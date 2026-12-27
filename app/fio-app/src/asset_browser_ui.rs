//! The Asset Browser dock (`editor/asset_browser.py`'s `AssetBrowser`,
//! `AssetBrowserTab`, `MapsBrowserTab`, `editor/audio_list.py`), drawn from
//! the GPU-free model in `fio_app::asset_browser`:
//!
//! * tabs Textures, Models, Maps, Audio; under them the action bar: the
//!   folder panel's toggle, and per tab FACE / FIT / Inspector / Tint /
//!   DECAL (Textures), "+" (Models), Sounds | Music and Give to Speaker
//!   (Audio);
//! * the folder panel (collapsed by default): home, the loose folders, one
//!   entry a `.fiopak` pack with its folders;
//! * the grid: Metro tiles, wide and tall textures over two slots, the name
//!   over the foot, model tiles framed by type; only the tiles in view ask
//!   for thumbnails (`fio_app::asset_loader`, off the UI thread), and the
//!   layout is made again only when the folder, the width or a size
//!   changes;
//! * the Audio tab's list (path, length, play), the Maps tab's list.
//!
//! What it does to the map goes through `Command`s, one undo step each:
//! a texture on a face (Face Mode's click, a face picked by a middle click
//! then a texture clicked, or a tile dropped on a face), Fit, the brush
//! colour (Tint), a model added ("+", a double click, or dropped on a view),
//! a Speaker's sound. Dragging tiles onto the views is the native editor's
//! own (Python has no drag and drop here).

use super::*;
use egui::{Align2, FontId, TextureHandle, TextureOptions};
use fio_app::asset_browser::{self as ab, FolderNode, Grid, Item, Kind, Spec, TabKind};
use fio_app::asset_index::AssetIndex;
use fio_app::asset_loader::{Key, Loader, Made, What};
use fio_app::docks::DockId;
use std::collections::HashMap;
use std::sync::Arc;

/// The tab bar's height.
/// The folder panel's width (`splitter.setSizes([180, ...])`).
/// The folder panel: as wide as its longest shown name, between these.
const TREE_W: (f32, f32) = (96.0, 180.0);
const TREE_ROW_H: f32 = 22.0;
const LIST_ROW_H: f32 = 24.0;
/// The Maps tab's button above its list.
const SWITCH_H: f32 = 28.0;
/// The memory kept for thumbnails (`asset_thumbnails` 100 MB LRU).
const THUMB_BYTES: usize = 100 << 20;

fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}
const TILE_BG: Color32 = Color32::from_rgb(0x33, 0x33, 0x33);
const GRID_BG: Color32 = Color32::from_rgb(0x2b, 0x2b, 0x2b);
const BAR_LINE: Color32 = Color32::from_rgb(0x44, 0x44, 0x44);
const TREE_BG: Color32 = Color32::from_rgb(0x25, 0x25, 0x25);
const ROW_SEL: Color32 = Color32::from_rgb(0x44, 0x44, 0x44);
const ROW_HOVER: Color32 = Color32::from_rgb(0x33, 0x33, 0x33);
const ORANGE: Color32 = Color32::from_rgb(0xF0, 0x80, 0x00);

/// A thumbnail on the GPU.
struct Thumb {
    /// None: it could not be made.
    tex: Option<TextureHandle>,
    bytes: usize,
    used: u64,
}

/// An animated GIF playing on its tile.
struct Preview {
    frames: Vec<(TextureHandle, f64)>,
    start: std::time::Instant,
    total: f64,
}

/// One asset tab's place and listing (`AssetBrowserTab`).
struct Tab {
    spec: Spec,
    folder: String,
    pack: Option<String>,
    loose: bool,
    items: Vec<Item>,
    sizes: HashMap<String, (u32, u32)>,
    /// The item rows by path (results find their items).
    rows: HashMap<String, Vec<usize>>,
    grid: Grid,
    /// What the grid was laid out for: width, thumbnail, spans' version.
    grid_key: (i32, i32, u64),
    spans_version: u64,
    generation: u64,
    selected: Option<usize>,
    tree: Option<Vec<FolderNode>>,
    open: std::collections::HashSet<String>,
    stale: bool,
    scroll_top: bool,
}

impl Tab {
    fn new(spec: Spec) -> Tab {
        Tab {
            folder: spec.root.clone(),
            spec,
            pack: None,
            loose: false,
            items: Vec::new(),
            sizes: HashMap::new(),
            rows: HashMap::new(),
            grid: Grid::default(),
            grid_key: (0, 0, u64::MAX),
            spans_version: 0,
            generation: 0,
            selected: None,
            tree: None,
            open: Default::default(),
            stale: true,
            scroll_top: false,
        }
    }

    fn selected_item(&self) -> Option<&Item> {
        self.selected.and_then(|i| self.items.get(i))
    }
}

/// A tile being dragged out of the grid.
#[derive(Clone, Debug)]
pub(crate) struct Drag {
    pub kind: Kind,
    pub path: String,
    pub name: String,
}

/// The Asset Browser's state.
pub(crate) struct Browser {
    /// The shown tab (`TabKind::ALL` index).
    pub tab: usize,
    pub thumb_name: &'static str,
    index: Option<Arc<AssetIndex>>,
    loader: Option<Loader>,
    /// Textures, Models, Audio.
    tabs: Vec<Tab>,
    thumbs: HashMap<Key, Thumb>,
    thumb_bytes: usize,
    clock: u64,
    previews: HashMap<String, Preview>,
    /// Face Mode (the FACE button, F): a click in the 3D view textures the
    /// face under it.
    pub face_mode: bool,
    /// The face a middle click picked: the next texture clicked goes on it.
    pub texture_pick: Option<(fio_world::Handle, String)>,
    /// The face under the cursor in Face Mode (outlined).
    pub hover_face: Option<(fio_world::Handle, String)>,
    before_decals: Option<(String, Option<String>, bool)>,
    tree_open: bool,
    /// The toolbar strip's scroll and its buttons' whole length.
    strip_scroll: f32,
    strip_len: f32,
    wireframe: bool,
    /// The packs unticked in the folder panel: nothing here shows theirs.
    hidden: ab::HiddenPacks,
    /// The Tint button's picker, open on this brush with this colour.
    tint: Option<(fio_world::Handle, [u8; 3])>,
    pub(crate) maps_packages: bool,
    /// The files, each with the pack it is in.
    maps: Option<Vec<(std::path::PathBuf, Option<String>)>>,
    map_selected: Option<usize>,
    audio_mode: &'static str,
    lengths: HashMap<String, Option<f64>>,
    lengths_rx: Option<std::sync::mpsc::Receiver<Vec<(String, Option<f64>)>>>,
    focused: bool,
    pub drag: Option<Drag>,
    /// The 3D view's rect last frame (drops onto it).
    pub view3d_rect: Rect,
    /// Thumbnails uploaded (Debug Tables).
    pub uploaded: u64,
}

impl Default for Browser {
    fn default() -> Self {
        Browser {
            tab: 0,
            thumb_name: ab::DEFAULT_THUMBNAIL_SIZE,
            index: None,
            loader: None,
            tabs: vec![
                Tab::new(Spec::new(TabKind::Textures)),
                Tab::new(Spec::new(TabKind::Models)),
                Tab::new(Spec::audio("sounds")),
            ],
            thumbs: HashMap::new(),
            thumb_bytes: 0,
            clock: 0,
            previews: HashMap::new(),
            face_mode: false,
            texture_pick: None,
            hover_face: None,
            before_decals: None,
            tree_open: false,
            strip_scroll: 0.0,
            strip_len: 0.0,
            wireframe: false,
            hidden: Default::default(),
            tint: None,
            maps_packages: false,
            maps: None,
            map_selected: None,
            audio_mode: "sounds",
            lengths: HashMap::new(),
            lengths_rx: None,
            focused: true,
            drag: None,
            view3d_rect: Rect::NOTHING,
            uploaded: 0,
        }
    }
}

/// The asset tab (into `Browser::tabs`) a UI tab shows.
fn asset_tab(tab: usize) -> Option<usize> {
    match tab {
        0 => Some(0),
        1 => Some(1),
        3 => Some(2),
        _ => None,
    }
}

impl Browser {
    /// They were another renderer's: made again as they are next shown.
    pub(crate) fn forget_pictures(&mut self) {
        self.thumbs.clear();
        self.thumb_bytes = 0;
        self.previews.clear();
    }

    pub fn thumb(&self) -> i32 {
        ab::THUMBNAIL_SIZES
            .iter()
            .find(|(n, _)| *n == self.thumb_name)
            .map_or(58, |(_, s)| *s)
    }

    /// Read `[AssetBrowser]` from settings.ini's text.
    pub fn load_ini(&mut self, text: &str) {
        use fio_app::settings::{get_ini, parse_bool};
        if let Some(v) = get_ini(text, ab::SECTION, ab::THUMBNAIL_SIZE_KEY) {
            if let Some((n, _)) = ab::THUMBNAIL_SIZES
                .iter()
                .find(|(n, _)| *n == v.trim().to_lowercase())
            {
                self.thumb_name = n;
            }
        }
        self.wireframe = get_ini(text, ab::SECTION, ab::WIREFRAME_KEY)
            .and_then(|v| parse_bool(&v))
            .unwrap_or(false);
        self.hidden = ab::hidden_packs(text);
    }

    /// Packs ticked or unticked in the folder panel: every tab shows or
    /// leaves out what is in them, now and next time.
    fn choose_packs(&mut self, act: PackAct, settings: &Settings) {
        match act {
            PackAct::Toggle(pack) => {
                if !self.hidden.remove(&pack) {
                    self.hidden.insert(pack);
                }
            }
            PackAct::Only(pack) => self.hidden = ab::only_pack(&self.index(), &pack),
            PackAct::All => self.hidden.clear(),
        }
        for tab in &mut self.tabs {
            tab.stale = true;
        }
        self.maps = None;
        let list: Vec<&str> = self.hidden.iter().map(String::as_str).collect();
        if let Err(e) = settings.save_key(ab::SECTION, ab::HIDDEN_PACKS_KEY, &list.join("|")) {
            eprintln!("fio-app: hidden packs not saved: {e}");
        }
    }

    /// Show the Textures tab.
    pub fn show_textures(&mut self) {
        self.tab = 0;
    }

    /// The selected texture's path, when the Textures tab is shown with one
    /// selected (`get_selected_filepath`).
    pub fn selected_texture(&self) -> Option<String> {
        (self.tab == 0)
            .then(|| self.tabs[0].selected_item().map(|i| i.path.clone()))
            .flatten()
    }

    fn ensure(&mut self, root: &std::path::Path, ctx: &egui::Context) {
        if self.index.is_some() {
            return;
        }
        let index = Arc::new(AssetIndex::scan(root));
        let loader = Loader::new(index.clone(), fio_app::asset_thumbs::cache_dir());
        let c = ctx.clone();
        loader.set_waker(Arc::new(move || c.request_repaint()));
        self.index = Some(index);
        self.loader = Some(loader);
    }

    /// The browser's index, made now if it has not been shown yet.
    pub(crate) fn shared_index(
        &mut self,
        root: &std::path::Path,
        ctx: &egui::Context,
    ) -> Arc<AssetIndex> {
        self.ensure(root, ctx);
        self.index()
    }

