//! The `.fiosave` format (`engine/savegame.py`): reading, validating,
//! migrating and writing a snapshot document, and the pure document helpers
//! (base-map identity and classification, Big World cell flattening).
//! Capturing and restoring a live session is the simulation's job.

use crate::fileio;
use crate::level::{masses_are_kg, migrate_legacy_records, MASS_UNIT_KEY, MASS_UNIT_KG};
use crate::pycompat::{self, PyExc};
use crate::validation::{validate_snapshot, ValidationError};
use fio_json::{DumpOptions, Map, Value};
use std::fmt;
use std::path::Path;

/// The save file format version.
pub const SAVE_VERSION: i64 = 3;
/// Marker key so a stray JSON file is never mistaken for a save.
pub const MAGIC: &str = "fio_savegame";
pub const SAVE_MODE_FULL: &str = "full";
pub const SAVE_MODE_DELTA: &str = "delta";
pub const SAVE_MODE_BOTH: &str = "both";
pub const VALID_SAVE_MODES: [&str; 3] = [SAVE_MODE_FULL, SAVE_MODE_DELTA, SAVE_MODE_BOTH];
pub const WORLD_MODE_BIGWORLD: &str = "bigworld";
pub const BASE_EXACT: &str = "exact";
pub const BASE_RELATED: &str = "related";
pub const BASE_INCOMPATIBLE: &str = "incompatible";

/// A save that cannot be read. `kind` is the Python exception class
/// (`ValueError`, or `OverflowError` escaping validation); `Io` is `OSError`.
#[derive(Debug)]
pub enum SaveError {
    Invalid { kind: PyExc, message: String },
    Io(std::io::Error),
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SaveError::Invalid { message, .. } => f.write_str(message),
            SaveError::Io(e) => write!(f, "{e}"),
        }
    }
}
impl std::error::Error for SaveError {}

fn invalid(message: String) -> SaveError {
    SaveError::Invalid { kind: PyExc::ValueError, message }
}

/// `migrate_masses(data)`: a save written before kilograms, brought to
/// kilograms in place (level, delta level, cell deltas) and marked.
pub fn migrate_masses(data: &mut Map) {
    if !data.get(MAGIC).is_some_and(Value::truthy) || masses_are_kg(&Value::Object(data.clone())) {
        return;
    }
    let fix = |level: &mut Value| {
        if let Some(l) = level.as_object_mut() {
            migrate_legacy_records(l.get_mut("things"));
            if l.contains_key("version") {
                l.insert(MASS_UNIT_KEY, Value::Str(MASS_UNIT_KG.into()));
            }
        }
    };
    if let Some(l) = data.get_mut("level") {
        fix(l);
    }
    // (data.get("delta") or {}).get("level")
    if let Some(Value::Object(delta)) = data.get_mut("delta").filter(|v| v.truthy()) {
        if let Some(l) = delta.get_mut("level") {
            fix(l);
        }
    }
    if let Some(Value::Object(cells)) = data.get_mut("cell_deltas").filter(|v| v.truthy()) {
        for (_, l) in cells.iter_mut() {
            fix(l);
        }
    }
    data.insert(MASS_UNIT_KEY, Value::Str(MASS_UNIT_KG.into()));
}

/// `read(path)`'s checks on already-loaded text. `path` is used in the
/// messages exactly as Python formats them.
pub fn read_text(path: &str, text: &str) -> Result<Map, SaveError> {
    if text.starts_with('\u{feff}') {
        return Err(invalid("Unexpected UTF-8 BOM (decode using utf-8-sig): line 1 column 1 (char 0)".into()));
    }
    let v = fio_json::parse(text).map_err(|e| invalid(e.to_string()))?;
    let mut data = match v {
        Value::Object(m) if m.get(MAGIC).is_some_and(Value::truthy) => m,
        _ => return Err(invalid(format!("'{path}' is not a Fio save file"))),
    };
    let ver = data.get("save_version").cloned().unwrap_or(Value::Int(0));
    let newer = match &ver {
        Value::Int(i) => *i > SAVE_VERSION,
        Value::BigInt(s) => !s.starts_with('-'),
        Value::Float(f) => *f > SAVE_VERSION as f64,
        other => return Err(invalid(format!("'{path}' has an invalid save_version: {}", pycompat::repr(other)))),
    };
    if newer {
        return Err(invalid(format!(
            "save '{path}' is version {}, newer than this build supports (v{SAVE_VERSION})",
            pycompat::str_of(&ver)
        )));
    }
    if let Err(ValidationError { kind, message }) = validate_snapshot(&data) {
        if kind != PyExc::ValueError {
            return Err(SaveError::Invalid { kind, message });
        }
        let base = Path::new(path).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        return Err(invalid(format!("'{base}' is not a valid save: {message}")));
    }
    migrate_masses(&mut data);
    Ok(data)
}

