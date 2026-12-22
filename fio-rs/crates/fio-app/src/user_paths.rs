//! Where Fio keeps what the user changes (`editor/user_paths.py`): a built
//! Fio (the `packaged` feature, as the release workflow builds it) keeps
//! its settings in the per-user data folder, never in its install folder
//! (replacing the install would lose them, and writing inside a signed
//! `Fio.app` breaks its signature); a source checkout keeps its own
//! `settings.ini` while its folder can be written.
//!
//! * macOS: `~/Library/Application Support/Fio`
//! * Windows: `%APPDATA%/Fio`
//! * elsewhere: `$XDG_DATA_HOME/Fio` (`~/.local/share/Fio`)

use std::path::{Path, PathBuf};

/// `APP_NAME`.
pub const APP_NAME: &str = "Fio";

/// `is_frozen`: a built Fio rather than a source checkout.
pub fn is_packaged() -> bool {
    cfg!(feature = "packaged")
}

/// `user_data_dir`: the per-user folder Fio writes to.
pub fn user_data_dir() -> PathBuf {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let base = if cfg!(target_os = "macos") {
        home.join("Library").join("Application Support")
    } else if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or(home)
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| home.join(".local").join("share"))
    };
    base.join(APP_NAME)
}

/// The per-user folder for what can be made again at any time (disk
/// streaming's page file; Rust-only): `~/Library/Caches/Fio`,
/// `%LOCALAPPDATA%/Fio/Cache`, `$XDG_CACHE_HOME/Fio` (`~/.cache/Fio`).
pub fn user_cache_dir() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    if cfg!(target_os = "macos") {
        home.join("Library").join("Caches").join(APP_NAME)
    } else if cfg!(windows) {
        match std::env::var_os("LOCALAPPDATA") {
            Some(d) => PathBuf::from(d).join(APP_NAME).join("Cache"),
            None => user_data_dir().join("Cache"),
        }
    } else {
        std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| home.join(".cache"))
            .join(APP_NAME)
    }
}

