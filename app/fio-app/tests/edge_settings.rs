//! Edge cases of `settings.ini`.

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
fn settings_python_wrote_on_windows_are_read() {
    let (s, path) = settings_from_windows("read");
    let _ = std::fs::remove_file(path);
    assert_eq!(s.font_size, 17.0);
}

#[test]
fn settings_that_cannot_be_read_are_not_wiped() {
    let (s, path) = settings_from_windows("wipe");
    // As `switch_plugin`, `set_binding`, the Colours window and
    // `toggle_connection_links` save: the text read, changed, written.
    let text = fio_app::settings::set_ini(&s.read_text(), "Display", "show_connections", "True");
    s.write_text(&text).unwrap();
    let kept = std::fs::read(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    // In the encoding it had, so that Python there still reads it.
    assert!(kept.windows(5).any(|w| w == b"Andr\xe9"));
    assert!(
        kept.windows(14).any(|w| w == b"font_size = 17"),
        "{}",
        String::from_utf8_lossy(&kept)
    );
}

#[cfg(unix)]
#[test]
fn a_settings_file_that_cannot_be_read_is_not_written() {
    // A folder in its place: what no user, root included, can read.
    let path = std::env::temp_dir().join(format!("fio-edge-folder-{}.ini", std::process::id()));
    std::fs::create_dir_all(&path).unwrap();
    let s = Settings::load(&path);
    assert!(s.write_text("[Display]\n").is_err());
    assert!(path.is_dir());
    std::fs::remove_dir(&path).unwrap();
}
