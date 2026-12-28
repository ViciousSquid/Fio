//! The level's placed decals: the `Decal` entities as the rows and images
//! the 3D view paints them from (`engine/decal_table.py`'s `place`,
//! `engine/decal_textures.py`, `engine/decal_text.py`). `passes/
//! placed_decals.rs` draws them; scorch marks and blood are `effects`'.
//!
//! A row is made again only when its decal changed or was selected. Only the
//! images the map's decals name are decoded (Python loads the whole folder),
//! each once, and the texture array is made again only when the list of them
//! changes. A decal with words has a layer of its own: its image with the
//! words drawn over it.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use ab_glyph::{Font, FontArc, PxScale, ScaleFont};
use fio_editor::decal_edit::{number, throw};
use fio_json::{Map, Value};
use fio_world::{Handle, Kind, ObjectRef, World};

use crate::effects::{box_inverse, box_matrix, decode_image, Image};
use crate::textures::Textures;

/// `decal_textures.DECAL_FOLDER`.
pub const FOLDER: &str = "assets/textures/decals";
/// `DECAL_TEXTURE_SIZE`, `IMAGE_TEXTURE_MAX`, `IMAGE_TEXTURE_BUDGET`.
const MIN_SIDE: u32 = 256;
const MAX_SIDE: u32 = 1024;
const BUDGET: u64 = 64 << 20;
/// `DECAL_LIGHT_STANDOFF`.
const LIGHT_STANDOFF: f64 = 1.0;

/// The flags of [`Row::params`]`[3]`.
pub const MIRRORED: f32 = 1.0;
pub const PICKED: f32 = 2.0;
pub const LIGHTEN: f32 = 4.0;

/// One decal as the GPU draws it: the box's column-major model matrix and
/// inverse, `(layer, opacity, 0, flags)`, its tint, and how much of its
/// layer its image fills.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Row {
    pub model: [f32; 16],
    pub inverse: [f32; 16],
    pub params: [f32; 4],
    pub tint: [f32; 4],
    pub scale: [f32; 4],
}

/// So many that come, go or are painted another way are put in their places
/// one by one; of more, every row is laid out again.
const PATCH_MOST: usize = 16;

/// How a decal is painted: into the surface's own light, over it in its own
/// colours, or as a wet patch. In draw order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Paint {
    Stain,
    Emissive,
    Wet,
}

/// What a layer of the texture array shows.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Layer {
    Image(String),
    Words(Words),
}

/// `decal_text.entry`: everything a decal's words are drawn from. The
/// numbers are in hundredths.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Words {
    image: String,
    text: String,
    /// Lower case; none known by it: Fio UI.
    font: String,
    white: bool,
    scale: i64,
    offset: (i64, i64),
    aspect: i64,
}

/// A decal's row before the layers are laid out.
#[derive(Clone, Debug, PartialEq)]
struct Entry {
    layer: Layer,
    paint: Paint,
    row: Row,
    picked: bool,
}

/// A layer's pixels, and how much of it they fill.
type Pixels = (Arc<Vec<u8>>, [f32; 2]);

#[derive(Default)]
pub struct PlacedDecals {
    /// By the entity's slot; `None`: a decal that is not drawn (hidden, no
    /// size, an image that is not there).
    entries: BTreeMap<u32, (Handle, Option<Entry>)>,
    /// Those drawn as selected, and the selection's version they are of.
    picked: BTreeSet<u32>,
    selection_seen: Option<(u64, bool)>,
    changes: Vec<u32>,
    full: bool,
    play: Option<bool>,
    /// The images decoded so far (`None`: not there, or unreadable).
    images: HashMap<String, Option<Arc<Image>>>,
    /// Room for them.
    held: Vec<fio_sim::pictures::Held>,
    colours: HashMap<String, [f64; 3]>,
    fonts: HashMap<String, Option<FontArc>>,
    drawn: HashMap<(Layer, u32), Pixels>,
    keys: Vec<Layer>,

    /// The rows, by [`Paint`], in the map's order within each; whose each is
    /// (its slot); and those written since the renderer took them.
    pub rows: Vec<Row>,
    order: Vec<u32>,
    changed: Option<std::ops::Range<usize>>,
    /// The slots of those drawn elsewhere than they are
    /// ([`PlacedDecals::place`]).
    placed: BTreeSet<u32>,
    /// How many rows of each [`Paint`].
    pub counts: [u32; 3],
    pub version: u64,
    /// The texture array: its side and its layers' pixels.
    pub side: u32,
    pub layers: Vec<Arc<Vec<u8>>>,
    pub layers_version: u64,
    /// Rows looked at by the last sync (0 on an idle frame).
    pub rows_made: usize,
    /// The console's `decalfade`: how far the wet ones reflect.
    pub fade: Option<f32>,
}

pub use fio_sim::decal_text::tint_of;

