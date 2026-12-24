//! Every file Fio was asked for and did not find, in one list
//! (`engine/missing_files.py`): what the Debug Console's `missing` lists.
//!
//! A loader that finds a file is not there notes its path where it already
//! found that out (`Textures::missed`, `ModelCache::missed`, the sound
//! library's reports), never as a new probe. The app takes those notes with
//! the World home, adds who names the file, and records them here; the
//! first report of a path is one warning toast, a repeat only counts.

use std::collections::HashMap;

/// Requesters kept for one path (`MAX_REQUESTERS`).
pub const MAX_REQUESTERS: usize = 8;
/// Paths kept at most (`MAX_RECORDS`): past it a new one is still told,
/// not remembered.
pub const MAX_RECORDS: usize = 4096;
/// Markers, not files (`NOT_FILES`): asked for like a file, never meant to
/// exist. A face in `caulk.jpg` is drawn as nothing.
const NOT_FILES: [&str; 1] = ["assets/textures/caulk.jpg"];

/// `MissingFile`: one missing path, its kind, who asked, how often.
#[derive(Clone, Debug, PartialEq)]
pub struct MissingFile {
    pub path: String,
    pub kind: String,
    pub wanted_by: Vec<String>,
    pub count: usize,
}

#[derive(Default)]
pub struct MissingFiles {
    records: HashMap<String, MissingFile>,
}

/// `normalise(path)`: `/` separators, no `./` or `a/..`.
pub fn normalise(path: &str) -> String {
    let text = path.trim().replace('\\', "/");
    let absolute = text.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for p in text.split('/') {
        match p {
            "" | "." => {}
            ".." if parts.last().is_some_and(|l| *l != "..") => {
                parts.pop();
            }
            ".." if absolute => {}
            p => parts.push(p),
        }
    }
    let joined = parts.join("/");
    if absolute {
        format!("/{joined}")
    } else {
        joined
    }
}

/// `kind_for_path(path)`: from its folder, else its suffix.
pub fn kind_for_path(path: &str) -> &'static str {
    let text = normalise(path).to_lowercase();
    let folders: Vec<&str> = match text.rfind('/') {
        Some(i) => text[..i].split('/').collect(),
        None => Vec::new(),
    };
    let within = |f: &str| folders.contains(&f);
    let ends = |s: &[&str]| s.iter().any(|e| text.ends_with(e));
    for (folder, kind) in [("music", "music"), ("sprites", "sprite"), ("decals", "decal image"), ("cookies", "light cookie")] {
        if within(folder) {
            return kind;
        }
    }
    for (folder, kind) in [("maps", "map"), ("cutscenes", "cutscene")] {
        if within(folder) && ends(&[".json"]) {
            return kind;
        }
    }
    for (suffixes, kind) in [
        (&[".wav", ".ogg", ".mp3"][..], "sound"),
        (&[".obj", ".glb", ".gltf"], "model"),
        (&[".mtl"], "material library"),
        (&[".ttf", ".otf"], "font"),
        (&[".json"], "data"),
    ] {
        if ends(suffixes) {
            return kind;
        }
    }
    if within("textures") || ends(&[".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp", ".tga", ".ppm"]) {
        return "texture";
    }
    "file"
}

/// `model_report_path(name)`: a project path as it is, a bare name under
/// `assets/models`.
pub fn model_path(name: &str) -> String {
    let n = normalise(name);
    if n.to_lowercase().starts_with("assets/") {
        n
    } else {
        format!("assets/models/{n}")
    }
}

