//! The `.fiopak` package reader (`engine/fiopak.py`).
//!
//! A `.fiopak` is a ZIP archive: `metadata.json`, `maps/*.json` (each with an
//! optional `<map>.paint` beside it), `cutscenes/*.json`, `navigation/*.json` and `assets/...`.
//! Every member is read straight out of the archive; nothing is extracted.
//! Resource limits are checked against ZIP metadata before inflating.

use crate::pycompat::{self, normpath, str_of};
use crate::terrain_stamp;
use crate::zip::{ZipArchive, ZipError};
use fio_json::{Map, Value};
use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::io::{Read, Seek};

/// Manifest names tried in order.
pub const MANIFEST_NAMES: [&str; 2] = ["metadata.json", "manifest.json"];
/// Manifest keys that may name the entry-point map, in order of preference.
pub const START_MAP_KEYS: [&str; 3] = ["map_path", "start_map", "main_map"];
/// Sub-directories an asset may live under when only a bare filename is known.
pub const ASSET_SUBDIRS: [&str; 6] = ["", "textures", "models", "sounds", "sprites", "materials"];
pub const MAX_ASSET_ENTRY_BYTES: u64 = 128 * 1024 * 1024;
/// (Python's is 512 MB; twice that is the owner's.)
pub const MAX_TOTAL_ASSET_BYTES: u64 = 1024 * 1024 * 1024;
pub const MAX_DOCUMENT_BYTES: u64 = 64 * 1024 * 1024;

/// The resource limits; [`Limits::default`] is the Python module's constants.
/// (The Python tests monkeypatch them; here they are a field.)
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_asset_entry_bytes: u64,
    pub max_total_asset_bytes: u64,
    pub max_document_bytes: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_asset_entry_bytes: MAX_ASSET_ENTRY_BYTES,
            max_total_asset_bytes: MAX_TOTAL_ASSET_BYTES,
            max_document_bytes: MAX_DOCUMENT_BYTES,
        }
    }
}

/// `PackageError`: a package that is missing, corrupt, or has no usable map.
#[derive(Clone, Debug, PartialEq)]
pub struct PackageError(pub String);

impl fmt::Display for PackageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for PackageError {}

/// What `load_json` raises: `KeyError(member)` or `ValueError(message)`.
#[derive(Clone, Debug, PartialEq)]
pub enum LoadJsonError {
    KeyError(String),
    ValueError(String),
}

/// A `report_missing(path, kind, context)` call the Python makes
/// (`engine.missing_files`), kept for the caller to surface.
#[derive(Clone, Debug, PartialEq)]
pub struct MissingReport {
    pub path: String,
    pub kind: Option<&'static str>,
    pub context: String,
}

/// Anything the package can be read from.
pub trait ReadSeek: Read + Seek + Send {}
impl<T: Read + Seek + Send> ReadSeek for T {}

/// `_normalize(path)`: forward slashes, no leading slash, no `./`.
pub fn normalize(path: &str) -> String {
    let p = path.replace('\\', "/");
    let mut p = p.trim_start_matches('/');
    while let Some(rest) = p.strip_prefix("./") {
        p = rest;
    }
    p.to_string()
}

/// `_basename(path)`.
pub fn basename(path: &str) -> String {
    let n = normalize(path);
    match n.rfind('/') {
        Some(i) => n[i + 1..].to_string(),
        None => n,
    }
}

/// `_is_plugin_payload(name)`: an entry that would land under a top-level
/// `plugins/`, compared case-insensitively, as written and after `..`.
pub fn is_plugin_payload(name: &str) -> bool {
    let written = pycompat::lower(&normalize(name));
    let resolved = normpath(&written);
    [written.as_str(), resolved.as_str()].iter().any(|p| *p == "plugins" || p.starts_with("plugins/"))
}

/// `_decode(data)`: UTF-8 (optional BOM), else Latin-1. Never fails.
pub fn decode(data: &[u8]) -> String {
    let body = data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(data);
    match std::str::from_utf8(body) {
        Ok(s) => s.to_string(),
        Err(_) => data.iter().map(|&b| b as char).collect(),
    }
}

/// `json.loads(_decode(raw))`.
fn parse_doc(raw: &[u8]) -> Result<Value, String> {
    let text = decode(raw);
    if text.starts_with('\u{feff}') {
        return Err("Unexpected UTF-8 BOM (decode using utf-8-sig): line 1 column 1 (char 0)".into());
    }
    fio_json::parse(&text).map_err(|e| e.to_string())
}