/// `is_emissive(props)`.
pub fn is_emissive(props: &Map) -> bool {
    match props.get("emissive") {
        Some(Value::Str(s)) => matches!(
            s.trim().to_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        ),
        v => v.is_some_and(Value::truthy),
    }
}

/// The image's file name: what a `texture` names in `textures/decals`.
pub fn image_name(props: &Map) -> String {
    let name = match props.get("texture") {
        Some(Value::Str(s)) => s.replace('\\', "/"),
        _ => String::new(),
    };
    name.rsplit('/').next().unwrap_or("").to_string()
}

/// `THICKEN`: Hornet Display's strokes are widened by this much of its size.
const HORNET: &str = "hornet display";
const THICKEN: f32 = 0.035;
/// `SUPERSAMPLE`, `FILL_ACROSS`, `FILL_UP`.
const SUPERSAMPLE: u32 = 4;
const FILL: (f32, f32) = (0.90, 0.70);

/// `decal_text.entry(props)`.
fn words_of(props: &Map) -> Option<Words> {
    let text = props
        .get("text")
        .and_then(Value::as_str)
        .filter(|t| !t.trim().is_empty())?;
    let width = number(props, "width", 128.0);
    let height = number(props, "height", width);
    let aspect = if width > 0.0 && height > 0.0 {
        width / height
    } else {
        1.0
    };
    let cents = |v: f64| (v * 100.0).round() as i64;
    let named = |k: &str| {
        props
            .get(k)
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_lowercase()
    };
    Some(Words {
        image: image_name(props),
        text: text.to_string(),
        font: named("font"),
        white: named("text_colour") == "white",
        scale: cents(number(props, "text_scale", 1.0).clamp(0.1, 1.0)),
        offset: (
            cents(number(props, "text_offset_x", 0.0).clamp(-0.5, 0.5)),
            cents(number(props, "text_offset_y", 0.0).clamp(-0.5, 0.5)),
        ),
        aspect: cents(aspect.clamp(1.0 / 16.0, 16.0)),
    })
}

impl PlacedDecals {
    /// The entities (slots) that changed since the last sync; `None`: any.
    pub fn note_changes(&mut self, slots: Option<&[u32]>) {
        match slots {
            Some(s) => self.changes.extend_from_slice(s),
            None => self.full = true,
        }
    }

    /// The rows written since the last call.
    pub fn take_changed(&mut self) -> std::ops::Range<usize> {
        self.changed.take().unwrap_or(0..0)
    }

    /// Bring the rows and layers up to date. A selected decal is tinted
    /// while editing (`show_selection`); `selection`: what is selected, with
    /// its version.
    pub fn sync(
        &mut self,
        world: &World,
        play: bool,
        (selection, version): (&HashSet<ObjectRef>, u64),
        shown: impl Fn(ObjectRef) -> bool,
        textures: Option<&mut Textures>,
    ) {
        self.rows_made = 0;
        let changes = std::mem::take(&mut self.changes);
        let full = std::mem::take(&mut self.full) || self.play != Some(play);
        self.play = Some(play);
        // A bare scene (tests) has no images to paint.
        let Some(textures) = textures else { return };
        let mut touched: Vec<u32> = if full {
            self.entries.clear();
            self.picked.clear();
            world
                .things
                .of_kind(Kind::Decal)
                .map(|r| world.things.handle(r).slot)
                .collect()
        } else {
            changes
        };
        self.read_images(world, &touched, textures);
        // The selection's tint, where that changed.
        let selected = |o: ObjectRef| selection.contains(&o);
        if self.selection_seen != Some((version, play)) {
            self.selection_seen = Some((version, play));
            touched.extend(&self.picked);
            touched.extend(selection.iter().filter_map(|o| match o {
                ObjectRef::Thing(h) if self.entries.contains_key(&h.slot) => Some(h.slot),
                _ => None,
            }));
        }
        // Those that are drawn no more, drawn now, or in another place.
        let mut moved: Vec<u32> = Vec::new();
        for slot in touched {
            let row = world
                .things
                .slot_row(slot)
                .filter(|&r| world.things.kinds[r] == Kind::Decal)
                .filter(|&r| shown(ObjectRef::Thing(world.things.handle(r))));
            let new = row.map(|r| {
                let h = world.things.handle(r);
                let p = world.things.pos[r];
                let picked = !play && selected(ObjectRef::Thing(h));
                self.rows_made += 1;
                (
                    h,
                    match world.things.hidden(r) {
                        true => None,
                        false => {
                            self.entry([p.x, p.y, p.z], &world.things.props[r], picked, textures)
                        }
                    },
                )
            });
            if self.entries.get(&slot) == new.as_ref() {
                continue;
            }
            let picked = |e: &(Handle, Option<Entry>)| e.1.as_ref().is_some_and(|e| e.picked);
            match new.as_ref().is_some_and(picked) {
                true => self.picked.insert(slot),
                false => self.picked.remove(&slot),
            };
            if !self.rewrite(slot, new.as_ref().and_then(|n| n.1.as_ref())) {
                moved.push(slot);
            }
            match new {
                Some(e) => self.entries.insert(slot, e),
                None => self.entries.remove(&slot),
            };
        }
        if full || moved.len() > PATCH_MOST || !self.patch(world, &moved) {
            self.lay_out(world, textures);
        }
    }

