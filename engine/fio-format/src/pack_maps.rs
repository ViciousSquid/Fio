//! Maps inside the user's packs (`assets/*.fiopak`; Rust only).
//!
//! A pack's `maps/<name>.json` is a map of the project it is in: it has the
//! path `<root>/maps/<name>.json`, where a file of that name comes before
//! it, as a loose asset comes before a packed one. So it is listed, opened,
//! led to and played as any other; saved, it becomes such a file, and the
//! pack is never written. Take the pack away and the map is not there.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use crate::asset_archive::{self, casefold, MAX_ENTRY_BYTES};
use crate::zip::{ZipArchive, ZipEntry};

/// The map a pack's member stands for: `maps/<name>.json`, or that in the
/// one folder the pack was zipped in.
pub fn map_name(member: &str) -> Option<&str> {
    let parts: Vec<&str> = member.split(['/', '\\']).collect();
    let name = match parts[..] {
        ["maps", name] => name,
        [top, "maps", name] if !matches!(top, "" | "." | ".." | "assets") => name,
        _ => return None,
    };
    let plain = !name.starts_with('.') && !name.contains(':') && !name.chars().any(char::is_control);
    (plain && name.len() > 5 && name.to_lowercase().ends_with(".json")).then_some(name)
}

type Sign = (Option<SystemTime>, u64);

/// A pack's maps, first of a name only.
struct Pack {
    sign: Sign,
    maps: Vec<(String, ZipEntry)>,
}

fn sign(p: &Path) -> Option<Sign> {
    let m = std::fs::metadata(p).ok()?;
    Some((m.modified().ok(), m.len()))
}

fn look(pack: &Path) -> Option<Vec<(String, ZipEntry)>> {
    let mut zip = ZipArchive::new(std::io::BufReader::new(std::fs::File::open(pack).ok()?)).ok()?;
    // (A pack that is refused gives nothing: `AssetIndex` says why.)
    asset_archive::readable(&mut zip).ok()?;
    asset_archive::admit(zip.entries(), asset_archive::Kind::Pack).ok()?;
    let mut out: Vec<(String, ZipEntry)> = Vec::new();
    for e in zip.entries().iter().filter(|e| e.file_size <= MAX_ENTRY_BYTES && !asset_archive::symlink(e)) {
        let Some(name) = map_name(&e.name) else { continue };
        if !out.iter().any(|(n, _)| casefold(n) == casefold(name)) {
            out.push((name.to_string(), e.clone()));
        }
    }
    Some(out)
}

/// The packs of `root` and their maps, in search order; a pack is looked in
/// again only when its file has changed.
fn packs(root: &Path) -> Vec<(PathBuf, Arc<Pack>)> {
    static SEEN: Mutex<Option<HashMap<PathBuf, Arc<Pack>>>> = Mutex::new(None);
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let seen = seen.get_or_insert_with(HashMap::new);
    let mut out = Vec::new();
    for path in asset_archive::user_pack_paths(root) {
        let Some(sign) = sign(&path) else { continue };
        let pack = match seen.get(&path).filter(|p| p.sign == sign) {
            Some(p) => p.clone(),
            None => {
                let p = Arc::new(Pack { sign, maps: look(&path).unwrap_or_default() });
                seen.insert(path.clone(), p.clone());
                p
            }
        };
        out.push((path, pack));
    }
    out
}

/// The pack and member `path` stands for, when no file is there.
fn find(path: &Path) -> Option<(PathBuf, ZipEntry)> {
    let folder = path.parent().filter(|f| f.file_name().is_some_and(|n| n == "maps"))?;
    let name = casefold(path.file_name()?.to_str()?);
    packs(folder.parent()?).into_iter().find_map(|(at, p)| {
        let e = p.maps.iter().find(|(n, _)| casefold(n) == name)?.1.clone();
        Some((at, e))
    })
}

/// Whether something is at `path` that a pack's map must not stand in for. (A
/// folder that happens to be called `x.json` is no map.)
fn taken(path: &Path) -> bool {
    path.exists() && !path.is_dir()
}

/// The pack that has the map at `path`; `None` for a file, or no map.
pub fn pack_of(path: &Path) -> Option<PathBuf> {
    if taken(path) {
        return None;
    }
    find(path).map(|(pack, _)| pack)
}

/// Whether there is a map at `path`: a file, or in a pack.
pub fn is_file(path: &Path) -> bool {
    path.is_file() || pack_of(path).is_some()
}

