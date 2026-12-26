//! Windows 11 native styling integration: DWM Mica backdrop, rounded window
//! corners, dark title-bar sync, native window icon, and Fluent 2 font family
//! selection.
//!
//! Non-Windows platforms compile to clean no-ops so callers do not need
//! `#[cfg]` guards around every window setup path.
#![cfg_attr(target_os = "windows", allow(unsafe_code))]

use slint::ComponentHandle;

use crate::{DiffWindow, MainWindow, RestoreWindow, Style};

/// Window components that expose the shared [`Style`] global.
pub(crate) trait StyledWindow: ComponentHandle + 'static {
    fn style(&self) -> Style<'_>;
}

impl StyledWindow for MainWindow {
    fn style(&self) -> Style<'_> {
        self.global::<Style>()
    }
}

impl StyledWindow for RestoreWindow {
    fn style(&self) -> Style<'_> {
        self.global::<Style>()
    }
}

impl StyledWindow for DiffWindow {
    fn style(&self) -> Style<'_> {
        self.global::<Style>()
    }
}

/// Apply platform font families and install the Windows 11 DWM backdrop hook
/// on a newly created window.
pub(crate) fn configure_window<W: StyledWindow>(component: &W) {
    let style = component.style();
    style.set_ui_font(ui_font_family().into());
    style.set_mono_font(mono_font_family().into());
    style.set_icon_font(icon_font_family().into());
    install_window_backdrop(component, |w, active| {
        w.style().set_mica_active(active);
    });
}

/// Show `component` and synchronize Windows 11 DWM chrome (Mica backdrop,
/// rounded corners, dark title bar) and the native window icon once its `HWND`
/// exists.
pub(crate) fn show_window<W: StyledWindow>(component: &W) -> Result<(), slint::PlatformError> {
    component.show()?;
    sync_window_backdrop(component, |w, active| {
        w.style().set_mica_active(active);
    });
    Ok(())
}

/// Minimum Windows build number for Windows 11 rounded corners and Fluent 2
/// typography (`Segoe UI Variable`).
#[cfg(any(target_os = "windows", test))]
const WIN11_BUILD: u32 = 22000;

/// Minimum Windows build number that supports `DWMWA_SYSTEMBACKDROP_TYPE`
/// (Windows 11 22H2 and later).
#[cfg(any(target_os = "windows", test))]
const WIN11_22H2_BUILD: u32 = 22621;

/// Parse a Windows `CurrentBuildNumber` registry string into a numeric build.
#[cfg(any(target_os = "windows", test))]
fn parse_build_number(raw: &str) -> Option<u32> {
    raw.trim().parse::<u32>().ok()
}

/// Whether a Windows build supports rounded corners and Windows 11 typography.
#[cfg(any(target_os = "windows", test))]
const fn supports_win11_chrome(build: u32) -> bool {
    build >= WIN11_BUILD
}

/// Whether a Windows build supports `DWMWA_SYSTEMBACKDROP_TYPE` (Mica).
#[cfg(any(target_os = "windows", test))]
const fn supports_mica(build: u32) -> bool {
    build >= WIN11_22H2_BUILD
}

/// Select the preferred Windows UI font family given the OS build and whether
/// `Segoe UI Variable Text` is installed.
#[cfg(any(target_os = "windows", test))]
const fn select_windows_ui_font(build: u32, has_segoe_variable: bool) -> &'static str {
    if supports_win11_chrome(build) && has_segoe_variable {
        "Segoe UI Variable Text"
    } else {
        "Segoe UI"
    }
}

/// Select the preferred Windows monospace font family.
#[cfg(any(target_os = "windows", test))]
const fn select_windows_mono_font(has_cascadia_mono: bool) -> &'static str {
    if has_cascadia_mono {
        "Cascadia Mono"
    } else {
        "Consolas"
    }
}

/// Select the preferred Windows vector icon font family.
#[cfg(any(target_os = "windows", test))]
const fn select_windows_icon_font(has_fluent_icons: bool, has_mdl2_assets: bool) -> &'static str {
    if has_fluent_icons {
        "Segoe Fluent Icons"
    } else if has_mdl2_assets {
        "Segoe MDL2 Assets"
    } else {
        ""
    }
}

/// Preferred UI font family for the current OS.
pub(crate) fn ui_font_family() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        select_windows_ui_font(
            windows_build_number(),
            windows_font_installed("Segoe UI Variable"),
        )
    }
    #[cfg(target_os = "macos")]
    {
        "Helvetica Neue"
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        ""
    }
}

