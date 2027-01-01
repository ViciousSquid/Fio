//! `.fiopak` files are Fio's (Rust only; owner, 2027-01-01): a double click
//! plays one, and "Edit in Fio" opens it in the editor. On a Mac the bundle
//! says so itself (`.github/workflows/fio-build.yml`); Windows and Linux are
//! told here, by a built Fio a person starts, for that person alone: there
//! is no installer. A program that already has the extension keeps it, and
//! Fio is only offered beside it.

use std::path::Path;

/// Tell the system, where it does not know it yet. Whatever fails, Fio
/// starts all the same. (Linux: on a thread, it runs the system's own tools.)
pub fn tell(root: &Path) {
    let exe = std::env::var_os("APPIMAGE")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::current_exe().ok());
    let Some(exe) = exe else { return };
    #[cfg(windows)]
    windows::tell(&exe, root);
    #[cfg(target_os = "linux")]
    if let Some(data) = dirs::data_dir() {
        let root = root.to_owned();
        std::thread::spawn(move || linux::tell(&exe, &root, &data));
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    let _ = (exe, root);
}

/// The registry's keys under `HKEY_CURRENT_USER\Software\Classes`, and what
/// each says by itself.
#[cfg(any(windows, test))]
fn classes(exe: &str, icon: &str) -> Vec<(&'static str, String)> {
    vec![
        ("Fio.Package", "Fio game package".into()),
        ("Fio.Package\\DefaultIcon", format!("\"{icon}\"")),
        ("Fio.Package\\shell\\open", "Open with Fio".into()),
        (
            "Fio.Package\\shell\\open\\command",
            format!("\"{exe}\" \"%1\""),
        ),
        ("Fio.Package\\shell\\edit", "Edit in Fio".into()),
        (
            "Fio.Package\\shell\\edit\\command",
            format!("\"{exe}\" --edit \"%1\""),
        ),
    ]
}

#[cfg(windows)]
mod windows {
    use std::path::Path;
    use windows_sys::Win32::System::Registry::{
        RegGetValueW, RegSetKeyValueW, HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, REG_SZ,
        RRF_RT_REG_SZ,
    };
    use windows_sys::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn read(top: HKEY, key: &str, name: &str) -> Option<String> {
        let (key, name) = (wide(key), wide(name));
        let mut buf = [0u16; 2048];
        let mut len = std::mem::size_of_val(&buf) as u32;
        // SAFETY: the strings end in a 0, and `buf` holds `len` bytes.
        let err = unsafe {
            RegGetValueW(
                top,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                &mut len,
            )
        };
        let n = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
        (err == 0).then(|| String::from_utf16_lossy(&buf[..n]))
    }

    /// Whether it had to be written.
    fn write(key: &str, name: &str, value: &str) -> bool {
        let key = format!("Software\\Classes\\{key}");
        if read(HKEY_CURRENT_USER, &key, name).as_deref() == Some(value) {
            return false;
        }
        let (key, name, value) = (wide(&key), wide(name), wide(value));
        // SAFETY: as above; the value's length is in bytes, its 0 included.
        let err = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                REG_SZ,
                value.as_ptr().cast(),
                (value.len() * 2) as u32,
            )
        };
        err == 0
    }

    pub fn tell(exe: &Path, root: &Path) {
        let icon = root.join("assets").join("fiopak.ico");
        let (exe, icon) = (exe.to_string_lossy(), icon.to_string_lossy());
        let mut new = false;
        for (key, value) in super::classes(&exe, &icon) {
            new |= write(key, "", &value);
        }
        new |= write(".fiopak\\OpenWithProgids", "Fio.Package", "");
        let whose = read(HKEY_CLASSES_ROOT, ".fiopak", "").unwrap_or_default();
        if whose.is_empty() {
            new |= write(".fiopak", "", "Fio.Package");
        }
        if new {
            // SAFETY: both items are none, as this event has it.
            unsafe {
                SHChangeNotify(
                    SHCNE_ASSOCCHANGED as i32,
                    SHCNF_IDLIST,
                    std::ptr::null(),
                    std::ptr::null(),
                );
            }
        }
    }
}

