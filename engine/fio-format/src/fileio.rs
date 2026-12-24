//! Crash-safe document writes (`engine/fileio.py`) and the map writer's
//! strict JSON (`editor/main_window.py` `_strict_json` / `_non_finite_at`).
//!
//! A document is serialised first, written to an exclusive sibling
//! `.fio-<16 hex>.tmp`, flushed and fsynced, given the replaced file's
//! permission bits, renamed over the destination, and the directory synced.
//! A symlinked destination is written through (its target is replaced).

use crate::ids::token_hex;
use fio_json::{DumpOptions, Map, Value};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// `os.path.realpath` for a path that may not exist yet.
fn realpath(path: &Path) -> PathBuf {
    if let Ok(p) = fs::canonicalize(path) {
        return p;
    }
    // A dangling symlink: follow it once.
    if let Ok(target) = fs::read_link(path) {
        let t = if target.is_absolute() { target } else { path.parent().unwrap_or(Path::new(".")).join(target) };
        return realpath(&t);
    }
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => {
            let parent = if parent.as_os_str().is_empty() { Path::new(".") } else { parent };
            fs::canonicalize(parent).map(|p| p.join(name)).unwrap_or_else(|_| path.to_path_buf())
        }
        _ => path.to_path_buf(),
    }
}

#[cfg(unix)]
fn sync_directory(dir: &Path) {
    if let Ok(f) = File::open(dir) {
        let _ = f.sync_all();
    }
}

#[cfg(not(unix))]
fn sync_directory(_dir: &Path) {}

/// `atomic_output(path)`: `write` fills the temporary file; on success it
/// replaces `path`. On any failure the temporary is removed and `path` is
/// untouched.
pub fn atomic_output(path: impl AsRef<Path>, write: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<()> {
    checked_output(path, write, |_| Ok(()))
}

/// [`atomic_output`], where what was written must also pass `check` (given
/// the temporary file) before it replaces `path` (Rust only).
pub fn checked_output(
    path: impl AsRef<Path>,
    write: impl FnOnce(&mut File) -> io::Result<()>,
    check: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    let path = realpath(path.as_ref());
    let dir = path.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."));
    let keep_mode = fs::metadata(&path).ok().filter(|m| m.is_file()).map(|m| m.permissions());
    let mut created = None;
    for _ in 0..100 {
        let temp = dir.join(format!(".fio-{}.tmp", token_hex(8)));
        let mut opts = OpenOptions::new();
        opts.read(true).write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o666);
        }
        match opts.open(&temp) {
            Ok(f) => {
                created = Some((temp, f));
                break;
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    let Some((temp, mut file)) = created else {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, "Could not create an exclusive temporary file"));
    };
    let result = (|| {
        write(&mut file)?;
        file.flush()?;
        file.sync_all()?;
        drop(file);
        check(&temp)?;
        if let Some(perm) = keep_mode {
            let _ = fs::set_permissions(&temp, perm);
        }
        fs::rename(&temp, &path)
    })();
    match result {
        Ok(()) => {
            sync_directory(&dir);
            Ok(())
        }
        Err(e) => {
            let _ = fs::remove_file(&temp);
            Err(e)
        }
    }
}

/// `write_text_atomic(path, text)` (UTF-8).
pub fn write_text_atomic(path: impl AsRef<Path>, text: &str) -> io::Result<()> {
    atomic_output(path, |f| f.write_all(text.as_bytes()))
}

/// `write_bytes` through [`atomic_output`].
pub fn write_bytes_atomic(path: impl AsRef<Path>, data: &[u8]) -> io::Result<()> {
    atomic_output(path, |f| f.write_all(data))
}

/// `write_json_atomic(path, data, **dump_kwargs)`: serialisation errors (a
/// NaN under `allow_nan=False`) are raised before the filesystem is touched.
pub fn write_json_atomic(path: impl AsRef<Path>, data: &Value, opts: &DumpOptions) -> io::Result<()> {
    let text = fio_json::try_dumps(data, opts).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    write_text_atomic(path, &text)
}

/// The two layouts a map is written in: `indent=4`, or minified
/// `separators=(",", ":")`. Both refuse NaN/infinity (`allow_nan=False`).
pub fn map_layout(minified: bool) -> DumpOptions {
    if minified {
        DumpOptions { separators: Some((",", ":")), allow_nan: false, ..Default::default() }
    } else {
        DumpOptions { indent: Some(4), allow_nan: false, ..Default::default() }
    }
}

/// `_non_finite_at(value)`: where the first NaN or infinite float is, for
/// example `brushes[3] ('wall').pos[1]`.
pub fn non_finite_at(value: &Value) -> Option<String> {
    fn walk(value: &Value, path: String) -> Option<String> {
        match value {
            Value::Float(f) => {
                if f.is_finite() {
                    None
                } else if path.is_empty() {
                    Some("a value".into())
                } else {
                    Some(path)
                }
            }
            Value::Object(m) => {
                let mut path = path;
                let mut name = m.get("name").filter(|v| v.truthy());
                if name.is_none() {
                    if let Some(Value::Object(p)) = m.get("properties") {
                        name = p.get("name");
                    }
                }
                if let Some(Value::Str(n)) = name {
                    if !n.is_empty() && path.ends_with(']') {
                        path = format!("{path} ('{n}')");
                    }
                }
                for (k, v) in m {
                    let p = if path.is_empty() { k.to_string() } else { format!("{path}.{k}") };
                    if let Some(found) = walk(v, p) {
                        return Some(found);
                    }
                }
                None
            }
            Value::Array(a) => {
                for (i, v) in a.iter().enumerate() {
                    if let Some(found) = walk(v, format!("{path}[{i}]")) {
                        return Some(found);
                    }
                }
                None
            }
            _ => None,
        }
    }
    walk(value, String::new())
}

