//! The entity table: the dense projection of `world.things` the renderer
//! draws from.
//!
//! Python reference: `engine/entity_table.py::EntityTable` (`begin_frame`,
//! `_reconcile`, `_apply_changes`, `refresh_rows`, `_resolve_row`,
//! `_resolve_pickup`, `intern_sprite`, `_intern_fight_frames`,
//! `intern_model_recipe`), fed by
//! `engine/logic_render.py::LogicRender.prepare_render_state` (which also
//! derives `visible_thing_slots`: every row, less the collected Props while
//! playing). The per-row resolvers are in [`crate::entity_rows`].
//!
//! ## Layout
//!
//! Python's table is what NumPy asks for: one array per field. This one is
//! laid out for who reads it (`DATA_LAYOUT.md`):
//!
//! * a dense column for each field that every row is filtered by
//!   (`class_bits`, `hidden`, `model_recipe`), and for each that both the
//!   sprites and the models draw with (`pos`, `alpha`);
//! * `matrix` on its own: 64 bytes, read for the models alone;
//! * one [`SpriteRow`] of 32 bytes for what only a sprite's row is built
//!   from, all of it read together;
//! * [`RowState`] for what only resolving a row reads, which no reader of
//!   the table pays for.
//!
//! What follows from a row's class and [`SPRITE_INPUTS`] alone is a
//! [`Look`], held once for all the rows that share it.
//!
//! The bytes of a digest are made from these rows by the tests
//! (`fio_diff::columns`), and only there.
//!
//! ## How it follows Python
//!
//! * One row per thing, in `world.things` row order (`EditorState.things`
//!   order). Python's are packed; here a row stays its thing's while others
//!   come and go (next part).
//! * A row is resolved when it enters the table and again when its thing
//!   changes. Python learns of changes from `engine.change_journal`; here a
//!   row remembers its thing's `(Handle, revision)` and position, so a
//!   property write (which bumps `ThingStore::revision`) re-resolves the
//!   row — the journal's `STATE` — and a bare move rewrites `pos` alone —
//!   its `MOVED`. Unchanged rows are never read past those three compares.
//! * Sprite and model recipes are interned in first-sight order, which is
//!   resolve order: slot order at the first reconcile, and within a row
//!   the row's sprite, the five Neon pickup faces the first time a weapon
//!   pickup is resolved, a live monster's eight facings, then its fight
//!   frames (shooting, shooting from eight facings, dead).
//! * `light_offset` (a LightVolume's source, an emissive decal's standoff)
//!   is folded into `pos`, and — as in Python — only from the first row
//!   that has one onwards (`EntityTable._light_offsets`): rows resolved
//!   before it keep their position exactly, later writes add the offset
//!   (`+ 0.0` for a row without one, which turns `-0.0` into `0.0`).
//!
//! ## Rows that keep their place
//!
//! A thing that comes takes a row after all the others, as it does in the
//! World, and one that goes leaves a gap: a blank row, not visible, of no
//! class. So each costs its own row and the lists it is in, and the rows are
//! in the map's order all the same. A row is no other thing's until the gaps
//! are squeezed out ([`EntityTable::rows_version`]): when they are a quarter
//! of the rows and more than [`MOST_GAPS`], when something was put in between
//! others (the editor's undo), or at a whole [`EntityTable::begin_frame`],
//! whose table is always packed: row for row the World's and Python's.
//! Which way was chosen, and by what figures: `DATA_LAYOUT.md`.
//!
//! ## Double buffering
//!
//! Python keeps two `EntityTable`s (`ThreadedGameState`'s read and write
//! buffers) and alternates them, each draining the journal on its own turn
//! and adopting the peer's rows and intern tables at a reconcile. Both hold
//! the same resolved rows after every publication (the oracle's intern
//! tables were dumped for both buffers on all eight trace maps and are
//! identical, and never grow after the first frame), so one table is kept
//! here. The intern tables belong to the table, which Python creates per
//! editor window: nothing is carried from one map to the next.
//!
//! ## Runtime state
//!
//! Columns that follow runtime state resolve to their at-rest values where
//! no session is given: `render_alpha` (`Prop._respawn_fade_alpha`),
//! `sprite_fixed_yaw` (`Prop._carry_sprite_yaw`;
//! a monster's `_sprite_up` gravity code is a property, resolved with its
//! row) and the Rotate animation's turn in `model_base_matrix`
//! (`Prop._rotate_angle`, `engine/prop_runtime.py`). The physics bodies' blended poses written over `pos` /
//! `model_base_matrix` between simulation steps
//! (`logic_render.overlay_body_positions`) are
//! `EntityTable::overlay_bodies`.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use fio_entities::class::Registry;
use fio_entities::EntityEnv;
use fio_json::{Map, Value};
use fio_world::change_log::ChangeLog;
use fio_world::{Handle, Kind, World};

use crate::entity_rows::{
    self as rows, ClassFacts, ModelRecipe, ModelTurn, MonsterState, PickupRow, SpriteRecipe,
    ENT_MONSTER, ENT_PROP, SPRITE_NONE,
};
use crate::session::PlaySession;
use crate::sight_fade::SightFade;

/// Every property a row's sprite recipes are a function of
/// (`sprite_candidates`, `_monster_sprite_candidates`, `icon_of`), with its
/// class.
pub(crate) const SPRITE_INPUTS: [&str; 15] = [
    "helmet",
    "tint",
    "dead",
    "is_shooting",
    "custom_dead",
    "custom_shoot",
    "custom_idle",
    "monster_type",
    "variant",
    "logic_type",
    "render_mode",
    "sprite_path",
    "collect_enabled",
    "collect_type",
    "collect_item",
];

/// What only a sprite's row is built from.
#[derive(Clone, Copy, Debug)]
struct SpriteRow {
    /// `monster_angle` (degrees, 0 = +Z, 90 = +X).
    angle: f64,
    /// `sprite_size` (width, height).
    size: [f32; 2],
    /// `sprite_key_id` ([`SPRITE_NONE`]: none).
    key: i32,
    /// `sprite_fixed_yaw` ([`FACES_CAMERA`]: faces the camera).
    fixed_yaw: f32,
    /// Packed actor-wound amount and pattern for the sprite shader (Rust
    /// only).
    wound: f32,
    /// The row's [`Look`], for a live monster's eight views.
    look: u32,
    /// What a Prop's pickup is drawn with.
    pickup: Option<PickupRow>,
}

/// `sprite_fixed_yaw` of a sprite that faces the camera.
const FACES_CAMERA: f32 = -10000.0;

/// `model_base_matrix` of a row without a model.
const NO_MODEL: [f32; 16] = {
    let mut m = [0.0; 16];
    m[15] = 1.0;
    m
};

impl SpriteRow {
    const NEW: SpriteRow = SpriteRow {
        angle: 0.0,
        size: [0.0; 2],
        key: 0,
        fixed_yaw: 0.0,
        wound: 0.0,
        look: NO_LOOK,
        pickup: None,
    };
}

/// What only resolving a row reads.
#[derive(Clone, Copy, Debug, Default)]
struct RowState {
    /// Index into [`Classes::facts`].
    class: u32,
    /// `Prop._rotate_angle` / `_rotate_axis` as last drawn.
    turn: ModelTurn,
    light_offset: [f64; 3],
    /// A gap: its thing went.
    gone: bool,
    /// A Prop row whose `collect_collected` is set.
    collected: bool,
    /// The flag was already set in the editor's frame. Python un-collects
    /// every Prop when Play starts (`Prop.reset_collection`, then
    /// `PropSession.start` rebuilds `collected_ids` from the properties);
    /// until the Prop session is ported a flag authored into the map is
    /// still set in Play here, and such a row is not in `collected_ids`.
    authored_collected: bool,
}

/// A row's sprites as its class and [`SPRITE_INPUTS`] give them. Rows of the
/// same class and inputs share one, so a row that goes back to a look it (or
/// another) had -- a monster that fires, then does not -- makes no recipe.
#[derive(Clone, Debug)]
struct Look {
    class: u32,
    inputs: [Option<Value>; SPRITE_INPUTS.len()],
    key: i32,
    /// A live monster's eight view recipes (`sprite_direction_ids`).
    views: Option<[i32; 8]>,
}

/// The look of a row not resolved yet.
const NO_LOOK: u32 = u32::MAX;

impl Look {
    fn is_of(&self, class: u32, props: &Map) -> bool {
        self.class == class
            && SPRITE_INPUTS.iter().zip(&self.inputs).all(|(key, was)| {
                match (props.get(key), was) {
                    (Some(now), Some(was)) => same_value(now, was),
                    (now, was) => now.is_none() && was.is_none(),
                }
            })
    }
}

/// Whether two property values are the same one, numbers by their bits: a
/// NaN is itself, or a row that holds one would have a new look every frame.
fn same_value(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Float(a), Value::Float(b)) => a.same_bits(b),
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same_value(a, b))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .zip(b.iter())
                    .all(|((k, a), (l, b))| k == l && same_value(a, b))
        }
        _ => a == b,
    }
}

/// The looks seen so far, found by a hash of what they are made from.
#[derive(Clone, Debug, Default)]
struct Looks {
    list: Vec<Look>,
    by_hash: HashMap<u64, Vec<u32>>,
}

impl Looks {
    fn hash(class: u32, props: &Map) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::hash::DefaultHasher::new();
        class.hash(&mut h);
        for key in SPRITE_INPUTS {
            // Enough to tell most apart: what is found is compared whole.
            match props.get(key) {
                None => 0u8.hash(&mut h),
                Some(Value::Str(s)) => s.hash(&mut h),
                Some(Value::Bool(b)) => b.hash(&mut h),
                Some(Value::Int(i)) => i.hash(&mut h),
                Some(_) => 1u8.hash(&mut h),
            }
        }
        h.finish()
    }
}

