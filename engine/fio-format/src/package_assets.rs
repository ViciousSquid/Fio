//! The assets a map uses, for a package (`engine/package_assets.py`).
//!
//! Python reference: `map_assets`, `companion_assets`, `ProjectAssets`.

use crate::asset_archive::{self, Kind};
use crate::pycompat::{dirname, join, normpath, py_strip, splitext, str_of};
use crate::zip::{ZipArchive, ZipEntry};
use fio_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

/// `ASSET_KEYS`: the properties naming an asset.
pub const ASSET_KEYS: [&str; 21] = [
    "texture",
    "texture_path",
    "sprite_2d",
    "custom_idle",
    "custom_shoot",
    "custom_dead",
    "model_path",
    "mesh",
    "sound_file",
    "sound",
    "audio",
    "sprite_path",
    "collect_custom_sprite",
    "world_sprite",
    "hud_sprite",
    "muzzle_flash",
    "fire_texture",
    "orb_texture",
    "custom_gif",
    "sky_image",
    "cookie_texture",
];
/// Those added since (a light's colour, a path node's cable).
const SINCE: [&str; 2] = ["colour_from_texture", "cable_texture"];
/// `COMPANION_SUFFIXES`: the files that name other files.
pub const COMPANION_SUFFIXES: [&str; 4] = [".obj", ".mtl", ".glb", ".gltf"];
const MTL_MAP_KEYWORDS: [&str; 4] = ["bump", "disp", "decal", "norm"];

/// `map_assets(node)`: every asset a map (or part of one) names. `font_file`
/// gives a decal font's file under `assets/fonts`.
pub fn map_assets(node: &Value, font_file: &dyn Fn(Option<&Value>) -> String) -> BTreeSet<String> {
    fn visit(v: &Value, key: &str, fonts: &dyn Fn(Option<&Value>) -> String, out: &mut BTreeSet<String>) {
        match v {
            Value::Object(m) => {
                if let (Some(Value::Str(t)), Some(Value::Str(text))) = (m.get("type"), m.get("text")) {
                    if &**t == "decal" && !py_strip(text).is_empty() {
                        out.insert(format!("fonts/{}", fonts(m.get("font"))));
                    }
                }
                // The flags of a cable that is bunting (`fio-app::cables`).
                let says = |k: &str, v: &str| matches!(m.get(k), Some(Value::Str(s)) if py_strip(s).eq_ignore_ascii_case(v));
                if says("link", "cable") && says("cable_look", "bunting") {
                    let of = if says("cable_bunting", "vintage") { "vintage" } else { "orange_green" };
                    out.insert(format!("bunting_{of}.png"));
                }
                if says("link", "cable") && says("cable_look", "festoon") {
                    let of = if says("cable_festoon", "one") { "colours" } else { "glass" };
                    out.insert(format!("festoon_{of}.png"));
                }
                // The numbers a pickup counts down with until it is back.
                let is = |k: &str| m.get(k).is_some_and(Value::truthy);
                if is("collect_enabled") && is("collect_respawns") && m.get("respawn_timer").is_none_or(Value::truthy) {
                    out.extend((0..10).map(|n| format!("assets/sprites/count/{n}.png")));
                }
                // What a row of a LogicSwap's look puts there (`fio-logic::swap`).
                if let Some(Value::Str(to)) = m.get("to").filter(|t| matches!(t, Value::Str(t) if !t.is_empty())) {
                    if says("what", "model") || says("what", "texture") {
                        out.insert(to.to_string());
                    } else if says("what", "cable") && to.starts_with("festoon") {
                        let of = if says("to", "festoon_one") { "colours" } else { "glass" };
                        out.insert(format!("festoon_{of}.png"));
                    } else if says("what", "cable") && !says("to", "cable") {
                        out.insert(format!("bunting_{to}.png"));
                    }
                }
                for (k, v) in m {
                    if &**k == "textures" {
                        if let Value::Object(faces) = v {
                            out.extend(faces.values().filter_map(Value::as_str).filter(|s| !s.is_empty()).map(String::from));
                        }
                    }
                    visit(v, k, fonts, out);
                }
            }
            Value::Array(a) => a.iter().for_each(|v| visit(v, key, fonts, out)),
            Value::Str(s) if !s.is_empty() && (ASSET_KEYS.contains(&key) || SINCE.contains(&key)) && !s.starts_with("data:") => {
                out.insert(s.to_string());
            }
            _ => {}
        }
    }
    let mut out = BTreeSet::new();
    visit(node, "", font_file, &mut out);
    out
}