    /// Write one decal's row where it is, if it is drawn there still: of the
    /// same layer, painted the same way.
    fn rewrite(&mut self, slot: u32, now: Option<&Entry>) -> bool {
        let was = self.entries.get(&slot).and_then(|e| e.1.as_ref());
        let (Some(was), Some(now), Some(at)) = (was, now, self.place_of(slot)) else {
            return false;
        };
        if was.layer != now.layer || was.paint != now.paint {
            return false;
        }
        let row = &mut self.rows[at];
        let (layer, scale) = (row.params[0], row.scale);
        *row = now.row;
        (row.params[0], row.scale) = (layer, scale);
        self.wrote(at);
        true
    }

    fn wrote(&mut self, at: usize) {
        self.changed = Some(match self.changed.take() {
            Some(c) => c.start.min(at)..c.end.max(at + 1),
            None => at..at + 1,
        });
        self.version += 1;
    }

    fn place_of(&self, slot: u32) -> Option<usize> {
        self.order.iter().position(|&s| s == slot)
    }

    /// Take the rows of `moved` out, and put those still drawn where they
    /// belong among the others. False, and nothing is done: one shows what no
    /// layer does yet.
    fn patch(&mut self, world: &World, moved: &[u32]) -> bool {
        let mut new = Vec::new();
        for &slot in moved {
            let Some(e) = self.entries.get(&slot).and_then(|e| e.1.as_ref()) else {
                continue;
            };
            let Some(layer) = self.keys.iter().position(|k| *k == e.layer) else {
                return false;
            };
            new.push((slot, e.paint, self.laid(e, layer)));
        }
        let mut from = usize::MAX;
        for &slot in moved {
            let Some(at) = self.place_of(slot) else {
                continue;
            };
            self.rows.remove(at);
            self.order.remove(at);
            let mut end = 0;
            let paint = self.counts.iter().position(|&n| {
                end += n as usize;
                at < end
            });
            self.counts[paint.expect("a row of some paint")] -= 1;
            from = from.min(at);
        }
        for (slot, paint, row) in new {
            let paint = paint as usize;
            let before = |n: &[u32]| n.iter().sum::<u32>() as usize;
            let (start, end) = (
                before(&self.counts[..paint]),
                before(&self.counts[..=paint]),
            );
            let place = |slot: u32| world.things.slot_row(slot);
            let at = self.order[start..end].partition_point(|&s| place(s) < place(slot));
            self.rows.insert(start + at, row);
            self.order.insert(start + at, slot);
            self.counts[paint] += 1;
            from = from.min(start + at);
        }
        if from != usize::MAX {
            // (What lay after it has moved.)
            let from = self.changed.take().map_or(from, |c| c.start.min(from));
            self.changed = Some(from.min(self.rows.len())..self.rows.len());
            self.version += 1;
        }
        true
    }

    /// The row of an entry whose picture is `layer` of the array.
    fn laid(&self, e: &Entry, layer: usize) -> Row {
        let mut row = e.row;
        row.params[0] = layer as f32;
        let s = self
            .drawn
            .get(&(e.layer.clone(), self.side))
            .map_or([1.0; 2], |p| p.1);
        row.scale = [s[0], s[1], 0.0, 0.0];
        row
    }

    /// `DecalTable._row`: one decal that is not hidden, or `None` when it is
    /// not drawn.
    fn entry(
        &mut self,
        pos: [f64; 3],
        props: &Map,
        picked: bool,
        textures: &mut Textures,
    ) -> Option<Entry> {
        let words = words_of(props);
        let name = image_name(props);
        let wet = fio_entities::env::is_wet_image(&name);
        let white = words.as_ref().is_some_and(|w| w.white);
        let layer = match words {
            Some(w) => Layer::Words(w),
            None => {
                self.image(&name, textures)?;
                Layer::Image(name)
            }
        };
        let width = number(props, "width", 128.0);
        let height = number(props, "height", width);
        let depth = number(props, "depth", 32.0);
        if width <= 0.0 || height <= 0.0 || depth <= 0.0 {
            return None;
        }
        let f = throw(props);
        let roll = number(props, "roll", 0.0).to_radians();
        let model = box_matrix(pos, [f.x, f.y, f.z], width, depth, roll, Some(height));
        let mut flags = 0.0;
        if props.get("mirrored").is_some_and(Value::truthy) {
            flags += MIRRORED;
        }
        if picked {
            flags += PICKED;
        }
        if white {
            flags += LIGHTEN;
        }
        let tint = tint_of(props.get("tint")).map(|v| v as f32);
        Some(Entry {
            layer,
            paint: match (wet, is_emissive(props)) {
                (true, _) => Paint::Wet,
                (_, true) => Paint::Emissive,
                _ => Paint::Stain,
            },
            row: Row {
                model,
                inverse: box_inverse(&model),
                params: [
                    0.0,
                    number(props, "opacity", 1.0).clamp(0.0, 1.0) as f32,
                    0.0,
                    flags,
                ],
                tint: [tint[0], tint[1], tint[2], 1.0],
                scale: [1.0; 4],
            },
            picked,
        })
    }