/// The map at `path`, from its file, else from a pack.
pub fn read(path: &Path) -> std::io::Result<Vec<u8>> {
    let missing = match std::fs::read(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound || path.is_dir() => e,
        done => return done,
    };
    let Some((pack, e)) = find(path) else { return Err(missing) };
    let mut zip = ZipArchive::new(std::io::BufReader::new(std::fs::File::open(pack)?)).map_err(std::io::Error::other)?;
    zip.read_entry(&e).map_err(std::io::Error::other)
}

/// How long the map at `path` is, and when it was changed (its pack was).
pub fn size_and_time(path: &Path) -> Option<(u64, Option<SystemTime>)> {
    if let Ok(m) = std::fs::metadata(path) {
        if !m.is_dir() {
            return m.is_file().then(|| (m.len(), m.modified().ok()));
        }
    }
    let (pack, e) = find(path)?;
    Some((e.file_size, sign(&pack)?.0))
}

/// The names of the maps `folder` has from packs: those of a project's own
/// `maps` folder with no file of the name in it, sorted.
pub fn in_folder(folder: &Path) -> Vec<String> {
    let Some(root) = folder.parent().filter(|_| folder.file_name().is_some_and(|n| n == "maps")) else { return Vec::new() };
    let mut out: Vec<String> = Vec::new();
    for (_, pack) in packs(root) {
        for (name, _) in &pack.maps {
            if !taken(&folder.join(name)) && !out.iter().any(|n| casefold(n) == casefold(name)) {
                out.push(name.clone());
            }
        }
    }
    out.sort();
    out
}

/// Every map in `folder`, files and packs' both, sorted.
pub fn files(folder: &Path) -> Vec<PathBuf> {
    let there = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path());
    let mut out: Vec<PathBuf> = there.filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("json")) && !p.is_dir()).collect();
    out.extend(in_folder(folder).into_iter().map(|n| folder.join(n)));
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_packs_maps_are_the_projects_until_it_goes() {
        let t = std::env::temp_dir().join(format!("fio-pack-maps-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        std::fs::create_dir_all(t.join("assets")).unwrap();
        std::fs::create_dir_all(t.join("maps")).unwrap();
        std::fs::write(t.join("maps/both.json"), b"file").unwrap();
        let pack = t.join("assets/theme.fiopak");
        let zip = crate::zip::build(&[
            ("maps/one.json", b"one", 8),
            ("maps/both.json", b"packed", 8),
            ("maps/deep/no.json", b"no", 0),
            ("maps/../out.json", b"no", 0),
            ("maps/notes.txt", b"no", 0),
            ("assets/textures/a.png", b"a", 0),
        ]);
        std::fs::write(&pack, zip.unwrap()).unwrap();
        let maps = t.join("maps");
        assert_eq!(in_folder(&maps), ["one.json"]);
        assert_eq!(files(&maps), [maps.join("both.json"), maps.join("one.json")]);
        assert_eq!(read(&maps.join("one.json")).unwrap(), b"one");
        assert_eq!(read(&maps.join("ONE.json")).unwrap(), b"one", "as a file is found on most systems");
        assert_eq!(read(&maps.join("both.json")).unwrap(), b"file", "a file comes first");
        assert_eq!(pack_of(&maps.join("one.json")), Some(pack.clone()));
        assert_eq!(pack_of(&maps.join("both.json")), None);
        assert_eq!(size_and_time(&maps.join("one.json")).unwrap().0, 3);
        // A folder of the name is no map.
        std::fs::create_dir(maps.join("one.json")).unwrap();
        assert_eq!(files(&maps), [maps.join("both.json"), maps.join("one.json")]);
        assert!(read(&maps.join("one.json")).unwrap() == b"one" && size_and_time(&maps.join("one.json")).unwrap().0 == 3);
        std::fs::remove_dir(maps.join("one.json")).unwrap();
        for no in ["deep/no.json", "no.json", "out.json", "notes.txt", "../assets/one.json"] {
            assert!(!is_file(&maps.join(no)) && read(&maps.join(no)).is_err(), "{no}");
        }
        std::fs::remove_file(&pack).unwrap();
        assert!(in_folder(&maps).is_empty() && !is_file(&maps.join("one.json")));
        assert_eq!(read(&maps.join("one.json")).unwrap_err().kind(), std::io::ErrorKind::NotFound);
        let _ = std::fs::remove_dir_all(&t);
    }

    #[test]
    fn names() {
        assert_eq!(map_name("maps/a.json"), Some("a.json"));
        assert_eq!(map_name("My pack/maps/a.JSON"), Some("a.JSON"));
        for no in ["maps/.json", "maps/._a.json", "maps/a.txt", "a/b/maps/a.json", "assets/maps/a.json", "maps/c:a.json", "../maps/a.json", "/maps/a.json"] {
            assert_eq!(map_name(no), None, "{no}");
        }
    }
}