/// A read-only view over a `.fiopak` (`FioPackage`).
pub struct FioPackage {
    zip: ZipArchive<Box<dyn ReadSeek>>,
    source: String,
    names: BTreeSet<String>,
    by_basename: HashMap<String, String>,
    cache: HashMap<String, Vec<u8>>,
    asset_bytes_loaded: u64,
    manifest: Map,
    limits: Limits,
    /// Every `report_missing` call made so far, in order.
    pub missing: Vec<MissingReport>,
    /// Diagnostics the Python prints (an unusable paint file).
    pub log: Vec<String>,
}

impl fmt::Debug for FioPackage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FioPackage").field("source", &self.source).field("entries", &self.names.len()).finish()
    }
}

impl FioPackage {
    /// `FioPackage.open(path)`.
    pub fn open(path: impl AsRef<std::path::Path>) -> Result<Self, PackageError> {
        Self::open_with(path, Limits::default())
    }

    /// `open` with explicit limits.
    pub fn open_with(path: impl AsRef<std::path::Path>, limits: Limits) -> Result<Self, PackageError> {
        let path = path.as_ref();
        let shown = path.display().to_string();
        let file = std::fs::File::open(path).map_err(|_| PackageError(format!("Package not found: {shown}")))?;
        let reader: Box<dyn ReadSeek> = Box::new(std::io::BufReader::new(file));
        let zip = ZipArchive::new(reader).map_err(|e| match e {
            ZipError::Io(_) => PackageError(format!("Package not found: {shown}")),
            _ => PackageError(format!("Not a valid .fiopak (bad zip): {shown}")),
        })?;
        Self::new(zip, shown, limits)
    }

    /// `FioPackage.from_bytes(data)`.
    pub fn from_bytes(data: Vec<u8>) -> Result<Self, PackageError> {
        Self::from_bytes_with(data, "<bytes>", Limits::default())
    }

    /// `from_bytes` with a source label and explicit limits.
    pub fn from_bytes_with(data: Vec<u8>, source: &str, limits: Limits) -> Result<Self, PackageError> {
        let reader: Box<dyn ReadSeek> = Box::new(std::io::Cursor::new(data));
        let zip = ZipArchive::new(reader).map_err(|_| PackageError("Not a valid .fiopak (bad zip)".into()))?;
        Self::new(zip, source.to_string(), limits)
    }

    fn new(zip: ZipArchive<Box<dyn ReadSeek>>, source: String, limits: Limits) -> Result<Self, PackageError> {
        let names: BTreeSet<String> = zip.names().map(str::to_string).collect();
        if names.iter().any(|n| is_plugin_payload(n)) {
            return Err(PackageError(
                "Bundled plugins are not permitted in .fiopak archives; install required plugins separately."
                    .into(),
            ));
        }
        // BTreeSet iterates in code-point order, as Python's sorted().
        let mut by_basename = HashMap::new();
        for n in &names {
            by_basename.entry(basename(n)).or_insert_with(|| n.clone());
        }
        let mut pak = FioPackage {
            zip,
            source,
            names,
            by_basename,
            cache: HashMap::new(),
            asset_bytes_loaded: 0,
            manifest: Map::new(),
            limits,
            missing: Vec::new(),
            log: Vec::new(),
        };
        pak.manifest = pak.load_manifest()?;
        Ok(pak)
    }

    fn report_missing(&mut self, path: String, kind: Option<&'static str>, context: String) {
        self.missing.push(MissingReport { path, kind, context });
    }

    fn load_manifest(&mut self) -> Result<Map, PackageError> {
        for name in MANIFEST_NAMES {
            if !self.names.contains(name) {
                continue;
            }
            let Some(raw) = self.read_raw(name)? else { continue };
            let data = parse_doc(&raw).map_err(|e| PackageError(format!("Corrupt manifest '{name}': {e}")))?;
            if let Value::Object(m) = data {
                return Ok(m);
            }
        }
        Ok(Map::new())
    }

    /// The parsed manifest (may be empty).
    pub fn metadata(&self) -> &Map {
        &self.manifest
    }