    /// The rows in draw order, and the layers they name.
    fn lay_out(&mut self, world: &World, textures: &mut Textures) {
        fio_prof::tally::rows(self.entries.len());
        let mut order: Vec<(Paint, usize, u32)> = self
            .entries
            .iter()
            .filter_map(|(slot, (_, e))| {
                Some((e.as_ref()?.paint, world.things.slot_row(*slot)?, *slot))
            })
            .collect();
        order.sort_unstable();
        let entries: Vec<Entry> = order
            .iter()
            .filter_map(|(_, _, s)| self.entries[s].1.clone())
            .collect();
        let mut keys: Vec<Layer> = Vec::new();
        let mut at: HashMap<Layer, usize> = HashMap::new();
        for e in &entries {
            at.entry(e.layer.clone()).or_insert_with(|| {
                keys.push(e.layer.clone());
                keys.len() - 1
            });
        }
        if keys.iter().any(|k| !self.keys.contains(k)) {
            // Layers nothing shows any more go with the next new one.
            self.paint_layers(&keys, textures);
            self.keys = keys;
        }
        let at: HashMap<&Layer, usize> =
            self.keys.iter().enumerate().map(|(i, k)| (k, i)).collect();
        let mut rows = Vec::with_capacity(entries.len());
        self.counts = [0; 3];
        for e in &entries {
            rows.push(self.laid(e, at.get(&e.layer).copied().unwrap_or(0)));
            self.counts[e.paint as usize] += 1;
        }
        self.order = order.iter().map(|o| o.2).collect();
        if rows != self.rows {
            self.changed = Some(0..rows.len());
            self.rows = rows;
            self.version += 1;
        }
    }

    /// Draw the decals a mover carries where [`fio_sim::motion`] has them, and
    /// those that have come as they are laid out. After
    /// [`sync`](Self::sync).
    pub fn place(&mut self, motion: Option<&fio_sim::motion::Motion>) {
        let was = std::mem::take(&mut self.placed);
        for (h, d) in motion.into_iter().flat_map(|m| m.things()) {
            // (A decal, by the slot; nearly nothing that moves is one.)
            if self.entries.get(&h.slot).is_some_and(|e| e.0 == h) {
                self.put(h.slot, Some(d));
                self.placed.insert(h.slot);
            }
        }
        for slot in was {
            if !self.placed.contains(&slot) {
                self.put(slot, None);
            }
        }
    }

    /// Draw the decal of `slot` at `at`, or where it is.
    fn put(&mut self, slot: u32, at: Option<&fio_sim::motion::Drawn>) {
        let laid = self.entries.get(&slot).and_then(|e| e.1.as_ref());
        let (Some(e), Some(i)) = (laid, self.place_of(slot)) else {
            return;
        };
        let (mut model, mut inverse) = (e.row.model, e.row.inverse);
        if let Some(d) = at {
            model = fio_sim::entity_rows::turned_on(d.q, model);
            for k in 0..3 {
                model[12 + k] = d.at[k] as f32;
            }
            inverse = box_inverse(&model);
        }
        let row = &mut self.rows[i];
        if row.model != model {
            (row.model, row.inverse) = (model, inverse);
            self.wrote(i);
        }
    }

    /// Every layer's pixels, at the side that holds the largest image
    /// (`image_side`, `budget_side`).
    fn paint_layers(&mut self, keys: &[Layer], textures: &mut Textures) {
        let mut largest = MIN_SIDE;
        for k in keys {
            let name = match k {
                Layer::Image(n) => n,
                Layer::Words(w) => {
                    largest = largest.max(MAX_SIDE / 2);
                    &w.image
                }
            };
            if let Some(i) = self.image(name, textures) {
                largest = largest.max(i.size.0.max(i.size.1));
            }
        }
        let mut side = largest.next_power_of_two().min(MAX_SIDE);
        while side > MIN_SIDE && keys.len() as u64 * (side as u64 * side as u64) * 16 / 3 > BUDGET {
            side /= 2;
        }
        // The images' own layers first, on every core.
        let new: Vec<(Layer, Arc<Image>)> = keys
            .iter()
            .filter(|k| !self.drawn.contains_key(&((*k).clone(), side)))
            .filter_map(|k| match k {
                Layer::Image(n) => Some((k.clone(), self.images.get(n)?.clone()?)),
                Layer::Words(_) => None,
            })
            .collect();
        let made = fio_par::map(&new, 2, |(_, i)| unstretched(i, side));
        for ((k, _), px) in new.into_iter().zip(made) {
            self.drawn.insert((k, side), px);
        }
        let mut drawn = HashMap::new();
        self.layers = keys
            .iter()
            .map(|k| {
                let id = (k.clone(), side);
                let made = self
                    .drawn
                    .remove(&id)
                    .unwrap_or_else(|| self.pixels(k, side, textures));
                drawn.insert(id, made.clone());
                made.0
            })
            .collect();
        self.drawn = drawn;
        self.side = side;
        self.layers_version += 1;
    }