/// Whether two values have the same bits, so that a NaN is itself and
/// `-0.0` is not `0.0`: what is drawn changes when the bits do.
trait SameBits {
    fn same_bits(&self, other: &Self) -> bool;
}
impl SameBits for f32 {
    #[inline]
    fn same_bits(&self, other: &Self) -> bool {
        self.to_bits() == other.to_bits()
    }
}
impl SameBits for f64 {
    #[inline]
    fn same_bits(&self, other: &Self) -> bool {
        self.to_bits() == other.to_bits()
    }
}
impl<T: SameBits, const N: usize> SameBits for [T; N] {
    #[inline]
    fn same_bits(&self, other: &Self) -> bool {
        self.iter()
            .zip(other)
            .fold(true, |same, (a, b)| same & a.same_bits(b))
    }
}
macro_rules! same_bits_by_eq {
    ($($t:ty),*) => {$(impl SameBits for $t {
        #[inline]
        fn same_bits(&self, other: &Self) -> bool {
            self == other
        }
    })*};
}
same_bits_by_eq!(bool, u8, u16, u32, i32);

/// Dense ids in first-sight order (`dict` + `list` in Python).
#[derive(Clone, Debug)]
struct Interner<K> {
    ids: HashMap<K, i32>,
    /// The keys by id (`sprite_recipes()` / `model_recipes()`).
    list: Vec<K>,
}

impl<K> Default for Interner<K> {
    fn default() -> Self {
        Interner {
            ids: HashMap::new(),
            list: Vec::new(),
        }
    }
}

impl<K: Eq + std::hash::Hash + Clone> Interner<K> {
    fn get(&self, key: &K) -> Option<i32> {
        self.ids.get(key).copied()
    }
    fn intern(&mut self, key: K) -> i32 {
        if let Some(&id) = self.ids.get(&key) {
            return id;
        }
        let next = self.list.len() as i32;
        self.list.push(key.clone());
        self.ids.insert(key, next);
        next
    }
    fn len(&self) -> usize {
        self.list.len()
    }
}

/// Per-class facts, resolved once per (type token, adopted?) pair.
#[derive(Clone, Default)]
struct Classes {
    registry: Option<Arc<Registry>>,
    facts: Vec<Arc<ClassFacts>>,
    /// Kind -> index into `facts`, for those whose class does not depend on
    /// the properties.
    by_kind: [Option<u32>; Kind::COUNT],
    /// The same by type token, of [`Kind::Other`].
    by_token: HashMap<Box<str>, u32>,
}

impl Classes {
    fn index(&mut self, kind: Kind, token: &str, props: &Map) -> u32 {
        // (A plain Prop may be adopted as prop_physics by its properties.)
        let known = match kind {
            Kind::Prop => None,
            Kind::Other => self.by_token.get(token).copied(),
            _ => self.by_kind[kind as usize],
        };
        if let Some(i) = known {
            return i;
        }
        let registry = self
            .registry
            .get_or_insert_with(|| Arc::new(Registry::core(EntityEnv::default())));
        let facts = rows::class_of(registry, token, props);
        let i = match self.facts.iter().position(|f| **f == facts) {
            Some(i) => i as u32,
            None => {
                self.facts.push(Arc::new(facts));
                (self.facts.len() - 1) as u32
            }
        };
        match kind {
            Kind::Prop => {}
            Kind::Other => _ = self.by_token.insert(token.into(), i),
            _ => self.by_kind[kind as usize] = Some(i),
        }
        i
    }
}

/// What a row last read of its thing: enough to tell a change without
/// reading the thing's properties.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Source {
    handle: Handle,
    revision: u32,
    pos: [u64; 3],
}

/// No thing's.
const NO_SOURCE: Source = Source {
    handle: Handle {
        slot: u32::MAX,
        gen: u32::MAX,
    },
    revision: 0,
    pos: [0; 3],
};

/// No row.
const NO_ROW: u32 = u32::MAX;

/// So many gaps are left whatever the size of the map: squeezing them out has
/// every reader look at everything, and a loop over a blank row is a
/// nanosecond or two.
pub const MOST_GAPS: usize = 1024;

/// The entity table and its change-detection state.
#[derive(Clone, Default)]
pub struct EntityTable {
    /// Rows, gaps included.
    count: usize,
    /// The gaps, in order.
    gaps: Vec<u32>,
    /// The row of each thing, by its slot in the World ([`NO_ROW`]: none).
    /// Whose row it is, `sources` says.
    place: Vec<u32>,
    /// Where the rows went when they were last numbered anew.
    renumbered: Vec<u32>,
    /// `World::thing_epoch` as of the last frame.
    thing_epoch: u64,
    // -- what the renderer reads, by row --
    class_bits: Vec<u16>,
    /// To be taken: a pickup, or a Prop that can be carried.
    to_take: Vec<bool>,
    hidden: Vec<bool>,
    /// By slot: what is live for the others of a match alone, and hidden
    /// here (`crate::streaming::bubble`). Whoever changes it names what went
    /// in or out among the next frame's changes.
    pub elsewhere: fio_world::fasthash::FastSet<u32>,
    /// `model_recipe_id` (-1: none).
    model_recipe: Vec<i32>,
    pos: Vec<[f64; 3]>,
    alpha: Vec<f32>,
    /// `model_base_matrix`, column-major.
    matrix: Vec<[f32; 16]>,
    sprite: Vec<SpriteRow>,
    /// The rows with an icon over their heads (`monster_alert`), by row.
    alerts: BTreeMap<u32, u8>,
    /// The monsters that leave a trail, or have a picture above them
    /// (`fio_ai::props`), by row.
    worn: BTreeMap<u32, (bool, String)>,
    /// Who gives off light, and in what colour.
    glowing: BTreeMap<u32, [f32; 3]>,
    /// The pickups that do not show how long they are away (`respawn_timer`
    /// off), by row.
    uncounted: BTreeMap<u32, ()>,
    /// The Props that fade by where the viewer stands, by row, and how solid
    /// each is now (`None`: not looked at yet).
    sights: BTreeMap<u32, (SightFade, Option<f64>)>,
    /// When they were last looked at.
    sights_at: f64,
    /// The rows written, for readers that patch what they built rather than
    /// rebuild it: see [`EntityTable::changes_since`]. Its version moves with
    /// every change to a row or to which are visible.
    changes: ChangeLog<u32>,
    /// Moves when the rows are numbered anew.
    rows_version: u64,
    // -- what resolving a row reads --
    sources: Vec<Source>,
    /// The world they are of (`World::identity`).
    world: u64,
    state: Vec<RowState>,
    looks: Looks,
    /// The things drawn turned (so leaving Play can put them back).
    turned: Vec<Handle>,
    /// A model turned while editing: the panel's Rotate preview.
    preview: Option<(Handle, ModelTurn)>,
    /// The Props drawn with a runtime alpha or sprite yaw (`crate::pickups`).
    prop_states: Vec<fio_world::Handle>,
    /// The monsters fading in as they arrive (`combat::Arrival`).
    arriving: Vec<fio_world::Handle>,
    /// The things drawn at a blended body pose last frame, by handle order
    /// (`overlay_body_positions`' `records`).
    blended: Vec<Handle>,
    /// Scratch for [`EntityTable::overlay_bodies`].
    poses: Poses,
    /// `EntityTable._light_offsets`.
    light_offsets: bool,
    sprites: Interner<SpriteRecipe>,
    models: Interner<ModelRecipe>,
    /// `EntityTable._pickup_neon_keys`.
    neon_keys: Option<[i32; 5]>,
    classes: Classes,
    /// Rows whose thing the last [`EntityTable::begin_frame`] read
    /// (`EntityTable.rows_read`): 0 on a frame in which nothing changed.
    rows_read: usize,
    /// Whether the last frame was of Play.
    play: bool,
}

impl std::fmt::Debug for EntityTable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EntityTable")
            .field("count", &self.count)
            .field("sprites", &self.sprites.len())
            .field("models", &self.models.len())
            .finish_non_exhaustive()
    }
}

/// Scratch of [`EntityTable::overlay_bodies`].
#[derive(Clone, Default)]
struct Poses {
    rows: Vec<usize>,
    origins: Vec<[f64; 3]>,
    turns: Vec<[f64; 4]>,
    now: Vec<Handle>,
}

#[inline]
fn pos_bits(world: &World, at: usize) -> [u64; 3] {
    world.things.pos[at].to_array().map(f64::to_bits)
}

/// Write a value of `row`, noting the row when its bits change.
macro_rules! put {
    ($table:ident, $row:expr, $at:expr, $value:expr) => {{
        let value = $value;
        if !$at.same_bits(&value) {
            $at = value;
            $table.wrote($row);
        }
    }};
}

/// A `glow` property's colour, `[r, g, b]` or "r g b" of 255: each part 0 to 1.
pub fn glow_of(v: &Value) -> Option<[f32; 3]> {
    let part = |c: f64| (c / 255.0).clamp(0.0, 1.0) as f32;
    let parts: Vec<f32> = match v {
        Value::Str(s) => s
            .split_whitespace()
            .map_while(|w| w.parse().ok())
            .map(part)
            .collect(),
        v => v
            .as_array()?
            .iter()
            .map_while(Value::as_f64)
            .map(part)
            .collect(),
    };
    parts.try_into().ok()
}

impl EntityTable {
    /// How many rows there are to go over, the gaps among them (which are of
    /// no class, hidden and not [`visible`](Self::visible)). After a whole
    /// [`EntityTable::begin_frame`], `EntityTable.count`: the things.
    pub fn count(&self) -> usize {
        self.count
    }