/// What a picture, sound, model or font is called.
const FILE_SUFFIXES: [&str; 16] =
    [".ppm", ".otf", ".png", ".jpg", ".jpeg", ".webp", ".gif", ".bmp", ".tga", ".wav", ".ogg", ".mp3", ".obj", ".glb", ".gltf", ".ttf"];

/// Any other value of a map or cutscene that reads as an asset's file: a
/// GUI's pictures, what a wire hands over. Each with whether it is
/// certainly one, to be reported when it is not there (Rust only).
pub fn other_files(node: &Value) -> BTreeMap<String, bool> {
    fn visit(v: &Value, key: &str, out: &mut BTreeMap<String, bool>) {
        match v {
            Value::Object(m) => m.iter().for_each(|(k, v)| visit(v, k, out)),
            Value::Array(a) => a.iter().for_each(|v| visit(v, key, out)),
            Value::Str(s) if s.len() < 1024 && !s.starts_with('@') && !s.starts_with("data:") => {
                let s = py_strip(s);
                if FILE_SUFFIXES.contains(&asset_archive::suffix(s).as_str()) {
                    *out.entry(s.to_string()).or_default() |= matches!(key, "image" | "background" | "parameter");
                }
            }
            _ => {}
        }
    }
    let mut out = BTreeMap::new();
    visit(node, "", &mut out);
    out
}

/// Those of `files` that a game's code names (`assets/sounds/horn.mp3`), with
/// all that a `{word}` in the name can stand for (Rust only).
pub fn named_in_code<'a>(code: &[u8], files: impl Iterator<Item = &'a String>) -> BTreeSet<String> {
    fn begins(code: &[u8], file: &[u8]) -> bool {
        match (code.first(), file.first()) {
            (_, None) => true,
            (Some(b'{'), Some(_)) => {
                let Some(end) = code.iter().take(40).position(|c| *c == b'}') else { return false };
                let part = file.iter().position(|c| *c == b'/').unwrap_or(file.len());
                (1..=part).any(|n| begins(&code[end + 1..], &file[n..]) && n < file.len())
            }
            (Some(a), Some(b)) => a == b && begins(&code[1..], &file[1..]),
            _ => false,
        }
    }
    let start = b"assets/";
    let named: Vec<&[u8]> = (0..code.len()).filter(|&i| code[i..].starts_with(start)).map(|i| &code[i..]).collect();
    files.filter(|f| f.as_bytes().starts_with(start) && named.iter().any(|n| begins(n, f.as_bytes()))).cloned().collect()
}

/// The fonts GUIs in `node` are drawn in, as `map_assets` has a decal's
/// (Rust only: Python leaves the user's own behind).
pub fn gui_fonts(node: &Value, font_file: &dyn Fn(Option<&Value>) -> String) -> BTreeSet<String> {
    fn visit(v: &Value, element: bool, fonts: &dyn Fn(Option<&Value>) -> String, out: &mut BTreeSet<String>) {
        match v {
            Value::Object(m) => {
                let named = [m.get("terminal_font"), m.get("font").filter(|_| element)];
                out.extend(named.into_iter().flatten().map(|f| format!("fonts/{}", fonts(Some(f)))));
                m.iter().for_each(|(k, v)| visit(v, &**k == "elements", fonts, out));
            }
            Value::Array(a) => a.iter().for_each(|v| visit(v, element, fonts, out)),
            _ => {}
        }
    }
    let mut out = BTreeSet::new();
    visit(node, false, font_file, &mut out);
    out
}