    fn pixels(&mut self, k: &Layer, side: u32, textures: &mut Textures) -> Pixels {
        match k {
            Layer::Image(name) => match self.image(name, textures) {
                Some(i) => unstretched(&i, side),
                None => (Arc::new(vec![0; (side * side * 4) as usize]), [1.0; 2]),
            },
            Layer::Words(w) => {
                // `_plate`: the image across the whole layer.
                let mut px = match self.image(&w.image, textures) {
                    Some(i) => resized(&i, side, side),
                    None => vec![0; (side * side * 4) as usize],
                };
                if let Some(font) = self.font(&w.font, textures) {
                    draw_words(&mut px, side, w, &font);
                }
                (Arc::new(px), [1.0; 2])
            }
        }
    }

    /// Decode the images `slots`' decals name that are not known yet, on
    /// every core (what [`Self::image`] would do one by one).
    fn read_images(&mut self, world: &World, slots: &[u32], textures: &mut Textures) {
        let t = &world.things;
        let decals = slots
            .iter()
            .filter_map(|&s| t.slot_row(s))
            .filter(|&r| &*t.kind[r] == fio_editor::decal_edit::KIND && !t.hidden(r));
        let mut names: Vec<String> = Vec::new();
        for r in decals {
            let props = &t.props[r];
            let name = words_of(props).map_or_else(|| image_name(props), |w| w.image);
            let known = self.images.contains_key(&name) || names.contains(&name);
            if !known && !name.is_empty() && name != ".." {
                names.push(name);
            }
        }
        if names.len() >= 2 {
            self.read(names, textures);
        }
    }

    /// Decode these images now, for decals that will name them.
    pub fn precache(&mut self, names: Vec<String>, textures: &mut Textures) {
        let new = |n: &String| !n.is_empty() && n != ".." && !self.images.contains_key(n);
        let names: Vec<String> = names.into_iter().filter(new).collect();
        self.read(names, textures);
    }

    fn read(&mut self, names: Vec<String>, textures: &mut Textures) {
        let read: Vec<Option<Vec<u8>>> = names
            .iter()
            .map(|n| textures.asset_bytes(&format!("{FOLDER}/{n}")))
            .collect();
        let made = fio_par::map_owned(read, 2, |b| decode_image(&b?));
        for (name, image) in names.into_iter().zip(made) {
            self.keep(name, image);
        }
    }

    /// An image in `textures/decals`, decoded once. An empty name, or one
    /// that is not a plain file name, is none.
    fn image(&mut self, name: &str, textures: &mut Textures) -> Option<Arc<Image>> {
        if name.is_empty() || name == ".." {
            return None;
        }
        if let Some(i) = self.images.get(name) {
            return i.clone();
        }
        let found = textures
            .asset_bytes(&format!("{FOLDER}/{name}"))
            .and_then(|b| decode_image(&b));
        self.keep(name.to_string(), found)
    }

    fn keep(&mut self, name: String, found: Option<Image>) -> Option<Arc<Image>> {
        let found = found.and_then(|i| {
            self.held.push(fio_sim::pictures::hold(i.rgba.len())?);
            Some(Arc::new(i))
        });
        self.images.insert(name, found.clone());
        found
    }

    /// `_load_font`: the font's file, else Fio UI's.
    fn font(&mut self, name: &str, textures: &mut Textures) -> Option<FontArc> {
        if let Some(f) = self.fonts.get(name) {
            return f.clone();
        }
        let root = textures.root().to_path_buf();
        let found = fio_sim::decal_text::load_font(&root, name, |file| {
            FontArc::try_from_vec(textures.asset_bytes(file)?).ok()
        });
        self.fonts.insert(name.to_string(), found.clone());
        found
    }