impl MissingFiles {
    /// `report_missing(path, kind, wanted_by)`: record that `path` is
    /// missing. The toast's words when it was not recorded yet; a repeat
    /// only counts, and adds the requesters not seen yet.
    pub fn report(&mut self, path: &str, kind: Option<&str>, wanted_by: &[String]) -> Option<String> {
        let key = normalise(path);
        if key.is_empty() || NOT_FILES.contains(&key.as_str()) {
            return None;
        }
        let add = |to: &mut Vec<String>| {
            for w in wanted_by {
                if to.len() < MAX_REQUESTERS && !w.is_empty() && !to.contains(w) {
                    to.push(w.clone());
                }
            }
        };
        if let Some(r) = self.records.get_mut(&key) {
            r.count += 1;
            add(&mut r.wanted_by);
            return None;
        }
        let kind = kind.map_or_else(|| kind_for_path(&key).to_string(), str::to_string);
        let mut r = MissingFile { path: key.clone(), kind, wanted_by: Vec::new(), count: 1 };
        add(&mut r.wanted_by);
        // `describe(kind, path, wanted_by)`, as the toast says it.
        let mut line = format!("Missing {} {}", r.kind, r.path);
        if !r.wanted_by.is_empty() {
            line.push_str(&format!(" (wanted by: {})", r.wanted_by.join(", ")));
        }
        if self.records.len() < MAX_RECORDS {
            self.records.insert(key, r);
        }
        Some(line)
    }

    /// `missing_files()`: sorted by kind, then path.
    pub fn list(&self) -> Vec<&MissingFile> {
        let mut out: Vec<&MissingFile> = self.records.values().collect();
        out.sort_by_cached_key(|r| (r.kind.clone(), r.path.to_lowercase(), r.path.clone()));
        out
    }

    /// `clear_missing()`: forget them all; how many there were.
    pub fn clear(&mut self) -> usize {
        let n = self.records.len();
        self.records.clear();
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn by(n: &[&str]) -> Vec<String> {
        n.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_first_report_is_told_and_a_repeat_only_counts() {
        let mut m = MissingFiles::default();
        let said = m.report("assets\\sounds/./x.wav", None, &by(&["monster 'imp'"]));
        assert_eq!(said.as_deref(), Some("Missing sound assets/sounds/x.wav (wanted by: monster 'imp')"));
        assert_eq!(m.report("assets/sounds/x.wav", None, &by(&["monster 'imp'", "speaker 's'"])), None);
        let l = m.list();
        assert_eq!((l.len(), l[0].count, l[0].wanted_by.join("|")), (1, 2, "monster 'imp'|speaker 's'".into()));
        assert_eq!(m.report("assets/textures/caulk.jpg", None, &[]), None, "a marker, not a file");
        assert_eq!(m.report("assets/textures/B.png", None, &[]).as_deref(), Some("Missing texture assets/textures/B.png"));
        for i in 0..20 {
            m.report("assets/textures/B.png", None, &by(&[&format!("brush {i}")]));
        }
        assert_eq!(m.list()[1].wanted_by.len(), MAX_REQUESTERS);
        assert_eq!(m.clear(), 2);
        assert!(m.report("assets/textures/B.png", None, &[]).is_some(), "told again once forgotten");
    }

    /// The rows Python's `kind_for_path` gives.
    #[test]
    fn a_kind_comes_from_the_folder_or_the_suffix() {
        for (path, kind) in [
            ("assets/music/a.ogg", "music"),
            ("assets/sprites/a.png", "sprite"),
            ("assets/decals/a.png", "decal image"),
            ("assets/cookies/a.png", "light cookie"),
            ("maps/a.json", "map"),
            ("maps/cutscenes/a.json", "map"),
            ("cutscenes/a.json", "cutscene"),
            ("assets/a.json", "data"),
            ("assets/models/a.obj", "model"),
            ("assets/models/a.mtl", "material library"),
            ("assets/fonts/a.ttf", "font"),
            ("assets/textures/a", "texture"),
            ("a.tga", "texture"),
            ("a.bin", "file"),
        ] {
            assert_eq!(kind_for_path(path), kind, "{path}");
        }
        assert_eq!(normalise("./a/../b//c"), "b/c");
        assert_eq!(model_path("barrel.obj"), "assets/models/barrel.obj");
        assert_eq!(model_path("assets/models/barrel.obj"), "assets/models/barrel.obj");
    }
}