/// Preferred monospace font family for code, paths, and the YAML editor.
pub(crate) fn mono_font_family() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        select_windows_mono_font(windows_font_installed("Cascadia Mono"))
    }
    #[cfg(target_os = "macos")]
    {
        "Menlo"
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        "DejaVu Sans Mono"
    }
}

/// Preferred hinted vector icon font on Windows (`Segoe Fluent Icons` on
/// Windows 11, `Segoe MDL2 Assets` on Windows 10). Returns `""` on non-Windows
/// (or when neither font is installed) so Slint falls back to SVG icons.
pub(crate) fn icon_font_family() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        select_windows_icon_font(
            windows_font_installed("Segoe Fluent Icons"),
            windows_font_installed("Segoe MDL2 Assets"),
        )
    }
    #[cfg(not(target_os = "windows"))]
    {
        ""
    }
}

/// Attach a Windows 11 DWM Mica backdrop and rounded corners to `component`'s
/// native window once it is created (and re-apply if recreated after hide/show).
///
/// Calls `set_mica(&component, active)` on the UI event loop so Slint switches
/// the window background to `transparent` only when DWM Mica actually succeeded,
/// keeping a crisp opaque Fluent 2 fallback on Windows 10 or unsupported hosts.
fn install_window_backdrop<W: ComponentHandle + 'static>(component: &W, set_mica: fn(&W, bool)) {
    #[cfg(target_os = "windows")]
    windows_impl::install_window_backdrop(component, set_mica);
    #[cfg(not(target_os = "windows"))]
    let _ = (component, set_mica);
}

/// Apply Windows 11 DWM chrome (Mica backdrop, rounded corners, dark title bar)
/// to `component` after calling `.show()`.
///
/// Because Slint's winit backend creates the native `HWND` lazily when the event
/// loop runs after `show()`, and Skia's software/D3D surfaces do not always fire
/// `RenderingState::BeforeRendering`, this retries briefly on the UI event loop
/// until the `HWND` is ready and stops as soon as it succeeds.
fn sync_window_backdrop<W: ComponentHandle + 'static>(component: &W, set_mica: fn(&W, bool)) {
    #[cfg(target_os = "windows")]
    windows_impl::sync_window_backdrop(component, set_mica);
    #[cfg(not(target_os = "windows"))]
    let _ = (component, set_mica);
}

#[cfg(target_os = "windows")]
fn windows_build_number() -> u32 {
    use std::sync::OnceLock;
    static BUILD: OnceLock<u32> = OnceLock::new();
    *BUILD.get_or_init(|| {
        let hklm = winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE);
        hklm.open_subkey("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion")
            .ok()
            .and_then(|key| key.get_value::<String, _>("CurrentBuildNumber").ok())
            .and_then(|raw| parse_build_number(&raw))
            .unwrap_or(0)
    })
}

#[cfg(target_os = "windows")]
fn windows_font_installed(prefix: &str) -> bool {
    let prefix_lower = prefix.to_ascii_lowercase();
    for root in [
        winreg::enums::HKEY_LOCAL_MACHINE,
        winreg::enums::HKEY_CURRENT_USER,
    ] {
        let key = winreg::RegKey::predef(root);
        if let Ok(fonts) = key.open_subkey("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Fonts")
        {
            for name in fonts.enum_values().flatten().map(|(n, _)| n) {
                if name.to_ascii_lowercase().starts_with(&prefix_lower) {
                    return true;
                }
            }
        }
    }
    false
}

#[cfg(target_os = "windows")]
mod windows_impl {
    use std::cell::Cell;

    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use slint::{ComponentHandle, RenderingState};
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::Graphics::Dwm::{
        DWMSBT_MAINWINDOW, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE,
        DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmExtendFrameIntoClientArea,
        DwmSetWindowAttribute,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Controls::MARGINS;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_SHARED, LoadImageW, SM_CXICON,
        SM_CXSMICON, SM_CYICON, SM_CYSMICON, SendMessageW, WM_SETICON,
    };

    use super::{supports_mica, supports_win11_chrome, windows_build_number};

    /// Resource ID assigned by `winresource::WindowsResource::set_icon` in `build.rs`.
    const APP_ICON_RESOURCE_ID: *const u16 = std::ptr::without_provenance(1);