    /// `_decal_light`: an emissive decal's light (one not hidden), from its face: its image's
    /// main colour times its tint.
    pub fn light_of(
        &mut self,
        pos: [f64; 3],
        props: &Map,
        textures: Option<&mut Textures>,
    ) -> Option<crate::scene::LightRow> {
        if !is_emissive(props) {
            return None;
        }
        let name = image_name(props);
        if fio_entities::env::is_wet_image(&name) {
            return None;
        }
        let colour = match self.colours.get(&name) {
            Some(c) => *c,
            None => {
                let c = textures
                    .and_then(|t| self.image(&name, t))
                    .map_or([1.0; 3], |i| dominant_colour(&i));
                self.colours.insert(name, c);
                c
            }
        };
        let tint = tint_of(props.get("tint"));
        let f = throw(props);
        let at = [
            pos[0] - f.x * LIGHT_STANDOFF,
            pos[1] - f.y * LIGHT_STANDOFF,
            pos[2] - f.z * LIGHT_STANDOFF,
        ];
        let at = at.map(|v| v as f32);
        let mut row = [0.0; 16];
        row[..3].copy_from_slice(&at);
        row[3] = number(props, "emissive_intensity", 1.0).max(0.0) as f32;
        for k in 0..3 {
            row[4 + k] = (colour[k] * tint[k]) as f32;
        }
        row[7] = number(props, "emissive_radius", 256.0).max(0.01) as f32;
        row[8..11].copy_from_slice(&at);
        Some(row)
    }
}

/// `dominant_colour(name)`: the mean of the fullest of 512 coarse colour
/// bins, each pixel weighed by its alpha, read at 64 pixels.
fn dominant_colour(img: &Image) -> [f64; 3] {
    let (w, h) = img.size;
    let k = (64.0 / w.max(h).max(1) as f64).min(1.0);
    let small = |v: u32| ((v as f64 * k).round() as u32).max(1);
    let px = resized(img, small(w), small(h));
    let mut bins = vec![[0.0f64; 4]; 512];
    for p in px.chunks_exact(4) {
        let a = p[3] as f64 / 255.0;
        let bin =
            &mut bins[(p[0] as usize >> 5) * 64 + (p[1] as usize >> 5) * 8 + (p[2] as usize >> 5)];
        for c in 0..3 {
            bin[c] += p[c] as f64 * a;
        }
        bin[3] += a;
    }
    let mut best = [0.0; 4];
    for b in bins {
        if b[3] > best[3] {
            best = b;
        }
    }
    if best[3] <= 1e-6 {
        return [1.0; 3];
    }
    [0, 1, 2].map(|c| (best[c] / (best[3] * 255.0)).clamp(0.0, 1.0))
}

fn resized(img: &Image, w: u32, h: u32) -> Vec<u8> {
    if img.size == (w, h) {
        return img.rgba.clone();
    }
    match image::RgbaImage::from_raw(img.size.0, img.size.1, img.rgba.clone()) {
        Some(i) => crate::resample::resize(&i, w, h, crate::resample::Kernel::Lanczos3).into_raw(),
        None => vec![0; (w * h * 4) as usize],
    }
}

/// `_unstretched_layer`: the image from the layer's corner with its aspect
/// kept, its longer side the layer's, the rest its edge pixels repeated.
fn unstretched(img: &Image, side: u32) -> Pixels {
    let fit = side as f64 / img.size.0.max(img.size.1).max(1) as f64;
    let fitted = |v: u32| ((v as f64 * fit).round() as u32).clamp(1, side);
    let (w, h) = (fitted(img.size.0), fitted(img.size.1));
    let px = resized(img, w, h);
    let mut out = Vec::with_capacity((side * side * 4) as usize);
    for y in 0..side.min(h) {
        let row = &px[(y * w * 4) as usize..((y + 1) * w * 4) as usize];
        out.extend_from_slice(row);
        let last: [u8; 4] = row[row.len() - 4..].try_into().expect("a pixel");
        for _ in w..side {
            out.extend_from_slice(&last);
        }
    }
    let last = out[out.len() - (side * 4) as usize..].to_vec();
    for _ in h..side {
        out.extend_from_slice(&last);
    }
    (
        Arc::new(out),
        [w as f32 / side as f32, h as f32 / side as f32],
    )
}

/// The words laid out at a size: each line's start and glyphs, and the ink
/// box of them all (`multiline_textbbox`, `align='center'`).
struct Laid {
    glyphs: Vec<ab_glyph::Glyph>,
    ink: [f32; 4],
}

fn lay(font: &FontArc, px: f32, lines: &[&str], stroke: f32) -> Laid {
    // Pillow's size is the em's.
    let upem = font.units_per_em().unwrap_or(1000.0);
    let scale = PxScale::from(px * font.height_unscaled() / upem);
    let sf = font.as_scaled(scale);
    // A line under the last: "A"'s foot, the stroke, and a fifth of the size.
    let advance = sf.ascent() + 2.0 * stroke + (px * 0.2).round();
    let mut rows: Vec<(Vec<ab_glyph::Glyph>, f32)> = Vec::new();
    for (k, line) in lines.iter().enumerate() {
        let (mut x, mut prev, mut glyphs) = (0.0, None, Vec::new());
        for ch in line.chars() {
            let id = sf.glyph_id(ch);
            if let Some(p) = prev {
                x += sf.kern(p, id);
            }
            glyphs.push(id.with_scale_and_position(
                scale,
                ab_glyph::point(x, sf.ascent() + k as f32 * advance),
            ));
            x += sf.h_advance(id);
            prev = Some(id);
        }
        rows.push((glyphs, x));
    }
    let widest = rows.iter().fold(0.0f32, |m, r| m.max(r.1));
    let mut out = Laid {
        glyphs: Vec::new(),
        ink: [f32::MAX, f32::MAX, f32::MIN, f32::MIN],
    };
    for (glyphs, w) in rows {
        for mut g in glyphs {
            g.position.x += (widest - w) / 2.0;
            if let Some(o) = font.outline_glyph(g.clone()) {
                let b = o.px_bounds();
                let e = &mut out.ink;
                *e = [
                    e[0].min(b.min.x - stroke),
                    e[1].min(b.min.y - stroke),
                    e[2].max(b.max.x + stroke),
                    e[3].max(b.max.y + stroke),
                ];
            }
            out.glyphs.push(g);
        }
    }
    if out.ink[0] > out.ink[2] {
        out.ink = [0.0; 4];
    }
    out
}