#[cfg(any(target_os = "linux", test))]
mod linux {
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};

    const TYPE: &str = "application/x-fiopak";

    /// As an `Exec` line has a word.
    fn quoted(word: &str) -> String {
        let mut out = String::from("\"");
        for c in word.chars() {
            match c {
                // (The file's own escape is undone before the line's.)
                '\\' => out.push_str("\\\\\\\\"),
                '"' | '`' | '$' => out.extend(["\\\\", &c.to_string()]),
                '%' => out.push_str("%%"),
                c => out.push(c),
            }
        }
        out + "\""
    }

    /// What is written, under the person's own `data` folder.
    pub(super) fn files(exe: &str, icon: &str, data: &Path) -> Vec<(PathBuf, String)> {
        let entry = |name: &str, flag: &str, rest: &str| {
            format!(
                "[Desktop Entry]\nType=Application\nName={name}\nExec={}{flag} %f\nIcon={icon}\nTerminal=false\nMimeType={TYPE};\n{rest}",
                quoted(exe)
            )
        };
        let apps = data.join("applications");
        vec![
            (
                data.join("mime/packages/fio.xml"),
                format!(
                    "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<mime-info xmlns=\"http://www.freedesktop.org/standards/shared-mime-info\">\n  <mime-type type=\"{TYPE}\">\n    <comment>Fio game package</comment>\n    <icon name=\"application-x-fiopak\"/>\n    <glob pattern=\"*.fiopak\"/>\n  </mime-type>\n</mime-info>\n"
                ),
            ),
            (
                apps.join("fio.desktop"),
                entry("Fio", "", "Categories=Game;Development;\n"),
            ),
            (
                apps.join("fio-edit.desktop"),
                entry("Edit in Fio", " --edit", "NoDisplay=true\n"),
            ),
        ]
    }

    /// One of the system's tools, and what it says. There may be none.
    fn run(tool: &str, args: &[&std::ffi::OsStr]) -> Option<String> {
        let done = Command::new(tool)
            .args(args)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        Some(String::from_utf8_lossy(&done.stdout).trim().to_owned())
    }

    pub fn tell(exe: &Path, root: &Path, data: &Path) {
        let app = root.join("assets/icon.png");
        let (exe, app) = (exe.to_string_lossy(), app.to_string_lossy());
        let mut new = false;
        for (to, text) in files(&exe, &app, data) {
            if std::fs::read_to_string(&to).ok().as_ref() == Some(&text) {
                continue;
            }
            let made = to.parent().map(std::fs::create_dir_all);
            new |= matches!(made, Some(Ok(()))) && std::fs::write(&to, text).is_ok();
        }
        if !new {
            return;
        }
        let icons = data.join("icons/hicolor/256x256/mimetypes");
        if std::fs::create_dir_all(&icons).is_ok() {
            let _ = std::fs::copy(
                root.join("assets/fiopak.png"),
                icons.join("application-x-fiopak.png"),
            );
        }
        run("update-mime-database", &[data.join("mime").as_os_str()]);
        run(
            "update-desktop-database",
            &[data.join("applications").as_os_str()],
        );
        let [query, default, kind] = ["query", "default", TYPE].map(std::ffi::OsStr::new);
        let whose = run("xdg-mime", &[query, default, kind]).unwrap_or_default();
        if whose.is_empty() || whose == "fio-edit.desktop" {
            run("xdg-mime", &[default, "fio.desktop".as_ref(), kind]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_systems_are_told() {
        let all = classes("C:\\My Games\\Fio.exe", "C:\\My Games\\assets\\fiopak.ico");
        let of = |key: &str| {
            let found = all.iter().find(|(k, _)| *k == key);
            found.map(|(_, v)| v.as_str())
        };
        assert_eq!(
            of("Fio.Package\\shell\\open\\command"),
            Some("\"C:\\My Games\\Fio.exe\" \"%1\"")
        );
        assert_eq!(
            of("Fio.Package\\shell\\edit\\command"),
            Some("\"C:\\My Games\\Fio.exe\" --edit \"%1\"")
        );

        let files = linux::files("/opt/My $ 5%/Fio", "/opt/icon.png", Path::new("/d"));
        let [mime, play, edit] = &files[..] else {
            panic!("{files:?}")
        };
        assert!(mime.1.contains("glob pattern=\"*.fiopak\""));
        assert_eq!(play.0, Path::new("/d/applications/fio.desktop"));
        assert!(
            play.1.contains("\nExec=\"/opt/My \\\\$ 5%%/Fio\" %f\n"),
            "{}",
            play.1
        );
        assert!(edit.1.contains("Fio\" --edit %f\n") && edit.1.contains("NoDisplay=true"));
    }

    /// Each system's own picture of the files is there.
    #[test]
    fn the_icons_are_there() {
        let assets = fio_sim::assets::default_project_root().join("assets");
        for (name, starts) in [
            ("fiopak.ico", &b"\0\0\x01\0"[..]),
            ("fiopak.icns", b"icns"),
            ("fiopak.png", b"\x89PNG"),
            ("icon.png", b"\x89PNG"),
        ] {
            let bytes = std::fs::read(assets.join(name)).unwrap();
            assert!(bytes.starts_with(starts), "{name}");
        }
    }
}