    /// Apply the embedded multi-resolution `.ico` to the window's title bar
    /// (`ICON_SMALL`) and taskbar/Alt+Tab switcher (`ICON_BIG`).
    ///
    /// winit leaves both `WNDCLASSEXW.hIcon` and `hIconSm` null on Windows, so
    /// without explicit `WM_SETICON` calls Windows falls back to the default
    /// application icon even when `icon.ico` is embedded in the executable.
    /// Must be called on the UI thread that owns `hwnd`.
    fn apply_window_icon(hwnd: HWND) {
        // SAFETY: passing null returns the module handle of the current executable.
        let hinstance = unsafe { GetModuleHandleW(std::ptr::null()) };
        if hinstance.is_null() {
            return;
        }
        for (icon_slot, cx_metric, cy_metric) in [
            (ICON_SMALL, SM_CXSMICON, SM_CYSMICON),
            (ICON_BIG, SM_CXICON, SM_CYICON),
        ] {
            // SAFETY: `GetSystemMetrics` has no preconditions.
            let cx = unsafe { GetSystemMetrics(cx_metric) };
            // SAFETY: `GetSystemMetrics` has no preconditions.
            let cy = unsafe { GetSystemMetrics(cy_metric) };
            // SAFETY: `hinstance` is the current executable module and
            // `APP_ICON_RESOURCE_ID` is the `MAKEINTRESOURCEW(1)` ID embedded by
            // `winresource`. `LR_SHARED` returns a process-lifetime handle that
            // must not be destroyed.
            let hicon = unsafe {
                LoadImageW(
                    hinstance,
                    APP_ICON_RESOURCE_ID,
                    IMAGE_ICON,
                    cx,
                    cy,
                    LR_SHARED,
                )
            };
            if !hicon.is_null() {
                // SAFETY: `hwnd` is a live top-level window owned by the UI thread
                // and `hicon` is a valid shared `HICON` for the process lifetime.
                unsafe {
                    SendMessageW(hwnd, WM_SETICON, icon_slot as usize, hicon as isize);
                }
            }
        }
    }

    fn system_prefers_dark_mode() -> bool {
        let hkcu = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
        hkcu.open_subkey("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize")
            .ok()
            .and_then(|key| key.get_value::<u32, _>("AppsUseLightTheme").ok())
            .is_some_and(|v| v == 0)
    }

