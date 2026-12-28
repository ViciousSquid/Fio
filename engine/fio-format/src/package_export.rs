//! Tools > Export Game Package: the open map, every map it reaches, their
//! cutscenes and every asset they use, in one `.fiopak`.
//!
//! Python reference: `editor/package_exporter.py` (`PackageExporter.export`
//! and its discovery). The layout itself is [`crate::package`]'s.
//!
//! A map is packed as it was saved. (Python rewrites a version-5 map as
//! version 4 for an early player, which moves some brushes by a rounding.)
//!
//! What every Fio ships with is left out, and only named in the manifest
//! ([`crate::shipped`]; Rust only). One of those files changed is packed.
//!
//! A project's `game/game.wasm` goes along as the game's own code
//! ([`crate::game_code`]; Rust only), and with it what it reads, all of
//! `game/data/` ([`crate::game_data`]). Nothing else that could run does.
//!
//! Better than Python: members are compressed on all cores (the archive is
//! the same whatever their number), one that deflate cannot shrink is
//! stored, and what is written is read back as its player would before it
//! replaces an older package: one that could not be played (too big, a map
//! that cannot be read) is an error, not a file.

use crate::asset_archive::{casefold, CODE_VERSION, FIOPAK_VERSION, FORMAT_KEY, SHIPPED_KEY};
use crate::fiopak::{MAX_ASSET_ENTRY_BYTES, MAX_TOTAL_ASSET_BYTES};
use crate::game_code;
use crate::game_data::GameData;
use crate::own_paths::{self, OwnPaths};
use crate::package::{self, MapSource};
use crate::package_assets::{
    companion_assets, gui_fonts, map_assets, named_in_code, other_files, texture_companions, ProjectAssets, Raw,
    COMPANION_SUFFIXES,
};
use crate::package_session::PackageSession;
use crate::pycompat::{lower, splitext};
use crate::shipped;
use crate::terrain_stamp;
use crate::zip::{ZipWriter, DEFLATED, STORED};
use fio_game::{Files, DATA_PATH};
use fio_json::{DumpOptions, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// As much is read, packed and held at once.
const BATCH_BYTES: u64 = 256 << 20;

/// This exporter's version, Fio's own.
pub const EXPORTER_VERSION: &str = "4.0";

/// What the format needs of the rest of the engine.
pub struct Hooks<'a> {
    /// Folders of the user's own maps, looked in after the project's
    /// (`package::collect_with`).
    pub own_maps: &'a [PathBuf],
    /// `decal_text.font_file(name)`: under `assets/fonts`.
    pub font_file: &'a (dyn Fn(Option<&Value>) -> String + Sync),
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
    /// Assets every Fio has, left out.
    pub shipped: usize,
    /// The game's own code is in it (`crate::game_code`).
    pub code: bool,
    /// Files for that code to read (`crate::game_data`).
    pub data: usize,
    /// What was left out, or wrong: the package was written all the same.
    pub warnings: Vec<String>,
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn read_doc(path: &Path, errors: &mut Vec<String>) -> Option<(Vec<u8>, Map)> {
    let read = crate::pack_maps::read(path).map_err(|e| e.to_string());
    match read.and_then(|raw| {
        fio_json::parse(&crate::fiopak::decode(&raw))
            .map(|v| (raw, v))
            .map_err(|e| e.to_string())
    }) {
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
fn resolve_cutscene(
    root: &Path,
    name: &str,
    map_file: &Path,
    errors: &mut Vec<String>,
) -> Option<PathBuf> {
    let rel = name.replace('\\', "/");
    let where_ = file_name(map_file);
    let outside = format!("Skipped cutscene outside cutscenes/: '{name}' referenced in {where_}");
    // (By its text, before the disk is asked: see `user_files::inside`.)
    if !crate::user_files::inside(&rel) {
        errors.push(outside);
        return None;
    }
    // The user's own comes first, as when it is played.
    if let Some(user) = crate::user_files::dir(root) {
        let own = user.join(&rel);
        if own.is_file() && package::inside(&own, &user.join("cutscenes")) {
            return Some(own);
        }
    }
    let candidate = root.join(&rel);
    let climbs = Path::new(&rel).is_absolute() || rel.split('/').any(|p| p == "..");
    if climbs
        || !(candidate.starts_with(root.join("cutscenes"))
            || package::inside(&candidate, &root.join("cutscenes")))
    {
        errors.push(outside);
        return None;
    }
    if !candidate.is_file() || !package::inside(&candidate, &root.join("cutscenes")) {
        errors.push(format!("Missing cutscene: '{name}' referenced in {where_}"));
        return None;
    }
    Some(candidate)
}

fn too_big(name: &str, size: u64) -> String {
    format!(
        "{name} is {} MB; one file of a package can be {} MB at most",
        size >> 20,
        MAX_ASSET_ENTRY_BYTES >> 20
    )
}

fn too_much(total: u64) -> String {
    format!(
        "The package would hold {} MB; {} MB is the most it can",
        total >> 20,
        MAX_TOTAL_ASSET_BYTES >> 20
    )
}

/// Add `doc`'s [`other_files`] to those found so far.
fn note(others: &mut BTreeMap<String, bool>, doc: &Value) {
    for (name, sure) in other_files(doc) {
        *others.entry(name).or_default() |= sure;
    }
}

/// `export(output_path, metadata, current_map_path)`: write the package.
/// `metadata` is the form's (title, author, version, description). `Err`
/// says why nothing was written; an existing package is then untouched.
/// The game's code, if it has any, and data are the project's.
pub fn export(
    root: &Path,
    output: &Path,
    metadata: &Map,
    current_map: &Path,
    hooks: &Hooks,
    progress: &Progress,
) -> Result<Exported, String> {
    let game = match game_code::of_project(root)? {
        Some(code) => Some(OwnGame {
            code: code.into(),
            data: GameData::of_project(root)?,
        }),
        None => None,
    };
    export_with(
        root,
        output,
        metadata,
        current_map,
        hooks,
        progress,
        game.as_ref(),
    )
}

/// A game's own code, and the data it reads.
pub struct OwnGame {
    pub code: std::sync::Arc<[u8]>,
    pub data: GameData,
}

/// [`export`] with `game` as the game's own: a map may be of another project
/// than the one its assets are found in, or be a copy made to be packed.
pub fn export_with(
    root: &Path,
    output: &Path,
    metadata: &Map,
    current_map: &Path,
    hooks: &Hooks,
    progress: &Progress,
    game: Option<&OwnGame>,
) -> Result<Exported, String> {
    let code = game.map(|g| &g.code[..]);
    let root = std::path::absolute(root).map_err(|e| e.to_string())?;
    if !root.is_dir() {
        return Err(format!("Project root not found: {}", root.display()));
    }
    let current = std::path::absolute(current_map).map_err(|e| e.to_string())?;
    if !crate::pack_maps::is_file(&current) {
        return Err(format!("Current map not found: {}", current.display()));
    }
    let mut errors = Vec::new();
    let mut found = BTreeSet::new();
    package::collect_with(&root, hooks.own_maps, &current, &mut found, &mut errors);
    let paths = package::archive_paths(&root, &current, &found);
    let mut manifest = metadata.clone();
    manifest.insert("map_path", Value::Str(paths[0].1.as_str().into()));
    // A world without code stays one any Fio 4 knows all of.
    let version = if code.is_some() {
        CODE_VERSION
    } else {
        FIOPAK_VERSION
    };
    manifest.insert(FORMAT_KEY, Value::Int(version));
    manifest.remove(game_code::CODE_KEY);
    if let Some(code) = code {
        manifest.insert(game_code::CODE_KEY, game_code::manifest_entry(code));
    }
    manifest.insert(
        "exporter",
        Value::Str(format!("Fio Package Exporter {EXPORTER_VERSION}")),
    );

    // The maps, their cutscenes, and every asset name in either.
    let mut maps = Vec::new();
    let mut wanted: BTreeSet<String> = BTreeSet::new();
    let mut others: BTreeMap<String, bool> = BTreeMap::new();
    let mut cutscenes: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut navigation: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut pictures: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let (mut entities, mut terrain) = (false, false);
    let own = OwnPaths::new(&root);
    let indent2 = DumpOptions {
        indent: Some(2),
        ..Default::default()
    };
    // A document with this computer's folders taken out, and its text: as it
    // was saved when there were none.
    let tidy = |raw: Vec<u8>, doc: Map| {
        let mut doc = Value::Object(doc);
        let changed = own.inside(&mut doc);
        let mut packed = doc.clone();
        let raw = if OwnPaths::outside(&mut packed) || changed {
            if package::is_minified(&raw) {
                fio_json::dumps_compact(&packed)
            } else {
                fio_json::dumps(&packed, &indent2)
            }
            .into_bytes()
        } else {
            raw
        };
        let map = |v| {
            if let Value::Object(m) = v {
                m
            } else {
                Map::new()
            }
        };
        (raw, map(doc), map(packed))
    };
    for (file, archive) in &paths {
        // One that could not be read was reported when it was looked at.
        let Some((raw, doc)) = read_doc(file, &mut Vec::new()) else {
            if let Ok(raw) = std::fs::read(file) {
                maps.push(package::PackagedMap {
                    archive_path: archive.clone(),
                    source: MapSource::Raw(raw),
                    paint: None,
                });
            }
            continue;
        };
        let (raw, doc, packed) = tidy(raw, doc);
        entities |= doc
            .get("things")
            .and_then(Value::as_array)
            .is_some_and(|t| !t.is_empty());
        terrain |= doc.get("terrain_data").is_some_and(Value::truthy);
        let whole = Value::Object(doc.clone());
        wanted.extend(map_assets(&whole, hooks.font_file));
        wanted.extend(package::command_sounds(&doc));
        note(&mut others, &whole);
        others.extend(
            gui_fonts(&whole, hooks.font_file)
                .into_iter()
                .map(|f| (f, false)),
        );
        for name in package::cutscene_references(&doc) {
            let Some(path) = resolve_cutscene(&root, &name, file, &mut errors) else {
                continue;
            };
            let real = path.canonicalize().unwrap_or(path.clone());
            let member = crate::user_files::project_path(&root, &real)
                .unwrap_or_else(|| name.replace('\\', "/"));
            if cutscenes.contains_key(&member) {
                continue;
            }
            match read_doc(&path, &mut errors) {
                Some((raw, doc)) => {
                    let (raw, doc, _) = tidy(raw, doc);
                    // The actors it spawns, and the images its events show.
                    for row in doc
                        .get("actors")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                    {
                        if let Some(d) = row.get("definition").filter(|d| d.as_object().is_some()) {
                            wanted.extend(map_assets(d, hooks.font_file));
                        }
                    }
                    for row in doc
                        .get("events")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                    {
                        if row.get("type").and_then(Value::as_str) == Some("image") {
                            for key in ["image", "path", "file"] {
                                wanted.extend(
                                    row.get(key)
                                        .and_then(Value::as_str)
                                        .filter(|s| !s.is_empty())
                                        .map(String::from),
                                );
                            }
                        }
                    }
                    note(&mut others, &Value::Object(doc));
                    cutscenes.insert(member, raw);
                }
                None => cutscenes.extend(std::fs::read(&path).ok().map(|raw| (member, raw))),
            }
        }
        // Its picture, for a menu to choose it by (Rust only).
        let picture = package::MAP_PICTURES.iter().find_map(|end| {
            let raw = std::fs::read(file.with_extension(&end[1..])).ok()?;
            let member = archive.strip_suffix(".json").unwrap_or(archive);
            Some((format!("{member}{end}"), raw))
        });
        pictures.extend(picture);
        // How its monsters find their way (Rust only), found as `fio-nav`
        // finds it; one that cannot be read does nothing in Play either.
        let name = |p: &Path| {
            p.file_stem()
                .map(|n| format!("navigation/{}.json", n.to_string_lossy()))
        };
        if let (Some(from), Some(member)) = (name(file), name(Path::new(archive))) {
            // (Of a copy made to be packed, beside the map it is of.)
            let theirs = std::iter::once(file.clone())
                .chain(hooks.own_maps.iter().map(|d| d.join(file_name(file))));
            let theirs = theirs.filter(|_| !package::inside(file, &root));
            let mut theirs = theirs
                .filter_map(|m| crate::user_files::other_project(&root, &m))
                .map(|p| crate::user_files::in_project(&p, &from));
            let from = theirs
                .find(|f| f.is_file())
                .unwrap_or_else(|| crate::user_files::find(&root, &from));
            if from.is_file() {
                navigation.extend(read_doc(&from, &mut errors).map(|(raw, _)| (member, raw)));
            }
        }
        let paint_path = terrain_stamp::paint_path(file);
        let paint = paint_path.as_ref().and_then(|p| {
            let read = std::fs::read(p).map_err(|e| e.to_string());
            read.and_then(|b| terrain_stamp::load_stamp_bytes(&b).map_err(|e| e.to_string()))
                .map_err(|e| errors.push(format!("{}: {e}", file_name(p))))
                .ok()
        });
        let paint = paint.map(|p| {
            let mut p = Value::Object(p);
            own.inside(&mut p);
            OwnPaths::outside(&mut p);
            if let Value::Object(p) = p {
                p
            } else {
                Map::new()
            }
        });
        let stamp = file.with_extension("paint");
        let (map, more) =
            package::prepare_map(archive, &raw, &packed, paint, None, &file_name(&stamp));
        errors.extend(more);
        maps.push(map);
    }

    // The assets: the ones named, those the game itself uses that are not as
    // shipped (states of monsters, weapons, water, effects) and what models
    // and materials name in turn. (Python packs all of the folders named
    // below, whatever else the user keeps there.)
    let mut sources = ProjectAssets::new(&root, &mut errors);
    // Those only looking like a file count when they are one.
    wanted.extend(
        others
            .into_iter()
            .filter(|(n, sure)| *sure || sources.resolve(n).is_some())
            .map(|(n, _)| n),
    );
    if let Some(code) = code {
        wanted.extend(named_in_code(code, sources.sources.keys()));
    }
    let ends = wanted.iter().filter_map(|n| crate::audio_paths::music_ends(n));
    let ends: Vec<String> = ends.flatten().filter(|n| sources.resolve(n).is_some()).collect();
    wanted.extend(ends);
    let mut prefixes: Vec<&str> = Vec::new();
    if entities {
        prefixes.extend([
            "assets/sprites/",
            "assets/textures/effects/",
            "assets/sounds/",
        ]);
        // What the game throws about as it is played (Rust only).
        prefixes.extend([
            "assets/textures/decals/blood_",
            "assets/textures/decals/scorch_",
            "assets/models/barrel",
            "assets/textures/default.",
        ]);
    }
    if terrain {
        prefixes.push("assets/textures/");
    }
    let mut pending: Vec<String> = sources
        .sources
        .keys()
        .filter(|n| {
            shipped::all().contains_key(n.as_str()) && prefixes.iter().any(|p| n.starts_with(p))
        })
        .cloned()
        .collect();
    // Those only the engine names need no mention.
    let mut engines: BTreeSet<String> = pending.iter().cloned().collect();
    let named = wanted.clone();
    pending.extend(wanted);
    let mut assets: BTreeSet<String> = BTreeSet::new();
    // Found only by another case, as a Mac does: this copy goes along, for
    // elsewhere the file Fio has would not be found by that name.
    let mut other_case: BTreeSet<String> = BTreeSet::new();
    while let Some(reference) = pending.pop() {
        let Some(name) = sources.resolve(&reference) else {
            let slashed = reference.replace('\\', "/");
            let outside = slashed.starts_with('/')
                || Path::new(&reference).is_absolute()
                || slashed.split('/').any(|p| p == "..");
            let kind = if outside {
                "Skipped asset outside the project"
            } else {
                "Missing asset"
            };
            errors.push(format!("{kind}: {reference}"));
            continue;
        };
        let asked = crate::pycompat::normpath(&reference.replace('\\', "/"));
        if !name.ends_with(&asked) && casefold(&name).ends_with(&casefold(&asked)) {
            other_case.insert(name.clone());
        }
        if !assets.insert(name.clone()) {
            continue;
        }
        // A sprite in a folder of its own: its other poses are beside it.
        if let Some((folder, _)) = name
            .rsplit_once('/')
            .filter(|(f, _)| f.starts_with("assets/sprites/"))
        {
            let beside = format!("{folder}/");
            pending.extend(
                sources
                    .sources
                    .keys()
                    .filter(|n| n.starts_with(&beside) && !assets.contains(*n))
                    .cloned(),
            );
        }
        pending.extend(
            texture_companions(&name)
                .into_iter()
                .filter(|c| sources.sources.contains_key(c)),
        );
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

    // What every Fio has stays out.
    for name in &named {
        engines.remove(&sources.resolve(name).unwrap_or_default());
    }
    let mut left_out: BTreeMap<String, u32> = BTreeMap::new();
    for name in assets
        .iter()
        .filter(|n| shipped::all().contains_key(n.as_str()) && !other_case.contains(*n))
    {
        if progress.cancel.load(Ordering::Relaxed) {
            return Err("Export cancelled".into());
        }
        if let Some(sum) = sources
            .read(name)
            .ok()
            .filter(|data| shipped::is(name, data))
            .and(shipped::all().get(name.as_str()))
        {
            left_out.insert(name.clone(), *sum);
        }
    }
    assets.retain(|n| !left_out.contains_key(n));
    // Told before the work, not after it.
    if let Some(name) = assets
        .iter()
        .find(|n| sources.size(n) > MAX_ASSET_ENTRY_BYTES)
    {
        return Err(too_big(name, sources.size(name)));
    }
    let data = game.map(|g| &g.data);
    let data_names: Vec<String> = data
        .iter()
        .flat_map(|d| d.names())
        .map(|n| format!("{DATA_PATH}{n}"))
        .collect();
    // One of those, by its name in the package.
    let data_file = |name: &str| Some((data?, name.strip_prefix(DATA_PATH)?.to_string()));
    let data_size = |name: &str| data_file(name).and_then(|(d, n)| d.size(&n));
    let sum = assets
        .iter()
        .map(|n| sources.size(n))
        .chain(data_names.iter().filter_map(|n| data_size(n)))
        .sum::<u64>()
        + code.map_or(0, |c| c.len() as u64);
    if sum > MAX_TOTAL_ASSET_BYTES {
        return Err(too_much(sum));
    }
    let mut out = Exported {
        maps: maps.len(),
        cutscenes: cutscenes.len(),
        assets: 0,
        shipped: left_out.len(),
        code: code.is_some(),
        data: 0,
        warnings: Vec::new(),
    };
    errors.extend(data.iter().flat_map(|d| d.warnings.iter().cloned()));
    left_out.retain(|n, _| !engines.contains(n));
    if !left_out.is_empty() {
        let list = left_out
            .into_iter()
            .map(|(n, sum)| (n, Value::Int(i64::from(sum))))
            .collect();
        manifest.insert(SHIPPED_KEY, Value::Object(list));
    }
    progress
        .of
        .store(assets.len() + data_names.len(), Ordering::Relaxed);
    let mut total = 0u64;
    let written = crate::fileio::checked_output(
        output,
        |file| {
            let fail = |e: &dyn std::fmt::Display| std::io::Error::other(e.to_string());
            let mut zf = ZipWriter::new(std::io::BufWriter::new(file));
            zf.comment = format!("fiopak {version}").into();
            let mut add = |zf: &mut ZipWriter<_>, name: &str, data: &[u8]| {
                total += data.len() as u64;
                zf.add(name, data, DEFLATED).map_err(|e| fail(&e))
            };
            add(
                &mut zf,
                "metadata.json",
                fio_json::dumps(&Value::Object(manifest.clone()), &indent2).as_bytes(),
            )?;
            if let Some(code) = code {
                add(&mut zf, fio_game::CODE_PATH, code)?;
            }
            for m in &maps {
                if let Some(p) = &m.paint {
                    add(
                        &mut zf,
                        &terrain_stamp::stamp_member(&m.archive_path),
                        terrain_stamp::stamp_file_text(p).as_bytes(),
                    )?;
                }
                match &m.source {
                    MapSource::Raw(b) => add(&mut zf, &m.archive_path, b)?,
                    MapSource::Json {
                        doc,
                        minified: true,
                    } => add(
                        &mut zf,
                        &m.archive_path,
                        fio_json::dumps_compact(doc).as_bytes(),
                    )?,
                    MapSource::Json {
                        doc,
                        minified: false,
                    } => add(
                        &mut zf,
                        &m.archive_path,
                        fio_json::dumps(doc, &indent2).as_bytes(),
                    )?,
                }
            }
            for (name, data) in cutscenes.iter().chain(&navigation).chain(&pictures) {
                add(&mut zf, name, data)?;
            }
            // A batch is read here in turn, inflated and deflated on all cores,
            // and written in order.
            let names: Vec<&String> = data_names.iter().chain(&assets).collect();
            let workers = std::thread::available_parallelism().map_or(2, |n| n.get());
            let mut rest = &names[..];
            while !rest.is_empty() {
                // Some for every core, but not a gigabyte in memory at once.
                let mut held = 0;
                let fits = rest.iter().take(workers * 4).take_while(|n| {
                    held += data_size(n).unwrap_or_else(|| sources.size(n));
                    held <= BATCH_BYTES
                });
                let (batch, after) = rest.split_at(fits.count().max(1));
                rest = after;
                if progress.cancel.load(Ordering::Relaxed) {
                    return Err(fail(&"Export cancelled"));
                }
                let raws: Vec<Result<Raw, String>> = batch
                    .iter()
                    .map(|n| match data_file(n) {
                        Some((d, file)) => d
                            .read(&file)
                            .map(|b| Raw::Bytes(b.to_vec()))
                            .ok_or_else(|| "it changed meanwhile".into()),
                        None => sources.raw(n),
                    })
                    .collect();
                let slots: Vec<std::sync::Mutex<Option<Result<Raw, String>>>> = raws
                    .into_iter()
                    .map(|r| std::sync::Mutex::new(Some(r)))
                    .collect();
                type Packed = Result<(Vec<u8>, u32, u64, u16), String>;
                let packed: Vec<std::sync::Mutex<Option<Packed>>> =
                    batch.iter().map(|_| std::sync::Mutex::new(None)).collect();
                let next = AtomicUsize::new(0);
                std::thread::scope(|s| {
                    for _ in 0..workers.min(batch.len()) {
                        s.spawn(|| loop {
                            let i = next.fetch_add(1, Ordering::Relaxed);
                            let Some(raw) = slots.get(i).and_then(|m| m.lock().ok()?.take()) else {
                                break;
                            };
                            let done = raw.and_then(Raw::finish).map(|mut data| {
                                if lower(splitext(batch[i]).1) == ".mtl"
                                    && !batch[i].starts_with(DATA_PATH)
                                {
                                    data = own_paths::material(&data).unwrap_or(data);
                                }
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
                                return Err(fail(&too_big(name, size)));
                            }
                            total += size;
                            *(if name.starts_with(DATA_PATH) {
                                &mut out.data
                            } else {
                                &mut out.assets
                            }) += 1;
                            zf.add_compressed(name, &payload, crc, size, method)
                                .map_err(|e| fail(&e))?;
                        }
                        Some(Err(e)) => errors.push(format!("Cannot read {name}: {e}")),
                        None => errors.push(format!("Cannot read {name}")),
                    }
                }
            }
            if total > MAX_TOTAL_ASSET_BYTES {
                return Err(fail(&too_much(total)));
            }
            zf.finish().map_err(|e| fail(&e))?;
            Ok(())
        },
        |file| {
            // Nothing its player could not open takes the old one's place.
            PackageSession::verify(file).map_err(|e| {
                std::io::Error::other(format!("The package written cannot be played: {e}"))
            })
        },
    );
    written.map_err(|e| e.to_string())?;
    out.warnings = errors;
    Ok(out)
}
