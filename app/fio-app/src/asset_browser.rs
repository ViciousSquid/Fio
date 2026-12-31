//! The Asset Browser's model, GPU- and UI-free: what each tab lists, in
//! what order and shape, its folder panel, the grid's packing and layout,
//! and the small rules around them.
//!
//! Python reference: `editor/asset_browser.py` (`AssetFolderModel`,
//! `AssetItem`, `pack_tiles`, `AssetGridView.relayout` / `visible_rows` /
//! `indexAt`, `AssetBrowserTab.load_directory`, `_files_under`,
//! `browser_order`, `never_listed`, `_hidden_sound`, `MapsBrowserTab`),
//! `editor/asset_thumbnails.py` (`spans`, `fit_box`), `editor/audio_list.py`
//! (`audio_length`, `format_length`), `editor/face_texture.py`
//! (`texture_name`), `engine/speaker_audio.py`, `engine/gameplay_sounds.py`.
//!
//! Paths are project-relative with forward slashes (`assets/textures/a.png`)
//! where Python joins absolute ones; [`crate::asset_index::AssetIndex`]
//! answers for loose files and `.fiopak` members alike.

use crate::asset_index::AssetIndex;
use std::collections::HashMap;

/// Thumbnail edge in pixels by name (right-click blank grid space).
pub const THUMBNAIL_SIZES: [(&str, i32); 3] = [("medium", 90), ("small", 72), ("smallest", 58)];
pub const DEFAULT_THUMBNAIL_SIZE: &str = "smallest";
/// The largest tile's thumbnail edge; smaller tiles scale it.
pub const THUMBNAIL_EDGE: u32 = 90;
/// A texture this many times wider than tall takes two slots across.
pub const WIDE: f64 = 1.5;
/// The gutter between tiles, across and down.
pub const TILE_SPACING: i32 = 4;
/// The name strip laid over a tile's foot.
pub const LABEL_HEIGHT: i32 = 14;
/// The play badge: this share of the tile's shorter side, at least the minimum.
pub const PREVIEW_SHARE: f64 = 0.42;
pub const PREVIEW_MIN: i32 = 20;
/// The grid's margin (`AssetGridView.MARGIN`).
pub const MARGIN: i32 = TILE_SPACING;
/// Pixmaps kept (`ThumbnailLoader.PIXMAP_LIMIT`): textures on the GPU here.
pub const PIXMAP_LIMIT: usize = 768;
/// A selected wet decal's frame (any other selected tile: orange).
pub const WET_DECAL_ACCENT: [u8; 3] = [0x4C, 0xAF, 0x50];
pub const FIO_ORANGE: [u8; 3] = [0xF0, 0x80, 0x00];
pub const FIO_GREEN: [u8; 3] = [0x2E, 0x7D, 0x32];

/// settings.ini keys.
pub const SECTION: &str = "AssetBrowser";
pub const THUMBNAIL_SIZE_KEY: &str = "thumbnail_size";
pub const WIREFRAME_KEY: &str = "WireframePreviews";
pub const HIDDEN_PACKS_KEY: &str = "hidden_packs";
pub const SIDE_BUTTON_KEY: &str = "asset_browser_toolbar_size";

/// The Textures tab's file types.
pub const TEXTURE_EXTENSIONS: [&str; 6] = [".png", ".jpg", ".jpeg", ".tga", ".bmp", ".gif"];
pub const MODEL_EXTENSIONS: [&str; 2] = [".obj", ".glb"];
/// `AUDIO_EXTENSIONS`.
pub const AUDIO_EXTENSIONS: [&str; 3] = [".wav", ".ogg", ".mp3"];
/// `SPEAKER_AUDIO_FOLDERS`.
pub const SPEAKER_AUDIO_FOLDERS: [&str; 2] = ["sounds", "music"];
/// The Textures tab's subfolders its home view leaves out.
pub const ROOT_HIDDEN_TEXTURES: [&str; 4] = ["decals", "effects", "cookies", "terrain"];
/// Folders whose images the browser never shows.
pub const NEVER_LISTED_FOLDERS: [&str; 1] = ["assets/textures/effects/"];
/// `tool_textures.HIDDEN`.
pub const HIDDEN_TOOL_TEXTURES: [&str; 2] = ["tools/gravity.jpg", "tools/trigger.jpg"];
/// The flags of a cable's Bunting (`cables::Flags`) and a festoon's glass: chosen in its form, and
/// nothing for a brush.
pub const BUNTING_TEXTURES: [&str; 4] = [
    "bunting_orange_green.png",
    "bunting_vintage.png",
    crate::cables::GLASS,
    crate::cables::COLOURS,
];
/// Models Fio puts there itself: a barrel's debris, and the stand that shows
/// a Player Start (and, by its preset, a team's flag).
pub const ENGINE_ONLY_MODELS: [&str; 2] = ["assets/models/barrel_shard.obj", "assets/models/menu_stand.obj"];
/// `gameplay_sounds()` (each `sound_key`): the sounds the engine plays by
/// itself, which the Audio tab leaves out.
pub const GAMEPLAY_SOUNDS: [&str; 21] = [
    "assets/sounds/collect.ogg",
    "assets/sounds/collect_weapon.ogg",
    "assets/sounds/death.mp3",
    "assets/sounds/door_slide.wav",
    "assets/sounds/door_swing_open.wav",
    "assets/sounds/enterwater.wav",
    "assets/sounds/exitwater.wav",
    "assets/sounds/explode.mp3",
    "assets/sounds/gui_beep.wav",
    "assets/sounds/hit.mp3",
    "assets/sounds/itemspawn.ogg",
    "assets/sounds/pain01.mp3",
    "assets/sounds/pain02.mp3",
    "assets/sounds/pain03.mp3",
    "assets/sounds/rpg.mp3",
    "assets/sounds/shoot.wav",
    "assets/sounds/shoot2.wav",
    "assets/sounds/shoot_flying.wav",
    "assets/sounds/spawn.mp3",
    "assets/sounds/waterwalk.wav",
    "assets/sounds/weaponswitch.mp3",
];

/// Python's `str.casefold` for the names Fio has (lower case, `ß` as `ss`).
pub use fio_format::asset_archive::casefold;

/// `os.path.splitext(name)[1].lower()`.
pub fn ext_of(name: &str) -> String {
    let base = name.rsplit('/').next().unwrap_or(name);
    let stem = base.trim_start_matches('.');
    match stem.rfind('.') {
        Some(i) => stem[i..].to_lowercase(),
        None => String::new(),
    }
}

pub fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

pub fn dirname(path: &str) -> &str {
    path.rfind('/').map_or("", |i| &path[..i])
}