/// The maps that may lie beside the picture `name` (normal, material,
/// height, emission) and their settings (Rust only).
pub fn texture_companions(name: &str) -> Vec<String> {
    if !name.starts_with("assets/") || !matches!(asset_archive::suffix(name).as_str(), ".png" | ".jpg" | ".jpeg" | ".webp" | ".gif" | ".bmp" | ".tga") {
        return Vec::new();
    }
    let base = splitext(name).0;
    let maps = ["_n", "_m", "_h", "_e"].iter().flat_map(|s| [".png", ".webp", ".jpg"].map(|e| format!("{base}{s}{e}")));
    maps.chain([format!("{base}.mat.json")]).collect()
}

/// `OBJLoader._parse_texture_map`: the file name after any map options.
fn texture_map(parts: &[&str]) -> Option<String> {
    let mut i = 0;
    while i < parts.len() {
        if !parts[i].starts_with('-') {
            let name = parts[i..].join(" ");
            let name = py_strip(&name).trim_matches('"').replace('\\', "/");
            return (!name.is_empty()).then_some(name);
        }
        i += 1 + match parts[i].to_lowercase().as_str() {
            "-blendu" | "-blendv" | "-boost" | "-texres" | "-clamp" | "-bm" | "-imfchan" | "-type" => 1,
            "-mm" => 2,
            "-o" | "-s" | "-t" => 3,
            _ => 0,
        };
    }
    None
}

/// `companion_assets(path, data, errors)`: an OBJ's materials, an MTL's
/// maps, a glTF's external buffers and images, by project path.
pub fn companion_assets(path: &str, data: &[u8], errors: &mut Vec<String>) -> Vec<String> {
    let mut refs: Vec<String> = Vec::new();
    let text = || String::from_utf8_lossy(data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(data)).into_owned();
    match splitext(path).1.to_lowercase().as_str() {
        ".obj" => {
            let text = text();
            for line in text.lines().filter(|l| l.contains("mtllib")) {
                let parts: Vec<&str> = line.split_whitespace().collect();
                if parts.first() == Some(&"mtllib") && parts.len() > 1 {
                    refs.push(parts[1..].join(" "));
                }
            }
        }
        ".mtl" => {
            for line in text().lines() {
                let parts: Vec<&str> = line.split_whitespace().collect();
                let Some(&keyword) = parts.first().filter(|p| !p.starts_with('#')) else { continue };
                if keyword.starts_with("map_") || MTL_MAP_KEYWORDS.contains(&keyword) {
                    refs.extend(texture_map(&parts[1..]));
                }
            }
        }
        suffix @ (".glb" | ".gltf") => {
            let json = if suffix == ".glb" {
                let word = |at: usize| u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]);
                if data.len() < 20 || &data[..4] != b"glTF" {
                    errors.push(format!("Invalid GLB: {path}"));
                    return Vec::new();
                }
                match data[20..].get(..word(12) as usize) {
                    Some(json) if word(16) == 0x4E4F_534A => json,
                    _ => {
                        errors.push(format!("Invalid GLB JSON chunk: {path}"));
                        return Vec::new();
                    }
                }
            } else {
                data
            };
            let doc = match fio_json::parse_bytes(json) {
                Ok(Value::Object(m)) => m,
                Ok(_) => {
                    errors.push(format!("Invalid glTF: {path}: not a JSON object"));
                    return Vec::new();
                }
                Err(e) => {
                    errors.push(format!("Invalid glTF: {path}: {e}"));
                    return Vec::new();
                }
            };
            for group in ["buffers", "images"] {
                for item in doc.get(group).and_then(Value::as_array).into_iter().flatten() {
                    if let Some(uri) = item.get("uri").and_then(Value::as_str).filter(|u| !u.is_empty() && !u.starts_with("data:")) {
                        refs.push(crate::gltf::percent_decode(uri));
                    }
                }
            }
        }
        _ => {}
    }
    let mut out = Vec::new();
    for r in refs {
        let r = r.replace('\\', "/");
        if r.starts_with('/') || r.contains(':') {
            errors.push(format!("Model companion must be project-relative: {r} (in {path})"));
            continue;
        }
        out.push(normpath(&join(&dirname(path), &r)));
    }
    out
}

/// Where a project asset comes from.
#[derive(Clone, Debug)]
pub enum Source {
    File(PathBuf),
    /// Archive and entry, by place in [`ProjectAssets`].
    Member(usize, Box<ZipEntry>),
}

