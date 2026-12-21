//! WebDAV server for browsing snapshot contents.
//!
//! Starts a read-only WebDAV server exposing snapshot contents as a virtual
//! filesystem. macOS Finder can mount it natively via "Connect to Server".

mod browser;
mod dav;
mod vfs;

#[cfg(test)]
mod tests;

use std::convert::Infallible;
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use dav_server::DavHandler;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use lru::LruCache;
use percent_encoding::percent_decode_str;
use tokio::net::TcpListener;

use crate::repo::Repo;
use crate::repo::control::{CancelToken, EventSink};
use vykar_types::error::{Result, VykarError};

use browser::{BrowserAction, classify_browser_request, html_escape, render_directory_html};
use dav::VykarDavFs;
use vfs::{DirLoader, VfsDir, VfsMeta, VfsNode, open_snapshot};

// ─── Public API ────────────────────────────────────────────────────────────

/// Progress events emitted by the mount command.
#[derive(Debug)]
pub enum MountProgressEvent {
    LoadingSnapshots,
    /// Sent only for a single snapshot built whole before serving (one
    /// without a usable listing key index); other snapshots and directories
    /// are read on first access. `name` is the resolved snapshot name, never
    /// `latest`.
    SnapshotLoaded {
        name: String,
        item_count: usize,
    },
    Serving {
        address: String,
    },
    ShuttingDown,
}

/// One mount.
#[derive(Debug, Clone, Copy)]
pub struct MountRequest<'a> {
    /// Serve this snapshot (an exact name, or `latest`) at the root; `None`:
    /// every snapshot as a directory.
    pub snapshot: Option<&'a str>,
    pub address: &'a str,
    pub cache_size: usize,
    /// With `snapshot: None`: only snapshots of these source labels; empty: all.
    pub source_filter: &'a [String],
}

/// How a mount opens the repository.
pub fn open_options() -> crate::repo::OpenOptions {
    crate::repo::OpenOptions::new().with_index()
}

/// Serve `repo` (opened with [`open_options`]) until `cancel` is cancelled.
///
/// With `req.snapshot` (an exact name, or `latest` for the newest snapshot),
/// that snapshot is served at the root; otherwise every
/// snapshot (filtered by `req.source_filter`) is a top-level directory. A
/// token cancelled before the call still binds and emits `Serving`, then
/// `ShuttingDown`, and returns `Ok(())`.
pub fn run_on_repo(
    repo: Repo,
    req: &MountRequest<'_>,
    events: Option<&dyn EventSink<MountProgressEvent>>,
    cancel: &CancelToken,
) -> Result<()> {
    if let Some(sink) = events {
        sink.emit(MountProgressEvent::LoadingSnapshots);
    }
    let repo = Arc::new(repo);
    let root = if let Some(query) = req.snapshot {
        // One snapshot: `latest` or an exact name, resolved as every
        // snapshot-oriented command does. Its root directory (or its whole
        // tree, without a usable key index) is read before serving, so a bad
        // snapshot fails the mount.
        let name = repo.manifest().resolve_snapshot(query)?.name.clone();
        let (root, item_count) = open_snapshot(&repo, &name)?;
        if let (Some(item_count), Some(sink)) = (item_count, events) {
            sink.emit(MountProgressEvent::SnapshotLoaded { name, item_count });
        }
        root
    } else {
        let entries: Vec<_> = repo
            .manifest()
            .snapshots
            .iter()
            .filter(|e| req.source_filter.is_empty() || req.source_filter.contains(&e.source_label))
            .cloned()
            .collect();
        multi_snapshot_root(&repo, &entries)
    };

    let cache_size = NonZeroUsize::new(req.cache_size)
        .unwrap_or_else(|| NonZeroUsize::new(256).expect("literal non-zero cache size"));
    let cache = Arc::new(Mutex::new(LruCache::new(cache_size)));

    let fs = VykarDavFs {
        root: root.clone(),
        repo,
        cache,
    };

    let handler = DavHandler::builder()
        .filesystem(Box::new(fs))
        .build_handler();

    let rt = tokio::runtime::Runtime::new()
        .map_err(|e| VykarError::Other(format!("failed to create tokio runtime: {e}")))?;

    let is_multi_snapshot = req.snapshot.is_none();
    rt.block_on(serve(
        handler,
        root,
        req.address,
        is_multi_snapshot,
        events,
        cancel,
    ))
}