    /// A map or a package was written: the Maps tab lists them again.
    pub(crate) fn maps_changed(&mut self) {
        self.maps = None;
    }

    /// The archives serving assets changed: look again.
    pub(crate) fn archives_changed(&mut self, ctx: &egui::Context, root: &std::path::Path) {
        if self.index.take().is_some() {
            self.ensure(root, ctx);
            for t in 0..self.tabs.len() {
                self.reload(t);
            }
        }
    }

    /// The project's assets as they are now, for a check outside the browser.
    pub(crate) fn fresh_index(&self, root: &std::path::Path) -> Arc<AssetIndex> {
        match &self.index {
            Some(i) if i.root() == root && !i.stale() => i.clone(),
            _ => Arc::new(AssetIndex::scan(root)),
        }
    }

    /// The browser's index, if it has one yet.
    pub(crate) fn index_if_shown(&self) -> Option<Arc<AssetIndex>> {
        self.index.clone()
    }

    fn index(&self) -> Arc<AssetIndex> {
        self.index.clone().expect("the browser's index")
    }

    /// [`Browser::load`], or once the dock has been shown and has its index.
    fn show(&mut self, t: usize, folder: String, pack: Option<String>, loose: bool) {
        if self.index.is_some() {
            return self.load(t, folder, pack, loose);
        }
        let tab = &mut self.tabs[t];
        (tab.folder, tab.pack, tab.loose, tab.stale) = (folder, pack, loose, true);
    }

    /// `load_directory(folder, pack, loose)` on asset tab `t`.
    fn load(&mut self, t: usize, folder: String, pack: Option<String>, loose: bool) {
        let index = self.index();
        let tab = &mut self.tabs[t];
        tab.folder = folder;
        tab.pack = pack;
        tab.loose = loose;
        tab.items = ab::list(
            &index,
            &tab.spec,
            &tab.folder,
            tab.pack.as_deref(),
            tab.loose,
            ab::Filters::ALL,
        );
        ab::mark_packs(&index, &mut tab.items);
        ab::without_packs(&mut tab.items, tab.pack.as_deref(), &self.hidden);
        tab.rows.clear();
        for (i, it) in tab.items.iter().enumerate() {
            tab.rows.entry(it.path.clone()).or_default().push(i);
        }
        tab.selected = None;
        tab.generation += 1;
        tab.spans_version += 1;
        tab.stale = false;
        tab.scroll_top = true;
        // Spans from sizes already read; the rest from the headers.
        let mut unread = Vec::new();
        for it in &mut tab.items {
            if it.kind != Kind::Image {
                continue;
            }
            match tab.sizes.get(&it.path) {
                Some(&(w, h)) => it.span = ab::spans(w as i64, h as i64),
                None => unread.push(it.path.clone()),
            }
        }
        let generation = tab.generation;
        for p in self.previews.keys().cloned().collect::<Vec<_>>() {
            self.previews.remove(&p);
        }
        if let Some(l) = self.loader.as_mut() {
            l.cancel();
            l.read_sizes(generation * 4 + t as u64, unread);
        }
        if t == 2 {
            self.read_lengths();
        }
    }

    fn reload(&mut self, t: usize) {
        let (f, p, l) = (
            self.tabs[t].folder.clone(),
            self.tabs[t].pack.clone(),
            self.tabs[t].loose,
        );
        self.load(t, f, p, l);
    }

    fn go_home(&mut self, t: usize) {
        let root = self.tabs[t].spec.root.clone();
        self.load(t, root, None, false);
        self.tabs[t].open.clear();
    }

    /// The Audio tab's lengths, read on a worker thread.
    fn read_lengths(&mut self) {
        let index = self.index();
        let paths: Vec<String> = self.tabs[2]
            .items
            .iter()
            .map(|i| i.path.clone())
            .filter(|p| !self.lengths.contains_key(p))
            .collect();
        if paths.is_empty() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let out = fio_par::background(|| {
                fio_par::map_owned(paths, 4, |p| {
                    let len = index.bytes(&p).and_then(|b| ab::audio_length(&p, &b));
                    (p, len)
                })
            });
            let _ = tx.send(out);
        });
        self.lengths_rx = Some(rx);
    }

    fn set_audio_mode(&mut self, mode: &'static str) {
        self.audio_mode = mode;
        self.tabs[2] = Tab::new(Spec::audio(mode));
        self.go_home(2);
    }

    /// Results from the loader: thumbnails uploaded, sizes applied.
    fn poll(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.lengths_rx {
            if let Ok(v) = rx.try_recv() {
                self.lengths.extend(v);
                self.lengths_rx = None;
            }
        }
        let Some(loader) = self.loader.as_mut() else {
            return;
        };
        for (key, made) in loader.drain() {
            match (key, made) {
                (Some(key), Made::Picture { pic, animated }) => {
                    if key.what == What::Image && key.path.to_lowercase().ends_with(".gif") {
                        for tab in &mut self.tabs {
                            for &r in tab.rows.get(&key.path).map(Vec::as_slice).unwrap_or(&[]) {
                                tab.items[r].animated = Some(animated);
                            }
                        }
                    }
                    let (tex, bytes) = match pic {
                        Some(p) => {
                            let img = egui::ColorImage::from_rgba_unmultiplied(
                                [p.w as usize, p.h as usize],
                                &p.rgba,
                            );
                            self.uploaded += 1;
                            (
                                Some(ctx.load_texture(
                                    format!("asset:{}", key.path),
                                    img,
                                    TextureOptions::LINEAR,
                                )),
                                p.bytes(),
                            )
                        }
                        None => (None, 0),
                    };
                    self.thumb_bytes += bytes;
                    if let Some(old) = self.thumbs.insert(
                        key,
                        Thumb {
                            tex,
                            bytes,
                            used: self.clock,
                        },
                    ) {
                        self.thumb_bytes -= old.bytes;
                    }
                }
                (Some(key), Made::Frames(frames)) => {
                    if frames.is_empty() {
                        continue;
                    }
                    let total = frames.iter().map(|f| f.1).sum();
                    let frames = frames
                        .into_iter()
                        .enumerate()
                        .map(|(i, (p, s))| {
                            let img = egui::ColorImage::from_rgba_unmultiplied(
                                [p.w as usize, p.h as usize],
                                &p.rgba,
                            );
                            (
                                ctx.load_texture(
                                    format!("asset-frame:{}:{i}", key.path),
                                    img,
                                    TextureOptions::LINEAR,
                                ),
                                s,
                            )
                        })
                        .collect();
                    self.previews.insert(
                        key.path,
                        Preview {
                            frames,
                            start: std::time::Instant::now(),
                            total,
                        },
                    );
                }
                (None, Made::Sizes(g, sizes)) => {
                    let t = (g % 4) as usize;
                    let Some(tab) = self.tabs.get_mut(t) else {
                        continue;
                    };
                    for (path, size) in &sizes {
                        tab.sizes.insert(path.clone(), *size);
                    }
                    if g / 4 != tab.generation {
                        continue;
                    }
                    for (path, (w, h)) in sizes {
                        for &r in tab.rows.get(&path).map(Vec::as_slice).unwrap_or(&[]) {
                            tab.items[r].span = ab::spans(w as i64, h as i64);
                        }
                    }
                    tab.spans_version += 1;
                }
                _ => {}
            }
        }
        // The LRU: what was drawn least recently goes first.
        if self.thumbs.len() > ab::PIXMAP_LIMIT || self.thumb_bytes > THUMB_BYTES {
            let mut by_age: Vec<(u64, Key)> = self
                .thumbs
                .iter()
                .map(|(k, t)| (t.used, k.clone()))
                .collect();
            by_age.sort_by_key(|(u, _)| *u);
            for (_, k) in by_age {
                if self.thumbs.len() <= ab::PIXMAP_LIMIT * 3 / 4
                    && self.thumb_bytes <= THUMB_BYTES * 3 / 4
                {
                    break;
                }
                if let Some(t) = self.thumbs.remove(&k) {
                    self.thumb_bytes -= t.bytes;
                }
            }
        }
    }

    /// The key of an item's thumbnail.
    fn key(&self, it: &Item) -> Option<Key> {
        let what = match it.kind {
            Kind::Image => What::Image,
            Kind::Model => What::Model {
                wireframe: self.wireframe,
            },
            Kind::Audio => return None,
        };
        Some(Key {
            path: it.path.clone(),
            what,
        })
    }

    fn set_thumb(&mut self, name: &'static str, settings: &fio_app::settings::Settings) {
        self.thumb_name = name;
        for t in &mut self.tabs {
            t.spans_version += 1;
        }
        self.previews.clear();
        if let Err(e) = settings.save_key(ab::SECTION, ab::THUMBNAIL_SIZE_KEY, name) {
            eprintln!("fio-app: thumbnail size not saved: {e}");
        }
    }

    /// The window came back into focus: the folders shown are listed again,
    /// and thumbnails made again as they are drawn (a file edited outside).
    fn refocused(&mut self) {
        if self.index.as_ref().is_some_and(|i| i.stale()) {
            let root = self.index.as_ref().unwrap().root().to_path_buf();
            let index = Arc::new(AssetIndex::scan(&root));
            if let Some(l) = &self.loader {
                l.set_index(index.clone());
            }
            self.index = Some(index);
            for t in &mut self.tabs {
                t.tree = None;
            }
        }
        for t in &mut self.tabs {
            t.stale = true;
        }
        self.thumbs.clear();
        self.thumb_bytes = 0;
        self.maps = None;
    }
}

impl App {
    /// The Asset Browser dock's body.
    pub(super) fn asset_browser_dock(&mut self, ui: &mut egui::Ui, body: Rect) {
        let ctx = ui.ctx().clone();
        let root = self.root.clone();
        let b = &mut self.ui.assets;
        b.ensure(&root, &ctx);
        b.clock += 1;
        let focused = ctx.input(|i| i.focused);
        if focused && !b.focused {
            b.refocused();
        }
        b.focused = focused;
        b.poll(&ctx);
        if let Some(t) = asset_tab(b.tab) {
            if b.tabs[t].stale {
                b.reload(t);
            }
        }
        let painter = ui.painter_at(body);
        painter.rect_filled(body, 0.0, crate::qt::p().window);
        // Tabs.
        let tabs = Rect::from_min_size(
            body.min + vec2(6.0, 5.0),
            vec2(body.width() - 12.0, crate::qt::tab_height(ui)),
        );
        self.asset_tabs(ui, tabs);
        // The toolbar: a narrow vertical strip down the right, drawn like
        // the Properties dock's side tabs (owner's choice; Python: a 50 px
        // bar above the grid).
        // One column; it scrolls (mouse wheel) when the dock is too short.
        let sw = crate::qt::vertical_strip_width(ui);
        let below = tabs.max.y + 6.0;
        let (strip, rest) = if strip_on_right() {
            let strip = Rect::from_min_max(
                pos2(body.max.x - 6.0 - sw, below),
                pos2(body.max.x - 6.0, body.max.y - 4.0),
            );
            (
                strip,
                Rect::from_min_max(pos2(body.min.x, below), pos2(strip.min.x - 6.0, body.max.y)),
            )
        } else {
            let strip = Rect::from_min_max(
                pos2(body.min.x + 6.0, below),
                pos2(body.min.x + 6.0 + sw, body.max.y - 4.0),
            );
            (
                strip,
                Rect::from_min_max(pos2(strip.max.x + 6.0, below), body.max),
            )
        };
        self.action_strip(ui, strip);
        match self.ui.assets.tab {
            // (Nothing is in the strip here.)
            2 => self.maps_tab(ui, rest.union(strip.intersect(body))),
            t => {
                let at = asset_tab(t).unwrap();
                let mut grid = rest;
                if self.ui.assets.tree_open {
                    let w = self.folder_panel_width(ui, at);
                    let tree = Rect::from_min_max(
                        rest.min,
                        pos2((rest.min.x + w).min(rest.max.x), rest.max.y),
                    );
                    self.folder_panel(ui, at, tree);
                    grid.min.x = tree.max.x + 2.0;
                }
                if at == 2 {
                    self.audio_list(ui, grid);
                } else {
                    self.asset_grid(ui, at, grid);
                }
            }
        }
        self.drag_tile(&ctx);
    }

