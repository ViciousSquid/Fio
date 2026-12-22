//! Tools > Export Game Package: the open map, every map it reaches, their
//! cutscenes and every asset they use, in one `.fiopak`.
//!
//! Python reference: `editor/package_exporter.py` (`PackageExporter.export`
//! and its discovery). The layout itself is [`crate::package`]'s.
//!
//! Better than Python: members are compressed on all cores (the archive is
//! the same whatever their number), one that deflate cannot shrink is
//! stored, and a package too big for its own player is reported.

use crate::fiopak::{MAX_ASSET_ENTRY_BYTES, MAX_TOTAL_ASSET_BYTES};
use crate::package::{self, MapSource};
use crate::package_assets::{companion_assets, map_assets, ProjectAssets, Raw, COMPANION_SUFFIXES};
use crate::pycompat::{lower, py_int, splitext};
use crate::zip::{ZipWriter, DEFLATED, STORED};
use crate::{level::MAP_VERSION, terrain_stamp};
use fio_json::{DumpOptions, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// What the format needs of the rest of the engine.
pub struct Hooks<'a> {
    /// Folders of the user's own maps, looked in after the project's
    /// (`package::collect_with`).
    pub own_maps: &'a [PathBuf],
    /// `decal_text.font_file(name)`: under `assets/fonts`.
    pub font_file: &'a (dyn Fn(Option<&Value>) -> String + Sync),
    /// `brush_placement.export_world_level(level)`.
    pub player_copy: &'a (dyn Fn(&Map) -> Map + Sync),
}

/// How far an export is, for a progress bar; and the way to stop it.
#[derive(Default)]
pub struct Progress {
    pub done: AtomicUsize,
    pub of: AtomicUsize,
    pub cancel: AtomicBool,
}

/// What was written.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Exported {
    pub maps: usize,
    pub cutscenes: usize,
    pub assets: usize,
    /// What was left out, or wrong: the package was written all the same.
    pub warnings: Vec<String>,
}