/// The root of a multi-snapshot mount: one directory per snapshot of
/// `entries`, each read on first access. Reads nothing.
fn multi_snapshot_root(
    repo: &Arc<Repo>,
    entries: &[crate::repo::manifest::SnapshotEntry],
) -> VfsNode {
    let children = entries
        .iter()
        .map(|entry| {
            let dir = VfsDir::lazy(
                DirLoader::Snapshot {
                    repo: Arc::clone(repo),
                    name: entry.name.clone(),
                },
                VfsMeta {
                    mtime: SystemTime::from(entry.time),
                    ..VfsMeta::dir_default()
                },
            );
            (entry.name.clone(), VfsNode::Dir(Arc::new(dir)))
        })
        .collect();
    VfsNode::Dir(Arc::new(VfsDir::ready(children, VfsMeta::dir_default())))
}

async fn serve(
    handler: DavHandler,
    root: VfsNode,
    address: &str,
    is_multi_snapshot: bool,
    events: Option<&dyn EventSink<MountProgressEvent>>,
    cancel: &CancelToken,
) -> Result<()> {
    let addr: std::net::SocketAddr = address
        .parse()
        .map_err(|e| VykarError::Config(format!("invalid address '{address}': {e}")))?;

    let listener = TcpListener::bind(addr)
        .await
        .map_err(|e| VykarError::Other(format!("failed to bind to {addr}: {e}")))?;
    let bound = listener
        .local_addr()
        .map_err(|e| VykarError::Other(format!("local_addr failed: {e}")))?;
    let is_loopback_bind = bound.ip().is_loopback();
    if !is_loopback_bind {
        tracing::warn!(
            address = %bound,
            "mount server is listening on a non-loopback address over unauthenticated plaintext HTTP; decrypted backup contents are accessible on the network"
        );
    }

    if let Some(sink) = events {
        sink.emit(MountProgressEvent::Serving {
            address: format!("{bound}"),
        });
    }

    // One future for the whole loop: a new one per iteration would register
    // a new waiter (and, on a static token, may respawn its watcher thread).
    let cancelled = cancel.cancelled();
    tokio::pin!(cancelled);
    loop {
        tokio::select! {
            result = listener.accept() => {
                let (stream, _) = result
                    .map_err(|e| VykarError::Other(format!("accept error: {e}")))?;
                // WebDAV clients issue many small request/response pairs; Nagle's
                // algorithm delays each reply waiting for an ACK.
                if let Err(e) = stream.set_nodelay(true) {
                    tracing::debug!("failed to set TCP_NODELAY on WebDAV connection: {e}");
                }
                let io = TokioIo::new(stream);
                let handler = handler.clone();
                let root = root.clone();

                tokio::spawn(async move {
                    if let Err(e) = http1::Builder::new()
                        .serve_connection(
                            io,
                            service_fn(move |req| {
                                let handler = handler.clone();
                                let root = root.clone();
                                async move {
                                    if is_loopback_bind && !is_allowed_loopback_request(&req, bound) {
                                        let resp = hyper::Response::builder()
                                            .status(403)
                                            .header("content-type", "text/plain; charset=utf-8")
                                            .body(dav_server::body::Body::from(
                                                "Forbidden: invalid Host or Origin header\n",
                                            ))
                                            .expect("static 403 response is valid");
                                        return Ok::<_, Infallible>(resp);
                                    }
                                    match classify_browser_request(&req, &root) {
                                        BrowserAction::ServeHtml => {
                                            let raw_path = req.uri().path().to_string();
                                            let decoded = percent_decode_str(&raw_path).decode_utf8_lossy();
                                            let is_snapshot_root = is_multi_snapshot
                                                && decoded.trim_matches('/').is_empty();
                                            let (status, html) = match render_directory_html(&decoded, &root, is_snapshot_root) {
                                                Ok(html) => (200, html),
                                                Err(e) => {
                                                    tracing::warn!("mount: {decoded}: {e}");
                                                    (500, format!(
                                                        "<html><body><h1>Error</h1><p>{}</p></body></html>",
                                                        html_escape(&e.to_string())
                                                    ))
                                                }
                                            };
                                            let resp = hyper::Response::builder()
                                                .status(status)
                                                .header("content-type", "text/html; charset=utf-8")
                                                .body(dav_server::body::Body::from(html))
                                                .expect("static HTML response is valid");
                                            Ok::<_, Infallible>(resp)
                                        }
                                        BrowserAction::Redirect(location) => {
                                            let resp = hyper::Response::builder()
                                                .status(301)
                                                .header("location", location)
                                                .body(dav_server::body::Body::from(""))
                                                .expect("redirect response is valid");
                                            Ok::<_, Infallible>(resp)
                                        }
                                        BrowserAction::PassThrough => {
                                            Ok::<_, Infallible>(handler.handle(req).await)
                                        }
                                    }
                                }
                            }),
                        )
                        .await
                    {
                        tracing::debug!("connection error: {e}");
                    }
                });
            }
            () = &mut cancelled => {
                if let Some(sink) = events {
                    sink.emit(MountProgressEvent::ShuttingDown);
                }
                break;
            }
        }
    }

    Ok(())
}