    fn asset_tabs(&mut self, ui: &mut egui::Ui, r: Rect) {
        let q = crate::qt::p();
        let painter = ui.painter_at(r.expand(4.0));
        // The folder panel's toggle (a hamburger), fixed left of the first
        // tab on every tab (the Maps tab has no folders: off there).
        let hb = Rect::from_min_size(r.min, vec2(r.height(), r.height()));
        let t = self.ui.assets.tab;
        let open = self.ui.assets.tree_open;
        let (resp, col) = crate::qt::vertical_button(
            ui,
            hb,
            ui.scope_id().with("asset-tree"),
            "",
            open && t != 2,
            t != 2,
            "Toggle Folder Panel",
        );
        if resp.clicked() {
            self.ui.assets.tree_open = !open;
        }
        let hs = hb.width() * 0.28;
        for dy in [-hs * 0.7, 0.0, hs * 0.7] {
            painter.line_segment(
                [hb.center() + vec2(-hs, dy), hb.center() + vec2(hs, dy)],
                Stroke::new(1.5, col),
            );
        }
        let x0 = hb.max.x + 6.0;
        let w = ((r.max.x - x0 - 18.0) / 4.0).min(112.0);
        for (i, t) in TabKind::ALL.iter().enumerate() {
            let tr = Rect::from_min_size(
                pos2(x0 + (w + 6.0) * i as f32, r.min.y),
                vec2(w, r.height()),
            );
            let resp = ui.interact(tr, ui.scope_id().with(("asset-tab", i)), Sense::click());
            if resp.clicked() && self.ui.assets.tab != i {
                // A sound preview stops when its tab is left.
                self.audio.view.stop_preview();
                self.ui.assets.tab = i;
                if i == 2 {
                    self.ui.assets.maps = None;
                    self.ui.status = "Double-click to open map or package".into();
                }
            }
            let sel = self.ui.assets.tab == i;
            let fill = if sel {
                q.accent
            } else if resp.hovered() {
                q.field_hover
            } else {
                q.field
            };
            painter.rect_filled(tr, 0.0, fill);
            let f = if sel {
                crate::qt::bold(ui)
            } else {
                crate::qt::font(ui)
            };
            painter.text(
                tr.center(),
                Align2::CENTER_CENTER,
                t.label(),
                f,
                if sel { Color32::WHITE } else { q.dim },
            );
        }
    }