fn join(folder: &str, rel: &str) -> String {
    if folder.is_empty() {
        rel.to_string()
    } else {
        format!("{}/{}", folder.trim_end_matches('/'), rel)
    }
}

/// `spans(width, height)`: (2, 1) for a wide texture, (1, 2) for a tall one.
pub fn spans(width: i64, height: i64) -> (u32, u32) {
    if width <= 0 || height <= 0 {
        return (1, 1);
    }
    let ratio = width as f64 / height as f64;
    if ratio >= WIDE {
        (2, 1)
    } else if ratio <= 1.0 / WIDE {
        (1, 2)
    } else {
        (1, 1)
    }
}

/// `fit_box(width, height, edge)`: `edge` per slot the image takes.
pub fn fit_box(width: i64, height: i64, edge: u32) -> (u32, u32) {
    let (a, d) = spans(width, height);
    (edge * a, edge * d)
}

/// `QSize.scaled(box, KeepAspectRatio)`: the largest size of `w:h` that
/// fits the box (Qt's rounding: the width from the height, truncated).
pub fn scaled_keep_aspect(w: u32, h: u32, bw: u32, bh: u32) -> (u32, u32) {
    if w == 0 || h == 0 {
        return (bw, bh);
    }
    // QSize::scaled: rw = bh * w / h; fits when rw <= bw.
    let rw = (bh as u64 * w as u64 / h as u64) as u32;
    if rw <= bw {
        (rw, bh)
    } else {
        (bw, (bw as u64 * h as u64 / w as u64) as u32)
    }
}

/// `AssetItem.tile_size`: a tile of two slots also covers the gutter.
pub fn tile_size(thumb: i32, span: (u32, u32)) -> (i32, i32) {
    let (a, d) = (span.0 as i32, span.1 as i32);
    (a * thumb + (a - 1) * TILE_SPACING, d * thumb + (d - 1) * TILE_SPACING)
}

/// `pack_tiles(spans, columns)`: each tile at the first free place it fits
/// from the first row with a free slot. Returns `(column, row)` per tile
/// and the rows used.
pub fn pack_tiles(spans: &[(u32, u32)], columns: usize) -> (Vec<(usize, usize)>, usize) {
    let columns = columns.max(1);
    let mut rows: Vec<Vec<bool>> = Vec::new();
    let mut first_open = 0usize;
    let mut start: HashMap<(usize, usize), usize> = HashMap::new();
    let mut places = Vec::with_capacity(spans.len());
    fn taken(rows: &mut Vec<Vec<bool>>, r: usize, columns: usize) {
        while r >= rows.len() {
            rows.push(vec![false; columns]);
        }
    }
    for &(across, down) in spans {
        let across = (across as usize).min(columns);
        let down = down as usize;
        let shape = (across, down);
        let mut r = first_open.max(*start.get(&shape).unwrap_or(&0));
        let placed = loop {
            taken(&mut rows, r + down.max(1) - 1, columns);
            let mut found = None;
            for c in 0..=(columns - across) {
                let free = (0..down.max(1)).all(|k| !rows[r + k][c..c + across].iter().any(|&t| t));
                if free {
                    found = Some((c, r));
                    break;
                }
            }
            match found {
                Some(p) => break p,
                None => r += 1,
            }
        };
        let (c, r) = placed;
        start.insert(shape, r);
        for k in 0..down {
            taken(&mut rows, r + k, columns);
            for t in &mut rows[r + k][c..c + across] {
                *t = true;
            }
        }
        places.push(placed);
        while first_open < rows.len() && rows[first_open].iter().all(|&t| t) {
            first_open += 1;
        }
    }
    (places, rows.len())
}

/// `browser_order(name)`: by name, blood decal images last; the owner wants
/// `astroturf` before everything (a Rust addition).
pub fn browser_order(name: &str) -> (u8, String) {
    let folded = casefold(name);
    let place = match folded.split('.').next() {
        Some("astroturf") => 0,
        _ if name.to_lowercase().starts_with("blood_") => 2,
        _ => 1,
    };
    (place, folded)
}

fn sort_browser(names: &mut [String]) {
    names.sort_by_cached_key(|n| browser_order(basename(n)));
}

/// `never_listed(path)`: an effect's animation, or a texture put there only
/// by its own control.
pub fn never_listed(rel: &str) -> bool {
    if !rel.starts_with("assets/") {
        return false;
    }
    let member = casefold(&rel.replace('\\', "/"));
    if NEVER_LISTED_FOLDERS.iter().any(|f| member.starts_with(f) || format!("{member}/") == *f) {
        return true;
    }
    HIDDEN_TOOL_TEXTURES.iter().chain(&BUNTING_TEXTURES).any(|n| member == casefold(&format!("assets/textures/{n}")))
}

/// `speaker_sound_path(value)`: `assets/<sounds|music>/...`, or None.
pub fn speaker_sound_path(value: &str) -> Option<String> {
    let raw = value.trim().replace('\\', "/");
    let b = raw.as_bytes();
    if raw.is_empty() || raw.starts_with('/') || (b.len() > 1 && b[1] == b':') {
        return None;
    }
    let mut parts: Vec<&str> = raw.split('/').filter(|p| !p.is_empty() && *p != ".").collect();
    if parts.is_empty() || parts.contains(&"..") {
        return None;
    }
    if parts.len() == 1 {
        parts.splice(0..0, ["assets", "sounds"]);
    } else if SPEAKER_AUDIO_FOLDERS.contains(&parts[0]) {
        parts.insert(0, "assets");
    }
    if parts.len() < 3 || parts[0] != "assets" || !SPEAKER_AUDIO_FOLDERS.contains(&parts[1]) {
        return None;
    }
    let last = parts[parts.len() - 1].to_lowercase();
    if !AUDIO_EXTENSIONS.iter().any(|e| last.ends_with(e)) {
        return None;
    }
    Some(parts.join("/"))
}

/// `is_gameplay_sound(name)`.
pub fn is_gameplay_sound(name: &str) -> bool {
    speaker_sound_path(name).is_some_and(|p| GAMEPLAY_SOUNDS.contains(&casefold(&p).as_str()))
}

/// `_hidden_sound(path)`.
pub fn hidden_sound(rel: &str) -> bool {
    rel.starts_with("assets/") && is_gameplay_sound(rel)
}

/// `texture_name(path)`: the name a face stores for a texture file.
pub fn texture_name(path: &str) -> String {
    let text = path.replace('\\', "/");
    let marker = "assets/textures/";
    let lowered = text.to_lowercase();
    if let Some(at) = lowered.rfind(&format!("/{marker}")) {
        return text[at + 1 + marker.len()..].to_string();
    }
    if lowered.starts_with(marker) {
        return text[marker.len()..].to_string();
    }
    basename(&text).to_string()
}