/// `ProjectAssets`: the project's loose files over its category archives
/// over its user packs. Nothing is extracted.
pub struct ProjectAssets {
    pub sources: BTreeMap<String, Source>,
    archives: Vec<ZipArchive<std::io::BufReader<std::fs::File>>>,
    by_name: HashMap<String, Vec<String>>,
    folded: HashMap<String, String>,
}

fn walk(dir: &Path, rel: &str, depth: usize, out: &mut BTreeMap<String, Source>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let Some(name) = e.file_name().to_str().map(String::from) else { continue };
        let (path, rel) = (e.path(), format!("{rel}/{name}"));
        // A link is followed only for a file, and `resolve` never leaves
        // `assets/`: a folder linked in could lead anywhere, or round.
        let Ok(kind) = e.file_type() else { continue };
        if kind.is_dir() {
            if depth < 64 {
                walk(&path, &rel, depth + 1, out);
            }
        } else if kind.is_file() && !matches!(asset_archive::suffix(&name).as_str(), ".py" | ".pyc" | ".fiopak") {
            out.insert(rel, Source::File(path));
        }
    }
}

impl ProjectAssets {
    /// The assets of the project at `root`. A bad archive is reported in
    /// `errors` and left out.
    pub fn new(root: &Path, errors: &mut Vec<String>) -> ProjectAssets {
        let mut sources = BTreeMap::new();
        let mut archives = Vec::new();
        // Later sources win: user packs (the later-named one), then the
        // category archives, then loose files.
        let mut mounted: Vec<(Kind, PathBuf)> = asset_archive::mounted(root);
        mounted.retain(|(k, _)| *k != Kind::Package);
        mounted.sort_by_key(|(k, _)| *k != Kind::Pack);
        for (kind, path) in mounted {
            let read = std::fs::File::open(&path)
                .map_err(|e| e.to_string())
                .and_then(|f| ZipArchive::new(std::io::BufReader::new(f)).map_err(|e| e.to_string()))
                .and_then(|mut z| asset_archive::admit(z.entries(), kind).and_then(|a| asset_archive::readable(&mut z).map(|_| (z, a))));
            match read {
                Ok((zip, admitted)) => {
                    for (name, i) in admitted.members {
                        sources.insert(name, Source::Member(archives.len(), Box::new(zip.entries()[i].clone())));
                    }
                    archives.push(zip);
                }
                Err(e) => errors.push(format!("Cannot read {}: {e}", path.file_name().unwrap_or_default().to_string_lossy())),
            }
        }
        walk(&root.join("assets"), "assets", 0, &mut sources);
        // What the user imported or made in a built Fio is kept outside it.
        if let Some(user) = crate::user_files::dir(root) {
            walk(&user.join("assets"), "assets", 0, &mut sources);
        }
        let mut by_name: HashMap<String, Vec<String>> = HashMap::new();
        for name in sources.keys() {
            by_name.entry(name.rsplit('/').next().unwrap_or(name).to_string()).or_default().push(name.clone());
        }
        // A Mac or Windows finds a file whatever its case (Rust only).
        let folded = sources.keys().map(|n| (asset_archive::casefold(n), n.clone())).collect();
        ProjectAssets { sources, archives, by_name, folded }
    }

    /// `resolve(reference)`: the asset a map's words mean.
    pub fn resolve(&self, reference: &str) -> Option<String> {
        let name = reference.replace('\\', "/");
        if name.starts_with('/') || name.contains(':') || name.split('/').any(|p| p == "..") {
            return None;
        }
        let name = normpath(&name);
        let folders = ["textures", "models", "sounds", "music", "sprites", "fonts", "materials", "backgrounds"];
        let places: Vec<String> =
            [name.clone(), format!("assets/{name}")].into_iter().chain(folders.iter().map(|f| format!("assets/{f}/{name}"))).collect();
        places
            .iter()
            .find(|c| self.sources.contains_key(*c))
            .cloned()
            .or_else(|| places.iter().find_map(|c| self.folded.get(&asset_archive::casefold(c)).cloned()))
            .or_else(|| match self.by_name.get(name.rsplit('/').next().unwrap_or(&name)).map(Vec::as_slice) {
                Some([only]) => Some(only.clone()),
                _ => None,
            })
    }