/// `_can_write`: whether a file can actually be created (and removed) in
/// `dir` (on Windows only trying tells: a read-only flag on a folder means
/// nothing there).
pub fn can_write(dir: &Path) -> bool {
    let probe = dir.join(format!(".fio-write-test-{}", std::process::id()));
    match std::fs::OpenOptions::new().write(true).create_new(true).open(&probe) {
        Ok(f) => {
            drop(f);
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

/// `writable_dir(root, 'saves')`: the folder save games live in, made on
/// demand.
pub fn saves_dir(root: &Path) -> PathBuf {
    saves_dir_in(root, is_packaged(), &user_data_dir())
}

/// [`saves_dir`] with its inputs given: a checkout's own `saves/` while it
/// can be written; otherwise the user folder's, which a built Fio fills the
/// first time from the saves in its install folder (`_migrate`).
pub fn saves_dir_in(root: &Path, packaged: bool, user_dir: &Path) -> PathBuf {
    let local = root.join("saves");
    if !packaged && std::fs::create_dir_all(&local).is_ok() && can_write(&local) {
        return local;
    }
    let user = user_dir.join("saves");
    let first = !user.exists();
    if std::fs::create_dir_all(&user).is_ok() && packaged && first {
        // Best effort: a file that cannot be copied stays where it was.
        for e in std::fs::read_dir(&local).into_iter().flatten().flatten() {
            if e.file_name().to_string_lossy().to_lowercase().ends_with(".fiosave") {
                let _ = std::fs::copy(e.path(), user.join(e.file_name()));
            }
        }
    }
    user
}

/// `writable_dir(root, 'maps')`: the folder autosaves are written in.
pub fn maps_dir(root: &Path) -> PathBuf {
    maps_dir_in(root, is_packaged(), &user_data_dir())
}

/// [`maps_dir`] with its inputs given: a checkout's own `maps/` while it can
/// be written; otherwise the user folder's, which a built Fio fills the
/// first time with the autosaves in its install folder.
pub fn maps_dir_in(root: &Path, packaged: bool, user_dir: &Path) -> PathBuf {
    let local = root.join("maps");
    if !packaged && std::fs::create_dir_all(&local).is_ok() && can_write(&local) {
        return local;
    }
    let user = user_dir.join("maps");
    let first = !user.exists();
    if std::fs::create_dir_all(&user).is_ok() && packaged && first {
        for e in std::fs::read_dir(&local).into_iter().flatten().flatten() {
            if e.file_name().to_string_lossy().ends_with("_autosave.json") {
                let _ = std::fs::copy(e.path(), user.join(e.file_name()));
            }
        }
    }
    user
}

/// `settings_path`: the `settings.ini` to read and save.
pub fn settings_path(root: &Path) -> PathBuf {
    settings_path_in(root, is_packaged(), &user_data_dir())
}

/// [`settings_path`] with its inputs given: a checkout's own file while its
/// folder can be written; otherwise (a built Fio, or a read-only checkout)
/// the user folder's, made the first time from the install's file (the
/// shipped defaults). If the user folder cannot be made, the install's.
pub fn settings_path_in(root: &Path, packaged: bool, user_dir: &Path) -> PathBuf {
    let bundled = root.join("settings.ini");
    if !packaged && can_write(root) {
        return bundled;
    }
    let user = user_dir.join("settings.ini");
    if !user.exists() {
        let made = std::fs::create_dir_all(user_dir).and_then(|_| {
            if bundled.is_file() {
                std::fs::copy(&bundled, &user).map(|_| ())
            } else {
                Ok(())
            }
        });
        if made.is_err() {
            return bundled;
        }
    }
    user
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_live_in_the_user_folder_when_built() {
        let t = std::env::temp_dir().join(format!("fio-user-saves-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        let (root, user) = (t.join("install"), t.join("user/Fio"));
        std::fs::create_dir_all(&root).unwrap();
        assert_eq!(saves_dir_in(&root, false, &user), root.join("saves"));
        assert!(root.join("saves").is_dir() && !user.exists());
        // A built Fio takes the install's saves with it, once.
        std::fs::write(root.join("saves/slot1.fiosave"), "one").unwrap();
        std::fs::write(root.join("saves/notes.txt"), "no").unwrap();
        let p = saves_dir_in(&root, true, &user);
        assert_eq!(p, user.join("saves"));
        assert_eq!(std::fs::read_to_string(p.join("slot1.fiosave")).unwrap(), "one");
        assert!(!p.join("notes.txt").exists());
        std::fs::write(p.join("slot1.fiosave"), "two").unwrap();
        assert_eq!(saves_dir_in(&root, true, &user), p);
        assert_eq!(std::fs::read_to_string(p.join("slot1.fiosave")).unwrap(), "two");
        let _ = std::fs::remove_dir_all(&t);
    }

    #[test]
    fn settings_live_in_the_user_folder_when_built() {
        let t = std::env::temp_dir().join(format!("fio-user-paths-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        let root = t.join("install");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("settings.ini"), "[Renderer]\nrenderer = Classic\n").unwrap();
        let user = t.join("user/Fio");

        // A checkout: its own file, nothing made elsewhere.
        assert_eq!(settings_path_in(&root, false, &user), root.join("settings.ini"));
        assert!(!user.exists());

        // A built Fio: the user folder's copy of the shipped defaults, kept
        // from then on (a later build does not overwrite it).
        let p = settings_path_in(&root, true, &user);
        assert_eq!(p, user.join("settings.ini"));
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "[Renderer]\nrenderer = Classic\n");
        std::fs::write(&p, "[Renderer]\nrenderer = HD_High\n").unwrap();
        assert_eq!(settings_path_in(&root, true, &user), p);
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "[Renderer]\nrenderer = HD_High\n");
        let _ = std::fs::remove_dir_all(&t);
    }
}