    /// The toolbar strip, top to bottom: the folder panel's toggle, then
    /// the tab's own buttons (Textures: Texture Lock, FACE, FIT, Tint, DECAL;
    /// Models: add; Audio: Sounds / Music, Give to Speaker).
    /// Returns the width it takes.
    fn action_strip(&mut self, ui: &mut egui::Ui, strip: Rect) {
        let id = ui.scope_id().with("asset-bar");
        let w = strip.width();
        // Clipped to the strip, scrolled by the wheel over it (no bar).
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(strip));
        child.set_clip_rect(strip.intersect(ui.clip_rect()));
        let ui = &mut child;
        {
            let b = &mut self.ui.assets;
            if ui.rect_contains_pointer(strip) {
                b.strip_scroll -= ui.input(|i| i.smooth_scroll_delta.y);
            }
            b.strip_scroll = b
                .strip_scroll
                .clamp(0.0, (b.strip_len - strip.height()).max(0.0));
        }
        let top = strip.min.y - self.ui.assets.strip_scroll;
        let mut y = top;
        let mut next = |ui: &egui::Ui, text: &str, gap: f32| {
            let h = crate::qt::vertical_button_height(ui, text);
            let r = Rect::from_min_size(pos2(strip.min.x, y), vec2(w, h));
            y += h + gap;
            r
        };
        let s = w * 0.3;
        let t = self.ui.assets.tab;
        let sel = asset_tab(t).and_then(|a| self.ui.assets.tabs[a].selected_item().cloned());
        let playing = self.playing();
        match t {
            0 => {
                // Texture Lock first (owner's order), then FACE and FIT:
                // square icons, their names in the tooltips.
                let r = next(ui, "", 3.0);
                let locked = self.ui.settings.prefs.texture_lock;
                let (resp, _) = crate::qt::vertical_button(
                    ui,
                    r,
                    id.with("lock"),
                    "",
                    locked,
                    !playing,
                    LOCK_TIP,
                );
                if resp.clicked() {
                    self.ui.status = match self.ui.settings.save_texture_lock(!locked) {
                        Ok(()) => format!("Texture Lock: {}", if locked { "OFF" } else { "ON" }),
                        Err(e) => format!("Texture Lock not saved: {e}"),
                    };
                }
                padlock(ui.painter(), r.center(), w * 0.3, locked);
                let on = self.ui.assets.face_mode;
                let r = next(ui, "", 3.0);
                if icon_button(
                    ui,
                    r,
                    id.with("face"),
                    None,
                    on,
                    !playing,
                    FACE_TIP,
                    face_icon,
                )
                .clicked()
                {
                    self.toggle_face_mode(!on);
                }
                let r = next(ui, "", 3.0);
                if icon_button(
                    ui,
                    r,
                    id.with("fit"),
                    None,
                    false,
                    !playing,
                    FIT_TIP,
                    fit_icon,
                )
                .clicked()
                {
                    self.fit_textures();
                }
                let r = next(ui, "", 3.0);
                let b = crate::qt::vertical_button(
                    ui,
                    r,
                    id.with("tint"),
                    "",
                    false,
                    !playing,
                    "Tint the selected brush",
                )
                .0;
                self.tint_button(&b);
                tint_icon(ui.painter(), r.center(), w * 0.32);
                let d = self.ui.decal.active;
                let r = next(ui, "", 3.0);
                if crate::qt::vertical_button(ui, r, id.with("decal"), "", d, !playing, DECAL_TIP)
                    .0
                    .clicked()
                {
                    self.set_decal_tool(!d);
                }
                decal_icon(ui.painter(), r.center(), w * 0.3);
            }
            1 => {
                let enabled = sel.is_some() && !playing;
                let r = next(ui, "", 3.0);
                let (resp, col) =
                    crate::qt::vertical_button(ui, r, id.with("add"), "", false, enabled, ADD_TIP);
                if resp.clicked() {
                    if let Some(it) = sel {
                        self.add_model(&it.path, None);
                    }
                }
                let c = r.center();
                ui.painter()
                    .line_segment([c - vec2(s, 0.0), c + vec2(s, 0.0)], Stroke::new(2.0, col));
                ui.painter()
                    .line_segment([c - vec2(0.0, s), c + vec2(0.0, s)], Stroke::new(2.0, col));
            }
            // Maps: its button is above the list ([`App::maps_tab`]).
            2 => {}
            _ => {
                // Audio: Python's "Showing: Sounds" link, as a toggle.
                let music = self.ui.assets.audio_mode == "music";
                let label = if music { "Music" } else { "Sounds" };
                let r = next(ui, label, 3.0);
                let tip = if music {
                    "Showing music: click for sounds"
                } else {
                    "Showing sounds: click for music"
                };
                if crate::qt::vertical_button(ui, r, id.with("audio-link"), label, false, true, tip)
                    .0
                    .clicked()
                {
                    self.audio.view.stop_preview();
                    self.ui
                        .assets
                        .set_audio_mode(if music { "sounds" } else { "music" });
                }
                // Give to Speaker: the Speaker thing's own sprite.
                let r = next(ui, "", 3.0);
                let enabled = sel.is_some() && !playing;
                let (resp, _) = crate::qt::vertical_button(
                    ui,
                    r,
                    id.with("give"),
                    "",
                    false,
                    enabled,
                    GIVE_TIP,
                );
                let ctx = ui.ctx().clone();
                if let Some(tex) = self.ui.icons.get(&ctx, &self.root, SPEAKER_SPRITE) {
                    let tint = if enabled {
                        Color32::WHITE
                    } else {
                        Color32::from_white_alpha(90)
                    };
                    let sr = Rect::from_center_size(
                        pos2(r.max.x - w * 0.38, r.center().y),
                        vec2(w * 0.68, w * 0.68),
                    );
                    ui.painter().image(
                        tex.id(),
                        sr,
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        tint,
                    );
                }
                // An arrow on its left, pointing at it: "give to".
                let ac = if enabled { ORANGE } else { crate::qt::p().note };
                let (cy, x0) = (r.center().y, r.min.x);
                ui.painter().line_segment(
                    [pos2(x0 + w * 0.08, cy), pos2(x0 + w * 0.36, cy)],
                    Stroke::new(2.0, ac),
                );
                ui.painter().add(egui::Shape::convex_polygon(
                    vec![
                        pos2(x0 + w * 0.48, cy),
                        pos2(x0 + w * 0.3, cy - w * 0.14),
                        pos2(x0 + w * 0.3, cy + w * 0.14),
                    ],
                    ac,
                    Stroke::NONE,
                ));
                if resp.clicked() {
                    self.give_to_speakers();
                }
                // Rust only: a new Speaker with this sound, ahead of the
                // 3D view's eye. The plus green while pointed at.
                let r = next(ui, "", 3.0);
                let tip = if sel.is_some() {
                    SPEAKER_ADD_TIP
                } else {
                    "Add a Speaker playing the selected sound\n(select a sound first)"
                };
                let (resp, _) = crate::qt::vertical_button(
                    ui,
                    r,
                    id.with("add-speaker"),
                    "",
                    false,
                    enabled,
                    tip,
                );
                let col = if !enabled {
                    crate::qt::p().note
                } else if resp.hovered() || resp.is_pointer_button_down_on() {
                    Color32::from_rgb(0x4C, 0xAF, 0x50)
                } else {
                    Color32::from_gray(0xA0)
                };
                let c = r.center();
                ui.painter()
                    .line_segment([c - vec2(s, 0.0), c + vec2(s, 0.0)], Stroke::new(2.5, col));
                ui.painter()
                    .line_segment([c - vec2(0.0, s), c + vec2(0.0, s)], Stroke::new(2.5, col));
                if resp.clicked() {
                    self.add_speaker();
                }
            }
        }
        self.ui.assets.strip_len = y - top;
    }

    /// The folder tree of tab `t`, read when first shown, and the width its
    /// open rows need.
    fn folder_panel_width(&mut self, ui: &egui::Ui, t: usize) -> f32 {
        let b = &mut self.ui.assets;
        if b.tabs[t].tree.is_none() {
            let index = b.index();
            let tab = &b.tabs[t];
            let shown = !(t == 2 && tab.spec.audio_archive(&index).is_some());
            let mut tree = ab::folder_tree(
                &index,
                &tab.spec.root.clone(),
                tab.spec.tab.extensions(),
                shown,
            );
            // The packs after the folders, in the order of the names shown.
            tree.sort_by_cached_key(|n| {
                (
                    n.pack.is_some(),
                    if n.pack.is_some() {
                        shown_name(n).to_lowercase()
                    } else {
                        String::new()
                    },
                )
            });
            b.tabs[t].tree = Some(tree);
        }
        let tab = &b.tabs[t];
        let widest = tab
            .tree
            .iter()
            .flatten()
            .fold(0.0f32, |w, n| w.max(row_width(ui, n, 0, &tab.open)));
        (widest + 10.0).ceil().clamp(TREE_W.0, TREE_W.1)
    }

    fn folder_panel(&mut self, ui: &mut egui::Ui, t: usize, r: Rect) {
        let painter = ui.painter_at(r);
        painter.rect_filled(r, 0.0, TREE_BG);
        let b = &mut self.ui.assets;
        // Home.
        let home = Rect::from_min_size(r.min, vec2(r.width(), 30.0));
        let root_name = ab::basename(&b.tabs[t].spec.root).to_string();
        let mut title = root_name.clone();
        if let Some(c) = title.get_mut(0..1) {
            c.make_ascii_uppercase();
        }
        let resp = ui
            .interact(home, ui.scope_id().with(("asset-home", t)), Sense::click())
            .on_hover_text(format!("Go to root {root_name} folder"));
        painter.rect_filled(
            home,
            0.0,
            if resp.hovered() {
                Color32::from_gray(0x44)
            } else {
                Color32::from_gray(0x33)
            },
        );
        painter.line_segment(
            [home.left_bottom(), home.right_bottom()],
            Stroke::new(1.0, BAR_LINE),
        );
        house(
            &painter,
            pos2(home.min.x + 18.0, home.center().y),
            if resp.hovered() {
                Color32::WHITE
            } else {
                Color32::from_gray(0xdd)
            },
        );
        painter.text(
            pos2(home.min.x + 30.0, home.center().y),
            Align2::LEFT_CENTER,
            &title,
            crate::qt::bold(ui),
            Color32::from_gray(0xdd),
        );
        if resp.clicked() {
            b.go_home(t);
        }
        let list = Rect::from_min_max(pos2(r.min.x, home.max.y), r.max);
        let tree = b.tabs[t].tree.clone().unwrap_or_default();
        let mut clicked: Option<(String, Option<String>)> = None;
        let mut act: Option<PackAct> = None;
        ui.scope_builder(egui::UiBuilder::new().max_rect(list), |ui| {
            egui::ScrollArea::vertical()
                .id_salt(("asset-tree", t))
                .auto_shrink(false)
                .show(ui, |ui| {
                    let Browser { tabs, hidden, .. } = &mut *b;
                    for node in &tree {
                        tree_rows(ui, node, 0, &mut tabs[t], hidden, &mut clicked, &mut act);
                    }
                });
        });
        if let Some((path, pack)) = clicked {
            let loose = pack.is_none();
            b.load(t, path, pack, loose);
        }
        if let Some(act) = act {
            b.choose_packs(act, &self.ui.settings);
        }
    }

    fn asset_grid(&mut self, ui: &mut egui::Ui, t: usize, r: Rect) {
        ui.painter_at(r).rect_filled(r, 0.0, GRID_BG);
        let thumb = self.ui.assets.thumb();
        let mut clicked: Option<(usize, bool)> = None;
        let mut blank_menu = false;
        let mut drag_start: Option<usize> = None;
        let mut hovered: Option<usize> = None;
        ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| {
            let b = &mut self.ui.assets;
            let mut area = egui::ScrollArea::vertical()
                .id_salt(("asset-grid", t))
                .auto_shrink(false);
            if std::mem::take(&mut b.tabs[t].scroll_top) {
                area = area.vertical_scroll_offset(0.0);
            }
            area.show_viewport(ui, |ui, viewport| {
                let width = ui.available_width() as i32;
                let key = (width, thumb, b.tabs[t].spans_version);
                if b.tabs[t].grid_key != key {
                    let spans: Vec<(u32, u32)> = b.tabs[t].items.iter().map(|i| i.span).collect();
                    b.tabs[t].grid = Grid::layout(&spans, thumb, width);
                    b.tabs[t].grid_key = key;
                }
                let content_h = b.tabs[t].grid.content_height.max(r.height() as i32);
                let origin = ui.max_rect().min;
                let (full, resp) = ui.allocate_exact_size(
                    vec2(width as f32, content_h as f32),
                    Sense::click_and_drag(),
                );
                let painter = ui.painter_at(ui.clip_rect());
                let rows = b.tabs[t]
                    .grid
                    .visible_rows(viewport.min.y as i32, viewport.height() as i32 + 1);
                let to_content = |p: egui::Pos2| ((p.x - origin.x) as i32, (p.y - origin.y) as i32);
                for row in rows {
                    let rect = b.tabs[t].grid.rects[row];
                    let cell = Rect::from_min_size(
                        origin + vec2(rect.x as f32, rect.y as f32),
                        vec2(rect.w as f32, rect.h as f32),
                    );
                    let item = b.tabs[t].items[row].clone();
                    let selected = b.tabs[t].selected == Some(row);
                    draw_tile(ui, &painter, b, &item, cell, selected, thumb);
                }
                if let Some(p) = resp.hover_pos() {
                    let (x, y) = to_content(p);
                    hovered = b.tabs[t].grid.index_at(x, y);
                }
                if let Some(p) = resp.interact_pointer_pos() {
                    let (x, y) = to_content(p);
                    let at = b.tabs[t].grid.index_at(x, y);
                    if resp.double_clicked() {
                        clicked = at.map(|i| (i, true));
                    } else if resp.clicked() {
                        clicked = at.map(|i| (i, false));
                    } else if resp.secondary_clicked() && at.is_none() {
                        blank_menu = true;
                    } else if resp.drag_started_by(PointerButton::Primary) {
                        drag_start = at;
                    }
                }
                let _ = full;
                resp.context_menu(|ui| {
                    crate::qt::menu(ui);
                    // Right-click blank space: the size (`_show_grid_menu`).
                    for (name, _) in ab::THUMBNAIL_SIZES {
                        let mut on = b.thumb_name == name;
                        if dock_ui::menu_check(ui, &mut on, &capitalised(name), "").clicked() {
                            b.set_thumb(name, &self.ui.settings);
                            ui.close();
                        }
                    }
                    crate::qt::menu_strip(ui, crate::qt::MENU_STRIP);
                });
            });
        });
        let _ = blank_menu;
        if let Some(i) = hovered {
            let b = &self.ui.assets;
            let it = &b.tabs[t].items[i];
            let info = match it.kind {
                Kind::Image => ab::texture_info(
                    &it.path,
                    b.tabs[t].sizes.get(&it.path).copied(),
                    it.animated == Some(true),
                ),
                Kind::Model => ab::ext_of(&it.path).trim_start_matches('.').to_uppercase(),
                Kind::Audio => String::new(),
            };
            let tip = match &it.pack {
                Some(pack) => format!("{}\n{info}\nIn {pack}", it.path),
                None => format!("{}\n{info}", it.path),
            };
            egui::Tooltip::always_open(
                ui.ctx().clone(),
                ui.layer_id(),
                ui.scope_id().with("asset-tip"),
                egui::PopupAnchor::Pointer,
            )
            .gap(12.0)
            .show(|ui| ui.label(tip));
        }
        if let Some(i) = drag_start {
            let it = &self.ui.assets.tabs[t].items[i];
            self.ui.assets.drag = Some(Drag {
                kind: it.kind,
                path: it.path.clone(),
                name: it.name.clone(),
            });
        }
        if let Some((i, double)) = clicked {
            self.select_tile(t, i);
            if double && t == 1 {
                let path = self.ui.assets.tabs[1].items[i].path.clone();
                self.add_model(&path, None);
            }
        }
    }

    /// `select_item`: the tile selected; an animated one plays or stops; a
    /// texture goes on the face a middle click picked.
    fn select_tile(&mut self, t: usize, i: usize) {
        let b = &mut self.ui.assets;
        let previous = b.tabs[t].selected;
        b.tabs[t].selected = Some(i);
        let item = b.tabs[t].items[i].clone();
        if let Some(p) = previous.filter(|p| *p != i) {
            let old = b.tabs[t].items[p].path.clone();
            b.previews.remove(&old);
        }
        if item.animated == Some(true) {
            if b.previews.remove(&item.path).is_none() {
                let rect = b.tabs[t].grid.rects.get(i).copied();
                if let (Some(rect), Some(l)) = (rect, b.loader.as_mut()) {
                    l.want(Key {
                        path: item.path.clone(),
                        what: What::Frames {
                            w: rect.w as u32,
                            h: rect.h as u32,
                        },
                    });
                }
            }
        }
        if t == 0 && self.ui.assets.texture_pick.is_some() {
            self.apply_texture_to_picked_face();
        }
    }

    fn audio_list(&mut self, ui: &mut egui::Ui, r: Rect) {
        let painter = ui.painter_at(r);
        painter.rect_filled(r, 0.0, TREE_BG);
        let header = Rect::from_min_size(r.min, vec2(r.width(), LIST_ROW_H));
        painter.rect_filled(header, 0.0, Color32::from_gray(0x2d));
        painter.line_segment(
            [header.left_bottom(), header.right_bottom()],
            Stroke::new(1.0, BAR_LINE),
        );
        let f = crate::qt::font(ui);
        let len_w = 70.0;
        let play_w = 40.0;
        painter.text(
            pos2(header.min.x + 6.0, header.center().y),
            Align2::LEFT_CENTER,
            "Path",
            f.clone(),
            Color32::from_gray(0xaa),
        );
        painter.text(
            pos2(header.max.x - play_w - 6.0, header.center().y),
            Align2::RIGHT_CENTER,
            "Length",
            f.clone(),
            Color32::from_gray(0xaa),
        );
        let list = Rect::from_min_max(pos2(r.min.x, header.max.y), r.max);
        let mut act: Option<(usize, u8)> = None;
        let previewing = self.audio.view.previewing().map(str::to_string);
        ui.scope_builder(egui::UiBuilder::new().max_rect(list), |ui| {
            let b = &mut self.ui.assets;
            let n = b.tabs[2].items.len();
            egui::ScrollArea::vertical()
                .id_salt("asset-audio")
                .auto_shrink(false)
                .show_rows(ui, LIST_ROW_H, n, |ui, range| {
                    for i in range {
                        let (row, resp) = ui.allocate_exact_size(
                            vec2(ui.available_width(), LIST_ROW_H),
                            Sense::click(),
                        );
                        let it = &b.tabs[2].items[i];
                        let sel = b.tabs[2].selected == Some(i);
                        let p = ui.painter();
                        if sel {
                            p.rect_filled(row, 0.0, ROW_SEL);
                        } else if resp.hovered() {
                            p.rect_filled(row, 0.0, ROW_HOVER);
                        }
                        // The folders plain, the name bold.
                        let shown = ab::audio_shown_path(&it.path, &it.name);
                        let (dir, name) = match shown.rfind('/') {
                            Some(k) => (&shown[..=k], &shown[k + 1..]),
                            None => ("", shown.as_str()),
                        };
                        let d = p.text(
                            pos2(row.min.x + 6.0, row.center().y),
                            Align2::LEFT_CENTER,
                            dir,
                            f.clone(),
                            Color32::WHITE,
                        );
                        p.text(
                            pos2(d.max.x, row.center().y),
                            Align2::LEFT_CENTER,
                            name,
                            crate::qt::bold(ui),
                            Color32::WHITE,
                        );
                        if let Some(pack) = &it.pack {
                            in_pack(
                                p,
                                pos2(row.max.x - play_w - len_w, row.center().y),
                                pack,
                                f.size,
                            );
                        }
                        let len = b.lengths.get(&it.path).copied().flatten();
                        p.text(
                            pos2(row.max.x - play_w - 6.0, row.center().y),
                            Align2::RIGHT_CENTER,
                            ab::format_length(len),
                            f.clone(),
                            Color32::from_gray(0xdd),
                        );
                        let play = Rect::from_center_size(
                            pos2(row.max.x - play_w * 0.5, row.center().y),
                            vec2(LIST_ROW_H - 6.0, LIST_ROW_H - 6.0),
                        );
                        let playing = previewing.as_deref() == Some(it.path.as_str());
                        play_badge(p, play, playing);
                        let resp = resp.on_hover_text(it.pack.as_ref().map_or_else(
                            || it.path.clone(),
                            |pack| format!("{}\nIn {pack}", it.path),
                        ));
                        if resp.double_clicked() {
                            act = Some((i, 2));
                        } else if resp.clicked() {
                            let on_play = resp
                                .interact_pointer_pos()
                                .is_some_and(|q| q.x >= row.max.x - play_w);
                            act = Some((i, if on_play { 1 } else { 0 }));
                        } else if resp.secondary_clicked() {
                            act = Some((i, 3));
                        }
                    }
                });
        });
        if let Some((i, what)) = act {
            let b = &mut self.ui.assets;
            b.tabs[2].selected = Some(i);
            let path = b.tabs[2].items[i].path.clone();
            match what {
                1 => {
                    // `SoundPreview.toggle`: the playing one stops, another
                    // starts (read through the index: loose or packed).
                    if previewing.as_deref() == Some(path.as_str()) {
                        self.audio.view.stop_preview();
                    } else {
                        let bytes = b.index.as_ref().and_then(|ix| ix.bytes(&path));
                        let res = match bytes {
                            Some(bytes) => self.audio.view.preview_bytes(&path, &bytes),
                            None => Err(format!("{path}: not found")),
                        };
                        if let Err(e) = res {
                            self.ui.status = format!("Sound preview: {e}");
                        }
                    }
                }
                2 => self.give_to_speakers(),
                3 => {
                    // Right-click: the path, copied.
                    ui.ctx().copy_text(path.clone());
                    self.ui.status = format!("Copied {path}");
                }
                _ => {}
            }
        }
    }

    pub(crate) fn maps_tab(&mut self, ui: &mut egui::Ui, rest: Rect) {
        let f = crate::qt::font(ui);
        // Above the list (owner): the other of the two lists.
        let packages = self.ui.assets.maps_packages;
        let top = Rect::from_min_size(
            rest.min + vec2(6.0, 0.0),
            vec2(rest.width() - 12.0, SWITCH_H),
        );
        let rest = Rect::from_min_max(pos2(rest.min.x, top.max.y + 6.0), rest.max);
        let (text, tip) = if packages {
            ("Switch to map view", "Shows the maps of this project instead, for example fortress.json: a double click opens one in the editor")
        } else {
            ("Switch to package view", "Shows the game packages instead, for example Multiplayer.fiopak: a double click plays one")
        };
        let id = ui.scope_id().with("maps-switch");
        if crate::qt::button(ui, top, id, text, false).on_hover_text(tip).clicked() {
            self.ui.assets.maps_packages = !packages;
            self.ui.assets.maps_changed();
        }
        // The project's, and where this Fio keeps the user's (Rust only: a
        // built one's exports and saved maps are outside it).
        let folders = |packages: bool| match packages {
            true => vec![
                self.root.join("packages"),
                fio_app::user_paths::writable_dir(&self.root, "packages"),
            ],
            false if fio_app::user_paths::is_packaged() => {
                vec![self.root.join("maps"), fio_app::user_paths::user_maps_dir()]
            }
            false => vec![self.root.join("maps")],
        };
        let found = self.ui.assets.maps.is_none().then(|| {
            ab::files_in(
                &folders(self.ui.assets.maps_packages),
                self.ui.assets.maps_packages,
            )
        });
        let b = &mut self.ui.assets;
        if let Some(found) = found {
            let pack = |f: &std::path::PathBuf| {
                fio_format::pack_maps::pack_of(f)
                    .and_then(|p| Some(p.file_name()?.to_string_lossy().into_owned()))
            };
            b.maps = Some(
                found
                    .into_iter()
                    .map(|f| (pack(&f), f))
                    .map(|(p, f)| (f, p))
                    .filter(|(_, p)| p.as_ref().is_none_or(|p| !b.hidden.contains(p)))
                    .collect(),
            );
            b.map_selected = None;
        }
        let files = b.maps.clone().unwrap_or_default();
        ui.painter_at(rest).rect_filled(rest, 0.0, TREE_BG);
        let mut open: Option<std::path::PathBuf> = None;
        ui.scope_builder(egui::UiBuilder::new().max_rect(rest), |ui| {
            egui::ScrollArea::vertical()
                .id_salt("asset-maps")
                .auto_shrink(false)
                .show_rows(ui, LIST_ROW_H, files.len().max(1), |ui, range| {
                    if files.is_empty() {
                        let (row, _) = ui.allocate_exact_size(
                            vec2(ui.available_width(), LIST_ROW_H),
                            Sense::hover(),
                        );
                        let what = if b.maps_packages {
                            "No packages found"
                        } else {
                            "No maps found"
                        };
                        ui.painter().text(
                            pos2(row.min.x + 6.0, row.center().y),
                            Align2::LEFT_CENTER,
                            what,
                            f.clone(),
                            Color32::from_gray(0x88),
                        );
                        return;
                    }
                    for i in range {
                        let (row, resp) = ui.allocate_exact_size(
                            vec2(ui.available_width(), LIST_ROW_H),
                            Sense::click(),
                        );
                        let sel = b.map_selected == Some(i);
                        if sel {
                            ui.painter().rect_filled(row, 0.0, ROW_SEL);
                        } else if resp.hovered() {
                            ui.painter().rect_filled(row, 0.0, ROW_HOVER);
                        }
                        ui.painter().text(
                            pos2(row.min.x + 6.0, row.center().y),
                            Align2::LEFT_CENTER,
                            files[i].0.file_name().unwrap_or_default().to_string_lossy(),
                            f.clone(),
                            Color32::from_gray(0xdd),
                        );
                        let resp = match &files[i].1 {
                            Some(pack) => {
                                in_pack(
                                    ui.painter(),
                                    pos2(row.max.x - 10.0, row.center().y),
                                    pack,
                                    f.size,
                                );
                                resp.on_hover_text(format!(
                                    "{}\nIn {pack}",
                                    files[i].0.file_name().unwrap_or_default().to_string_lossy()
                                ))
                            }
                            None => resp.on_hover_text(files[i].0.display().to_string()),
                        };
                        if resp.clicked() {
                            b.map_selected = Some(i);
                        }
                        if resp.double_clicked() {
                            open = Some(files[i].0.clone());
                        }
                    }
                });
        });
        if let Some(path) = open {
            if self.ui.assets.maps_packages {
                self.guard_unsaved(menus::Pending::Package(path));
            } else {
                self.guard_unsaved(menus::Pending::Open(crate::loading::Source::File(path)));
            }
        }
    }

    // -- what it does --------------------------------------------------------

    /// `toggle_face_mode`.
    pub(crate) fn toggle_face_mode(&mut self, on: bool) {
        if self.playing() {
            return;
        }
        self.ui.assets.face_mode = on;
        if on {
            self.ui.status = "FACE MODE: Select a face to texture (Orange) — Shift+arrows or Page Up/Down rotate it".into();
            self.edit(Command::Select(Vec::new()));
        } else {
            self.ui.status = "FACE MODE: OFF".into();
            self.ui.assets.hover_face = None;
        }
    }

    /// `pick_face_for_texture` (a middle click in the 3D view).
    pub(super) fn pick_face_for_texture(&mut self, hit: Option<(fio_world::Handle, String)>) {
        match hit {
            None => {
                if self.ui.assets.texture_pick.take().is_some() {
                    self.ui.status = "Face pick cleared".into();
                }
            }
            Some((h, face)) => {
                self.ui.status = format!("Picked {face}: click a texture to apply it");
                self.remember_face(h, &face);
                if self.ui.surface.open {
                    self.show_surface_inspector(h, &face);
                }
                self.ui.assets.texture_pick = Some((h, face));
            }
        }
    }

    fn apply_texture_to_picked_face(&mut self) {
        let Some((h, face)) = self.ui.assets.texture_pick.clone() else {
            return;
        };
        if self.ed.world.brushes.row(h).is_none() {
            self.ui.assets.texture_pick = None;
            return;
        }
        self.apply_texture_to_face(h, &face, None);
    }

    /// `apply_texture_to_specific_face`: the selected texture (or `path`)
    /// on the face, one undo step.
    pub(crate) fn apply_texture_to_face(
        &mut self,
        h: fio_world::Handle,
        face: &str,
        path: Option<String>,
    ) {
        let Some(path) = path.or_else(|| self.ui.assets.selected_texture()) else {
            self.ui.status = "Select a texture first".into();
            return;
        };
        let Some(r) = self.ed.world.brushes.row(h) else {
            return;
        };
        match ab::with_texture(&self.ed.world.brushes.records[r], face, &path) {
            None => self.ui.status = "That face no longer exists".into(),
            Some((record, said)) => {
                self.edit(Command::SetBrushRecord {
                    brush: h,
                    label: "Apply texture".into(),
                    record,
                });
                self.remember_face(h, face);
                self.ui.status = said.unwrap_or_else(|| format!("Applied to {face}"));
            }
        }
    }

    fn primary_brush(&self) -> Option<fio_world::Handle> {
        match self.ed.selection.last() {
            Some(ObjectRef::Brush(h)) => Some(*h),
            _ => None,
        }
    }

    /// The Tint button: the property editor's colour picker, on the brush
    /// selected last. A colour is one undo step, when the mouse lets go.
    fn tint_button(&mut self, button: &egui::Response) {
        let record = |app: &App, h| {
            app.ed
                .world
                .brushes
                .row(h)
                .map(|r| app.ed.world.brushes.records[r].clone())
        };
        let brush = self
            .primary_brush()
            .and_then(|h| Some((h, record(self, h)?)));
        let Some((h, record)) = brush else {
            self.ui.assets.tint = None;
            if button.clicked() {
                self.ui.status = "Select a brush first".into();
            }
            return;
        };
        let held = ab::brush_colour(&record).map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
        if let (true, Err(why)) = (button.clicked(), ab::coloured(&record, [1.0; 3])) {
            self.ui.status = why.into();
            return;
        }
        let mut rgb = self
            .ui
            .assets
            .tint
            .filter(|t| t.0 == h)
            .map_or(held, |t| t.1);
        let shown = crate::qt::colour_popup(button, &mut rgb);
        // Let go, or closed: that is the colour.
        let done = !shown || !button.ctx.input(|i| i.pointer.any_down());
        self.ui.assets.tint = (!done).then_some((h, rgb));
        if done && rgb != held {
            match ab::coloured(&record, rgb.map(|v| f64::from(v) / 255.0)) {
                Ok(record) => self.edit(Command::SetBrushRecord {
                    brush: h,
                    label: "Brush colour".into(),
                    record,
                }),
                Err(why) => self.ui.status = why.into(),
            }
        }
    }

    /// `show_decal_folder`: textures/decals while the Decal tool is on
    /// (remembering the folder shown before), then back.
    pub(super) fn show_decal_folder(&mut self, on: bool) {
        if on {
            self.ui.docks.set_visible(DockId::Assets, true);
        }
        let b = &mut self.ui.assets;
        if on {
            b.tab = 0;
        }
        let decals = format!("{}/decals", b.tabs[0].spec.root);
        if on {
            if b.tabs[0].folder != decals {
                b.before_decals = Some((
                    b.tabs[0].folder.clone(),
                    b.tabs[0].pack.clone(),
                    b.tabs[0].loose,
                ));
            }
            b.show(0, decals, None, false);
        } else if let Some((f, p, l)) = b.before_decals.take() {
            if b.tabs[0].folder == decals {
                b.show(0, f, p, l);
            }
        }
    }

    /// `add_model_to_scene(path, [0, 0, 0], [1, 1, 1], pos)`: at `pos`, or
    /// ahead of the camera; selected; one undo step.
    pub(super) fn add_model(&mut self, rel: &str, pos: Option<[f64; 3]>) {
        if self.playing() {
            return;
        }
        let pos = pos.unwrap_or_else(|| {
            let c = self.cam.pos.map(f64::from);
            let grid = if self.ed.grid.snap {
                self.ed.grid.size as f64
            } else {
                0.0
            };
            fio_editor::placement::placement_ahead(
                c,
                (self.cam.yaw as f64).to_degrees(),
                &self.ed.world.brushes.records,
                grid,
            )
        });
        let index = self.ui.assets.index();
        let ini = fio_app::settings::read_ini(&self.ui.settings.path);
        let e = ab::model_entity(&index, rel, pos, ab::simplified_collision(&ini));
        let name = e
            .props
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        self.edit(Command::AddEntities {
            label: "Add model".into(),
            entities: vec![e],
            select: true,
        });
        self.ui.status = format!("Added {name}");
    }

    /// Rust only: a Speaker playing the selected sound (the property Give
    /// to Speaker sets), 64 units ahead of the 3D view's eye where it
    /// looks, short of walls and out of brushes; selected; one undo step.
    fn add_speaker(&mut self) {
        if self.playing() {
            return;
        }
        let Some(path) = self.ui.assets.tabs[2]
            .selected_item()
            .map(|i| i.path.clone())
        else {
            return;
        };
        let Some(sound) = ab::speaker_value(&path).filter(|s| *s == path) else {
            self.ui.status = "Speakers play only from assets/sounds and assets/music".into();
            return;
        };
        let eye = self.cam.pos.map(f64::from);
        let dir = self.cam.forward().map(f64::from);
        let half = [fio_editor::placement::POINT_HALF; 3];
        let pos = fio_editor::placement::placement_along_view(
            eye,
            dir,
            64.0,
            half,
            &self.ed.world.brushes.records,
        );
        let mut props = fio_json::Map::new();
        props.insert("sound_file", Value::Str(sound.clone()));
        let e = fio_editor::NewEntity {
            class: "Speaker".into(),
            pos: Value::vec3(pos),
            ctor: None,
            props,
        };
        self.edit(Command::AddEntities {
            label: "Add Speaker".into(),
            entities: vec![e],
            select: true,
        });
        self.ui.status = format!("Added Speaker: {}", ab::basename(&sound));
    }

    /// Give to Speaker (`assign_to_speakers`): every selected Speaker's
    /// sound, one undo step.
    fn give_to_speakers(&mut self) {
        let Some(path) = self.ui.assets.tabs[2]
            .selected_item()
            .map(|i| i.path.clone())
        else {
            return;
        };
        let Some(sound) = ab::speaker_value(&path).filter(|s| *s == path) else {
            return;
        };
        let w = &self.ed.world;
        let speakers: Vec<fio_world::Handle> = self
            .ed
            .selection
            .iter()
            .filter_map(|o| match o {
                ObjectRef::Thing(h) => w
                    .things
                    .row(*h)
                    .filter(|&r| fio_app::props::token(&w.things.kind[r]) == "speaker")
                    .map(|_| *h),
                _ => None,
            })
            .collect();
        if speakers.is_empty() {
            self.ui.status = "Select a Speaker to give it this sound".into();
            return;
        }
        let commands = speakers
            .iter()
            .map(|&h| Command::SetThingProperty {
                thing: h,
                key: "sound_file".into(),
                value: Value::Str(sound.clone()),
            })
            .collect();
        self.edit(Command::Together {
            label: "Speaker sound".into(),
            commands,
        });
        self.ui.status = format!("Speaker sound: {}", ab::basename(&sound));
    }

    /// A tile dragged out of the grid: its name follows the pointer, and on
    /// release over a view it is dropped there.
    fn drag_tile(&mut self, ctx: &egui::Context) {
        let Some(d) = self.ui.assets.drag.clone() else {
            return;
        };
        let (ptr, down) = ctx.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down()));
        if down {
            if let Some(p) = ptr {
                let painter = ctx.layer_painter(egui::LayerId::new(
                    egui::Order::Tooltip,
                    egui::Id::NULL.with(egui::IdSalt::new("asset-drag")),
                ));
                let text = painter.layout_no_wrap(
                    d.name.clone(),
                    FontId::proportional(12.0),
                    Color32::WHITE,
                );
                let r = Rect::from_min_size(p + vec2(12.0, 8.0), text.size() + vec2(10.0, 6.0));
                painter.rect_filled(r, 0.0, Color32::from_black_alpha(200));
                painter.rect_stroke(r, 0.0, Stroke::new(1.0, ORANGE), StrokeKind::Inside);
                painter.galley(r.min + vec2(5.0, 3.0), text, Color32::WHITE);
                ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
            }
            return;
        }
        self.ui.assets.drag = None;
        let Some(p) = ptr else { return };
        let r3 = self.ui.assets.view3d_rect;
        if r3.contains(p) && self.ui.docks.is_showing(DockId::View3D) {
            let (o, dir) = self.ray_3d(r3, p);
            match d.kind {
                Kind::Image if d.path.starts_with("assets/textures/") => {
                    match self.face_along(o, dir) {
                        Some((h, face)) => {
                            self.apply_texture_to_face(h, &face, Some(d.path.clone()))
                        }
                        None => self.ui.status = "Drop a texture on a face".into(),
                    }
                }
                Kind::Model => {
                    let at = self.ed.along(o, dir).map(|(_, t)| o + dir * t);
                    self.add_model(&d.path, at.map(|v| [v.x, v.y, v.z]));
                }
                _ => {}
            }
        } else if let (Some((view, at)), Kind::Model) = (self.ui.pointer_world, d.kind) {
            let (i1, i2) = view.axes();
            let mut pos = [0.0, 40.0, 0.0];
            pos[i1] = at[0];
            pos[i2] = at[1];
            self.add_model(&d.path, Some(pos));
        }
    }

    /// The editor camera's ray through `p` in the 3D view at `rect`.
    pub(crate) fn ray_3d(&self, rect: Rect, p: egui::Pos2) -> (fio_math::DVec3, fio_math::DVec3) {
        let ndc = [
            (p.x - rect.min.x) / rect.width() * 2.0 - 1.0,
            1.0 - (p.y - rect.min.y) / rect.height() * 2.0,
        ];
        let d = self.cam.ray(ndc, rect.width() / rect.height());
        let o = self.cam.pos;
        (
            fio_math::DVec3::new(o[0] as f64, o[1] as f64, o[2] as f64),
            fio_math::DVec3::new(d[0] as f64, d[1] as f64, d[2] as f64),
        )
    }

    /// Face Mode in the 3D view: the face under the cursor outlined in
    /// orange (its press is `view3d_tools`'). A middle click (any mode)
    /// picks the face the next texture clicked goes on. The Surface
    /// Inspector's face stays outlined whatever the cursor is over.
    pub(super) fn view3d_faces(&mut self, rect: Rect, resp: &egui::Response) {
        self.ui.assets.view3d_rect = rect;
        if resp.clicked_by(PointerButton::Middle) {
            if let Some(p) = resp.interact_pointer_pos() {
                let (o, d) = self.ray_3d(rect, p);
                let hit = self.face_along(o, d);
                self.pick_face_for_texture(hit);
            }
        }
        if self.ui.assets.face_mode {
            self.ui.assets.hover_face = resp.hover_pos().and_then(|p| {
                let (o, d) = self.ray_3d(rect, p);
                self.face_along(o, d)
            });
        }
        // (The scene draws them: `Aids::faces`, from the next frame on.)
        if !self.playing() && self.face_marks() != self.scene.aids.faces {
            self.request_redraw();
        }
    }

    /// The face a ray meets first, of what the 3D view shows.
    pub(crate) fn face_along(
        &mut self,
        o: fio_math::DVec3,
        d: fio_math::DVec3,
    ) -> Option<(fio_world::Handle, String)> {
        self.ed.face_along(o, d)
    }

    /// A world point on the 3D view at `rect`, or None behind the camera.
    pub(crate) fn project(&self, rect: Rect, v: fio_math::DVec3) -> Option<egui::Pos2> {
        let (f, s, u) = self.cam.basis();
        let rel = [
            v.x as f32 - self.cam.pos[0],
            v.y as f32 - self.cam.pos[1],
            v.z as f32 - self.cam.pos[2],
        ];
        let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let z = dot(rel, f);
        if z <= self.cam.near.max(0.01) {
            return None;
        }
        let t = (self.cam.fov_y.to_radians() / 2.0).tan();
        let aspect = rect.width() / rect.height();
        let x = dot(rel, s) / (z * t * aspect);
        let y = dot(rel, u) / (z * t);
        Some(pos2(
            rect.min.x + (x + 1.0) * 0.5 * rect.width(),
            rect.min.y + (1.0 - y) * 0.5 * rect.height(),
        ))
    }

    /// View > Asset Browser.
    pub(super) fn toggle_asset_browser(&mut self) {
        let on = self.ui.docks.get(DockId::Assets).is_some_and(|d| d.visible);
        self.ui.docks.set_visible(DockId::Assets, !on);
    }

    /// View > Thumbnail Size.
    pub(super) fn set_thumbnail_size(&mut self, k: usize) {
        if let Some((name, _)) = ab::THUMBNAIL_SIZES.get(k) {
            let settings = self.ui.settings.clone();
            self.ui.assets.set_thumb(name, &settings);
        }
    }
}