    /// How many things it has.
    pub fn len(&self) -> usize {
        self.count - self.gaps.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The row of a thing, if it has one.
    #[inline]
    pub fn row(&self, thing: Handle) -> Option<usize> {
        let row = *self.place.get(thing.slot as usize)? as usize;
        (self.sources.get(row)?.handle == thing).then_some(row)
    }

    /// Whose row it is (None: a gap).
    #[inline]
    pub fn handle(&self, row: usize) -> Option<Handle> {
        let gone = self.state.get(row)?.gone;
        (!gone).then(|| self.sources[row].handle)
    }

    /// The place of `row`'s thing among the things of the map: its row, were
    /// there no gaps.
    pub fn rank(&self, row: usize) -> usize {
        row - self.gaps.partition_point(|&gap| (gap as usize) < row)
    }

    /// The row that was `row` before the rows were last numbered anew
    /// ([`EntityTable::rows_version`]); None: its thing had gone.
    pub fn renumbered(&self, row: u32) -> Option<u32> {
        let now = *self.renumbered.get(row as usize)?;
        (now != NO_ROW).then_some(now)
    }

    /// Rows read from their things by the last frame.
    pub fn rows_read(&self) -> usize {
        self.rows_read
    }

    /// How many sprite and model recipes are interned.
    pub fn interned(&self) -> (usize, usize) {
        (self.sprites.len(), self.models.len())
    }

    /// Count a new table's versions from `at`, where no table a reader
    /// followed before has been.
    pub fn count_from(&mut self, at: u64) {
        self.changes.count_from(at);
    }

    /// Bumped by every change to a column or the visible slots.
    pub fn version(&self) -> u64 {
        self.changes.version()
    }

    /// Moves when the rows are numbered anew. Until then a row is its own
    /// thing's, or once that has gone nobody's: who keeps something by row
    /// drops it with a row that has no [`handle`](Self::handle).
    pub fn rows_version(&self) -> u64 {
        self.rows_version
    }

    /// The interned sprite recipes, by `sprite_key_id` (`sprite_recipes()`).
    pub fn sprite_recipes(&self) -> &[SpriteRecipe] {
        &self.sprites.list
    }

    /// The interned model recipes, by `model_recipe_id` (`model_recipes()`).
    pub fn model_recipes(&self) -> &[ModelRecipe] {
        &self.models.list
    }

    /// A live monster's eight view recipes (`sprite_direction_ids[slot]`),
    /// or None.
    pub fn sprite_directions(&self, slot: usize) -> Option<[i32; 8]> {
        let look = self.sprite.get(slot)?.look;
        self.looks.list.get(look as usize)?.views
    }

    /// `pos[slot]`.
    #[inline]
    pub fn pos(&self, slot: usize) -> [f64; 3] {
        self.pos[slot]
    }
    /// `hidden[slot]`.
    #[inline]
    pub fn hidden(&self, slot: usize) -> bool {
        self.hidden[slot]
    }
    /// `class_bits[slot]`.
    #[inline]
    pub fn class_bits(&self, slot: usize) -> u16 {
        self.class_bits[slot]
    }
    /// Whether someone may take what is in `slot`: a pickup, or a Prop that
    /// can be carried.
    #[inline]
    pub fn to_take(&self, slot: usize) -> bool {
        self.to_take[slot]
    }
    /// `sprite_key_id[slot]` (-1: none).
    #[inline]
    pub fn sprite_key(&self, slot: usize) -> i32 {
        self.sprite[slot].key
    }
    /// `sprite_size[slot]` (width, height).
    #[inline]
    pub fn sprite_size(&self, slot: usize) -> [f32; 2] {
        self.sprite[slot].size
    }
    /// `monster_angle[slot]` (degrees, 0 = +Z, 90 = +X).
    #[inline]
    pub fn monster_angle(&self, slot: usize) -> f64 {
        self.sprite[slot].angle
    }
    /// `model_base_matrix[slot]` (column-major).
    #[inline]
    pub fn model_base_matrix(&self, slot: usize) -> [f32; 16] {
        self.matrix[slot]
    }
    /// `render_alpha[slot]`.
    #[inline]
    pub fn render_alpha(&self, slot: usize) -> f32 {
        self.alpha[slot]
    }
    /// `sprite_fixed_yaw[slot]` (-10000: faces the camera).
    #[inline]
    pub fn sprite_fixed_yaw(&self, slot: usize) -> f32 {
        self.sprite[slot].fixed_yaw
    }
    /// Packed actor-wound amount and per-actor pattern.
    #[inline]
    pub fn sprite_wound(&self, slot: usize) -> f32 {
        self.sprite[slot].wound
    }
    /// `alert_slots()` with `monster_alert`: the monsters with an icon over
    /// their heads (1 heard, 2 seen, 3 investigating, 4 lost). Nothing is
    /// read while there is none.
    pub fn alerts(&self) -> impl Iterator<Item = (usize, u8)> + '_ {
        self.alerts.iter().map(|(&row, &a)| (row as usize, a))
    }
    /// The monsters that leave a flyer's trail though they may walk, or have
    /// a picture above their heads.
    pub fn worn(&self) -> impl Iterator<Item = (usize, bool, &str)> + '_ {
        let all = self.worn.iter();
        all.map(|(&row, (trail, above))| (row as usize, *trail, &**above))
    }
    /// The monsters and pickups that give off light, and its colour.
    pub fn glowing(&self) -> impl Iterator<Item = (usize, [f32; 3])> + '_ {
        self.glowing.iter().map(|(&row, &c)| (row as usize, c))
    }
    /// Whether the pickup in `row` shows how long it is still away.
    pub fn counts(&self, row: usize) -> bool {
        !self.uncounted.contains_key(&(row as u32))
    }
    /// What the pickup in `slot` is drawn with (None: not one).
    #[inline]
    pub fn pickup(&self, slot: usize) -> Option<PickupRow> {
        self.sprite[slot].pickup
    }
    /// `model_recipe_id[slot]` (-1: none).
    #[inline]
    pub fn model_recipe_id(&self, slot: usize) -> i32 {
        self.model_recipe[slot]
    }
    /// Whether `slot` is one of the visible slots (`visible_thing_slots`):
    /// all are, but the Props collected in Play (and the gaps).
    #[inline]
    pub fn visible(&self, slot: usize) -> bool {
        let s = &self.state[slot];
        !s.gone && !(self.play && s.collected && !s.authored_collected)
    }
    /// The visible slots, in order.
    pub fn visible_slots(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.count).filter(|&slot| self.visible(slot))
    }

    /// The Props that fade by where the viewer stands (`crate::sight_fade`), as
    /// the eye at `eye` sees them `now` seconds on: in Play. As placed, as
    /// solid as each may be, while editing. One that is coming back or in
    /// somebody's hands keeps that fade.
    pub fn fade_by_sight(&mut self, eye: [f64; 3], now: f64, play: bool) {
        if self.sights.is_empty() {
            return;
        }
        let dt = now - self.sights_at;
        self.sights_at = now;
        let mut sights = std::mem::take(&mut self.sights);
        for (&row, (fade, seen)) in &mut sights {
            let row = row as usize;
            let there = match play {
                true => fade.at(self.pos[row], eye),
                false => fade.most(),
            };
            // (At once where it was not looked at, as after a load.)
            let from = seen.filter(|_| play && (0.0..1.0).contains(&dt));
            let shown = from.map_or(there, |from| fade.step(from, there, dt));
            *seen = Some(shown);
            let handle = self.sources[row].handle;
            if !self.prop_states.contains(&handle) && !self.arriving.contains(&handle) {
                put!(self, row, self.alpha[row], shown as f32);
            }
        }
        self.sights = sights;
    }

    /// Note that `row` was written.
    #[inline]
    fn wrote(&mut self, row: usize) {
        self.changes.note(row as u32);
    }

    /// The rows written since the table was at `version`: `Some(rows)`
    /// (possibly repeated, never missing one), or `None` when the reader must
    /// look at every row (it is too far behind, or the rows were numbered
    /// anew). A thing that came or went is a row written.
    pub fn changes_since(&self, version: u64) -> Option<&[u32]> {
        self.changes.since(version)
    }

    /// `self.pos[slot] = thing.pos`, plus the row's light offset once any
    /// row has had one.
    fn write_pos(&mut self, world: &World, row: usize, at: usize) {
        let mut pos = world.things.pos[at].to_array();
        if self.light_offsets {
            let offset = self.state[row].light_offset;
            for (p, o) in pos.iter_mut().zip(offset) {
                *p += o;
            }
        }
        put!(self, row, self.pos[row], pos);
    }

    /// The sign over a monster's head: none over a dead or a hidden one.
    fn show_alert(&mut self, props: &Map, row: usize) {
        let alert = match self.class_bits[row] & ENT_MONSTER {
            0 => 0,
            _ if self.hidden[row] || props.get("dead").is_some_and(Value::truthy) => 0,
            _ => props.get("alert_icon").and_then(Value::as_i64).unwrap_or(0) as u8,
        };
        match alert {
            0 => self.alerts.remove(&(row as u32)),
            _ => self.alerts.insert(row as u32, alert),
        };
        if self.class_bits[row] & ENT_PROP != 0 {
            match fio_entities::prop::shows_respawn_timer(props) {
                false => drop(self.uncounted.insert(row as u32, ())),
                true if self.uncounted.is_empty() => {}
                true => drop(self.uncounted.remove(&(row as u32))),
            }
        }
        match SightFade::of(props).filter(|_| self.class_bits[row] & ENT_PROP != 0) {
            Some(fade) => {
                let now = self.sights.get(&(row as u32)).and_then(|s| s.1);
                self.sights.insert(row as u32, (fade, now));
            }
            None if self.sights.is_empty() => {}
            None => drop(self.sights.remove(&(row as u32))),
        }
        let trail = props.get(fio_ai::props::TRAIL).is_some_and(Value::truthy);
        let above = props.get(fio_ai::props::ABOVE).and_then(Value::as_str);
        let worn = trail || above.is_some_and(|a| !a.is_empty());
        let there = !self.hidden[row] && !props.get("dead").is_some_and(Value::truthy);
        if worn && there && self.class_bits[row] & ENT_MONSTER != 0 {
            let above = above.unwrap_or_default().to_string();
            self.worn.insert(row as u32, (trail, above));
        } else if !self.worn.is_empty() {
            self.worn.remove(&(row as u32));
        }
        let glow = props.get(fio_ai::props::GLOW).and_then(glow_of);
        match glow.filter(|_| there && self.class_bits[row] & (ENT_MONSTER | ENT_PROP) != 0) {
            Some(colour) => drop(self.glowing.insert(row as u32, colour)),
            None if self.glowing.is_empty() => {}
            None => drop(self.glowing.remove(&(row as u32))),
        }
    }

    /// Whether the thing at `at` in the World is hidden, or shown to others
    /// alone.
    fn hidden_here(&self, world: &World, at: usize) -> bool {
        let out = !self.elsewhere.is_empty();
        world.things.hidden(at) || out && self.elsewhere.contains(&world.things.handle(at).slot)
    }

    /// `refresh_rows` for one slot: `_resolve_row`, then the position. `at`:
    /// where its thing is in the World.
    fn resolve_row(&mut self, world: &World, row: usize, at: usize) {
        let props = &world.things.props[at];
        let class_index =
            (self.classes).index(world.things.kinds[at], &world.things.kind[at], props);
        self.state[row].class = class_index;
        let class = Arc::clone(&self.classes.facts[class_index as usize]);
        let class = &*class;

        let bits = rows::class_bits(class, props);
        put!(self, row, self.class_bits[row], bits);
        let yes = |key: &str| props.get(key).is_some_and(Value::truthy);
        let to_take = yes("collect_enabled") || yes("carry_enabled");
        put!(self, row, self.to_take[row], to_take);
        let hidden = self.hidden_here(world, at);
        put!(self, row, self.hidden[row], hidden);
        put!(
            self,
            row,
            self.sprite[row].size,
            rows::sprite_size(class, bits, props)
        );
        // `_render_alpha` / `_carry_sprite_yaw`: runtime Prop state, at rest
        // (a Prop's are put over these in `update`). A monster stood along
        // another up in a gravity volume (`fio_ai::gravity`): a code no
        // fixed yaw can be, which the sprite shader turns into that up.
        put!(self, row, self.alpha[row], 1.0);
        let fixed_yaw = match bits & ENT_MONSTER {
            0 => None,
            _ => fio_ai::gravity::sprite_up_code(props),
        };
        put!(
            self,
            row,
            self.sprite[row].fixed_yaw,
            fixed_yaw.map_or(FACES_CAMERA, |c| c as f32)
        );
        self.show_alert(props, row);
        let wounds = props
            .get("_wounds")
            .and_then(Value::as_i64)
            .unwrap_or(0)
            .clamp(0, 15);
        let handle = world.things.handle(at);
        let pattern = (handle.slot.wrapping_mul(0x9e37_79b9) ^ handle.gen.rotate_left(13)) % 16;
        let packed_wound = if wounds > 0 {
            2.0 * (wounds as f32 + 16.0 * pattern as f32)
        } else {
            0.0
        };
        put!(self, row, self.sprite[row].wound, packed_wound);

        // -- sprite identity, in Python's interning order --
        let look = self.look_of(row, class_index, class, bits, props);
        let views =
            |table: &Self, look: u32| table.looks.list.get(look as usize).and_then(|l| l.views);
        if views(self, self.sprite[row].look) != views(self, look) {
            self.wrote(row);
        }
        self.sprite[row].look = look;
        let pickup = match bits & ENT_PROP {
            0 => None,
            _ => PickupRow::of(props),
        };
        if self.sprite[row].pickup != pickup {
            self.sprite[row].pickup = pickup;
            self.wrote(row);
        }
        put!(
            self,
            row,
            self.sprite[row].key,
            self.looks.list[look as usize].key
        );
        put!(
            self,
            row,
            self.sprite[row].angle,
            rows::float_property(props, "angle", 0.0)
        );

        // -- model --
        let (recipe, matrix) = match rows::model_recipe(class, props) {
            Some(recipe) => (
                self.models.intern(recipe),
                rows::model_matrix(class, props, self.state[row].turn),
            ),
            None => (-1, NO_MODEL),
        };
        put!(self, row, self.model_recipe[row], recipe);
        put!(self, row, self.matrix[row], matrix);

        // -- light offset, then the position --
        let offset = rows::light_offset(class, bits, props);
        self.light_offsets |= offset.is_some();
        self.state[row].light_offset = offset.unwrap_or([0.0; 3]);
        self.write_pos(world, row, at);

        let collected =
            bits & ENT_PROP != 0 && props.get("collect_collected").is_some_and(Value::truthy);
        let was = self.visible(row);
        let state = &mut self.state[row];
        if !self.play {
            state.authored_collected = collected;
        } else if !collected {
            state.authored_collected = false;
        }
        state.collected = collected;
        if self.visible(row) != was {
            self.wrote(row);
        }
    }

    /// The [`Look`] of `row`: the one it has while its class and inputs
    /// stand, else the one of its new inputs, whose recipes are interned the
    /// first time it is seen.
    fn look_of(
        &mut self,
        row: usize,
        class_index: u32,
        class: &ClassFacts,
        bits: u16,
        props: &Map,
    ) -> u32 {
        let now = self.sprite[row].look;
        if self
            .looks
            .list
            .get(now as usize)
            .is_some_and(|l| l.is_of(class_index, props))
        {
            return now;
        }
        let hash = Looks::hash(class_index, props);
        let seen = self.looks.by_hash.get(&hash).into_iter().flatten();
        if let Some(&look) = seen
            .into_iter()
            .find(|&&l| self.looks.list[l as usize].is_of(class_index, props))
        {
            return look;
        }
        let mut key = match rows::sprite_candidates(class, props) {
            Some(recipe) if !recipe.is_empty() => self.sprites.intern(recipe),
            _ => SPRITE_NONE,
        };
        // `_resolve_pickup`: the default look is Neon, so a weapon pickup
        // shows its Neon face.
        if bits & ENT_PROP != 0 {
            if let Some(icon) = rows::icon_of(props) {
                let sprites = &mut self.sprites;
                let keys = self.neon_keys.get_or_insert_with(|| {
                    std::array::from_fn(|icon| sprites.intern(rows::neon_recipe(icon)))
                });
                key = keys[icon];
            }
        }
        let live_monster = bits & ENT_MONSTER != 0 && !props.get("dead").is_some_and(Value::truthy);
        let views = live_monster.then(|| {
            // `sprite_direction_ids`, then `_intern_fight_frames`.
            let recipe = |state, rotation| rows::monster_sprite_candidates(props, state, rotation);
            let views = std::array::from_fn(|i| {
                self.sprites
                    .intern(recipe(MonsterState::Live, Some(i as u8 + 1)))
            });
            let last = recipe(MonsterState::Shooting, Some(8));
            let dead = recipe(MonsterState::Dead, None);
            if self.sprites.get(&last).is_none() || self.sprites.get(&dead).is_none() {
                self.sprites.intern(recipe(MonsterState::Shooting, None));
                for rotation in 1..=8 {
                    self.sprites
                        .intern(recipe(MonsterState::Shooting, Some(rotation)));
                }
                self.sprites.intern(dead);
            }
            views
        });
        let look = self.looks.list.len() as u32;
        self.looks.list.push(Look {
            class: class_index,
            inputs: SPRITE_INPUTS.map(|key| props.get(key).cloned()),
            key,
            views,
        });
        self.looks.by_hash.entry(hash).or_default().push(look);
        look
    }

    /// The model matrix of a row as its thing has it.
    fn placed_matrix(&self, world: &World, row: usize, at: usize) -> [f32; 16] {
        let state = &self.state[row];
        rows::model_matrix(
            &self.classes.facts[state.class as usize],
            &world.things.props[at],
            state.turn,
        )
    }

    /// A model whose Rotate turn moved: its matrix alone
    /// (`_model_transform_columns` with the new `_rotate_angle`).
    fn turn(&mut self, world: &World, thing: Handle, turn: ModelTurn) {
        let (Some(row), Some(at)) = (self.row(thing), world.things.row(thing)) else {
            return;
        };
        if self.state[row].turn == turn {
            return;
        }
        self.state[row].turn = turn;
        if self.model_recipe[row] >= 0 {
            let placed = self.placed_matrix(world, row, at);
            put!(self, row, self.matrix[row], placed);
        }
    }

    /// Every row numbered anew as the World's are, with no gaps, carrying the
    /// rows whose thing is still in the world to their new slots
    /// (`_reconcile`: a survivor keeps its resolved columns). The others are
    /// left to be read.
    fn reconcile(&mut self, world: &World) {
        let n = world.things.len();
        // new slot -> old slot
        let from: Vec<Option<u32>> = (0..n)
            .map(|at| self.row(world.things.handle(at)).map(|row| row as u32))
            .collect();
        self.renumbered.clear();
        self.renumbered.resize(self.count, NO_ROW);
        for (src, row) in from.iter().zip(0..) {
            if let Some(src) = src {
                self.renumbered[*src as usize] = row;
            }
        }
        fn carry<T: Copy>(rows: &mut Vec<T>, from: &[Option<u32>], new: T) {
            *rows = from
                .iter()
                .map(|src| src.map_or(new, |src| rows[src as usize]))
                .collect();
        }
        carry(&mut self.class_bits, &from, 0);
        carry(&mut self.to_take, &from, false);
        carry(&mut self.hidden, &from, false);
        carry(&mut self.model_recipe, &from, 0);
        carry(&mut self.pos, &from, [0.0; 3]);
        carry(&mut self.alpha, &from, 0.0);
        carry(&mut self.matrix, &from, [0.0; 16]);
        carry(&mut self.sprite, &from, SpriteRow::NEW);
        let alerts = std::mem::take(&mut self.alerts);
        let renumbered = |(row, alert)| Some((self.renumbered(row)?, alert));
        self.alerts = alerts.into_iter().filter_map(renumbered).collect();
        let worn = std::mem::take(&mut self.worn);
        let renumbered = |(row, w)| Some((self.renumbered(row)?, w));
        self.worn = worn.into_iter().filter_map(renumbered).collect();
        let counts = std::mem::take(&mut self.uncounted);
        let glowing = std::mem::take(&mut self.glowing);
        let renumbered = |(row, c)| Some((self.renumbered(row)?, c));
        self.uncounted = counts.into_iter().filter_map(renumbered).collect();
        let renumbered = |(row, c)| Some((self.renumbered(row)?, c));
        self.glowing = glowing.into_iter().filter_map(renumbered).collect();
        let sights = std::mem::take(&mut self.sights);
        let renumbered = |(row, s)| Some((self.renumbered(row)?, s));
        self.sights = sights.into_iter().filter_map(renumbered).collect();
        carry(&mut self.state, &from, RowState::default());
        carry(&mut self.sources, &from, NO_SOURCE);
        self.place.clear();
        for row in 0..n {
            self.take_place(world.things.handle(row), row);
        }
        self.gaps.clear();
        self.count = n;
        self.rows_version += 1;
        self.changes.all();
    }

    /// `row` is `thing`'s: one it does not have yet is still to be read.
    fn take_place(&mut self, thing: Handle, row: usize) {
        let slot = thing.slot as usize;
        if self.place.len() <= slot {
            self.place.resize(slot + 1, NO_ROW);
        }
        self.place[slot] = row as u32;
        let source = &mut self.sources[row];
        if source.handle != thing {
            // (No row was ever read at this revision.)
            (source.handle, source.revision) = (thing, u32::MAX);
        }
    }

    /// A thing that came, put last in the World: a row of its own, still to
    /// be read.
    fn come(&mut self, thing: Handle) -> usize {
        let row = self.count;
        self.class_bits.push(0);
        self.to_take.push(false);
        self.hidden.push(false);
        self.model_recipe.push(0);
        self.pos.push([0.0; 3]);
        self.alpha.push(0.0);
        self.matrix.push([0.0; 16]);
        self.sprite.push(SpriteRow::NEW);
        self.state.push(RowState::default());
        self.sources.push(NO_SOURCE);
        self.count += 1;
        self.take_place(thing, row);
        self.wrote(row);
        row
    }

    /// A thing that went: its row is a gap.
    fn go(&mut self, thing: Handle) {
        let Some(row) = self.row(thing) else {
            return;
        };
        self.place[thing.slot as usize] = NO_ROW;
        self.class_bits[row] = 0;
        self.to_take[row] = false;
        self.hidden[row] = true;
        self.model_recipe[row] = -1;
        self.matrix[row] = NO_MODEL;
        self.sprite[row] = SpriteRow {
            key: SPRITE_NONE,
            ..SpriteRow::NEW
        };
        self.alerts.remove(&(row as u32));
        self.worn.remove(&(row as u32));
        self.uncounted.remove(&(row as u32));
        self.sights.remove(&(row as u32));
        self.glowing.remove(&(row as u32));
        self.state[row] = RowState {
            gone: true,
            ..RowState::default()
        };
        self.sources[row] = NO_SOURCE;
        let at = self.gaps.partition_point(|&gap| (gap as usize) < row);
        self.gaps.insert(at, row as u32);
        self.wrote(row);
    }

    /// `EntityTable.begin_frame` for this frame's things, then the visible
    /// slots of `prepare_render_state`. The table is packed after it: its rows
    /// are the World's.
    pub fn begin_frame(&mut self, world: &World, session: Option<&PlaySession>) {
        let things = &world.things;
        let n = things.len();
        self.rows_read = 0;
        self.changes.trim(self.count);
        self.note_play(session.is_some());
        self.thing_epoch = world.thing_epoch;
        if self.world != world.identity() {
            self.world = world.identity();
            // (No row was ever read at this revision.)
            self.sources.iter_mut().for_each(|s| s.revision = u32::MAX);
        }
        let same_rows = n == self.count
            && self.gaps.is_empty()
            && self
                .sources
                .iter()
                .enumerate()
                .all(|(row, source)| source.handle == things.handle(row));
        if !same_rows {
            self.reconcile(world);
        }
        for row in 0..n {
            self.refresh_row(world, row, row);
        }
        self.runtime_rows(world, session);
    }

    /// [`EntityTable::begin_frame`] for a frame in which only the things in
    /// `slots` changed (the World's things journal: `_apply_changes`): only
    /// those rows are read, and those of the things that came. The rest keep
    /// their rows, and those that went leave gaps.
    pub fn begin_frame_changes(
        &mut self,
        world: &World,
        session: Option<&PlaySession>,
        slots: &[u32],
    ) {
        let things = &world.things;
        let passed = match self.world == world.identity() {
            true if self.thing_epoch == world.thing_epoch => Some(Vec::new()),
            true => world.things_since(self.thing_epoch),
            false => None,
        };
        let Some(passed) = passed else {
            return self.begin_frame(world, session);
        };
        self.thing_epoch = world.thing_epoch;
        let mut came: Vec<(usize, usize)> = Vec::new();
        for &(thing, here) in &passed {
            match things.row(thing) {
                _ if !here => self.go(thing),
                Some(at) => came.push((self.come(thing), at)),
                // (Gone again since.)
                None => {}
            }
        }
        let squeeze = self.gaps.len() > MOST_GAPS.max(self.count / 4);
        if squeeze || self.len() != things.len() {
            return self.begin_frame(world, session);
        }
        self.rows_read = 0;
        self.changes.trim(self.count);
        self.note_play(session.is_some());
        let changed = |table: &Self, slot: u32| {
            let at = things.slot_row(slot)?;
            Some((table.row(things.handle(at))?, at))
        };
        if passed.is_empty() {
            for &slot in slots {
                if let Some((row, at)) = changed(self, slot) {
                    self.refresh_row(world, row, at);
                }
            }
        } else {
            // In the map's order, as a whole frame reads them: recipes are
            // numbered as they are first seen.
            came.extend(slots.iter().filter_map(|&slot| changed(self, slot)));
            came.sort_unstable();
            came.dedup();
            for (row, at) in came {
                self.refresh_row(world, row, at);
            }
            #[cfg(debug_assertions)]
            {
                let rows = (0..self.count).filter_map(|row| self.handle(row));
                debug_assert!(rows.eq((0..things.len()).map(|at| things.handle(at))));
            }
        }
        self.runtime_rows(world, session);
    }

    /// Whether Play is running: entering or leaving it changes which
    /// collected Props are visible.
    fn note_play(&mut self, play: bool) {
        if play != self.play {
            // (Once at Play's start and once at its end.)
            for row in 0..self.count {
                let s = &self.state[row];
                if s.collected && !s.authored_collected {
                    self.wrote(row);
                }
            }
            self.play = play;
        }
    }

    /// Re-read one row from its thing if it changed (`refresh_rows`): the
    /// whole row on a property write, the position alone on a bare move.
    fn refresh_row(&mut self, world: &World, row: usize, at: usize) {
        let things = &world.things;
        let source = self.sources[row];
        let handle = things.handle(at);
        let revision = things.revision[at];
        if source.handle != handle || source.revision != revision {
            self.rows_read += 1;
            self.resolve_row(world, row, at);
            self.sources[row] = Source {
                handle,
                revision,
                pos: pos_bits(world, at),
            };
        } else {
            let hidden = self.hidden_here(world, at);
            if self.hidden[row] != hidden {
                // Parked or brought back, which its record says nothing of.
                self.rows_read += 1;
                self.hidden[row] = hidden;
                self.wrote(row);
                self.show_alert(&things.props[at], row);
            }
            let pos = pos_bits(world, at);
            if source.pos != pos {
                self.rows_read += 1;
                self.write_pos(world, row, at);
                self.sources[row].pos = pos;
            }
        }
    }

    /// `logic_render.overlay_body_positions`: each physics body that moved
    /// in Soma's last step drawn where it is between that step and the next
    /// (`Soma::render_poses`) -- `pos` and `model_base_matrix` only, never
    /// the thing -- and the rows blended last frame and not this one put
    /// back where their things are.
    ///
    /// Between ticks (the app's frames) it is all that is on its way, as
    /// [`crate::motion`] has it.
    fn overlay_bodies(&mut self, world: &World, session: Option<&PlaySession>) {
        let things = &world.things;
        let mut poses = std::mem::take(&mut self.poses);
        poses.now.clear();
        match session {
            Some(s) if s.motion.on() => {
                for (handle, d) in s.motion.things() {
                    let (Some(row), Some(at)) = (self.row(handle), things.row(handle)) else {
                        continue;
                    };
                    poses.now.push(handle);
                    let mut pos = d.at;
                    if self.light_offsets {
                        let offset = self.state[row].light_offset;
                        pos = std::array::from_fn(|k| pos[k] + offset[k]);
                    }
                    put!(self, row, self.pos[row], pos);
                    if self.model_recipe[row] < 0 {
                        continue;
                    }
                    let state = &self.state[row];
                    let matrix = if d.body {
                        let facts = &self.classes.facts[state.class as usize];
                        let scale = rows::turnable_scale(facts, &things.props[at], state.turn);
                        rows::body_matrix(d.q, scale.unwrap_or([1.0; 3]))
                    } else {
                        rows::turned_on(d.q, self.placed_matrix(world, row, at))
                    };
                    put!(self, row, self.matrix[row], matrix);
                }
            }
            Some(s) => {
                let props = &s.props;
                props
                    .soma
                    .render_poses(&mut poses.rows, &mut poses.origins, &mut poses.turns);
                for k in 0..poses.rows.len() {
                    let Some(&handle) = props.things.get(poses.rows[k]) else {
                        continue;
                    };
                    let (Some(row), Some(at)) = (self.row(handle), things.row(handle)) else {
                        continue;
                    };
                    poses.now.push(handle);
                    put!(self, row, self.pos[row], poses.origins[k]);
                    let state = &self.state[row];
                    let facts = &self.classes.facts[state.class as usize];
                    let scale = rows::turnable_scale(facts, &things.props[at], state.turn);
                    let matrix = rows::body_matrix(poses.turns[k], scale.unwrap_or([1.0; 3]));
                    put!(self, row, self.matrix[row], matrix);
                }
            }
            None => {
                poses.rows.clear();
            }
        }
        poses.now.sort_unstable();
        for i in 0..self.blended.len() {
            let handle = self.blended[i];
            if poses.now.binary_search(&handle).is_ok() {
                continue;
            }
            let (Some(row), Some(at)) = (self.row(handle), things.row(handle)) else {
                continue;
            };
            // `pos[slot] = entity.pos`, then `_model_transform_columns`.
            if self.light_offsets && self.state[row].light_offset != [0.0; 3] {
                self.write_pos(world, row, at);
            } else {
                put!(self, row, self.pos[row], things.pos[at].to_array());
            }
            let facts = &self.classes.facts[self.state[row].class as usize];
            let matrix = match rows::model_recipe(facts, &things.props[at]) {
                Some(_) => self.placed_matrix(world, row, at),
                None => NO_MODEL,
            };
            put!(self, row, self.matrix[row], matrix);
        }
        std::mem::swap(&mut self.blended, &mut poses.now);
        self.poses = poses;
    }

    /// Whether Play has state the table draws that no thing holds (a
    /// Rotate animation turning, a Prop fading or carried), now or last
    /// frame: such a frame refreshes even with no thing changed.
    /// Turn `turn.0` as the panel's Rotate preview has it now, while not in
    /// Play; `None`: as placed.
    pub fn set_preview(&mut self, turn: Option<(Handle, ModelTurn)>) {
        self.preview = turn;
    }

    pub fn runtime_pending(&self, session: Option<&PlaySession>) -> bool {
        let busy = session.is_some_and(|s| {
            !s.gameplay.state.rotations.items().is_empty() || !s.pickups.render_states().is_empty()
        });
        let bodies = session.is_some_and(|s| match s.motion.on() {
            true => !s.motion.is_empty(),
            false => !s.props.soma.stepped.is_empty(),
        });
        busy || bodies
            || !self.turned.is_empty()
            || self.preview.is_some()
            || !self.prop_states.is_empty()
            || !self.arriving.is_empty()
            || session.is_some_and(|s| !s.gunfire.arrivals.is_empty())
            || !self.blended.is_empty()
    }

    /// The runtime state's columns, then the visible slots.
    fn runtime_rows(&mut self, world: &World, session: Option<&PlaySession>) {
        // The Rotate animation's turns (runtime state, not a property). What
        // was turned and is no more is put back as it was placed
        // (`_stop_rotations`).
        let was = std::mem::take(&mut self.turned);
        match session.map(|s| s.gameplay.state.rotations.items()) {
            Some(items) if !items.is_empty() => {
                for item in items {
                    // (One that is hidden is turned when it shows.)
                    if self.row(item.handle).is_some_and(|row| !self.hidden[row]) {
                        let mut turn = item.turn();
                        let motion = session.map(|s| &s.motion);
                        turn.angle = motion.map_or(turn.angle, |m| m.spin(item.was, turn.angle));
                        self.turn(world, item.handle, turn);
                    }
                    self.turned.push(item.handle);
                }
                if self.turned != was {
                    for h in was
                        .into_iter()
                        .filter(|h| !self.turned.contains(h))
                        .collect::<Vec<_>>()
                    {
                        self.turn(world, h, ModelTurn::default());
                    }
                }
            }
            rest => {
                let preview = self.preview.filter(|_| rest.is_none());
                for &h in &was {
                    if preview.is_none_or(|(turning, _)| turning != h) {
                        self.turn(world, h, ModelTurn::default());
                    }
                }
                if let Some((h, turn)) = preview {
                    self.turn(world, h, turn);
                    self.turned.push(h);
                }
            }
        }
        // A Prop's respawn fade and its yaw in the hands (`_render_alpha`,
        // `_carry_sprite_yaw`: runtime state too).
        let states = session.map_or(&[][..], |s| s.pickups.render_states());
        if !states.is_empty() || !self.prop_states.is_empty() {
            for i in 0..self.prop_states.len() {
                let handle = self.prop_states[i];
                if states.iter().any(|s| s.handle == handle) {
                    continue;
                }
                if let Some(row) = self.row(handle) {
                    put!(self, row, self.alpha[row], 1.0);
                    put!(self, row, self.sprite[row].fixed_yaw, FACES_CAMERA);
                }
            }
            self.prop_states.clear();
            for state in states {
                if let Some(row) = self.row(state.handle) {
                    put!(self, row, self.alpha[row], state.alpha);
                    put!(self, row, self.sprite[row].fixed_yaw, state.fixed_yaw);
                }
                self.prop_states.push(state.handle);
            }
        }
        // Who has just come fades in the same way.
        let arrivals = session.map_or(&[][..], |s| &s.gunfire.arrivals[..]);
        if !arrivals.is_empty() || !self.arriving.is_empty() {
            for handle in std::mem::take(&mut self.arriving) {
                if let Some(row) = self.row(handle) {
                    put!(self, row, self.alpha[row], 1.0);
                }
            }
            let now = session.map_or(0.0, |s| s.clock);
            for a in arrivals {
                let crate::combat::Comer::Thing(handle) = a.who else {
                    continue;
                };
                let there = a.there(now);
                if let (true, Some(row)) = (there < 1.0, self.row(handle)) {
                    put!(self, row, self.alpha[row], there as f32);
                    self.arriving.push(handle);
                }
            }
        }
        self.overlay_bodies(world, session);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fio_math::det;
    use fio_math::DVec3;

    fn world(things: &str) -> World {
        let doc = fio_json::parse(&format!(
            r#"{{"version":5,"brushes":[],"things":[{things}]}}"#
        ))
        .unwrap();
        World::from_level(&doc).unwrap()
    }

    const START: &str = r#"{"type":"playerstart","pos":[0,128,0],"properties":{"name":"Start","id":"s","angle":270.0}}"#;
    const LIGHT: &str = r#"{"type":"light","pos":[1,2,3],"properties":{"name":"L","id":"l"}}"#;
    const KEY: &str = r#"{"type":"prop_physics","pos":[4,5,6],"properties":{"name":"K","id":"k","render_mode":"billboard","sprite_path":"assets/sprites/bluekey.png","collect_enabled":true,"collect_type":"key","physics_enabled":true}}"#;
    const GUN: &str = r#"{"type":"prop_physics","pos":[7,8,9],"properties":{"name":"G","id":"g","render_mode":"billboard","sprite_path":"assets/sprites/gun2.png","collect_enabled":true,"collect_type":"item","collect_item":"gun2","physics_enabled":true}}"#;
    const MONSTER: &str =
        r#"{"type":"monster","pos":[0,0,0],"properties":{"name":"M","id":"m","angle":45.0}}"#;

    fn each<T>(t: &EntityTable, of: impl Fn(&EntityTable, usize) -> T) -> Vec<T> {
        (0..t.count()).map(|row| of(t, row)).collect()
    }

    fn sprite_keys(t: &EntityTable) -> Vec<i32> {
        each(t, EntityTable::sprite_key)
    }

    fn visible(t: &EntityTable) -> Vec<usize> {
        t.visible_slots().collect()
    }

    fn of(w: &World, session: Option<&PlaySession>) -> EntityTable {
        let mut t = EntityTable::default();
        t.begin_frame(w, session);
        t
    }

    /// Who has just come fades in over two seconds, as a pickup does; a Player
    /// Start says whether and in what colour.
    #[test]
    fn who_has_just_come_fades_in() {
        use crate::combat::{Arrival, Comer};
        let start = START.replace(r#""angle""#, r#""spawn_colour":[164,172,72],"angle""#);
        let mut w = world(&[&start, MONSTER].join(","));
        let mut s = PlaySession::start(&mut w).unwrap();
        let mut t = of(&w, Some(&s));
        let monster = w.things.handle(1);
        assert_eq!(t.render_alpha(1), 1.0);
        s.arrive(&w, Comer::Thing(monster), [500.0, 0.0, 0.0], [255; 3]);
        t.begin_frame(&w, Some(&s));
        assert_eq!(t.render_alpha(1), 0.0);
        s.clock += 1.0;
        t.begin_frame(&w, Some(&s));
        assert_eq!(t.render_alpha(1), 0.5);
        s.clock += 1.1;
        t.begin_frame(&w, Some(&s));
        assert_eq!(t.render_alpha(1), 1.0);
        // Back at the Player Start: in its colour, once.
        assert!(s.respawn_player(&w, 0, None) && s.respawn_player(&w, 0, None));
        let own = |a: &&Arrival| matches!(a.who, Comer::Player(_));
        let come: Vec<_> = s.gunfire.arrivals.iter().filter(own).collect();
        assert_eq!((come.len(), come[0].tint), (1, [164, 172, 72]));
        assert_eq!(s.gunfire.there(s.players[0].id, s.clock), 0.0);
        assert!(s.body_seen(0).unwrap().alpha < 0.01);
        // Each is heard once, and no other sound of who comes back.
        let heard = s.gameplay.state.sounds.iter().filter_map(|s| s.file());
        let heard: Vec<_> = heard.filter(|f| f.contains("spawn")).collect();
        assert_eq!(heard, [crate::sounds::ARRIVAL_SOUND; 2]);
        // Unticked: nothing.
        let mut off = Map::new();
        off.insert("spawn_effect", Value::Bool(false));
        assert_eq!(crate::entity_rows::spawn_effect(&off), None);
        // A side's own start has the side's colour, whatever is set there.
        use crate::entity_rows::{AVOCADO_SPAWN, ORANGE_SPAWN};
        off.insert("spawn_colour", Value::Str("#0000ff".into()));
        for (team, own) in [("red", ORANGE_SPAWN), ("blue", AVOCADO_SPAWN)] {
            off.insert("team", Value::Str(team.into()));
            assert_eq!(crate::entity_rows::spawn_effect(&off), Some(own));
        }
        assert_eq!(
            crate::entity_rows::spawn_effect(&Map::new()),
            Some([255; 3])
        );
    }

    #[test]
    fn a_prop_fades_for_the_eye_it_is_drawn_for() {
        const SIGN: &str = r#"{"type":"prop","pos":[0,270,0],"properties":{"name":"S","id":"n","render_mode":"model",
            "model_path":"a.obj","sight_fade":true,"sight_side":"below","sight_angle":40,"sight_time":0.5,"sight_opacity":0.8}}"#;
        let w = world(&[START, SIGN, KEY].join(","));
        let mut one = of(&w, None);
        let mut two = one.clone();
        let row = 1;
        let (below, above) = ([0.0, 0.0, 0.0], [0.0, 400.0, 0.0]);
        // Each player's table is their own.
        one.fade_by_sight(below, 1.0, true);
        two.fade_by_sight(above, 1.0, true);
        assert_eq!((one.render_alpha(row), two.render_alpha(row)), (0.8, 0.0));
        assert_eq!(one.render_alpha(2), 1.0, "the others do not fade");
        // Half its time on, half of it is gone, and the row was written.
        let seen = one.version();
        one.fade_by_sight(above, 1.25, true);
        assert_eq!(one.render_alpha(row), 0.4);
        assert_eq!(one.changes_since(seen), Some(&[row as u32][..]));
        one.fade_by_sight(above, 1.5, true);
        assert_eq!(one.render_alpha(row), 0.0);
        // Nothing more to write while it stays so.
        let seen = one.version();
        one.fade_by_sight(above, 1.6, true);
        assert_eq!(one.changes_since(seen), Some(&[][..]));
        // As placed while editing.
        one.fade_by_sight(above, 2.0, false);
        assert_eq!(one.render_alpha(row), 0.8);
    }

    /// What a row draws, by name (`{:?}` tells `-0.0` from `0.0`): the names
    /// of the fields in which two tables differ, over all rows.
    fn differs(a: &EntityTable, b: &EntityTable) -> Vec<&'static str> {
        assert_eq!(a.count(), b.count());
        let mut names = Vec::new();
        for r in 0..a.count() {
            for (x, y) in fields(a, r).into_iter().zip(fields(b, r)) {
                if x.1 != y.1 && !names.contains(&x.0) {
                    names.push(x.0);
                }
            }
        }
        if visible(a) != visible(b) {
            names.push("visible");
        }
        names
    }

    fn fields(t: &EntityTable, r: usize) -> [(&'static str, String); 12] {
        [
            ("pos", format!("{:?}", t.pos(r))),
            ("hidden", format!("{:?}", t.hidden(r))),
            ("class_bits", format!("{:?}", t.class_bits(r))),
            ("sprite_key", format!("{:?}", t.sprite_key(r))),
            ("sprite_size", format!("{:?}", t.sprite_size(r))),
            ("monster_angle", format!("{:?}", t.monster_angle(r))),
            ("matrix", format!("{:?}", t.model_base_matrix(r))),
            ("alpha", format!("{:?}", t.render_alpha(r))),
            ("fixed_yaw", format!("{:?}", t.sprite_fixed_yaw(r))),
            ("model_recipe", format!("{:?}", t.model_recipe_id(r))),
            ("directions", format!("{:?}", t.sprite_directions(r))),
            ("wound", format!("{:?}", t.sprite_wound(r))),
        ]
    }

    /// The row layout and intern order the oracle shows for Key_Test:
    /// lights share recipe 0, the key is 1, the PlayerStart draws no sprite
    /// and owns model recipe 0.
    #[test]
    fn publishes_rows_in_thing_order_with_first_sight_ids() {
        let w = world(&[LIGHT, KEY, START, LIGHT].join(","));
        let t = of(&w, None);
        assert_eq!(sprite_keys(&t), [0, 1, -1, 0]);
        assert_eq!(each(&t, EntityTable::model_recipe_id), [-1, -1, 0, -1]);
        assert_eq!(visible(&t), [0, 1, 2, 3]);
        assert_eq!(t.pos(1), [4.0, 5.0, 6.0]);
        assert_eq!(each(&t, EntityTable::monster_angle), [0.0, 0.0, 270.0, 0.0]);
        assert_eq!(each(&t, EntityTable::hidden), [false; 4]);
        let bits = each(&t, EntityTable::class_bits);
        assert_eq!(bits, [520, 304, 76, 520], "as the oracle's Key_Test dump");
    }

    /// `_resolve_pickup` under the default (Neon) look: the flat face is
    /// interned first, then the five Neon faces, and the row shows gun2's.
    #[test]
    fn weapon_pickup_shows_its_neon_face() {
        let w = world(&[LIGHT, GUN].join(","));
        let mut table = EntityTable::default();
        table.begin_frame(&w, None);
        assert_eq!(sprite_keys(&table), [0, 3]);
        assert_eq!(table.interned().0, 7);
    }

    /// A live monster interns its sprite, eight facings, then the fight
    /// frames (shooting, eight shooting facings, dead): 19 recipes.
    #[test]
    fn monster_interns_its_facings_and_fight_frames() {
        let w = world(MONSTER);
        let mut table = EntityTable::default();
        table.begin_frame(&w, None);
        assert_eq!(table.interned().0, 19);
        assert_eq!(sprite_keys(&table), [0]);
        assert_eq!(table.sprite_size(0), [128.0, 128.0]);
    }

    #[test]
    fn a_journalled_change_reads_only_its_rows() {
        let mut w = world(&[LIGHT, MONSTER, START].join(","));
        let mut changes = EntityTable::default();
        changes.begin_frame(&w, None);
        let v0 = changes.version();
        // Nothing changed: nothing read, the version stands.
        changes.begin_frame_changes(&w, None, &[]);
        assert_eq!((changes.rows_read(), changes.version()), (0, v0));
        let monster = w.things.handle(1);
        w.set_thing_property(monster, "angle", Value::Float(90.0));
        w.set_thing_pos(monster, DVec3::from_array([10.0, 0.0, -5.0]));
        changes.begin_frame_changes(&w, None, &[monster.slot]);
        assert_eq!(changes.rows_read(), 1, "only the named row");
        assert!(changes.version() > v0);
        assert_eq!(changes.monster_angle(1), 90.0);
        assert_eq!(changes.pos(1), [10.0, 0.0, -5.0]);
        // The same table as a full refresh gives.
        assert_eq!(differs(&changes, &of(&w, None)), [""; 0]);
        assert!(
            changes.sprite_directions(1).is_some(),
            "a live monster has eight views"
        );
        assert!(changes.sprite_directions(0).is_none());
        // A thing added: its row alone.
        let rec = w.thing_record(0);
        let added = w.add_thing_record(&rec);
        changes.begin_frame_changes(&w, None, &[added.slot]);
        assert_eq!((changes.count(), changes.rows_read()), (4, 1));
        assert_eq!(changes.row(added), Some(3));
    }

    /// One that goes leaves a gap, one that comes is put last, and every
    /// other keeps its row, until the gaps are squeezed out.
    #[test]
    fn a_thing_that_comes_or_goes_leaves_the_other_rows_alone() {
        let mut w = world(&[LIGHT, MONSTER, KEY, START].join(","));
        let mut t = of(&w, None);
        let (monster, start) = (w.things.handle(1), w.things.handle(3));
        let (seen, numbered) = (t.version(), t.rows_version());
        w.remove_thing(monster);
        t.begin_frame_changes(&w, None, &[monster.slot]);
        assert_eq!((t.count(), t.len(), t.rows_read()), (4, 3, 0));
        assert_eq!(t.changes_since(seen), Some(&[1][..]));
        assert_eq!((t.handle(1), t.row(monster)), (None, None));
        assert!(!t.visible(1) && t.hidden(1) && t.class_bits(1) == 0);
        assert_eq!((t.row(start), t.rank(3)), (Some(3), 2));
        // The next takes its slot in the World, and no other's row.
        let seen = t.version();
        let new = w.add_thing_record(fio_json::parse(GUN).unwrap().as_object().unwrap());
        assert_eq!(new.slot, monster.slot);
        t.begin_frame_changes(&w, None, &[new.slot]);
        assert_eq!(
            (t.row(new), t.row(monster), t.rows_read()),
            (Some(4), None, 1)
        );
        assert_eq!(t.changes_since(seen), Some(&[4][..]));
        assert_eq!(visible(&t), [0, 2, 3, 4]);
        assert_eq!(t.rows_version(), numbered);
        // Read whole, it is packed.
        t.begin_frame(&w, None);
        assert_eq!((t.count(), t.rows_version()), (4, numbered + 1));
        assert_eq!(
            [0, 1, 2, 3, 4].map(|row| t.renumbered(row)),
            [Some(0), None, Some(1), Some(2), Some(3)]
        );
        assert_eq!(
            differs(&t, &of(&w, None)),
            ["sprite_key"],
            "but for the monster's recipes"
        );
    }

    /// Things come, go, move and change at random, few and many in a frame:
    /// the table that is told of them has, thing for thing and number for
    /// number, what one read whole in every frame has.
    #[test]
    fn rows_that_stay_hold_what_a_table_made_afresh_holds() {
        let kinds = [LIGHT, MONSTER, KEY, GUN, START];
        let mut w = world(&kinds.repeat(8).join(","));
        let (mut kept, mut whole) = (of(&w, None), of(&w, None));
        let mut seed = 5u64;
        let mut roll = move |n: usize| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n
        };
        let (mut squeezed, mut numbered) = (0, kept.rows_version());
        for frame in 0..500 {
            // (Now and then nearly all go, so that the gaps are squeezed out;
            // or more pass than the World tells of.)
            let many = [1, 2, 5, 400][if frame % 50 == 49 { 3 } else { roll(3) }];
            let mut slots = Vec::new();
            for _ in 0..many {
                let n = w.things.len();
                let what = if n < 2 { 0 } else { roll(7) };
                let h = (n > 0).then(|| w.things.handle(roll(n)));
                match (what, h) {
                    (0 | 1, _) => {
                        let rec = fio_json::parse(kinds[roll(5)]).unwrap();
                        let mut rec = rec.as_object().unwrap().clone();
                        rec.insert("pos", Value::vec3([roll(500) as f64, 1.0, 2.0]));
                        slots.push(w.add_thing_record(&rec).slot);
                    }
                    (2 | 3, Some(h)) => {
                        w.remove_thing(h);
                        slots.push(h.slot);
                    }
                    (4, Some(h)) => {
                        w.set_thing_pos(h, DVec3::from_array([roll(500) as f64, 3.0, 4.0]));
                        slots.push(h.slot);
                    }
                    (5, Some(h)) => {
                        w.set_thing_property(h, "hidden", Value::Bool(roll(2) == 0));
                        slots.push(h.slot);
                    }
                    (_, Some(h)) => {
                        w.set_thing_property(h, "alert_icon", Value::Int(roll(5) as i64));
                        slots.push(h.slot);
                    }
                    _ => {}
                }
            }
            if frame % 97 == 96 {
                // Put in between the others, as the editor's undo does.
                let rec = fio_json::parse(KEY).unwrap();
                slots.push(w.insert_thing_record_at(1, rec.as_object().unwrap()).slot);
            }
            kept.begin_frame_changes(&w, None, &slots);
            whole.begin_frame(&w, None);
            squeezed += usize::from(kept.rows_version() != numbered);
            numbered = kept.rows_version();
            let rows: Vec<usize> = (0..kept.count())
                .filter(|&r| kept.handle(r).is_some())
                .collect();
            assert_eq!(rows.len(), w.things.len(), "frame {frame}");
            assert_eq!(rows.len(), kept.len(), "frame {frame}");
            for (at, &row) in rows.iter().enumerate() {
                assert_eq!(kept.handle(row), Some(w.things.handle(at)), "frame {frame}");
                assert_eq!(
                    (kept.row(w.things.handle(at)), kept.rank(row)),
                    (Some(row), at)
                );
                assert_eq!(
                    fields(&kept, row),
                    fields(&whole, at),
                    "frame {frame}, row {row}"
                );
                assert_eq!(kept.visible(row), whole.visible(at));
            }
            let ranked = kept.alerts().map(|(row, a)| (kept.rank(row), a));
            assert!(ranked.eq(whole.alerts()), "frame {frame}");
        }
        assert!((3..60).contains(&squeezed), "{squeezed}");
    }

    /// A monster stood along another up by a gravity volume
    /// (`_sprite_up`, `fio_ai::gravity`): its fixed-yaw column carries the
    /// up's code, and the at-rest value again once it stands upright.
    #[test]
    fn a_monster_stood_sideways_carries_its_up_code() {
        let mut w = world(&[LIGHT, MONSTER, START].join(","));
        let mut t = EntityTable::default();
        t.begin_frame(&w, None);
        assert_eq!(t.sprite_fixed_yaw(1), -10000.0);
        let monster = w.things.handle(1);
        w.set_thing_property(monster, "_sprite_up", Value::Int(3));
        t.begin_frame_changes(&w, None, &[monster.slot]);
        assert_eq!(t.sprite_fixed_yaw(1), -20004.0);
        w.remove_thing_property(monster, "_sprite_up");
        t.begin_frame_changes(&w, None, &[monster.slot]);
        assert_eq!(t.sprite_fixed_yaw(1), -10000.0);
        // Not a monster: no code.
        let light = w.things.handle(0);
        w.set_thing_property(light, "_sprite_up", Value::Int(3));
        t.begin_frame_changes(&w, None, &[light.slot]);
        assert_eq!(t.sprite_fixed_yaw(0), -10000.0);
    }

    /// The change log a renderer reads: the rows written since its version,
    /// or None when it must look at every row.
    #[test]
    fn changes_since_names_the_written_rows() {
        let mut w = world(&[LIGHT, MONSTER, START].join(","));
        let mut t = EntityTable::default();
        t.begin_frame(&w, None);
        let v0 = t.version();
        assert_eq!(t.changes_since(v0), Some(&[][..]));
        assert_eq!(
            t.changes_since(0),
            None,
            "a reader from before the rows existed"
        );
        t.begin_frame_changes(&w, None, &[]);
        assert_eq!(t.changes_since(v0), Some(&[][..]), "an idle frame");
        let monster = w.things.handle(1);
        w.set_thing_pos(monster, DVec3::from_array([10.0, 0.0, -5.0]));
        t.begin_frame_changes(&w, None, &[monster.slot]);
        let rows = t.changes_since(v0).expect("one refresh behind");
        assert!(!rows.is_empty() && rows.iter().all(|&r| r == 1), "{rows:?}");
        let v1 = t.version();
        w.set_thing_pos(monster, DVec3::from_array([11.0, 0.0, -5.0]));
        t.begin_frame_changes(&w, None, &[monster.slot]);
        assert_eq!(t.changes_since(v0), Some(&[1][..]), "two refreshes behind");
        assert_eq!(t.changes_since(v1), Some(&[1][..]));
        // A thing added: its row. The rows numbered anew: every one.
        let v2 = t.version();
        let rec = w.thing_record(0);
        let added = w.add_thing_record(&rec);
        t.begin_frame_changes(&w, None, &[added.slot]);
        assert_eq!(t.changes_since(v2), Some(&[3][..]));
        w.remove_thing(added);
        t.begin_frame(&w, None);
        assert_eq!(t.changes_since(v2), None);
        assert_eq!(t.clone().changes_since(t.version()), Some(&[][..]));
    }

    #[test]
    fn unchanged_rows_are_not_read_again() {
        let mut w = world(&[LIGHT, MONSTER, START].join(","));
        let mut table = of(&w, None);
        assert_eq!(table.rows_read(), 3);
        let was = table.clone();
        table.begin_frame(&w, None);
        assert_eq!((table.rows_read(), table.version()), (0, was.version()));

        // A move rewrites `pos` alone.
        let monster = w.things.handle(1);
        w.set_thing_pos(monster, DVec3::from_array([10.0, 0.0, -5.0]));
        table.begin_frame(&w, None);
        assert_eq!(table.rows_read(), 1);
        assert_eq!(differs(&was, &table), ["pos"]);
        assert_eq!(table.pos(1), [10.0, 0.0, -5.0]);

        // A property write re-resolves the row; only what changed is written.
        let was = table.clone();
        w.set_thing_property(monster, "angle", Value::Float(90.0));
        table.begin_frame(&w, None);
        assert_eq!(table.rows_read(), 1);
        assert_eq!(table.version(), was.version() + 1);
        assert_eq!(differs(&was, &table), ["monster_angle"]);
        assert_eq!(table.monster_angle(1), 90.0);

        let was = table.clone();
        w.set_thing_property(monster, "is_shooting", Value::Bool(true));
        table.begin_frame(&w, None);
        assert_eq!(differs(&was, &table), ["sprite_key", "directions"]);
        assert_eq!(
            table.sprite_key(1),
            10,
            "the shooting frame interned with the fight frames"
        );
        assert_eq!(table.interned().0, 20, "nothing new is interned in a fight");
        assert_eq!(table.looks.list.len(), 4);

        // Not shooting again: the look it had, whose recipes are not made
        // again.
        w.set_thing_property(monster, "is_shooting", Value::Bool(false));
        table.begin_frame(&w, None);
        w.set_thing_property(monster, "is_shooting", Value::Bool(true));
        table.begin_frame(&w, None);
        assert_eq!(
            table.looks.list.len(),
            5,
            "told no, which it was not before"
        );
        assert_eq!(table.sprite_key(1), 10);
    }

    /// Rows of the same class and inputs share one look, and one whose
    /// inputs hold a NaN does not have a new one each time it is read.
    #[test]
    fn looks_are_shared_and_a_nan_is_itself() {
        let mut w = world(&[LIGHT, LIGHT, MONSTER, MONSTER].join(","));
        let mut t = of(&w, None);
        assert_eq!(t.looks.list.len(), 2);
        let monster = w.things.handle(3);
        w.set_thing_property(
            monster,
            "tint",
            Value::Array(vec![Value::Float(f64::NAN); 3]),
        );
        t.begin_frame(&w, None);
        assert_eq!(t.looks.list.len(), 3);
        for angle in [1.0, 2.0, 3.0] {
            w.set_thing_property(monster, "angle", Value::Float(angle));
            t.begin_frame(&w, None);
        }
        assert_eq!(t.looks.list.len(), 3);
    }

    /// `_reconcile`: a surviving row keeps its columns; a new thing takes a
    /// new row and the next ids.
    #[test]
    fn added_things_take_new_rows() {
        let mut w = world(&[LIGHT, START].join(","));
        let mut table = EntityTable::default();
        table.begin_frame(&w, None);
        let rec = fio_json::parse(KEY).unwrap();
        w.add_thing_record(rec.as_object().unwrap());
        table.begin_frame(&w, None);
        assert_eq!(table.count(), 3);
        assert_eq!(table.rows_read(), 1, "the survivors are not resolved again");
        assert_eq!(sprite_keys(&table), [0, -1, 1]);
        assert_eq!(visible(&table), [0, 1, 2]);
    }

    /// `EntityTable._light_offsets`: a LightVolume's source offset is
    /// folded into its position, and positions written from then on have
    /// the (zero) offset added — which turns `-0.0` into `0.0` — while a
    /// row resolved before it keeps its position exactly.
    #[test]
    fn light_offset_is_folded_into_pos_from_the_first_row_that_has_one() {
        let before = r#"{"type":"light","pos":[-0.0,1,1],"properties":{"name":"A","id":"a"}}"#;
        let volume = r#"{"type":"light_volume","pos":[10,20,30],"properties":{"name":"V","id":"v","source_offset":[1.0,2.0,3.0]}}"#;
        let after = r#"{"type":"light","pos":[-0.0,2,2],"properties":{"name":"B","id":"b"}}"#;
        let w = world(&[before, volume, after].join(","));
        let mut table = EntityTable::default();
        table.begin_frame(&w, None);
        assert_eq!(table.pos(1), [11.0, 22.0, 33.0]);
        assert!(
            table.pos(0)[0].is_sign_negative(),
            "resolved before any offset: as authored"
        );
        assert!(
            table.pos(2)[0].is_sign_positive(),
            "resolved after: -0.0 + 0.0"
        );
    }

    /// `things_without_collected`: in Play a collected Prop is not drawn. A
    /// flag authored into the map is un-collected when Play starts.
    #[test]
    fn collected_props_leave_the_visible_slots_in_play() {
        let stale = KEY.replace(
            r#""collect_type":"key""#,
            r#""collect_type":"key","collect_collected":true"#,
        );
        let mut w = world(&[START, KEY, &stale].join(","));
        let mut t = of(&w, None);
        let session = PlaySession::start(&mut w).unwrap();
        t.begin_frame(&w, Some(&session));
        assert_eq!(visible(&t), [0, 1, 2]);
        let key = w.things.handle(1);
        w.set_thing_property(key, "collect_collected", Value::Bool(true));
        t.begin_frame(&w, Some(&session));
        assert_eq!(visible(&t), [0, 2]);
        assert_eq!(t.count(), 3);
        t.begin_frame(&w, None);
        assert_eq!(visible(&t), [0, 1, 2], "the editor draws every row");
    }

    /// The Rotate animation turns the model matrix each tick and leaves the
    /// other columns alone.
    #[test]
    fn rotating_model_turns_its_matrix() {
        let reel = r#"{"type":"prop","pos":[0,0,0],"properties":{"name":"R","id":"r","model_path":"assets/models/none.glb","rotate_enabled":true,"rotate_autostart":true,"rotate_axis":"z","rotate_speed":90.0}}"#;
        let mut w = world(&[START, reel].join(","));
        let mut table = of(&w, None);
        let placed = table.model_base_matrix(1);
        let mut session = PlaySession::start(&mut w).unwrap();
        assert_eq!(session.gameplay.state.rotations.items().len(), 1);
        session.tick(&mut w, Default::default());
        let was = table.clone();
        table.begin_frame(&w, Some(&session));
        assert_eq!(differs(&was, &table), ["matrix"]);
        let turned = table.model_base_matrix(1);
        // glm.rotate(mat4(1), radians(1.5), z): 90 degrees a second, one tick.
        let a = (1.5f64 * (std::f64::consts::PI / 180.0)) as f32;
        assert_eq!(turned[0], det::cos(a));
        assert_eq!(turned[1], det::sin(a));
        assert_eq!(turned[4], -det::sin(a));
        // Leaving Play puts it back as placed.
        table.begin_frame(&w, None);
        assert_eq!(table.model_base_matrix(1), placed);
    }
}