/// `read(path)`: read, validate and migrate a save file.
pub fn read(path: impl AsRef<Path>) -> Result<Map, SaveError> {
    let p = path.as_ref();
    let bytes = std::fs::read(p).map_err(SaveError::Io)?;
    let shown = p.display().to_string();
    let text = String::from_utf8(bytes).map_err(|e| {
        invalid(format!("'utf-8' codec can't decode byte at position {}", e.utf8_error().valid_up_to()))
    })?;
    read_text(&shown, &text)
}

/// The layout a save is written in: `indent=2, allow_nan=False`.
pub fn save_layout() -> DumpOptions {
    DumpOptions { indent: Some(2), allow_nan: false, ..Default::default() }
}

/// `write(path, snapshot)`: parent directories created, written atomically;
/// a NaN or infinity is refused before the old file is touched.
pub fn write(path: impl AsRef<Path>, snapshot: &Map) -> std::io::Result<()> {
    let path = path.as_ref();
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    fileio::write_json_atomic(path, &Value::Object(snapshot.clone()), &save_layout())
}

/// `_flatten_cell_deltas(cell_deltas)`: every cell's records in one partial level.
pub fn flatten_cell_deltas(cell_deltas: &Map) -> Map {
    let mut things = Vec::new();
    let mut brushes = Vec::new();
    for cell in cell_deltas.values() {
        let Some(c) = cell.as_object() else { continue };
        if let Some(Value::Array(t)) = c.get("things").filter(|v| v.truthy()) {
            things.extend(t.iter().cloned());
        }
        if let Some(Value::Array(b)) = c.get("brushes").filter(|v| v.truthy()) {
            brushes.extend(b.iter().cloned());
        }
    }
    let mut out = Map::new();
    out.insert("things", Value::Array(things));
    out.insert("brushes", Value::Array(brushes));
    out
}

fn thing_ids(level: &Value) -> Vec<String> {
    let mut ids: Vec<String> = level
        .get("things")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|t| t.get("properties").and_then(|p| p.get("id")).and_then(Value::as_str))
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    ids.sort();
    ids
}

/// `_base_map_identity(base_level, map_name)`: name, a 16-hex SHA-1
/// fingerprint over the sorted thing and brush ids, and their counts.
/// (Ids are assumed to be strings, as every saved id is.)
pub fn base_map_identity(base_level: &Value, map_name: &str) -> Map {
    let thing_ids = thing_ids(base_level);
    let mut brush_ids: Vec<String> = base_level
        .get("brushes")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|b| b.get("id").and_then(Value::as_str))
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    brush_ids.sort();
    let raw = format!("{}\0{}", thing_ids.join("\n"), brush_ids.join("\n"));
    let digest = sha1(raw.as_bytes());
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    let name = map_name.rsplit('/').next().unwrap_or("");
    let mut m = Map::new();
    m.insert("name", Value::Str(name.to_string()));
    m.insert("fingerprint", Value::Str(hex[..16].to_string()));
    m.insert("thing_count", Value::Int(thing_ids.len() as i64));
    m.insert("brush_count", Value::Int(brush_ids.len() as i64));
    m
}

/// `classify_base_map(data, current_level, current_map_name)`.
pub fn classify_base_map(data: &Map, current_level: &Value, current_map_name: &str) -> &'static str {
    let base = match data.get("base_map") {
        Some(Value::Object(b)) if !b.is_empty() => b,
        _ => return BASE_RELATED,
    };
    let current = base_map_identity(current_level, current_map_name);
    if let Some(fp) = base.get("fingerprint").filter(|v| v.truthy()) {
        if Some(fp) == current.get("fingerprint") {
            return BASE_EXACT;
        }
    }
    let same_name = base.get("name").is_some_and(|n| n.truthy() && Some(n) == current.get("name"));
    let ids_of = |level: Option<&Value>| -> std::collections::HashSet<String> {
        level
            .and_then(|l| l.get("things"))
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|t| t.get("properties").and_then(|p| p.get("id")))
                    .filter(|v| !v.is_null())
                    .map(pycompat::repr)
                    .collect()
            })
            .unwrap_or_default()
    };
    let base_ids = ids_of(data.get("level"));
    if base_ids.is_empty() {
        return if same_name { BASE_RELATED } else { BASE_INCOMPATIBLE };
    }
    let live_ids = ids_of(Some(current_level));
    let overlap = base_ids.intersection(&live_ids).count() as f64 / base_ids.len() as f64;
    if same_name || overlap >= 0.5 { BASE_RELATED } else { BASE_INCOMPATIBLE }
}

/// SHA-1 (for the base-map fingerprint; `hashlib.sha1`).
pub fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x6745_2301, 0xEFCD_AB89, 0x98BA_DCFE, 0x1032_5476, 0xC3D2_E1F0];
    let mut msg = data.to_vec();
    let bit_len = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for block in msg.chunks(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([block[4 * i], block[4 * i + 1], block[4 * i + 2], block[4 * i + 3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A82_7999),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = t;
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0u8; 20];
    for (i, x) in h.iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&x.to_be_bytes());
    }
    out
}