fn capitalised(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
        .unwrap_or_default()
}

/// Whether a row stands for a pack (not a folder inside one).
fn is_pack_entry(node: &FolderNode) -> bool {
    node.pack.is_some() && node.held > 0
}

/// Whether a row has a checkbox: a pack's, unless it is always shown.
fn has_box(node: &FolderNode) -> bool {
    is_pack_entry(node) && !node.pack.as_deref().is_some_and(ab::always_shown)
}

/// A row's name. A pack's `models_` or `model_` is left out (owner's decision: the panel
/// can be narrower for it); its tooltip has the whole file name.
fn shown_name(node: &FolderNode) -> &str {
    let short = ["models_", "model_"]
        .iter()
        .find_map(|p| node.name.strip_prefix(p));
    match short {
        Some(short) if is_pack_entry(node) && !short.is_empty() => short,
        _ => &node.name,
    }
}

/// How wide a row and its open children are.
fn row_width(
    ui: &egui::Ui,
    node: &FolderNode,
    depth: usize,
    open: &std::collections::HashSet<String>,
) -> f32 {
    let before = 6.0 + depth as f32 * 14.0 + if has_box(node) { PACK_TEXT_X } else { 14.0 };
    let own = before
        + crate::qt::text_width(
            ui,
            shown_name(node),
            &if is_pack_entry(node) {
                crate::qt::bold(ui)
            } else {
                crate::qt::font(ui)
            },
        );
    if node.children.is_empty() || !open.contains(&row_key(node)) {
        return own;
    }
    node.children
        .iter()
        .fold(own, |w, c| w.max(row_width(ui, c, depth + 1, open)))
}