/// Returns `true` when `authority` is a loopback host (`127.0.0.0/8`, `[::1]`,
/// or `localhost`) bound to `expected_port` (or omitting the port only when
/// `expected_port == 80`). Rejects DNS-rebinding hostnames and userinfo/paths.
fn is_allowed_loopback_host(authority: &str, expected_port: u16) -> bool {
    if authority.is_empty()
        || authority.contains('@')
        || authority.contains('/')
        || authority.contains('?')
        || authority.contains('#')
        || authority.chars().any(|c| c.is_ascii_whitespace())
    {
        return false;
    }

    let (is_loopback_host, port_opt) = if let Some(rest) = authority.strip_prefix('[') {
        let Some((addr_str, after)) = rest.split_once(']') else {
            return false;
        };
        let Ok(ip) = addr_str.parse::<std::net::Ipv6Addr>() else {
            return false;
        };
        if !ip.is_loopback() {
            return false;
        }
        let port_opt = if after.is_empty() {
            None
        } else if let Some(port_str) = after.strip_prefix(':') {
            Some(port_str)
        } else {
            return false;
        };
        (true, port_opt)
    } else {
        let (host, port_opt) = match authority.split_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (authority, None),
        };
        let is_loopback = host.eq_ignore_ascii_case("localhost")
            || host
                .parse::<std::net::Ipv4Addr>()
                .is_ok_and(|ip| ip.is_loopback());
        (is_loopback, port_opt)
    };

    if !is_loopback_host {
        return false;
    }

    match port_opt {
        None => expected_port == 80,
        Some(p) => p.parse::<u16>().ok() == Some(expected_port),
    }
}

/// Validates `Host` and `Origin` headers on loopback-bound mount requests to
/// mitigate DNS rebinding and cross-origin exfiltration from browsers.
pub(super) fn is_allowed_loopback_request<B>(
    req: &hyper::Request<B>,
    bound: std::net::SocketAddr,
) -> bool {
    let mut hosts = req.headers().get_all(hyper::header::HOST).iter();
    let Some(host_val) = hosts.next() else {
        return false;
    };
    if hosts.next().is_some() {
        return false;
    }
    let Ok(host_str) = host_val.to_str() else {
        return false;
    };
    if !is_allowed_loopback_host(host_str, bound.port()) {
        return false;
    }

    for origin_val in req.headers().get_all(hyper::header::ORIGIN) {
        let Ok(origin_str) = origin_val.to_str() else {
            return false;
        };
        let Some((scheme, authority)) = origin_str.split_once("://") else {
            return false;
        };
        if !scheme.eq_ignore_ascii_case("http") {
            return false;
        }
        if !is_allowed_loopback_host(authority, bound.port()) {
            return false;
        }
    }

    true
}