/// `is_wet_decal(path)`.
pub fn is_wet_decal(rel: &str) -> bool {
    if basename(dirname(rel)).to_lowercase() != "decals" {
        return false;
    }
    let base = casefold(basename(rel));
    base.contains("wet") || base.contains("puddle")
}

/// `is_preset_only_model(path)`: the Oil Barrel's variants, the engine's
/// debris.
pub fn is_preset_only_model(rel: &str) -> bool {
    let key = match rel.rfind("assets/models/") {
        Some(i) => &rel[i..],
        None => rel,
    };
    // (With them their pictures: the property editor puts them on.)
    key.starts_with("assets/models/Oil_Drum") || ENGINE_ONLY_MODELS.contains(&key)
}

/// A model tile's border colour by file type: GLB orange, OBJ green.
pub fn model_border_colour(rel: &str) -> Option<[u8; 3]> {
    match ext_of(rel).as_str() {
        ".glb" => Some(FIO_ORANGE),
        ".obj" => Some(FIO_GREEN),
        _ => None,
    }
}

/// `model_border_width(thumb_size)`: 2 px at Medium.
pub fn model_border_width(thumb: i32) -> i32 {
    ((thumb as f64 / 45.0).round_ties_even() as i32).max(1)
}

/// `preview_button_rect(cell)`: `(x, y, side)`.
pub fn preview_button_rect(x: i32, y: i32, w: i32, h: i32) -> (i32, i32, i32) {
    let side = PREVIEW_MIN.max((w.min(h) as f64 * PREVIEW_SHARE) as i32);
    // QRect.center(): (left + right) / 2 with right = left + w - 1.
    let cx = x + (w - 1) / 2;
    let cy = y + (h - 1) / 2;
    (cx - side / 2 + 1, cy - side / 2 + 1, side)
}

// -- items -----------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Image,
    Model,
    Audio,
}

/// One asset in a tab (`AssetItem`).
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub name: String,
    pub path: String,
    pub kind: Kind,
    /// Grid slots (across, down), from the image's header.
    pub span: (u32, u32),
    /// An animated GIF; None until known.
    pub animated: Option<bool>,
    /// The `.fiopak` it is in; None for a loose file ([`mark_packs`]).
    pub pack: Option<String>,
}

/// Say of each asset which pack it is in (Rust only, owner).
pub fn mark_packs(index: &AssetIndex, items: &mut [Item]) {
    for it in items {
        it.pack = index.archive_name(&it.path).map(str::to_string);
    }
}

impl Item {
    pub fn new(name: String, path: String, kind: Kind) -> Item {
        let gif = kind == Kind::Image && path.to_lowercase().ends_with(".gif");
        Item { name, path, kind, span: (1, 1), animated: if gif { None } else { Some(false) }, pack: None }
    }

    pub fn is_gif(&self) -> bool {
        self.kind == Kind::Image && self.path.to_lowercase().ends_with(".gif")
    }
}

/// Which tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TabKind {
    Textures,
    Models,
    Maps,
    Audio,
}

impl TabKind {
    pub const ALL: [TabKind; 4] = [TabKind::Textures, TabKind::Models, TabKind::Maps, TabKind::Audio];

    pub fn label(self) -> &'static str {
        match self {
            TabKind::Textures => "Textures",
            TabKind::Models => "Models",
            TabKind::Maps => "Maps",
            TabKind::Audio => "Audio",
        }
    }

    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            TabKind::Textures => &TEXTURE_EXTENSIONS,
            TabKind::Models => &MODEL_EXTENSIONS,
            TabKind::Audio => &AUDIO_EXTENSIONS,
            TabKind::Maps => &[],
        }
    }

    pub fn item_kind(self) -> Kind {
        match self {
            TabKind::Models => Kind::Model,
            TabKind::Audio => Kind::Audio,
            _ => Kind::Image,
        }
    }
}

/// What Python's settings leave out of the home views.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Filters {
    /// `[AssetBrowser] HideFiopakTextures` (default on).
    pub hide_pack_textures: bool,
    /// `[AssetBrowser] HideFiopakModels` (default on).
    pub hide_pack_models: bool,
}

impl Default for Filters {
    fn default() -> Self {
        Filters { hide_pack_textures: true, hide_pack_models: true }
    }
}

impl Filters {
    /// Every pack's files too: as Fio lists them. Which packs are left out is
    /// for the tree's checkboxes ([`without_packs`]).
    pub const ALL: Filters = Filters { hide_pack_textures: false, hide_pack_models: false };
}

/// The packs unticked in the folder panel, by file name (Rust only, owner).
pub type HiddenPacks = std::collections::BTreeSet<String>;

/// The pack that is never hidden (owner): Clip, NoDraw and the like, which
/// every map needs.
pub fn always_shown(pack: &str) -> bool {
    pack.eq_ignore_ascii_case("editor_tools.fiopak")
}

/// Unticked until the user ticks or unticks any (owner).
pub const HIDDEN_AT_FIRST: &str = "theme_1970s.fiopak";

/// `[AssetBrowser] hidden_packs`: file names with `|` between, which no
/// Windows file's name has. Empty: the user hides none.
pub fn hidden_packs(text: &str) -> HiddenPacks {
    let list = crate::settings::get_ini(text, SECTION, HIDDEN_PACKS_KEY).unwrap_or(HIDDEN_AT_FIRST.into());
    list.split('|').map(str::trim).filter(|n| !n.is_empty() && !always_shown(n)).map(str::to_string).collect()
}

/// "Show only this": every other pack that can be is unticked. Loose files are in none.
pub fn only_pack(index: &AssetIndex, pack: &str) -> HiddenPacks {
    index.user_packs().into_iter().filter(|p| p != pack && !always_shown(p)).collect()
}

/// Leave out what is in an unticked pack. `pack`: the one whose files are
/// listed, if they are one pack's.
pub fn without_packs(items: &mut Vec<Item>, pack: Option<&str>, hidden: &HiddenPacks) {
    match pack {
        Some(p) if hidden.contains(p) => items.clear(),
        Some(_) => {}
        None => items.retain(|i| i.pack.as_ref().is_none_or(|p| !hidden.contains(p))),
    }
}

fn has_ext(name: &str, exts: &[&str]) -> bool {
    exts.contains(&ext_of(name).as_str())
}