fn row_key(node: &FolderNode) -> String {
    format!("{}|{}", node.pack.as_deref().unwrap_or(""), node.path)
}

/// Where a pack row's name starts, after its arrow and checkbox.
const PACK_TEXT_X: f32 = 32.0;

/// A pack's checkbox: Qt's, smaller.
fn tick_box(p: &egui::Painter, c: egui::Pos2, on: bool) {
    let r = Rect::from_center_size(c, vec2(13.0, 13.0));
    if on {
        p.rect_filled(r, 0.0, ORANGE);
        p.line(
            vec![
                r.min + vec2(3.0, 6.5),
                r.min + vec2(5.5, 9.0),
                r.min + vec2(10.0, 3.5),
            ],
            Stroke::new(1.5, Color32::WHITE),
        );
    } else {
        p.rect(
            r,
            0.0,
            Color32::from_gray(0x2a),
            Stroke::new(1.0, Color32::from_gray(0x88)),
            StrokeKind::Inside,
        );
    }
}

/// Words in bold italic: how the browser writes a pack's name, and what is
/// in one (owner). Where they were drawn.
fn pack_words(
    p: &egui::Painter,
    at: egui::Pos2,
    align: Align2,
    text: &str,
    size: f32,
    colour: Color32,
) -> Rect {
    let format = egui::TextFormat {
        italics: true,
        ..egui::TextFormat::simple(
            FontId::new(size, egui::FontFamily::Name("bold".into())),
            colour,
        )
    };
    let galley = p.layout_job(egui::text::LayoutJob::single_section(
        text.to_string(),
        format,
    ));
    let r = align.anchor_size(at, galley.size());
    p.galley(r.min, galley, colour);
    r
}