    fn apply_dwm_chrome(hwnd: HWND) -> bool {
        let build = windows_build_number();

        let dark: i32 = i32::from(system_prefers_dark_mode());
        // SAFETY: `hwnd` is a live top-level Win32 window handle from the Slint
        // backend; `dark` is a valid `BOOL` (`i32`) whose size matches `cbattribute`.
        let _ = unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
                (&raw const dark).cast(),
                size_of::<i32>() as u32,
            )
        };

        if supports_win11_chrome(build) {
            let corner_pref: i32 = DWMWCP_ROUND;
            // SAFETY: `hwnd` is live and `corner_pref` is a valid `DWM_WINDOW_CORNER_PREFERENCE`.
            let _ = unsafe {
                DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                    (&raw const corner_pref).cast(),
                    size_of::<i32>() as u32,
                )
            };
        }

        if !supports_mica(build) {
            return false;
        }

        // Extend the DWM glass frame across the entire client area so transparent
        // pixels rendered by Slint/Skia reveal the real Windows 11 Mica surface.
        let margins = MARGINS {
            cxLeftWidth: -1,
            cxRightWidth: -1,
            cyTopHeight: -1,
            cyBottomHeight: -1,
        };
        // SAFETY: `hwnd` is live and `margins` points to an initialized `MARGINS` struct.
        let extend_hr = unsafe { DwmExtendFrameIntoClientArea(hwnd, &raw const margins) };
        if extend_hr < 0 {
            return false;
        }

        let backdrop: i32 = DWMSBT_MAINWINDOW;
        // SAFETY: `hwnd` is live and `backdrop` is a valid `DWM_SYSTEMBACKDROP_TYPE`.
        let backdrop_hr = unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE as u32,
                (&raw const backdrop).cast(),
                size_of::<i32>() as u32,
            )
        };
        backdrop_hr >= 0
    }

    pub(super) fn sync_window_backdrop<W: ComponentHandle + 'static>(
        component: &W,
        set_mica: fn(&W, bool),
    ) {
        fn try_apply<W: ComponentHandle + 'static>(
            weak: slint::Weak<W>,
            set_mica: fn(&W, bool),
            remaining_attempts: u8,
        ) {
            let Some(win) = weak.upgrade() else {
                return;
            };
            let window_handle = win.window().window_handle();
            if let Ok(handle) = window_handle.window_handle()
                && let RawWindowHandle::Win32(win32) = handle.as_raw()
            {
                let hwnd: HWND = win32.hwnd.get() as HWND;
                apply_window_icon(hwnd);
                let mica_active = apply_dwm_chrome(hwnd);
                set_mica(&win, mica_active);
                return;
            }
            if remaining_attempts > 0 {
                slint::Timer::single_shot(std::time::Duration::from_millis(30), move || {
                    try_apply(weak, set_mica, remaining_attempts - 1);
                });
            }
        }

        let weak = component.as_weak();
        let _ = slint::invoke_from_event_loop(move || {
            try_apply(weak, set_mica, 15);
        });
    }

    pub(super) fn install_window_backdrop<W: ComponentHandle + 'static>(
        component: &W,
        set_mica: fn(&W, bool),
    ) {
        let weak = component.as_weak();
        let needs_apply = Cell::new(true);
        let applied_hwnd = Cell::new(0isize);

        // Headless/software backends used in unit tests may return `Unsupported`.
        let _ =
            component
                .window()
                .set_rendering_notifier(move |state, _graphics_api| match state {
                    RenderingState::RenderingSetup => {
                        needs_apply.set(true);
                    }
                    RenderingState::BeforeRendering => {
                        if !needs_apply.replace(false) {
                            return;
                        }
                        let Some(win) = weak.upgrade() else {
                            return;
                        };
                        let window_handle = win.window().window_handle();
                        let Ok(handle) = window_handle.window_handle() else {
                            // Window handle not populated yet; retry on next frame.
                            needs_apply.set(true);
                            return;
                        };
                        let RawWindowHandle::Win32(win32) = handle.as_raw() else {
                            return;
                        };
                        let raw_hwnd = win32.hwnd.get();
                        if applied_hwnd.get() == raw_hwnd {
                            return;
                        }
                        let hwnd: HWND = raw_hwnd as HWND;
                        let mica_active = apply_dwm_chrome(hwnd);
                        applied_hwnd.set(raw_hwnd);

                        let weak_ui = win.as_weak();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(ui) = weak_ui.upgrade() {
                                if let Ok(handle) = ui.window().window_handle().window_handle()
                                    && let RawWindowHandle::Win32(win32) = handle.as_raw()
                                {
                                    apply_window_icon(win32.hwnd.get() as HWND);
                                }
                                set_mica(&ui, mica_active);
                            }
                        });
                    }
                    RenderingState::RenderingTeardown => {
                        applied_hwnd.set(0);
                        needs_apply.set(true);
                    }
                    _ => {}
                });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_build_number_handles_valid_and_invalid_strings() {
        assert_eq!(parse_build_number("26300"), Some(26300));
        assert_eq!(parse_build_number("  22621\n"), Some(22621));
        assert_eq!(parse_build_number(""), None);
        assert_eq!(parse_build_number("win11"), None);
    }

    #[test]
    fn win11_capabilities_match_build_thresholds() {
        // Windows 10 22H2
        assert!(!supports_win11_chrome(19045));
        assert!(!supports_mica(19045));

        // Windows 11 21H2: rounded corners & Segoe UI Variable, no DWMWA_SYSTEMBACKDROP_TYPE
        assert!(supports_win11_chrome(22000));
        assert!(!supports_mica(22000));

        // Windows 11 22H2+
        assert!(supports_win11_chrome(22621));
        assert!(supports_mica(22621));
        assert!(supports_mica(26300));
    }

    #[test]
    fn windows_font_selection_respects_build_and_availability() {
        assert_eq!(
            select_windows_ui_font(26300, true),
            "Segoe UI Variable Text"
        );
        assert_eq!(select_windows_ui_font(26300, false), "Segoe UI");
        assert_eq!(select_windows_ui_font(19045, true), "Segoe UI");

        assert_eq!(select_windows_mono_font(true), "Cascadia Mono");
        assert_eq!(select_windows_mono_font(false), "Consolas");

        assert_eq!(select_windows_icon_font(true, true), "Segoe Fluent Icons");
        assert_eq!(select_windows_icon_font(false, true), "Segoe MDL2 Assets");
        assert_eq!(select_windows_icon_font(false, false), "");
    }

    #[test]
    fn platform_font_families_match_target_os() {
        assert!(!mono_font_family().is_empty());
        #[cfg(not(target_os = "windows"))]
        assert_eq!(icon_font_family(), "");
    }
}