/// `_non_finite_message(where)`.
pub fn non_finite_message(at: &str) -> String {
    format!("{at} is not a number (NaN or infinity); the map was not written. Fix that value and save again.")
}

/// `_strict_json(data, **layout)`: `json.dumps(allow_nan=False)`, the error
/// saying where the bad number is.
pub fn strict_json(data: &Value, opts: &DumpOptions) -> Result<String, String> {
    let opts = DumpOptions { allow_nan: false, ..opts.clone() };
    fio_json::try_dumps(data, &opts).map_err(|e| match non_finite_at(data) {
        Some(at) => non_finite_message(&at),
        None => e,
    })
}

/// `MainWindow._map_texts(minified)`: the map JSON and its paint file. The
/// paint and stamps are split out of the level (`terrain_stamp.split_level`)
/// and the level encoded strictly.
pub fn map_texts(level: &Map, minified: bool) -> Result<(String, Option<Map>), String> {
    let (level, stamps) = crate::terrain_stamp::split_level(level).map_err(|e| e.0)?;
    let text = strict_json(&Value::Object(level), &map_layout(minified))?;
    if let Some(s) = &stamps {
        if let Some(at) = non_finite_at(&Value::Object(s.clone())) {
            return Err(non_finite_message(&format!("the paint file's {at}")));
        }
    }
    Ok((text, stamps))
}

/// `terrain_stamp.write_map_stamps(map_path, data)` then the map itself, as
/// `MainWindow._commit_map_texts` writes them (paint first). An empty paint
/// file is only written to blank one already beside the map. Returns the
/// paint path written, if any.
pub fn commit_map_texts(map_path: impl AsRef<Path>, text: &str, stamps: Option<&Map>) -> io::Result<Option<PathBuf>> {
    let map_path = map_path.as_ref();
    let mut written = None;
    if let Some(data) = stamps {
        let paint = map_path.with_extension("paint");
        let empty = !data.get("stamps").is_some_and(Value::truthy)
            && !data.get("paint").is_some_and(Value::truthy)
            && !data.get("terrains").is_some_and(Value::truthy);
        let existing = crate::terrain_stamp::LEGACY_EXTENSIONS
            .iter()
            .map(|e| map_path.with_extension(e.trim_start_matches('.')))
            .chain(std::iter::once(paint.clone()))
            .any(|p| p.exists());
        if !(empty && !existing) {
            write_text_atomic(&paint, &crate::terrain_stamp::stamp_file_text(data))?;
            written = Some(paint);
        }
    }
    write_text_atomic(map_path, text)?;
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("fio-format-{tag}-{}", token_hex(6)));
        fs::create_dir_all(&d).unwrap();
        d
    }

    // tests/persistence/test_atomic_saves.py (shape): the destination holds
    // the old or the whole new document, and no temporary is left.
    #[test]
    fn atomic_replace_and_failure() {
        let d = tmpdir("atomic");
        let p = d.join("map.json");
        write_text_atomic(&p, "old").unwrap();
        let err = atomic_output(&p, |f| {
            f.write_all(b"half")?;
            Err(io::Error::other("boom"))
        });
        assert!(err.is_err());
        assert_eq!(fs::read_to_string(&p).unwrap(), "old");
        write_text_atomic(&p, "new").unwrap();
        assert_eq!(fs::read_to_string(&p).unwrap(), "new");
        let leftovers: Vec<_> = fs::read_dir(&d)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty());
        // NaN refused before the file is touched.
        let v = fio_json::parse(r#"{"a": NaN}"#).unwrap();
        assert!(write_json_atomic(&p, &v, &map_layout(false)).is_err());
        assert_eq!(fs::read_to_string(&p).unwrap(), "new");
        fs::remove_dir_all(&d).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn symlink_is_written_through_and_mode_kept() {
        use std::os::unix::fs::PermissionsExt;
        let d = tmpdir("link");
        let real = d.join("real.json");
        let link = d.join("link.json");
        fs::write(&real, "old").unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o640)).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        write_text_atomic(&link, "new").unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert_eq!(fs::read_to_string(&real).unwrap(), "new");
        assert_eq!(fs::metadata(&real).unwrap().permissions().mode() & 0o777, 0o640);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn non_finite_is_located() {
        let v = fio_json::parse(r#"{"brushes": [{"name": "floor", "pos": [0, 0, 0]}, {"name": "wall", "pos": [0, NaN, 0]}]}"#).unwrap();
        assert_eq!(non_finite_at(&v).as_deref(), Some("brushes[1] ('wall').pos[1]"));
        let err = strict_json(&v, &map_layout(true)).unwrap_err();
        assert_eq!(err, non_finite_message("brushes[1] ('wall').pos[1]"));
        assert_eq!(non_finite_at(&fio_json::parse("Infinity").unwrap()).as_deref(), Some("a value"));
        let t = fio_json::parse(r#"{"things": [{"properties": {"name": "lamp", "r": -Infinity}}]}"#).unwrap();
        assert_eq!(non_finite_at(&t).as_deref(), Some("things[0] ('lamp').properties.r"));
    }
}
