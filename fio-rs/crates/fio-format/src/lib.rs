//! Fio's document formats.
//!
//! | Module | Python |
//! |---|---|
//! | [`level`] | map document model; `EditorState.load_from_data` / `get_level_data` (document steps), `brush_placement.drop_play_state`, `prop_entity` mass migration |
//! | [`validation`] | `engine/level_validation.py` (messages identical) |
//! | [`fiopak`] | `engine/fiopak.py` |
//! | [`gltf`] | `engine/glb_loader.py` (`GLBLoader`, `flat_normals`) |
//! | [`asset_archive`] | `engine/asset_archives.py`: what an asset archive may hold, and the played package |
//! | [`package`], [`package_export`] | `editor/package_exporter.py` |
//! | [`package_assets`] | `engine/package_assets.py` |
//! | [`package_session`] | `editor/package_session.py` |
//! | [`savegame`] | `engine/savegame.py` (format: read / validate / migrate / write) |
//! | [`fileio`] | `engine/fileio.py`, the map writer's strict JSON |
//! | [`terrain_set`], [`terrain_stamp`] | document halves of the terrain modules |
//! | [`game_code`], [`game_data`], [`sha256`] | a game's own code and what it reads (Rust only); `hashlib.sha256` |
//! | [`zip`], [`crc32`] | Python `zipfile` semantics, `zlib.crc32` |
//! | [`ids`] | `uuid.uuid4()` behind a trait (deterministic in tests) |
//! | [`pycompat`] | `repr`, `int()`, `float()`, `posixpath` details the messages depend on |

pub mod asset_archive;
pub mod audio_paths;
pub mod crc32;
pub mod fileio;
pub mod fiopak;
pub mod game_code;
pub mod game_data;
pub mod gltf;
pub mod ids;
pub mod level;
pub mod npy;
pub mod own_paths;
pub mod pack_maps;
pub mod package;
pub mod package_assets;
pub mod package_export;
pub mod package_session;
pub mod pycompat;
pub mod savegame;
pub mod sha256;
pub mod shipped;
pub mod terrain_set;
pub mod terrain_stamp;
pub mod user_files;
pub mod validation;
pub mod zip;

pub use fiopak::{FioPackage, PackageError};
pub use ids::{OsUuids, SeqUuids, UuidSource};
pub use level::{load_level_data, validate_level_data, Level, LoadedLevel, MAP_VERSION};
pub use validation::{validate_level, validate_map, validate_snapshot, ValidationError};
