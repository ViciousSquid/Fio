//! A game's own code in its project and its `.fiopak` (Rust only):
//! `game/game.wasm`, which the manifest names with its SHA-256 and the
//! version of Fio's game calls it was packed for:
//!
//! ```text
//! "game_code": {"path": "game/game.wasm", "sha256": "...", "api": 1}
//! ```
//!
//! Only that one file is the game's code, and only when the manifest says
//! so. Here it is no more than bytes: found, measured and checked, never run.

use crate::asset_archive::casefold;
use crate::sha256::sha256_hex;
use crate::zip::ZipArchive;
use fio_game::{API_VERSION, CODE_PATH};
use fio_json::{Map, Value};
use std::path::Path;
use std::sync::Arc;

/// The key of a package's manifest that says it has code.
pub const CODE_KEY: &str = "game_code";
/// The most a game's code can be: what the sandbox takes.
// MERGE: sandbox. Its own number: `fio_game::limits::MODULE_BYTES as u64`.
pub const MAX_CODE_BYTES: u64 = 8 << 20;

/// The code of a package, as its manifest says it is.
#[derive(Clone, PartialEq)]
pub struct GameCode {
    /// Lower case hexadecimal.
    pub sha256: String,
    /// [`fio_game::API_VERSION`] of the Fio that packed it.
    pub api: i64,
    pub bytes: Arc<[u8]>,
}

impl std::fmt::Debug for GameCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "GameCode({} bytes, {}, api {})", self.bytes.len(), self.sha256, self.api)
    }
}

/// What the manifest says of `code`.
pub fn manifest_entry(code: &[u8]) -> Value {
    let mut m = Map::new();
    m.insert("path", Value::Str(CODE_PATH.into()));
    m.insert("sha256", Value::Str(sha256_hex(code).into()));
    m.insert("api", Value::Int(i64::from(API_VERSION)));
    Value::Object(m)
}

fn too_large(size: u64) -> String {
    format!("The game's code is too large: {:.1} MB; {} MB is the most it can be", size as f64 / f64::from(1 << 20), MAX_CODE_BYTES >> 20)
}

/// Whether `code` is a WebAssembly module, by how it begins.
fn is_module(code: &[u8]) -> Result<(), String> {
    code.starts_with(b"\0asm").then_some(()).ok_or_else(|| format!("{CODE_PATH} is not a WebAssembly module"))
}

/// The code of the project at `project`, if it has any. A link that leads
/// out of the project is refused.
pub fn of_project(project: &Path) -> Result<Option<Vec<u8>>, String> {
    let file = project.join(CODE_PATH);
    if !file.is_file() {
        return Ok(None);
    }
    if !crate::package::inside(&file, project) {
        return Err(format!("{CODE_PATH} is a link to a file outside the project"));
    }
    let said = |e: std::io::Error| format!("Cannot read {CODE_PATH}: {e}");
    let size = std::fs::metadata(&file).map_err(said)?.len();
    if size > MAX_CODE_BYTES {
        return Err(too_large(size));
    }
    let code = std::fs::read(&file).map_err(said)?;
    is_module(&code)?;
    Ok(Some(code))
}

/// The code the manifest of the package `zip` names, read and checked; the
/// error says why the package is not to be played.
pub(crate) fn of_package<R: std::io::Read + std::io::Seek>(zip: &mut ZipArchive<R>, manifest: &Map) -> Result<Option<GameCode>, String> {
    let Some(said) = manifest.get(CODE_KEY).filter(|v| **v != Value::Null) else { return Ok(None) };
    let text = |k| said.get(k).and_then(Value::as_str);
    if text("path") != Some(CODE_PATH) {
        return Err(format!("A game's code can only be at {CODE_PATH}"));
    }
    let (Some(sha256), Some(api)) = (text("sha256").map(str::to_ascii_lowercase), said.get("api").and_then(Value::as_i64)) else {
        return Err("The package does not say which code is the game's".into());
    };
    if zip.names().filter(|n| casefold(n) == CODE_PATH).count() > 1 {
        return Err(format!("{CODE_PATH} is in the package more than once"));
    }
    let entry = zip.entry(CODE_PATH).cloned().ok_or("The game's code is missing from the package")?;
    if entry.file_size > MAX_CODE_BYTES {
        return Err(too_large(entry.file_size));
    }
    let bytes = zip.read_entry(&entry).map_err(|e| format!("The game's code cannot be read: {e}"))?;
    if sha256_hex(&bytes) != sha256 {
        return Err("The game's code is not what was packed: the package is damaged, or was changed after it was made".into());
    }
    is_module(&bytes)?;
    Ok(Some(GameCode { sha256, api, bytes: bytes.into() }))
}