/// The loose names in a folder (`os.listdir`).
fn loose_listdir(index: &AssetIndex, folder: &str) -> Vec<String> {
    std::fs::read_dir(fio_format::user_files::in_project(index.root(), folder))
        .map(|rd| rd.flatten().filter(|e| fio_format::user_files::listed(folder, e)).filter_map(|e| e.file_name().to_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

/// `_files_under(folder, extensions, loose)`: a folder's own files first,
/// then each subfolder's, in browser order.
pub fn files_under(index: &AssetIndex, folder: &str, exts: &[&str], loose: bool) -> Vec<String> {
    let mut names = if loose {
        let mut n = loose_listdir(index, folder);
        n.sort();
        n
    } else {
        index.list_dir(folder)
    };
    names.sort_by_cached_key(|n| browser_order(n));
    let (mut files, mut folders) = (Vec::new(), Vec::new());
    for name in names {
        let full = join(folder, &name);
        let dir = if loose { fio_format::user_files::in_project(index.root(), &full).is_dir() } else { index.is_dir(&full) };
        if dir {
            folders.push(name);
        } else if has_ext(&name, exts) {
            files.push(name);
        }
    }
    let mut found = files;
    for name in folders {
        found.extend(files_under(index, &join(folder, &name), exts, loose).into_iter().map(|r| format!("{name}/{r}")));
    }
    found
}

/// `_pack_files(pack, folder, recursive)`: the files under `folder` that
/// archive `pack` holds, relative to it.
pub fn pack_files(index: &AssetIndex, pack: &str, folder: &str, recursive: bool) -> Vec<String> {
    let prefix = format!("{}/", folder.trim_end_matches('/'));
    index
        .pack_assets(&prefix)
        .into_iter()
        .find(|(n, _)| n == pack)
        .map(|(_, held)| held.into_iter().map(|a| a[prefix.len()..].to_string()).filter(|n| recursive || !n.contains('/')).collect())
        .unwrap_or_default()
}

/// One tab's place (`AssetBrowserTab` state the listing reads).
#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    pub tab: TabKind,
    /// The tab's root folder (`assets/textures`, `assets/models`,
    /// `assets/sounds` or `assets/music`).
    pub root: String,
    pub root_hidden: Vec<String>,
}

impl Spec {
    pub fn new(tab: TabKind) -> Spec {
        let root = match tab {
            TabKind::Textures => "assets/textures",
            TabKind::Models => "assets/models",
            TabKind::Audio => "assets/sounds",
            TabKind::Maps => "maps",
        };
        let root_hidden = if tab == TabKind::Textures { ROOT_HIDDEN_TEXTURES.iter().map(|s| s.to_string()).collect() } else { Vec::new() };
        Spec { tab, root: root.into(), root_hidden }
    }

    /// The Audio tab's Sounds / Music root.
    pub fn audio(mode: &str) -> Spec {
        Spec { tab: TabKind::Audio, root: format!("assets/{mode}"), root_hidden: Vec::new() }
    }

    /// `_active_audio_archive`: the authoritative `<mode>.fiopak`, if any.
    pub fn audio_archive(&self, index: &AssetIndex) -> Option<String> {
        if self.tab != TabKind::Audio {
            return None;
        }
        let mode = basename(&self.root);
        let rel = format!("assets/{mode}.fiopak");
        fio_format::user_files::in_project(index.root(), &rel).is_file().then_some(rel)
    }
}

/// Every sound a Speaker can play: loose under `assets/sounds` and
/// `assets/music`, in their archives and in the user packs.
pub fn speaker_sounds(root: &std::path::Path) -> Vec<String> {
    let index = AssetIndex::scan(root);
    let exts: Vec<&str> = AUDIO_EXTENSIONS.iter().map(|e| e.trim_start_matches('.')).collect();
    let mut out = std::collections::BTreeSet::new();
    for mode in SPEAKER_AUDIO_FOLDERS {
        let spec = Spec::audio(mode);
        out.extend(crate::forms::asset_files(root, &spec.root, &exts));
        if let Some(archive) = spec.audio_archive(&index) {
            out.extend(archive_audio(&index, &archive, mode));
        }
        out.extend(index.pack_assets(&format!("{}/", spec.root)).into_iter().flat_map(|(_, held)| held));
    }
    out.retain(|p| speaker_sound_path(p).as_deref() == Some(p.as_str()));
    out.into_iter().collect()
}

/// `list_speaker_audio(root, folder)` over an authoritative archive: its
/// audio members under `assets/<folder>`, and the user packs'.
fn archive_audio(index: &AssetIndex, archive: &str, folder: &str) -> Vec<String> {
    let prefix = format!("assets/{folder}/");
    let valid = |m: &str| {
        !m.is_empty()
            && !m.contains('\\')
            && !m.starts_with('/')
            && !m.split('/').any(|p| matches!(p, "" | "." | ".."))
            && m.starts_with(&prefix)
            && AUDIO_EXTENSIONS.iter().any(|e| m.to_lowercase().ends_with(e))
    };
    let mut found: Vec<String> = Vec::new();
    if let Ok(bytes) = std::fs::File::open(fio_format::user_files::in_project(index.root(), archive)) {
        let zip = fio_format::zip::ZipArchive::new(std::io::BufReader::new(bytes)).ok();
        if let Some(zip) = zip.and_then(|mut z| fio_format::asset_archive::readable(&mut z).ok().map(|_| z)) {
            let set: std::collections::BTreeSet<String> = zip.entries().iter().filter(|e| !e.name.ends_with('/')).map(|e| e.name.clone()).filter(|m| valid(m)).collect();
            found.extend(set);
        }
    }
    found.sort_by_cached_key(|m| casefold(m));
    found
}

/// `load_directory(path, pack, loose)`: the assets a tab shows for a
/// folder, a pack's entry (`pack`), or a plain folder row (`loose`).
/// Returns the items and whether the folder panel is usable (the Audio
/// tab over an authoritative archive with no packs disables it).
pub fn list(index: &AssetIndex, spec: &Spec, folder: &str, pack: Option<&str>, loose: bool, filters: Filters) -> Vec<Item> {
    let kind = spec.tab.item_kind();
    let exts = spec.tab.extensions();
    let archive = if pack.is_none() { spec.audio_archive(index) } else { None };
    if let Some(archive) = archive {
        let mode = basename(&spec.root).to_string();
        let prefix = format!("assets/{mode}/");
        let mut members = archive_audio(index, &archive, &mode);
        let mut seen: std::collections::HashSet<String> = members.iter().map(|m| casefold(m)).collect();
        for (_, held) in index.pack_assets(&prefix) {
            for name in held {
                let audio = AUDIO_EXTENSIONS.iter().any(|e| name.to_lowercase().ends_with(e));
                if !seen.contains(&casefold(&name)) && audio && speaker_sound_path(&name).as_deref() == Some(name.as_str()) {
                    seen.insert(casefold(&name));
                    members.push(name);
                }
            }
        }
        members.sort_by_cached_key(|m| casefold(m));
        return members
            .into_iter()
            .filter(|m| !is_gameplay_sound(m))
            .map(|m| Item::new(m[prefix.len()..].to_string(), m, Kind::Audio))
            .collect();
    }
    if !index.is_dir(folder) {
        return Vec::new();
    }
    let at_root = folder.trim_end_matches('/') == spec.root.trim_end_matches('/');
    if spec.tab == TabKind::Audio {
        let rels = match pack {
            None => files_under(index, folder, exts, loose),
            Some(p) => pack_files(index, p, folder, true),
        };
        return rels
            .into_iter()
            .map(|r| (join(folder, &r), r))
            .filter(|(full, r)| has_ext(r, exts) && !hidden_sound(full))
            .map(|(full, r)| Item::new(r, full, Kind::Audio))
            .collect();
    }
    let mut rels: Vec<String> = if let Some(p) = pack {
        let mut r = pack_files(index, p, folder, at_root);
        sort_browser(&mut r);
        r
    } else if at_root && !loose {
        files_under(index, folder, exts, false)
    } else if loose {
        let mut r: Vec<String> = loose_listdir(index, folder).into_iter().filter(|n| fio_format::user_files::in_project(index.root(), format!("{folder}/{n}")).is_file()).collect();
        r.sort();
        sort_browser(&mut r);
        r
    } else {
        let mut r = index.list_dir(folder);
        sort_browser(&mut r);
        r
    };
    if at_root && !loose && !spec.root_hidden.is_empty() {
        let hidden: Vec<String> = spec.root_hidden.iter().map(|h| casefold(h)).collect();
        rels.retain(|r| match r.split_once('/') {
            Some((first, _)) => !hidden.contains(&casefold(first)),
            None => true,
        });
    }
    let hide_packs = at_root
        && !loose
        && pack.is_none()
        && match spec.tab {
            TabKind::Models => filters.hide_pack_models,
            _ => filters.hide_pack_textures,
        };
    if hide_packs {
        rels.retain(|r| index.archive_name(&join(folder, r)).is_none());
    }
    rels.into_iter()
        .filter(|r| has_ext(r, exts))
        .map(|r| (join(folder, &r), r))
        .filter(|(full, _)| !never_listed(full) && !is_preset_only_model(full))
        .map(|(full, r)| Item::new(basename(&r).to_string(), full, kind))
        .collect()
}

// -- the folder panel --------------------------------------------------------

/// One row of the folder panel (`AssetFolderModel`).
#[derive(Clone, Debug, PartialEq)]
pub struct FolderNode {
    pub name: String,
    pub path: String,
    /// The pack whose files alone it shows (a pack entry, or a folder under one).
    pub pack: Option<String>,
    /// How many files a pack entry holds (its tooltip).
    pub held: usize,
    pub children: Vec<FolderNode>,
}

fn scan_folders(index: &AssetIndex, folder: &str, out: &mut Vec<String>) {
    let mut names = loose_listdir(index, folder);
    names.sort();
    for name in names {
        let path = join(folder, &name);
        if fio_format::user_files::in_project(index.root(), &path).is_dir() && !never_listed(&path) {
            out.push(path.clone());
            scan_folders(index, &path, out);
        }
    }
}

/// `_packs()`: each archive holding this tab's files under the root.
pub fn packs(index: &AssetIndex, root: &str, exts: &[&str]) -> Vec<(String, Vec<String>)> {
    let prefix = format!("{}/", root.trim_end_matches('/'));
    index
        .pack_assets(&prefix)
        .into_iter()
        .filter_map(|(name, assets)| {
            let held: Vec<String> = assets.into_iter().filter(|a| has_ext(a, exts) && !never_listed(a)).map(|a| a[prefix.len()..].to_string()).collect();
            (!held.is_empty()).then_some((name, held))
        })
        .collect()
}

/// The nodes whose folder is directly in `parent` (`rels` relative to
/// `root`, parents listed before their children), in list order.
fn nest(root: &str, rels: &[String], parent: &str, pack: Option<&str>) -> Vec<FolderNode> {
    rels.iter()
        .filter(|r| dirname(r) == parent)
        .map(|r| FolderNode {
            name: basename(r).into(),
            path: join(root, r),
            pack: pack.map(str::to_string),
            held: 0,
            children: nest(root, rels, r, pack),
        })
        .collect()
}

/// The folder panel of a tab rooted at `root`: its loose subfolders
/// (nested), then one entry a pack with its folders under it. Without
/// `folders_shown` (Audio over an authoritative archive) only the packs.
pub fn folder_tree(index: &AssetIndex, root: &str, exts: &[&str], folders_shown: bool) -> Vec<FolderNode> {
    let root = root.trim_end_matches('/');
    let mut out: Vec<FolderNode> = Vec::new();
    if folders_shown {
        let mut folders = Vec::new();
        scan_folders(index, root, &mut folders);
        let rels: Vec<String> = folders.iter().map(|f| f[root.len() + 1..].to_string()).collect();
        out = nest(root, &rels, "", None);
    }
    for (name, held) in packs(index, root, exts) {
        let stem = name.rsplit_once('.').map_or(name.as_str(), |(s, _)| s).to_string();
        let mut dirs: Vec<String> = held
            .iter()
            .flat_map(|rel| {
                let parts: Vec<&str> = rel.split('/').collect();
                (1..parts.len()).map(move |d| parts[..d].join("/"))
            })
            .collect();
        dirs.sort();
        dirs.dedup();
        let children = nest(root, &dirs, "", Some(&name));
        out.push(FolderNode { name: stem, path: root.into(), pack: Some(name.clone()), held: held.len(), children });
    }
    out
}

// -- maps -----------------------------------------------------------------

/// `MapsBrowserTab.refresh_list`, Maps: the `.json` files, sorted, with
/// `_SHOWCASE.json` first.
pub fn maps_list(folder: &std::path::Path) -> Vec<String> {
    let mut files: Vec<String> = std::fs::read_dir(folder)
        .map(|rd| rd.flatten().filter_map(|e| e.file_name().to_str().map(str::to_string)).filter(|f| f.to_lowercase().ends_with(".json")).collect())
        .unwrap_or_default();
    files.extend(fio_format::pack_maps::in_folder(folder));
    files.sort();
    if let Some(i) = files.iter().position(|f| f == "_SHOWCASE.json") {
        let s = files.remove(i);
        files.insert(0, s);
    }
    files
}

/// Packages: the `.fiopak` files of the packages folder, sorted.
pub fn packages_list(folder: &std::path::Path) -> Vec<String> {
    let mut files: Vec<String> = std::fs::read_dir(folder)
        .map(|rd| rd.flatten().filter_map(|e| e.file_name().to_str().map(str::to_string)).filter(|f| f.to_lowercase().ends_with(".fiopak")).collect())
        .unwrap_or_default();
    files.sort();
    files
}

/// The maps, or packages, of `folders`, one folder's after another's; a
/// folder named twice counts once.
pub fn files_in(folders: &[std::path::PathBuf], packages: bool) -> Vec<std::path::PathBuf> {
    let list = if packages { packages_list } else { maps_list };
    let mut out: Vec<std::path::PathBuf> = Vec::new();
    for (i, folder) in folders.iter().enumerate() {
        if !folders[..i].contains(folder) {
            out.extend(list(folder).into_iter().map(|n| folder.join(n)));
        }
    }
    out
}

// -- the grid -------------------------------------------------------------

/// A tile's place in the grid's content (pixels).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TileRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl TileRect {
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

/// `AssetGridView`'s layout: every tile placed once, then only the bands
/// in view are looked at.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Grid {
    pub columns: usize,
    pub rects: Vec<TileRect>,
    /// Slot row -> the rows (items) starting in it.
    pub bands: HashMap<usize, Vec<usize>>,
    pub content_height: i32,
    pub thumb: i32,
}

impl Grid {
    /// The slot (tile and gutter).
    pub fn slot(thumb: i32) -> (i32, i32) {
        let (w, h) = tile_size(thumb, (1, 1));
        (w + TILE_SPACING, h + TILE_SPACING)
    }

    /// `columns` for a viewport `width` wide.
    pub fn columns_for(thumb: i32, width: i32) -> usize {
        ((width - 2 * MARGIN + TILE_SPACING) / Grid::slot(thumb).0).max(1) as usize
    }

    /// `relayout`.
    pub fn layout(spans: &[(u32, u32)], thumb: i32, width: i32) -> Grid {
        let (slot_w, slot_h) = Grid::slot(thumb);
        let columns = Grid::columns_for(thumb, width);
        let (places, rows) = pack_tiles(spans, columns);
        let mut rects = Vec::with_capacity(spans.len());
        let mut bands: HashMap<usize, Vec<usize>> = HashMap::new();
        for (i, (&span, &(c, r))) in spans.iter().zip(&places).enumerate() {
            let span = ((span.0 as usize).min(columns) as u32, span.1);
            let (w, h) = tile_size(thumb, span);
            rects.push(TileRect { x: MARGIN + c as i32 * slot_w, y: MARGIN + r as i32 * slot_h, w, h });
            bands.entry(r).or_default().push(i);
        }
        Grid { columns, rects, bands, content_height: 2 * MARGIN + rows as i32 * slot_h, thumb }
    }

    /// `visible_rows`: the items whose tiles lie (partly) in `top..top+height`.
    pub fn visible_rows(&self, top: i32, height: i32) -> Vec<usize> {
        let bottom = top + height;
        let slot_h = Grid::slot(self.thumb).1;
        let first = ((top - MARGIN).div_euclid(slot_h) - 1).max(0) as usize;
        let last = (bottom - MARGIN).div_euclid(slot_h);
        let mut rows = Vec::new();
        if last < 0 {
            return rows;
        }
        for band in first..=last as usize {
            for &row in self.bands.get(&band).map(Vec::as_slice).unwrap_or(&[]) {
                let r = self.rects[row];
                // QRect.bottom() is y + h - 1.
                if r.y + r.h - 1 >= top && r.y <= bottom {
                    rows.push(row);
                }
            }
        }
        rows
    }

    /// `indexAt` (content coordinates).
    pub fn index_at(&self, x: i32, y: i32) -> Option<usize> {
        let slot_h = Grid::slot(self.thumb).1;
        let band = (y - MARGIN).div_euclid(slot_h);
        for b in [band, band - 1] {
            if b < 0 {
                continue;
            }
            for &row in self.bands.get(&(b as usize)).map(Vec::as_slice).unwrap_or(&[]) {
                if self.rects[row].contains(x, y) {
                    return Some(row);
                }
            }
        }
        None
    }
}

// -- audio lengths -------------------------------------------------------------

fn u16le(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(d.get(at..at + 2)?.try_into().ok()?))
}
fn u32le(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?))
}
fn u32be(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(d.get(at..at + 4)?.try_into().ok()?))
}