fn file_name(p: &Path) -> String {
    p.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

fn read_doc(path: &Path, errors: &mut Vec<String>) -> Option<(Vec<u8>, Map)> {
    let read = std::fs::read(path).map_err(|e| e.to_string());
    match read.and_then(|raw| fio_json::parse(&crate::fiopak::decode(&raw)).map(|v| (raw, v)).map_err(|e| e.to_string())) {
        Ok((raw, Value::Object(m))) => Some((raw, m)),
        Ok(_) => {
            errors.push(format!("Not a map document: {}", path.display()));
            None
        }
        Err(e) => {
            errors.push(format!("Could not read {}: {e}", path.display()));
            None
        }
    }
}

/// `_resolve_cutscene(name, map_file)`.
fn resolve_cutscene(root: &Path, name: &str, map_file: &Path, errors: &mut Vec<String>) -> Option<PathBuf> {
    let rel = name.replace('\\', "/");
    let where_ = file_name(map_file);
    let candidate = root.join(&rel);
    let climbs = Path::new(&rel).is_absolute() || rel.split('/').any(|p| p == "..");
    if climbs || !(candidate.starts_with(root.join("cutscenes")) || package::inside(&candidate, &root.join("cutscenes"))) {
        errors.push(format!("Skipped cutscene outside cutscenes/: '{name}' referenced in {where_}"));
        return None;
    }
    if !candidate.is_file() || !package::inside(&candidate, &root.join("cutscenes")) {
        errors.push(format!("Missing cutscene: '{name}' referenced in {where_}"));
        return None;
    }
    Some(candidate)
}

/// `_player_layout(map_file)`: the version-4 copy of a version-5 map.
fn player_layout(doc: &Map, hooks: &Hooks) -> Option<Map> {
    let version = doc.get("version").filter(|v| v.truthy()).map_or(Some(0), |v| match py_int(v) {
        Ok(i) => i64::try_from(i).ok(),
        _ => None,
    })?;
    (version >= MAP_VERSION).then(|| (hooks.player_copy)(doc))
}

/// `export(output_path, metadata, current_map_path)`: write the package.
/// `metadata` is the form's (title, author, version, description). `Err`
/// says why nothing was written; an existing package is then untouched.
pub fn export(
    root: &Path,
    output: &Path,
    metadata: &Map,
    current_map: &Path,
    hooks: &Hooks,
    progress: &Progress,
) -> Result<Exported, String> {
    let root = std::path::absolute(root).map_err(|e| e.to_string())?;
    if !root.is_dir() {
        return Err(format!("Project root not found: {}", root.display()));
    }
    let current = std::path::absolute(current_map).map_err(|e| e.to_string())?;
    if !current.is_file() {
        return Err(format!("Current map not found: {}", current.display()));
    }
    let mut errors = Vec::new();
    let mut found = BTreeSet::new();
    package::collect_with(&root, hooks.own_maps, &current, &mut found, &mut errors);
    let paths = package::archive_paths(&root, &current, &found);
    let mut manifest = metadata.clone();
    manifest.insert("map_path", Value::Str(paths[0].1.as_str().into()));

    // The maps, their cutscenes, and every asset name in either.
    let mut maps = Vec::new();
    let mut wanted: BTreeSet<String> = BTreeSet::new();
    let mut cutscenes: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let (mut entities, mut terrain) = (false, false);
    for (file, archive) in &paths {
        // One that could not be read was reported when it was looked at.
        let Some((raw, doc)) = read_doc(file, &mut Vec::new()) else {
            if let Ok(raw) = std::fs::read(file) {
                maps.push(package::PackagedMap { archive_path: archive.clone(), source: MapSource::Raw(raw), paint: None });
            }
            continue;
        };
        entities |= doc.get("things").and_then(Value::as_array).is_some_and(|t| !t.is_empty());
        terrain |= doc.get("terrain_data").is_some_and(Value::truthy);
        wanted.extend(map_assets(&Value::Object(doc.clone()), hooks.font_file));
        for name in package::cutscene_references(&doc) {
            let Some(path) = resolve_cutscene(&root, &name, file, &mut errors) else { continue };
            let real = path.canonicalize().unwrap_or(path.clone());
            let base = root.canonicalize().unwrap_or(root.clone());
            let member = real.strip_prefix(&base).unwrap_or(&real).to_string_lossy().replace('\\', "/");
            if cutscenes.contains_key(&member) {
                continue;
            }
            match read_doc(&path, &mut errors) {
                Some((raw, doc)) => {
                    // The actors it spawns, and the images its events show.
                    for row in doc.get("actors").and_then(Value::as_array).into_iter().flatten() {
                        if let Some(d) = row.get("definition").filter(|d| d.as_object().is_some()) {
                            wanted.extend(map_assets(d, hooks.font_file));
                        }
                    }
                    for row in doc.get("events").and_then(Value::as_array).into_iter().flatten() {
                        if row.get("type").and_then(Value::as_str) == Some("image") {
                            for key in ["image", "path", "file"] {
                                wanted.extend(row.get(key).and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from));
                            }
                        }
                    }
                    cutscenes.insert(member, raw);
                }
                None => cutscenes.extend(std::fs::read(&path).ok().map(|raw| (member, raw))),
            }
        }
        let paint_path = terrain_stamp::paint_path(file);
        let paint = paint_path.as_ref().and_then(|p| {
            let read = std::fs::read(p).map_err(|e| e.to_string());
            read.and_then(|b| terrain_stamp::load_stamp_bytes(&b).map_err(|e| e.to_string()))
                .map_err(|e| errors.push(format!("{}: {e}", file_name(p))))
                .ok()
        });
        let copy = player_layout(&doc, hooks);
        let stamp = file.with_extension("paint");
        let (map, more) = package::prepare_map(archive, &raw, &doc, paint, copy, &file_name(&stamp));
        errors.extend(more);
        maps.push(map);
    }

    // The assets: the ones named, the game's own (states of monsters,
    // weapons, water, effects) and what models and materials name in turn.
    let mut sources = ProjectAssets::new(&root, &mut errors);
    let mut pending: Vec<String> = wanted.into_iter().collect();
    let mut prefixes: Vec<&str> = Vec::new();
    if entities {
        prefixes.extend(["assets/sprites/", "assets/textures/effects/", "assets/sounds/"]);
    }
    if terrain {
        prefixes.push("assets/textures/");
    }
    pending.extend(sources.sources.keys().filter(|n| prefixes.iter().any(|p| n.starts_with(p))).cloned());
    let mut assets: BTreeSet<String> = BTreeSet::new();
    while let Some(reference) = pending.pop() {
        let Some(name) = sources.resolve(&reference) else {
            let slashed = reference.replace('\\', "/");
            let outside = slashed.starts_with('/') || Path::new(&reference).is_absolute() || slashed.split('/').any(|p| p == "..");
            let kind = if outside { "Skipped asset outside the project" } else { "Missing asset" };
            errors.push(format!("{kind}: {reference}"));
            continue;
        };
        if !assets.insert(name.clone()) {
            continue;
        }
        if COMPANION_SUFFIXES.contains(&lower(splitext(&name).1).as_str()) {
            match sources.read(&name) {
                Ok(data) => pending.extend(companion_assets(&name, &data, &mut errors)),
                Err(e) => errors.push(format!("Cannot read {name}: {e}")),
            }
            let collision = format!("{}.collision.json", splitext(&name).0);
            if sources.sources.contains_key(&collision) {
                pending.push(collision);
            }
        }
    }

    let mut out = Exported { maps: maps.len(), cutscenes: cutscenes.len(), assets: 0, warnings: Vec::new() };
    progress.of.store(assets.len(), Ordering::Relaxed);
    let mut total = 0u64;
    let written = crate::fileio::atomic_output(output, |file| {
        let fail = |e: &dyn std::fmt::Display| std::io::Error::other(e.to_string());
        let mut zf = ZipWriter::new(std::io::BufWriter::new(file));
        let indent2 = DumpOptions { indent: Some(2), ..Default::default() };
        let mut add = |zf: &mut ZipWriter<_>, name: &str, data: &[u8]| {
            total += data.len() as u64;
            zf.add(name, data, DEFLATED).map_err(|e| fail(&e))
        };
        add(&mut zf, "metadata.json", fio_json::dumps(&Value::Object(manifest.clone()), &indent2).as_bytes())?;
        for m in &maps {
            if let Some(p) = &m.paint {
                add(&mut zf, &terrain_stamp::stamp_member(&m.archive_path), terrain_stamp::stamp_file_text(p).as_bytes())?;
            }
            match &m.source {
                MapSource::Raw(b) => add(&mut zf, &m.archive_path, b)?,
                MapSource::Json { doc, minified: true } => add(&mut zf, &m.archive_path, fio_json::dumps_compact(doc).as_bytes())?,
                MapSource::Json { doc, minified: false } => add(&mut zf, &m.archive_path, fio_json::dumps(doc, &indent2).as_bytes())?,
            }
        }
        for (name, data) in &cutscenes {
            add(&mut zf, name, data)?;
        }
        // A batch is read here in turn, inflated and deflated on all cores,
        // and written in order.
        let names: Vec<&String> = assets.iter().collect();
        let workers = std::thread::available_parallelism().map_or(2, |n| n.get());
        for batch in names.chunks(workers * 4) {
            if progress.cancel.load(Ordering::Relaxed) {
                return Err(fail(&"Export cancelled"));
            }
            let raws: Vec<Result<Raw, String>> = batch.iter().map(|n| sources.raw(n)).collect();
            let slots: Vec<std::sync::Mutex<Option<Result<Raw, String>>>> = raws.into_iter().map(|r| std::sync::Mutex::new(Some(r))).collect();
            type Packed = Result<(Vec<u8>, u32, u64, u16), String>;
            let packed: Vec<std::sync::Mutex<Option<Packed>>> = batch.iter().map(|_| std::sync::Mutex::new(None)).collect();
            let next = AtomicUsize::new(0);
            std::thread::scope(|s| {
                for _ in 0..workers.min(batch.len()) {
                    s.spawn(|| loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(raw) = slots.get(i).and_then(|m| m.lock().ok()?.take()) else { break };
                        let done = raw.and_then(Raw::finish).map(|data| {
                            let (crc, size) = (crate::crc32::crc32(&data), data.len() as u64);
                            let small = crate::zip::deflate(&data);
                            if small.len() < data.len() {
                                (small, crc, size, DEFLATED)
                            } else {
                                (data, crc, size, STORED)
                            }
                        });
                        if let Ok(mut m) = packed[i].lock() {
                            *m = Some(done);
                        }
                    });
                }
            });
            for (name, p) in batch.iter().zip(packed) {
                progress.done.fetch_add(1, Ordering::Relaxed);
                match p.into_inner().ok().flatten() {
                    Some(Ok((payload, crc, size, method))) => {
                        if size > MAX_ASSET_ENTRY_BYTES {
                            errors.push(format!("{name} is larger than a package may hold; the player will refuse it"));
                        }
                        total += size;
                        out.assets += 1;
                        zf.add_compressed(name, &payload, crc, size, method).map_err(|e| fail(&e))?;
                    }
                    Some(Err(e)) => errors.push(format!("Cannot read {name}: {e}")),
                    None => errors.push(format!("Cannot read {name}")),
                }
            }
        }
        if total > MAX_TOTAL_ASSET_BYTES {
            errors.push(format!("The package holds {} MB, more than the player's limit of {} MB", total >> 20, MAX_TOTAL_ASSET_BYTES >> 20));
        }
        zf.finish().map_err(|e| fail(&e))?;
        Ok(())
    });
    written.map_err(|e| e.to_string())?;
    out.warnings = errors;
    Ok(out)
}
