#[derive(Clone)]
pub struct ServerSection {
    /// Root directory where repositories are stored.
    pub data_dir: String,

    /// Shared bearer token for authentication.
    pub token: String,

    /// If true, committed objects are neither overwritten nor deleted: only
    /// `locks/`, `sessions/` and the legacy `index` and `index.gen` stay
    /// mutable, and `index.d/` objects may be re-PUT with their own bytes.
    /// Only temp files, locks and sessions can be deleted.
    pub append_only: bool,
}

impl Default for ServerSection {
    fn default() -> Self {
        Self {
            data_dir: "/var/lib/vykar".to_string(),
            token: String::new(),
            append_only: false,
        }
    }
}

impl std::fmt::Debug for ServerSection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let token_view = if self.token.is_empty() {
            ""
        } else {
            "<redacted>"
        };
        f.debug_struct("ServerSection")
            .field("data_dir", &self.data_dir)
            .field("token", &token_view)
            .field("append_only", &self.append_only)
            .finish()
    }
}

pub use vykar_common::display::parse_size;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_redacts_server_token() {
        let cfg = ServerSection {
            data_dir: "/var/lib/vykar".into(),
            token: "SERVER_TOKEN_SENTINEL".into(),
            append_only: true,
        };
        let dbg = format!("{cfg:?}");
        assert!(dbg.contains("<redacted>"));
        assert!(!dbg.contains("SERVER_TOKEN_SENTINEL"));
    }
}