/// The words over the layer (`layer_pixels`): laid out at the box's
/// proportions on a larger canvas, as large as fits, then scaled to it.
fn draw_words(px: &mut [u8], side: u32, w: &Words, font: &FontArc) {
    let text = w.text.replace("\\n", "\n");
    let text = text.trim_matches('\n');
    if text.trim().is_empty() {
        return;
    }
    let lines: Vec<&str> = text.split('\n').collect();
    let aspect = w.aspect as f32 / 100.0;
    let big = side * SUPERSAMPLE;
    let short = |v: f32| (v.round() as u32).max(16);
    let (cw, ch) = if aspect >= 1.0 {
        (big, short(big as f32 / aspect))
    } else {
        (short(big as f32 * aspect), big)
    };
    let scale = w.scale as f32 / 100.0;
    let (across, up) = (cw as f32 * FILL.0 * scale, ch as f32 * FILL.1 * scale);
    let weight = if w.font == HORNET { THICKEN } else { 0.0 };
    let measure = |px: f32| lay(font, px, &lines, (px * weight).round());
    let size = |l: &Laid| (l.ink[2] - l.ink[0], l.ink[3] - l.ink[1]);
    let first = size(&measure(100.0));
    let fit = (across / first.0.max(1.0)).min(up / first.1.max(1.0));
    let mut pt = (100.0 * fit).floor().max(4.0);
    let mut laid = measure(pt);
    while pt > 4.0 && (size(&laid).0 > across || size(&laid).1 > up) {
        pt -= (pt / 20.0).floor().max(1.0);
        laid = measure(pt);
    }
    let (iw, ih) = size(&laid);
    let dx = (cw as f32 - iw) / 2.0 - laid.ink[0] + w.offset.0 as f32 / 100.0 * cw as f32;
    let dy = (ch as f32 - ih) / 2.0 - laid.ink[1] - w.offset.1 as f32 / 100.0 * ch as f32;
    // The ink: coverage on the canvas.
    let mut ink = vec![0u8; (cw * ch) as usize];
    for mut g in laid.glyphs {
        g.position.x += dx;
        g.position.y += dy;
        if let Some(o) = font.outline_glyph(g) {
            let r = o.px_bounds();
            let (x0, y0) = (r.min.x as i64, r.min.y as i64);
            o.draw(|gx, gy, cov| {
                let (x, y) = (x0 + gx as i64, y0 + gy as i64);
                if x >= 0 && y >= 0 && x < cw as i64 && y < ch as i64 {
                    let c = &mut ink[(y as u32 * cw + x as u32) as usize];
                    *c = (*c).max((cov * 255.0).round() as u8);
                }
            });
        }
    }
    let stroke = (pt * weight).round();
    if stroke > 0.0 {
        thicken(&mut ink, cw as usize, ch as usize, stroke);
    }
    // A box filter down to the layer, over what is there.
    let paint = if w.white { 255.0 } else { 0.0 };
    for y in 0..side {
        let (y0, y1) = (
            y * ch / side,
            ((y + 1) * ch / side).max(y * ch / side + 1).min(ch),
        );
        for x in 0..side {
            let (x0, x1) = (
                x * cw / side,
                ((x + 1) * cw / side).max(x * cw / side + 1).min(cw),
            );
            let mut sum = 0u32;
            for yy in y0..y1 {
                let row = &ink[(yy * cw + x0) as usize..(yy * cw + x1) as usize];
                sum += row.iter().map(|&v| v as u32).sum::<u32>();
            }
            if sum == 0 {
                continue;
            }
            let a = sum as f32 / ((y1 - y0) * (x1 - x0)) as f32 / 255.0;
            let p = &mut px[((y * side + x) * 4) as usize..][..4];
            let under = p[3] as f32 / 255.0;
            let out = a + under * (1.0 - a);
            for c in &mut p[..3] {
                *c = ((paint * a + *c as f32 * under * (1.0 - a)) / out).round() as u8;
            }
            p[3] = (out * 255.0).round() as u8;
        }
    }
}