    /// `str(manifest.get("title") or "Untitled")`.
    pub fn title(&self) -> String {
        match self.manifest.get("title").filter(|v| v.truthy()) {
            Some(v) => str_of(v),
            None => "Untitled".into(),
        }
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    /// The resource limits in force.
    pub fn limits(&self) -> Limits {
        self.limits
    }

    /// Names of separately installed plugins this package depends on.
    pub fn required_plugins(&self) -> Vec<String> {
        required_plugins(&self.manifest)
    }

    /// All map JSON entries, sorted, manifest / assets / cutscenes /
    /// navigation excluded.
    pub fn list_maps(&self) -> Vec<String> {
        self.names
            .iter()
            .filter(|n| {
                pycompat::lower(n).ends_with(".json")
                    && !MANIFEST_NAMES.contains(&basename(n).as_str())
                    && !n.starts_with("assets/")
                    && !n.starts_with("cutscenes/")
                    && !n.starts_with("navigation/")
            })
            .cloned()
            .collect()
    }

    /// Resolve the entry-point map's archive path.
    pub fn start_map_path(&self) -> Result<String, PackageError> {
        for key in START_MAP_KEYS {
            let Some(raw) = self.manifest.get(key).filter(|v| v.truthy()) else { continue };
            let candidate = normalize(&str_of(raw));
            if self.names.contains(&candidate) {
                return Ok(candidate);
            }
            let base = basename(&candidate);
            if let Some(n) = self.list_maps().into_iter().find(|n| basename(n) == base) {
                return Ok(n);
            }
        }
        self.list_maps()
            .into_iter()
            .next()
            .ok_or_else(|| PackageError(format!("No map (.json) found in package: {}", self.source)))
    }

    /// Parse a map entry, with its terrain paint laid over it.
    pub fn load_map(&mut self, archive_path: &str) -> Result<Map, PackageError> {
        let norm = normalize(archive_path);
        let Some(raw) = self.read_raw(&norm)? else {
            let ctx = format!("package {}", self.source);
            self.report_missing(norm, Some("map"), ctx);
            return Err(PackageError(format!("Map not found in package: {archive_path}")));
        };
        let data = parse_doc(&raw).map_err(|e| PackageError(format!("Corrupt map '{archive_path}': {e}")))?;
        let Value::Object(level) = data else {
            return Err(PackageError(format!("Map must be a JSON object: {archive_path}")));
        };
        Ok(self.with_terrain_stamps(level, &norm))
    }

    fn with_terrain_stamps(&mut self, mut level: Map, map_member: &str) -> Map {
        let member = terrain_stamp::stamp_member(map_member);
        if !self.names.contains(&member) {
            let marked = level
                .get(terrain_stamp::TERRAIN_KEY)
                .and_then(Value::as_object)
                .is_some_and(|t| t.get(terrain_stamp::MARKER_KEY).is_some_and(Value::truthy));
            if marked {
                self.report_missing(member, Some("terrain paint"), format!("map {map_member}"));
            }
            return level;
        }
        let stamps = match self.read_raw(&member) {
            Err(e) => {
                self.log.push(format!("[Package] {member} was not used: {e}"));
                return level;
            }
            Ok(None) => Value::Null,
            Ok(Some(raw)) => match parse_doc(&raw) {
                Ok(v) => v,
                Err(e) => {
                    self.log.push(format!("[Package] {member} was not used: {e}"));
                    return level;
                }
            },
        };
        terrain_stamp::apply_stamp_delta(&mut level, &stamps);
        level
    }

    /// Parse the entry-point map.
    pub fn load_start_map(&mut self) -> Result<Map, PackageError> {
        let p = self.start_map_path()?;
        self.load_map(&p)
    }

    /// Resolve a level transition within this archive.
    pub fn resolve_map(&mut self, reference: &str, current: &str) -> Result<String, PackageError> {
        let mut name = normalize(reference);
        if !pycompat::lower(&name).ends_with(".json") {
            name.push_str(".json");
        }
        let maps = self.list_maps();
        let candidates = [
            name.clone(),
            format!("maps/{name}"),
            pycompat::join(&pycompat::dirname(current), &name),
        ];
        for c in candidates {
            let c = normpath(&c);
            if maps.contains(&c) {
                return Ok(c);
            }
        }
        let base = basename(&name);
        let matches: Vec<&String> = maps.iter().filter(|p| basename(p) == base).collect();
        if matches.len() == 1 {
            return Ok(matches[0].clone());
        }
        if matches.is_empty() {
            let ctx = format!("package {}", self.source);
            self.report_missing(name, Some("map"), ctx);
        }
        Err(PackageError(format!("Missing or ambiguous package map: {reference}")))
    }

    /// Raw bytes for an asset, or `None` if it cannot be found / read /
    /// would exceed the limits.
    pub fn read_asset(&mut self, relative_path: &str) -> Option<Vec<u8>> {
        let norm = normalize(relative_path);
        if let Some(d) = self.cache.get(&norm) {
            return Some(d.clone());
        }
        let Some(resolved) = self.resolve(&norm) else {
            let ctx = format!("package {} (entry)", self.source);
            self.report_missing(norm, None, ctx);
            return None;
        };
        if let Some(d) = self.cache.get(&resolved) {
            return Some(d.clone());
        }
        let entry = self.zip.entry(&resolved)?.clone();
        let declared = entry.file_size;
        if declared > self.limits.max_asset_entry_bytes {
            return None;
        }
        if self.asset_bytes_loaded + declared > self.limits.max_total_asset_bytes {
            return None;
        }
        let data = self.zip.read_entry(&entry).ok()?;
        self.asset_bytes_loaded += declared;
        self.cache.insert(resolved, data.clone());
        Some(data)
    }

    /// The archive entry that satisfies `norm`, or `None`.
    pub fn resolve(&self, norm: &str) -> Option<String> {
        for c in resolution_candidates(norm) {
            if self.names.contains(&c) {
                return Some(c);
            }
        }
        self.by_basename.get(&basename(norm)).cloned()
    }

    /// `read_text`: an asset decoded as [`decode`] does.
    pub fn read_text(&mut self, relative_path: &str) -> Option<String> {
        self.read_asset(relative_path).map(|d| decode(&d))
    }

    /// The entry `relative_path` names exactly, or `None`: absent, absolute,
    /// or climbing out of the package.
    pub fn member(&self, relative_path: Option<&str>) -> Option<String> {
        let raw = relative_path.unwrap_or("").replace('\\', "/");
        let raw = pycompat::py_strip(&raw);
        let parts: Vec<&str> = raw.split('/').collect();
        if raw.is_empty() || raw.starts_with('/') || parts[0].contains(':') || parts.contains(&"..") {
            return None;
        }
        let name = normpath(raw);
        self.names.contains(&name).then_some(name)
    }

    /// `load_json(member)`: a member parsed as JSON.
    pub fn load_json(&mut self, member: &str) -> Result<Value, LoadJsonError> {
        let raw = self.read_raw(member).map_err(|e| LoadJsonError::ValueError(e.0))?;
        let Some(raw) = raw else {
            return Err(LoadJsonError::KeyError(member.to_string()));
        };
        parse_doc(&raw).map_err(LoadJsonError::ValueError)
    }

    pub fn has_asset(&self, relative_path: &str) -> bool {
        self.resolve(&normalize(relative_path)).is_some()
    }

    /// Bytes of a manifest or map entry, refusing one too large to parse.
    /// `Ok(None)`: absent or unreadable.
    pub fn read_raw(&mut self, name: &str) -> Result<Option<Vec<u8>>, PackageError> {
        if !self.names.contains(name) {
            return Ok(None);
        }
        let Some(entry) = self.zip.entry(name).cloned() else { return Ok(None) };
        let max = self.limits.max_document_bytes;
        if entry.file_size > max {
            return Err(PackageError(format!(
                "'{name}' is {} bytes, over the {max} byte limit for package documents",
                entry.file_size
            )));
        }
        Ok(self.zip.read_entry(&entry).ok())
    }

    /// All entry names, sorted.
    pub fn namelist(&self) -> Vec<String> {
        self.names.iter().cloned().collect()
    }

    /// The underlying archive (entry metadata, raw reads, CRC checks).
    pub fn archive(&mut self) -> &mut ZipArchive<Box<dyn ReadSeek>> {
        &mut self.zip
    }
}

/// `required_plugins` on a manifest: its `plugins` list's strings.
pub fn required_plugins(manifest: &Map) -> Vec<String> {
    match manifest.get("plugins") {
        Some(Value::Array(a)) => a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect(),
        _ => Vec::new(),
    }
}

/// `_resolution_candidates(norm)`.
pub fn resolution_candidates(norm: &str) -> Vec<String> {
    let mut c = vec![norm.to_string()];
    match norm.strip_prefix("assets/") {
        Some(rest) => c.push(rest.to_string()),
        None => c.push(format!("assets/{norm}")),
    }
    let base = basename(norm);
    if base != norm {
        for sub in ASSET_SUBDIRS {
            let prefix = if sub.is_empty() { "assets/".to_string() } else { format!("assets/{sub}/") };
            c.push(format!("{prefix}{base}"));
        }
    }
    let mut seen = std::collections::HashSet::new();
    c.retain(|x| seen.insert(x.clone()));
    c
}