/// `wave.open(...).getnframes() / getframerate()`.
fn wav_length(d: &[u8]) -> Option<f64> {
    if d.get(0..4)? != b"RIFF" || d.get(8..12)? != b"WAVE" {
        return None;
    }
    let mut at = 12usize;
    let mut fmt: Option<(u16, u32, u16)> = None;
    while at + 8 <= d.len() {
        let id = &d[at..at + 4];
        let size = u32le(d, at + 4)? as usize;
        let body = at + 8;
        if id == b"fmt " {
            let tag = u16le(d, body)?;
            let channels = u16le(d, body + 2)?;
            let rate = u32le(d, body + 4)?;
            let bits = u16le(d, body + 14)?;
            let pcm = match tag {
                1 => true,
                // WAVE_FORMAT_EXTENSIBLE with the PCM sub-format.
                0xFFFE => d.get(body + 24..body + 26).is_some_and(|g| g == [1, 0]),
                _ => false,
            };
            if !pcm || channels == 0 || bits == 0 {
                return None;
            }
            fmt = Some((channels, rate, bits.div_ceil(8)));
        } else if id == b"data" {
            let (channels, rate, width) = fmt?;
            let frames = size / (channels as usize * width as usize);
            return (rate != 0).then(|| frames as f64 / rate as f64);
        }
        at = body + size + (size & 1);
    }
    None
}

