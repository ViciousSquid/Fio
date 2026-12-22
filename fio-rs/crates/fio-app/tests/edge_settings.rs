//! Edge cases of `settings.ini`. Each fails until its fault is mended, so
//! all are ignored.

use fio_app::settings::Settings;

/// Python writes the file in the machine's own encoding (`main_window.py`,
/// `save_config`): on Windows an accented folder name is one byte.
fn settings_from_windows(name: &str) -> (Settings, std::path::PathBuf) {
    let path = std::env::temp_dir().join(format!("fio-edge-{name}-{}.ini", std::process::id()));
    let text = b"[Display]\nfont_size = 17\n\n[RecentFiles]\nfile1 = C:\\Andr\xe9\\maps\\a.json\n";
    std::fs::write(&path, text).unwrap();
    (Settings::load(&path), path)
}

#[test]
#[ignore = "edge case: a settings.ini that is not UTF-8 is read as an empty one"]
fn settings_python_wrote_on_windows_are_read() {
    let (s, path) = settings_from_windows("read");
    let _ = std::fs::remove_file(path);
    assert_eq!(s.font_size, 17.0);
}

#[test]
#[ignore = "edge case: a settings.ini that is not UTF-8 is wiped by a plugin switch, a key binding, a colour or the link lines' switch"]
fn settings_that_cannot_be_read_are_not_wiped() {
    let (s, path) = settings_from_windows("wipe");
    // As `switch_plugin`, `set_binding`, the Colours window and
    // `toggle_connection_links` save: the text read, changed, written.
    let text = fio_app::settings::set_ini(&s.read_text(), "Display", "show_connections", "True");
    let _ = s.write_text(&text);
    let kept = std::fs::read(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    assert!(
        kept.windows(14).any(|w| w == b"font_size = 17"),
        "{}",
        String::from_utf8_lossy(&kept)
    );
}
