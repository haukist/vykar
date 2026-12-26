/// `text` made safe for a tinyfiledialogs message. It replaces the whole
/// message when it holds an ASCII quote, and on Linux it passes the text to a
/// shell inside double quotes, so backticks and `$` must not reach it either.
/// The replacements are typographic so names stay readable.
pub(crate) fn dialog_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut open = true;
    for c in text.chars() {
        match c {
            '\'' | '\x60' => out.push('’'),
            '"' => {
                out.push(if open { '“' } else { '”' });
                open = !open;
            }
            '$' => out.push('＄'),
            c => out.push(c),
        }
    }
    out
}

/// Open a native folder picker starting at `default_path` (when non-empty).
///
/// On Windows, uses `rfd` (modern COM `IFileOpenDialog` / Windows 11 Explorer)
/// instead of `tinyfiledialogs`' legacy `SHBrowseForFolderW` tree dialog.
pub(crate) fn select_folder(title: &str, default_path: &str) -> Option<String> {
    #[cfg(target_os = "windows")]
    {
        let mut dialog = rfd::FileDialog::new().set_title(title);
        if !default_path.is_empty() && std::path::Path::new(default_path).is_dir() {
            dialog = dialog.set_directory(default_path);
        }
        dialog.pick_folder().map(|p| p.display().to_string())
    }
    #[cfg(not(target_os = "windows"))]
    {
        tinyfiledialogs::select_folder_dialog(title, default_path)
    }
}

/// Open a native file picker filtered to YAML configuration files.
///
/// On Windows, uses `rfd` (modern COM `IFileOpenDialog` / Windows 11 Explorer)
/// instead of `tinyfiledialogs`' legacy `GetOpenFileNameW`.
pub(crate) fn open_yaml_file(title: &str) -> Option<String> {
    #[cfg(target_os = "windows")]
    {
        rfd::FileDialog::new()
            .set_title(title)
            .add_filter("YAML files", &["yaml", "yml"])
            .pick_file()
            .map(|p| p.display().to_string())
    }
    #[cfg(not(target_os = "windows"))]
    {
        tinyfiledialogs::open_file_dialog(title, "", Some((&["*.yaml", "*.yml"], "YAML files")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialog_text_replaces_quotes_and_shell_characters() {
        let text = dialog_text("Sam's \"docs\" at \x60/x\x60 with ${HOME}");
        assert_eq!(text, "Sam’s “docs” at ’/x’ with ＄{HOME}");
        assert!(!text.contains(['\'', '"', '\x60', '$']));
        assert_eq!(dialog_text("plain “text”"), "plain “text”");
    }
}