/// Vorbis or Opus: the last page's granule position over the rate.
fn ogg_length(d: &[u8]) -> Option<f64> {
    let head = &d[..d.len().min(4096)];
    let find = |hay: &[u8], needle: &[u8]| hay.windows(needle.len()).position(|w| w == needle);
    let (rate, skip) = if let Some(v) = find(head, b"\x01vorbis") {
        (u32le(head, v + 12)? as f64, 0i64)
    } else if let Some(o) = find(head, b"OpusHead") {
        (48000.0, u16le(head, o + 10)? as i64)
    } else {
        return None;
    };
    let tail = &d[d.len().saturating_sub(65536)..];
    let last = tail.windows(4).rposition(|w| w == b"OggS")?;
    if last + 14 > tail.len() || rate == 0.0 {
        return None;
    }
    let granule = i64::from_le_bytes(tail[last + 6..last + 14].try_into().ok()?);
    (granule >= 0).then(|| (granule - skip).max(0) as f64 / rate)
}

const MP3_RATES_V1: [u32; 3] = [44100, 48000, 32000];
const MP3_RATES_V2: [u32; 3] = [22050, 24000, 16000];
const MP3_RATES_V25: [u32; 3] = [11025, 12000, 8000];

fn mp3_bitrate(mpeg1: bool, layer: u32, i: usize) -> u32 {
    const T: [[u32; 15]; 6] = [
        [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320],
        [0, 32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384],
        [0, 32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448],
        [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
        [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
        [0, 32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256],
    ];
    let row = if mpeg1 { 3 - layer } else { 6 - layer };
    T[row as usize][i]
}

/// From the Xing/Info or VBRI frame count, else the bit rate (CBR).
fn mp3_length(d: &[u8]) -> Option<f64> {
    let mut start = 0usize;
    if d.len() >= 10 && &d[..3] == b"ID3" {
        let s = &d[6..10];
        start = 10 + (((s[0] as usize) << 21) | ((s[1] as usize) << 14) | ((s[2] as usize) << 7) | s[3] as usize);
    }
    let end = (d.len() as i64 - 4).min(start as i64 + 65536);
    let mut pos = start as i64;
    let mut found = None;
    while pos < end {
        let p = pos as usize;
        // Python reads data[pos + 1] (an IndexError, caught, past the end).
        if d[p] == 0xFF && (*d.get(p + 1)? & 0xE0) == 0xE0 {
            let h = u32be(d, p)?;
            let version = (h >> 19) & 3;
            let layer = 4 - ((h >> 17) & 3);
            let bi = ((h >> 12) & 15) as usize;
            let ri = ((h >> 10) & 3) as usize;
            if version != 1 && layer != 4 && bi > 0 && bi < 15 && ri < 3 {
                found = Some((p, h, version, layer, bi, ri));
                break;
            }
        }
        pos += 1;
    }
    let (p, h, version, layer, bi, ri) = found?;
    let mpeg1 = version == 3;
    let rate = match version {
        3 => MP3_RATES_V1[ri],
        2 => MP3_RATES_V2[ri],
        _ => MP3_RATES_V25[ri],
    } as f64;
    let kbps = mp3_bitrate(mpeg1, layer, bi) as f64;
    let samples = if layer == 1 { 384.0 } else if layer == 2 || mpeg1 { 1152.0 } else { 576.0 };
    let mono = (h >> 6) & 3 == 3;
    let side = if mpeg1 { if mono { 17 } else { 32 } } else if mono { 9 } else { 17 };
    let xing = p + 4 + side;
    let mut frames = None;
    if matches!(d.get(xing..xing + 4), Some(b"Xing") | Some(b"Info")) {
        let flags = u32be(d, xing + 4)?;
        if flags & 1 != 0 {
            frames = Some(u32be(d, xing + 8)?);
        }
    } else if d.get(p + 36..p + 40) == Some(b"VBRI") {
        frames = Some(u32be(d, p + 50)?);
    }
    if let Some(f) = frames.filter(|&f| f != 0) {
        return Some(f as f64 * samples / rate);
    }
    (kbps != 0.0).then(|| (d.len() - p) as f64 * 8.0 / (kbps * 1000.0))
}

/// `audio_length(path, data)`: seconds, or None when the file does not say.
pub fn audio_length(path: &str, data: &[u8]) -> Option<f64> {
    if data.is_empty() {
        return None;
    }
    match ext_of(path).as_str() {
        ".wav" => wav_length(data),
        ".ogg" => ogg_length(data),
        ".mp3" => mp3_length(data),
        _ => None,
    }
}

/// Python's `round` (half to even) on an f64, as an integer.
fn py_round(x: f64) -> i64 {
    x.round_ties_even() as i64
}

/// `format_length(seconds)`: `0.4s` under a second, else `m:ss`.
pub fn format_length(seconds: Option<f64>) -> String {
    let Some(s) = seconds else { return String::new() };
    if s < 1.0 {
        return format!("{:.1}s", s);
    }
    let total = py_round(s);
    format!("{}:{:02}", total.div_euclid(60), total.rem_euclid(60))
}

/// The Audio tab's Path column: the file from its sounds or music folder
/// (`sounds/ui/click.wav`).
pub fn audio_shown_path(rel: &str, name: &str) -> String {
    rel.strip_prefix("assets/").map(str::to_string).unwrap_or_else(|| name.to_string())
}

/// `texture_info(path, animated)`: `"PNG 512x512"`.
pub fn texture_info(path: &str, size: Option<(u32, u32)>, animated: bool) -> String {
    let ext = ext_of(path).trim_start_matches('.').to_uppercase();
    let kind = match ext.as_str() {
        "JPEG" => "JPG".to_string(),
        "" => "Image".to_string(),
        e => e.to_string(),
    };
    let text = match size {
        Some((w, h)) if w > 0 && h > 0 => format!("{kind} {w}x{h}"),
        _ => kind,
    };
    if animated {
        format!("{text}, animated")
    } else {
        text
    }
}

// -- what the browser does to the map ----------------------------------------
//
// Pure: each returns the new record (or entity) for one undo step
// (`Command::SetBrushRecord`, `Command::AddEntities`, `Command::Together`).

use fio_json::{Map, Value};

/// `apply_texture_to_specific_face`: `rec` with `texture` (a file path) on
/// face `key`, then `settle_clip_brushes` (a brush now clip or nodraw on
/// every face drops the kinds such a brush cannot have) and what that says.
/// None when the face no longer exists.
pub fn with_texture(rec: &Map, key: &str, texture_path: &str) -> Option<(Map, Option<String>)> {
    let mut out = rec.clone();
    let edit = fio_geometry::faces::MaterialEdit::default().texture(texture_name(texture_path));
    if !fio_geometry::faces::set_face_material(&mut out, key, &edit) {
        return None;
    }
    let said = fio_editor::face_texture::settle_clip(&mut out);
    Some((out, said))
}

/// `brush_colour(brush)`: its tint if one was set, else its colour (0-1).
pub fn brush_colour(rec: &Map) -> [f64; 3] {
    crate::forms::brush_colour(rec)
}

/// `set_brush_colour(brush, rgb)`: `colour` set, a console `tint` removed;
/// Err with the toast when the brush may have no colour (a trigger ...).
pub fn coloured(rec: &Map, rgb: [f64; 3]) -> Result<Map, &'static str> {
    if let Some(why) = fio_geometry::kinds::refusal(rec, fio_geometry::kinds::Kind::Colour) {
        return Err(why);
    }
    let mut out = rec.clone();
    out.insert("colour", Value::Array(rgb.iter().map(|&c| Value::Float(c)).collect()));
    out.remove("tint");
    Ok(out)
}

/// The OBJ's largest extent across its vertices (`add_model_to_scene`'s
/// small-model check), None when it does not load.
pub fn obj_extent(index: &AssetIndex, rel: &str) -> Option<f64> {
    let text = String::from_utf8(index.bytes(rel)?).ok()?;
    let d = crate::model_obj::parse_obj(&text)?;
    if d.vertices.is_empty() {
        return None;
    }
    let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for v in &d.vertices {
        for a in 0..3 {
            lo[a] = lo[a].min(v[a] as f32);
            hi[a] = hi[a].max(v[a] as f32);
        }
    }
    Some((0..3).map(|a| (hi[a] - lo[a]) as f64).fold(f64::NEG_INFINITY, f64::max))
}

/// `TILE_SIZE`.
pub const TILE_SIZE: f64 = 50.0;

/// `add_model_to_scene(path, [0, 0, 0], [1, 1, 1], pos)`: `Prop.for_model`
/// (solid scenery, the model's own settings without physics) named after
/// the file, a small OBJ scaled up to be seen. `simplified`:
/// settings.ini `[Settings] simplified_collision`.
pub fn model_entity(index: &AssetIndex, rel: &str, pos: [f64; 3], simplified: bool) -> fio_editor::NewEntity {
    let mut ctor = Map::new();
    ctor.insert("render_mode", Value::Str("model".into()));
    ctor.insert("collision_shape", Value::Str(if simplified { "simple" } else { "mesh" }.into()));
    ctor.insert("no_collision", Value::Bool(false));
    ctor.insert("physics_enabled", Value::Bool(false));
    ctor.insert("gravity", Value::Bool(false));
    for (k, v) in fio_entities::prop::model_settings(rel).unwrap_or_default() {
        ctor.insert(k, v);
    }
    for k in fio_entities::prop::PHYSICS_ONLY_FLAGS {
        ctor.remove(k);
    }
    let ints = |v: [i64; 3]| Value::Array(v.iter().map(|&c| Value::Int(c)).collect());
    ctor.insert("rotation", ints([0, 0, 0]));
    ctor.insert("model_path", Value::Str(rel.replace('\\', "/")));
    let mut scale = ints([1, 1, 1]);
    if ext_of(rel) == ".obj" {
        if let Some(extent) = obj_extent(index, rel) {
            if extent > 0.0 && extent < TILE_SIZE * 0.2 {
                let fit = (TILE_SIZE * 0.5 / extent).min(25.0);
                scale = Value::Array(vec![Value::Float(fit); 3]);
            }
        }
    }
    let mut props = Map::new();
    props.insert("scale", scale);
    let name = basename(rel);
    let stem = match name.rfind('.') {
        Some(i) if i > 0 => &name[..i],
        _ => name,
    };
    props.insert("name", Value::Str(stem.to_string()));
    fio_editor::NewEntity {
        class: "Prop".into(),
        pos: Value::Array(pos.iter().map(|&c| Value::Float(c)).collect()),
        ctor: Some(ctor),
        props,
    }
}

/// settings.ini `[Settings] simplified_collision` (on unless False).
pub fn simplified_collision(ini: &str) -> bool {
    crate::settings::get_ini(ini, "Settings", "simplified_collision").and_then(|v| crate::settings::parse_bool(&v)).unwrap_or(true)
}

/// A Speaker's `sound_file` for an Audio tab asset (`give_to_speakers`):
/// the path as Speakers store it.
pub fn speaker_value(rel: &str) -> Option<String> {
    speaker_sound_path(rel)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_rules() {
        assert_eq!(model_border_width(90), 2);
        assert_eq!(model_border_width(58), 1);
        assert_eq!(model_border_width(72), 2);
        assert_eq!(tile_size(58, (2, 1)), (120, 58));
        assert_eq!(ext_of("a/b.tar.GZ"), ".gz");
        assert_eq!(ext_of(".hidden"), "");
        assert!(is_wet_decal("assets/textures/decals/Wet_floor.png"));
        assert!(!is_wet_decal("assets/textures/wet.png"));
        assert!(is_preset_only_model("assets/models/Oil_Drum_Grey.obj"));
        assert!(is_preset_only_model("assets/models/Oil_Drum_White_Texture.webp"));
        assert!(is_preset_only_model("assets/models/barrel_shard.obj"));
        assert!(is_preset_only_model(fio_entities::prop::STAND_MODEL_PATH));
        assert!(!is_preset_only_model("assets/models/ball.obj"));
        assert_eq!(scaled_keep_aspect(512, 256, 180, 90), (180, 90));
        assert_eq!(scaled_keep_aspect(300, 200, 90, 90), (90, 60));
        let g = Grid::layout(&[(1, 1), (2, 1), (1, 2), (1, 1)], 58, 200);
        assert_eq!(g.columns, 3);
        assert_eq!(g.index_at(5, 5), Some(0));
        assert_eq!(g.index_at(3, 3), None);
        assert_eq!(g.visible_rows(0, 10), vec![0, 1]);
    }

    #[test]
    fn astroturf_is_the_first_texture_and_blood_the_last() {
        let mut names = ["brick.png", "blood_1.png", "Astroturf.png", "astro.png", "astroturfed.png"]
            .map(String::from);
        sort_browser(&mut names);
        let sorted = ["Astroturf.png", "astro.png", "astroturfed.png", "brick.png", "blood_1.png"];
        assert_eq!(names, sorted);
    }

    #[test]
    fn the_maps_tab_lists_the_projects_and_the_users_packages() {
        let dir = std::env::temp_dir().join(format!("fio-maps-tab-{}", std::process::id()));
        let (a, b) = (dir.join("app/packages"), dir.join("user/packages"));
        for (d, f) in [(&a, "one.fiopak"), (&b, "Two.FIOPAK"), (&b, "note.txt"), (&b, "map.json")] {
            std::fs::create_dir_all(d).unwrap();
            std::fs::write(d.join(f), "").unwrap();
        }
        assert_eq!(files_in(&[a.clone(), b.clone(), a.clone()], true), [a.join("one.fiopak"), b.join("Two.FIOPAK")]);
        assert_eq!(files_in(&[a, b.clone()], false), [b.join("map.json")]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