/// Widen the ink by `r` pixels all round (`stroke_width`): every pixel
/// within `r` of it (an exact distance, by rows then columns).
fn thicken(ink: &mut [u8], w: usize, h: usize, r: f32) {
    let reach = r.ceil() as i64 + 1;
    let far = (reach + 1) as f32;
    // Along each row, how far the nearest ink is.
    let mut across = vec![far; w * h];
    for y in 0..h {
        let row = &ink[y * w..(y + 1) * w];
        let out = &mut across[y * w..(y + 1) * w];
        let mut d = far;
        for x in 0..w {
            d = if row[x] >= 128 {
                0.0
            } else {
                (d + 1.0).min(far)
            };
            out[x] = d;
        }
        d = far;
        for x in (0..w).rev() {
            d = if row[x] >= 128 {
                0.0
            } else {
                (d + 1.0).min(far)
            };
            out[x] = out[x].min(d);
        }
    }
    for x in 0..w {
        for y in 0..h {
            let mut best = f32::MAX;
            for dy in -reach..=reach {
                let yy = y as i64 + dy;
                if yy >= 0 && (yy as usize) < h {
                    let a = across[yy as usize * w + x];
                    if a < far {
                        best = best.min(a * a + (dy * dy) as f32);
                    }
                }
            }
            if best < f32::MAX {
                let v = ((r + 0.5 - best.sqrt()).clamp(0.0, 1.0) * 255.0) as u8;
                let c = &mut ink[y * w + x];
                *c = (*c).max(v);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(text: &str) -> Map {
        match fio_json::parse(text).unwrap() {
            Value::Object(m) => m,
            _ => unreachable!(),
        }
    }

    #[test]
    fn tints_read_as_python_reads_them() {
        let t = |s: &str| tint_of(map(&format!("{{\"tint\": {s}}}")).get("tint"));
        assert_eq!(t("[0.5, 0.25, 1]"), [0.5, 0.25, 1.0]);
        assert_eq!(t("[255, 0, 51]"), [1.0, 0.0, 0.2]);
        assert_eq!(t("\"255 0, 51\""), [1.0, 0.0, 0.2]);
        assert_eq!(t("\"#ff0033\""), [1.0, 0.0, 0.2]);
        for bad in ["\"#f03\"", "\"red\"", "[1, 2]", "null", "\"\"", "3"] {
            assert_eq!(t(bad), [1.0; 3], "{bad}");
        }
    }

    #[test]
    fn an_image_keeps_its_shape_in_its_layer() {
        let img = Image {
            size: (4, 2),
            rgba: (0..32).map(|v| v as u8 * 8).collect(),
        };
        let (px, scale) = unstretched(&img, 4);
        assert_eq!(scale, [1.0, 0.5]);
        assert_eq!(&px[..32], &img.rgba[..]);
        // The rest repeats the last row.
        assert_eq!(&px[32..48], &img.rgba[16..]);
        assert_eq!(&px[48..64], &img.rgba[16..]);
    }

    #[test]
    fn words_fill_the_middle_and_stay_inside() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for (name, file) in fio_sim::decal_text::FONTS {
            let bytes = std::fs::read(root.join("assets/fonts").join(file)).unwrap();
            let font = FontArc::try_from_vec(bytes).unwrap();
            let props = map(&format!("{{\"text\": \"EXIT\\\\n12\", \"font\": \"{name}\", \"width\": 256, \"height\": 128, \"text_colour\": \"white\"}}"));
            let w = words_of(&props).unwrap();
            assert_eq!(
                (w.font.as_str(), w.white, w.aspect),
                (name.to_lowercase().as_str(), true, 200)
            );
            let side = 128u32;
            let mut px = vec![0u8; (side * side * 4) as usize];
            draw_words(&mut px, side, &w, &font);
            let (mut lo, mut hi) = ([side; 2], [0u32; 2]);
            for y in 0..side {
                for x in 0..side {
                    let p = &px[((y * side + x) * 4) as usize..][..4];
                    if p[3] > 60 {
                        assert_eq!(p[0], 255);
                        lo = [lo[0].min(x), lo[1].min(y)];
                        hi = [hi[0].max(x), hi[1].max(y)];
                    }
                }
            }
            let span = [0, 1].map(|k| (hi[k] - lo[k] + 1) as f32 / side as f32);
            assert!(
                span[0] <= FILL.0 + 0.02 && span[1] <= FILL.1 + 0.02,
                "{name}: {span:?}"
            );
            assert!(
                span[0] > FILL.0 * 0.85 || span[1] > FILL.1 * 0.85,
                "{name}: {span:?}"
            );
            for k in 0..2 {
                let middle = (hi[k] + lo[k] + 1) as f32 / 2.0;
                assert!(
                    (middle - side as f32 / 2.0).abs() < 2.5,
                    "{name}: {lo:?} {hi:?}"
                );
            }
        }
    }
}