/// A pack's name at the end of a list's row, ending at `right`: what is
/// there is in that pack. A loose file has none.
fn in_pack(p: &egui::Painter, right: egui::Pos2, pack: &str, size: f32) {
    let stem = pack.rsplit_once('.').map_or(pack, |(s, _)| s);
    pack_words(
        p,
        right,
        Align2::RIGHT_CENTER,
        stem,
        size,
        Color32::from_gray(0x99),
    );
}

/// What a pack's row was asked for.
enum PackAct {
    /// Its checkbox.
    Toggle(String),
    /// Its menu: every other pack unticked, or all of them ticked.
    Only(String),
    All,
}

/// One folder row and its open children.
fn tree_rows(
    ui: &mut egui::Ui,
    node: &FolderNode,
    depth: usize,
    tab: &mut Tab,
    hidden: &ab::HiddenPacks,
    clicked: &mut Option<(String, Option<String>)>,
    act: &mut Option<PackAct>,
) {
    let key = row_key(node);
    let (row, resp) =
        ui.allocate_exact_size(vec2(ui.available_width(), TREE_ROW_H), Sense::click());
    let current =
        tab.folder == node.path && tab.pack == node.pack && (node.pack.is_some() || tab.loose);
    let p = ui.painter();
    if current {
        p.rect_filled(row, 0.0, ROW_SEL);
    } else if resp.hovered() {
        p.rect_filled(row, 0.0, ROW_HOVER);
    }
    let x = row.min.x + 6.0 + depth as f32 * 14.0;
    let open = tab.open.contains(&key);
    if !node.children.is_empty() {
        let c = pos2(x + 5.0, row.center().y);
        let tri = if open {
            vec![
                c + vec2(-4.0, -2.0),
                c + vec2(4.0, -2.0),
                c + vec2(0.0, 3.0),
            ]
        } else {
            vec![
                c + vec2(-2.0, -4.0),
                c + vec2(-2.0, 4.0),
                c + vec2(3.0, 0.0),
            ]
        };
        p.add(egui::Shape::convex_polygon(
            tri,
            Color32::from_gray(0xaa),
            Stroke::NONE,
        ));
    }
    let parcel = is_pack_entry(node);
    let off = node.pack.as_ref().is_some_and(|p| hidden.contains(p));
    let boxed = has_box(node);
    if boxed {
        tick_box(p, pos2(x + 20.0, row.center().y), !off);
    }
    let colour = match (off, current) {
        (true, _) => Color32::from_gray(0x77),
        (false, true) => Color32::WHITE,
        (false, false) => Color32::from_gray(0xdd),
    };
    let font = crate::qt::font(ui);
    if parcel {
        pack_words(
            p,
            pos2(x + if boxed { PACK_TEXT_X } else { 14.0 }, row.center().y),
            Align2::LEFT_CENTER,
            shown_name(node),
            font.size,
            colour,
        );
    } else {
        p.text(
            pos2(x + 14.0, row.center().y),
            Align2::LEFT_CENTER,
            shown_name(node),
            font,
            colour,
        );
    }
    let resp = match &node.pack {
        Some(pack) if parcel => resp.on_hover_text(format!(
            "{pack}: {} files\n{}",
            node.held,
            if !boxed {
                "Always shown"
            } else if off {
                "Not shown: tick to show them"
            } else {
                "Untick to leave them out of the Asset Browser"
            }
        )),
        _ => resp,
    };
    if let Some(pack) = node.pack.as_ref().filter(|_| parcel) {
        resp.context_menu(|ui| {
            crate::qt::menu(ui);
            if ui.button("Show only this").clicked() {
                *act = Some(PackAct::Only(pack.clone()));
                ui.close();
            }
            if ui
                .add_enabled(!hidden.is_empty(), egui::Button::new("Show all packs"))
                .clicked()
            {
                *act = Some(PackAct::All);
                ui.close();
            }
        });
    }
    if resp.clicked() {
        let at = resp.interact_pointer_pos().map_or(f32::MAX, |q| q.x);
        let on_arrow = at < x + 12.0;
        if boxed && !on_arrow && at < x + 29.0 {
            *act = node.pack.clone().map(PackAct::Toggle);
            return;
        }
        if !node.children.is_empty() && (on_arrow || !open) {
            if open {
                tab.open.remove(&key);
            } else {
                tab.open.insert(key.clone());
            }
        }
        if !on_arrow {
            *clicked = Some((node.path.clone(), node.pack.clone()));
        }
    }
    if tab.open.contains(&key) {
        for c in &node.children {
            tree_rows(ui, c, depth + 1, tab, hidden, clicked, act);
        }
    }
}

/// `AssetDelegate.paint`: one tile.
fn draw_tile(
    ui: &egui::Ui,
    painter: &egui::Painter,
    b: &mut Browser,
    it: &Item,
    cell: Rect,
    selected: bool,
    thumb: i32,
) {
    let accent = if selected && ab::is_wet_decal(&it.path) {
        rgb(ab::WET_DECAL_ACCENT)
    } else {
        ORANGE
    };
    painter.rect_filled(cell, 0.0, TILE_BG);
    let fit = |w: usize, h: usize| {
        let (fw, fh) = ab::scaled_keep_aspect(
            w as u32,
            h as u32,
            cell.width() as u32,
            cell.height() as u32,
        );
        Rect::from_center_size(cell.center(), vec2(fw as f32, fh as f32))
    };
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    let mut previewing = false;
    if let Some(pv) = b.previews.get(&it.path) {
        // The frame the clock is on.
        let t = pv.start.elapsed().as_secs_f64() % pv.total.max(1e-3);
        let mut acc = 0.0;
        let mut shown = &pv.frames[0];
        let mut next = pv.frames[0].1;
        for f in &pv.frames {
            acc += f.1;
            if t < acc {
                shown = f;
                next = acc - t;
                break;
            }
        }
        let size = shown.0.resolution();
        painter.image(shown.0.id(), fit(size[0], size[1]), uv, Color32::WHITE);
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs_f64(next.max(0.02)));
        previewing = true;
    } else if let Some(key) = b.key(it) {
        let clock = b.clock;
        match b.thumbs.get_mut(&key) {
            Some(th) => {
                th.used = clock;
                match &th.tex {
                    Some(tex) => {
                        let size = tex.resolution();
                        painter.image(tex.id(), fit(size[0], size[1]), uv, Color32::WHITE);
                    }
                    None if it.kind == Kind::Model => {
                        // A model that cannot be drawn: its type.
                        painter.rect_filled(cell, 0.0, Color32::from_rgb(60, 70, 80));
                        let label = if ab::ext_of(&it.path) == ".glb" {
                            "GLB"
                        } else {
                            "OBJ"
                        };
                        let size = 16.0 * cell.height().min(cell.width()) / 90.0 * 1.3;
                        painter.text(
                            cell.center(),
                            Align2::CENTER_CENTER,
                            label,
                            FontId::proportional(size.max(8.0)),
                            Color32::from_gray(200),
                        );
                    }
                    None => {
                        painter.text(
                            cell.center(),
                            Align2::CENTER_CENTER,
                            "?",
                            crate::qt::font(ui),
                            Color32::from_gray(0xcc),
                        );
                    }
                }
            }
            None => {
                // Being made: the bare tile.
                if let Some(l) = b.loader.as_mut() {
                    if !l.is_pending(&key) {
                        l.want(key);
                    }
                }
            }
        }
    }
    if it.animated == Some(true) && !previewing {
        let (x, y, side) = ab::preview_button_rect(
            cell.min.x as i32,
            cell.min.y as i32,
            cell.width() as i32,
            cell.height() as i32,
        );
        play_badge(
            painter,
            Rect::from_min_size(pos2(x as f32, y as f32), vec2(side as f32, side as f32)),
            false,
        );
    }
    // The name over the foot, on a shade.
    let lh = ab::LABEL_HEIGHT as f32;
    let strip = Rect::from_min_max(pos2(cell.min.x, cell.max.y - lh), cell.max);
    let shade = Rect::from_min_max(pos2(cell.min.x, strip.min.y - 4.0), cell.max);
    let mut mesh = egui::Mesh::default();
    let (top, bottom) = (Color32::from_black_alpha(0), Color32::from_black_alpha(190));
    mesh.colored_vertex(shade.left_top(), top);
    mesh.colored_vertex(shade.right_top(), top);
    mesh.colored_vertex(shade.right_bottom(), bottom);
    mesh.colored_vertex(shade.left_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(mesh);
    let font = match it.pack {
        Some(_) => FontId::new(10.0, egui::FontFamily::Name("bold".into())),
        None => FontId::proportional(10.0),
    };
    let text_w = strip.width() - 7.0;
    let name = elide(ui, &it.name, &font, text_w);
    let over = painter.with_clip_rect(strip.intersect(painter.clip_rect()));
    let (at, colour) = (
        pos2(strip.min.x + 4.0, strip.center().y),
        if selected {
            accent
        } else {
            Color32::from_gray(0xee)
        },
    );
    if it.pack.is_some() {
        pack_words(&over, at, Align2::LEFT_CENTER, &name, 10.0, colour);
    } else {
        over.text(at, Align2::LEFT_CENTER, name, font, colour);
    }
    let mut inset = 0.0;
    if it.kind == Kind::Model {
        if let Some(c) = ab::model_border_colour(&it.path) {
            inset = ab::model_border_width(thumb) as f32;
            painter.rect_stroke(cell, 0.0, Stroke::new(inset, rgb(c)), StrokeKind::Inside);
        }
    }
    if it.kind == Kind::Image && it.pack.is_some() {
        // A texture in a pack (owner).
        inset = 1.0;
        painter.rect_stroke(cell, 0.0, Stroke::new(inset, ORANGE), StrokeKind::Inside);
    }
    if selected {
        let frame = if inset > 0.0 { Color32::WHITE } else { accent };
        painter.rect_stroke(
            cell.shrink(inset + 1.0),
            0.0,
            Stroke::new(2.0, frame),
            StrokeKind::Middle,
        );
    }
}