    /// How large `name` is, unpacked.
    pub fn size(&self, name: &str) -> u64 {
        match self.sources.get(name) {
            Some(Source::File(p)) => std::fs::metadata(p).map_or(0, |m| m.len()),
            Some(Source::Member(_, e)) => e.file_size,
            None => 0,
        }
    }

    /// The stored bytes of `name`: a file read whole, a member still to be
    /// inflated.
    pub fn raw(&mut self, name: &str) -> Result<Raw, String> {
        match self.sources.get(name) {
            Some(Source::File(p)) => std::fs::read(p).map(Raw::Bytes).map_err(|e| e.to_string()),
            Some(Source::Member(a, e)) => self.archives[*a].read_raw(e).map(|m| Raw::Member(Box::new(m))).map_err(|e| e.to_string()),
            None => Err(format!("no such asset: {}", str_of(&Value::Str(name.into())))),
        }
    }

    pub fn read(&mut self, name: &str) -> Result<Vec<u8>, String> {
        self.raw(name)?.finish()
    }
}

/// See [`ProjectAssets::raw`].
pub enum Raw {
    Bytes(Vec<u8>),
    Member(Box<crate::zip::RawMember>),
}

impl Raw {
    pub fn finish(self) -> Result<Vec<u8>, String> {
        match self {
            Raw::Bytes(b) => Ok(b),
            Raw::Member(m) => m.finish().map_err(|e| e.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A cable that is bunting takes the picture of its flags along.
    #[test]
    fn buntings_pictures_are_named() {
        let of = |t: &str| map_assets(&fio_json::parse(t).unwrap(), &|_| String::new()).into_iter().collect::<Vec<_>>();
        assert_eq!(of(r#"{"link":"cable","cable_look":"bunting"}"#), ["bunting_orange_green.png"]);
        assert_eq!(of(r#"{"link":"cable","cable_look":"bunting","cable_bunting":"vintage"}"#), ["bunting_vintage.png"]);
        assert_eq!(of(r#"{"link":"cable","cable_look":"festoon"}"#), ["festoon_glass.png"]);
        assert_eq!(of(r#"{"what":"cable","to":"festoon_warm"}"#), ["festoon_glass.png"]);
        let one = r#"{"link":"cable","cable_look":"festoon","cable_festoon":"one"}"#;
        assert_eq!(of(one), ["festoon_colours.png"]);
        assert_eq!(of(r#"{"what":"cable","to":"festoon_one"}"#), ["festoon_colours.png"]);
        assert!(of(r#"{"link":"path","cable_look":"bunting"}"#).is_empty() && of(r#"{"link":"cable"}"#).is_empty());
    }

    #[test]
    fn what_a_logicswap_puts_there_is_named() {
        let t = r#"{"looks":[{"rows":[{"what":"model","from":"a.obj","to":"assets/models/b.obj"},{"what":"texture","from":"","to":"c.png"},
            {"what":"cable","to":"vintage"},{"what":"cable","to":"cable"},{"what":"show","to":"Summer"},{"what":"model","to":""}]}]}"#;
        let all: Vec<_> = map_assets(&fio_json::parse(t).unwrap(), &|_| String::new()).into_iter().collect();
        assert_eq!(all, ["assets/models/b.obj", "bunting_vintage.png", "c.png"]);
    }

    /// A pickup that comes back counts down until then, unless told not to.
    #[test]
    fn a_countdowns_numbers_are_named() {
        let of = |more: &str| {
            let t = format!(r#"{{"collect_enabled":true{more}}}"#);
            map_assets(&fio_json::parse(&t).unwrap(), &|_| String::new()).len()
        };
        assert_eq!(of(r#","collect_respawns":true"#), 10);
        assert_eq!(of(r#","collect_respawns":true,"respawn_timer":true"#), 10);
        assert_eq!(of(r#","collect_respawns":true,"respawn_timer":false"#), 0);
        assert_eq!(of(""), 0, "it does not come back");
    }
}