/// `elidedText(..., ElideRight, width)`.
fn elide(ui: &egui::Ui, text: &str, font: &FontId, width: f32) -> String {
    let w = |s: &str| {
        ui.fonts_mut(|f| {
            f.layout_no_wrap(s.to_string(), font.clone(), Color32::WHITE)
                .size()
                .x
        })
    };
    if w(text) <= width {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let s: String = chars[..mid].iter().collect::<String>() + "…";
        if w(&s) <= width {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    chars[..lo].iter().collect::<String>() + "…"
}

/// A play arrow in a circle (a stop square while playing).
fn play_badge(p: &egui::Painter, r: Rect, playing: bool) {
    let ring = (r.width() / 16.0).max(1.5);
    p.circle(
        r.center(),
        r.width() * 0.5 - ring * 0.5,
        Color32::from_black_alpha(150),
        Stroke::new(ring, ORANGE),
    );
    let s = r.width() * 0.22;
    if playing {
        p.rect_filled(
            Rect::from_center_size(r.center(), vec2(s * 1.6, s * 1.6)),
            0.0,
            ORANGE,
        );
        return;
    }
    let c = r.center() + vec2(s * 0.18, 0.0);
    p.add(egui::Shape::convex_polygon(
        vec![
            c + vec2(-s * 0.75, -s),
            c + vec2(-s * 0.75, s),
            c + vec2(s, 0.0),
        ],
        ORANGE,
        Stroke::NONE,
    ));
}

fn padlock(p: &egui::Painter, c: egui::Pos2, r: f32, shut: bool) {
    let col = if shut { ORANGE } else { crate::qt::p().dim };
    let body = Rect::from_min_max(c + vec2(-r * 0.8, -r * 0.05), c + vec2(r * 0.8, r));
    p.rect_filled(body, 1.0, col);
    // The shackle: both feet in, or one out.
    let (w, top) = (r * 0.5, if shut { -r * 0.45 } else { -r * 0.7 });
    let left = if shut { r * 0.05 } else { -r * 0.35 };
    let mut arch = vec![c + vec2(-w, left)];
    arch.extend((0..=8).map(|k| {
        let a = std::f32::consts::PI * (1.0 + k as f32 / 8.0);
        c + vec2(a.cos() * w, top + a.sin() * w)
    }));
    arch.push(c + vec2(w, 0.0));
    p.add(egui::Shape::line(arch, Stroke::new(r * 0.26, col)));
    p.circle_filled(body.center(), r * 0.2, crate::qt::p().window);
}

/// The Surface Inspector's: a paintbrush, its orange bristles down left.
pub(super) fn paintbrush(p: &egui::Painter, c: egui::Pos2, r: f32) {
    // `t` along the brush from its tip, `s` across it.
    let at = |t: f32, s: f32| c + vec2(-0.95 + t + s, 0.95 - t + s) * r;
    let part =
        |pts: Vec<egui::Pos2>, col| p.add(egui::Shape::convex_polygon(pts, col, Stroke::NONE));
    let wood = Color32::from_rgb(0xE6, 0xE9, 0xEE);
    part(
        vec![
            at(0.98, -0.17),
            at(1.8, -0.1),
            at(1.9, 0.0),
            at(1.8, 0.1),
            at(0.98, 0.17),
        ],
        wood,
    );
    part(
        vec![at(0.74, -0.24), at(1.0, -0.2), at(1.0, 0.2), at(0.74, 0.24)],
        Color32::from_rgb(0x8A, 0x93, 0xA0),
    );
    part(
        vec![
            at(0.0, 0.0),
            at(0.2, -0.2),
            at(0.45, -0.29),
            at(0.7, -0.24),
            at(0.7, 0.24),
            at(0.45, 0.29),
            at(0.2, 0.2),
        ],
        ORANGE,
    );
}

/// The toolbar strip's edge: left (the owner's choice); true puts it on
/// the right (the hamburger stays in the tab row either way).
fn strip_on_right() -> bool {
    false
}

/// A strip button with `icon` drawn above its turned `label` (alone and
/// centred with no label).
#[allow(clippy::too_many_arguments)]
fn icon_button(
    ui: &mut egui::Ui,
    r: Rect,
    id: egui::Id,
    label: Option<&str>,
    on: bool,
    enabled: bool,
    tip: &str,
    icon: fn(&egui::Painter, egui::Pos2, f32, Color32),
) -> egui::Response {
    let (resp, fg) = crate::qt::vertical_button(ui, r, id, "", on, enabled, tip);
    let w = r.width();
    let p = ui.painter();
    let Some(label) = label else {
        icon(p, r.center(), w * 0.3, fg);
        return resp;
    };
    icon(p, pos2(r.center().x, r.min.y + w * 0.5), w * 0.3, fg);
    let galley = p.layout_no_wrap(label.to_string(), crate::qt::bold(ui), fg);
    crate::qt::turned_text(p, r.center().x, r.min.y + w * 0.8 + 8.0, galley, fg);
    resp
}

/// FACE: a wire cube with its front face filled (Fio orange); unlike the
/// main toolbar's Face tool (a grey bracket).
fn face_icon(p: &egui::Painter, c: egui::Pos2, r: f32, col: Color32) {
    let front = Rect::from_min_max(c + vec2(-r, -r * 0.6), c + vec2(r * 0.6, r));
    let back = front.translate(vec2(r * 0.4, -r * 0.4));
    let st = Stroke::new((r * 0.16).max(1.0), col);
    for (a, b) in [
        (front.left_top(), back.left_top()),
        (front.right_top(), back.right_top()),
        (front.right_bottom(), back.right_bottom()),
        (back.left_top(), back.right_top()),
        (back.right_top(), back.right_bottom()),
    ] {
        p.line_segment([a, b], st);
    }
    p.rect_filled(front, 0.0, ORANGE);
}

/// FIT: a ring with four arrowheads pointing out from its corners.
fn fit_icon(p: &egui::Painter, c: egui::Pos2, r: f32, col: Color32) {
    p.circle_stroke(c, r * 0.5, Stroke::new((r * 0.2).max(1.0), col));
    for (sx, sy) in [(-1.0f32, -1.0f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
        let d = vec2(sx, sy) * std::f32::consts::FRAC_1_SQRT_2;
        let perp = vec2(-d.y, d.x) * r * 0.3;
        let base = c + d * r * 0.8;
        let tip = c + d * r * 1.25;
        p.add(egui::Shape::convex_polygon(
            vec![tip, base + perp, base - perp],
            col,
            Stroke::NONE,
        ));
    }
}

fn tint_icon(p: &egui::Painter, c: egui::Pos2, r: f32) {
    let colours = [
        Color32::from_rgb(0xE5, 0x39, 0x35),
        Color32::from_rgb(0xFB, 0xC0, 0x2D),
        Color32::from_rgb(0x43, 0xA0, 0x47),
        Color32::from_rgb(0x1E, 0x88, 0xE5),
    ];
    for (i, col) in colours.iter().enumerate() {
        let off = (i as f32 - 1.5) * r * 0.32;
        let a = c + vec2(-r + off * 0.3, -r * 0.6 + off);
        let b = c + vec2(r + off * 0.3, -r * 0.2 + off);
        p.line_segment([a, b], Stroke::new(r * 0.3, *col));
    }
}

fn decal_icon(p: &egui::Painter, c: egui::Pos2, r: f32) {
    p.circle_filled(c, r * 0.45, Color32::WHITE);
    for k in 0..8 {
        let a = k as f32 * std::f32::consts::TAU / 8.0 + 0.3;
        let len = if k % 2 == 0 { r } else { r * 0.75 };
        p.line_segment(
            [c, c + vec2(a.cos(), a.sin()) * len],
            Stroke::new(r * 0.16, Color32::WHITE),
        );
    }
}

fn house(p: &egui::Painter, c: egui::Pos2, col: Color32) {
    let s = Stroke::new(1.5, col);
    p.line_segment([c + vec2(-6.0, -1.0), c + vec2(0.0, -6.0)], s);
    p.line_segment([c + vec2(0.0, -6.0), c + vec2(6.0, -1.0)], s);
    p.rect_stroke(
        Rect::from_min_max(c + vec2(-4.0, -1.0), c + vec2(4.0, 6.0)),
        0.0,
        s,
        StrokeKind::Middle,
    );
}

const FACE_TIP: &str = "Toggle Face Selection Mode\nClick a face in the 3D view to texture it\n(F); a middle click picks a face for the next texture clicked\nShift+arrows or Page Up / Page Down rotate its texture";
const FIT_TIP: &str = "Fit (Shift+5)\nStretch the texture to span the face exactly -- the Surface\nInspector's face, or every face of the selected brushes.";
const LOCK_TIP: &str = "Texture Lock\nOn: textures go with their brush, and stretch as it is resized\nOff: they stay where they are while the brush is moved or resized";
const DECAL_TIP: &str = "Decal Tool\nShows textures/decals: click a surface in the 3D view to place the\nselected image. Click again to go back to the folder you were in.";
const ADD_TIP: &str =
    "Add the selected model to the scene\n(double-clicking a model does the same)";
const SPEAKER_ADD_TIP: &str =
    "Add a Speaker playing the selected sound\nahead of the 3D view, where it looks";
/// The Speaker thing's sprite (`sprites.rs`), the Give to Speaker icon.
const SPEAKER_SPRITE: &str = "assets/sprites/speaker.png";
const GIVE_TIP: &str = "Give to Speaker\nSet the selected sound as the sound file of every selected Speaker\n(double-click a sound does the same). Speakers play only from\nassets/sounds and assets/music.";
