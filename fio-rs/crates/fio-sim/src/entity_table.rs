//! Entity-table publication: the dense projection of `world.things` the
//! renderer borrows, as exactly the bytes `tools/trace_play.py::_digest`
//! hashes.
//!
//! Python reference: `engine/entity_table.py::EntityTable` (`_COLUMNS`,
//! `begin_frame`, `_reconcile`, `_apply_changes`, `refresh_rows`,
//! `_resolve_row`, `_resolve_pickup`, `intern_sprite`,
//! `_intern_fight_frames`, `intern_model_recipe`), fed by
//! `engine/logic_render.py::LogicRender.prepare_render_state` (which also
//! derives `visible_thing_slots`: every row, less the collected Props while
//! playing). The per-row resolvers are in [`crate::entity_rows`].
//!
//! Published: `pos`, `hidden`, `class_bits`, `sprite_key_id`, `sprite_size`,
//! `monster_angle`, `model_base_matrix`, `render_alpha`, `sprite_fixed_yaw`,
//! `model_recipe_id`, `visible`, and `Frame::entity_count`.
//!
//! ## How it follows Python
//!
//! * One row per thing, in `world.things` row order (`EditorState.things`
//!   order); `count` is the number of things.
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

use std::collections::HashMap;
use std::sync::Arc;

use fio_entities::class::Registry;
use fio_entities::EntityEnv;
use fio_json::{Map, Value};
use fio_world::{Handle, World};

use crate::entity_rows::{
    self as rows, ClassFacts, ModelRecipe, ModelTurn, MonsterState, SpriteRecipe, ENT_MONSTER,
    ENT_PROP, SPRITE_NONE,
};
use crate::publish::Frame;
use crate::session::PlaySession;

/// The published columns, in `tools/trace_play.py::COLUMNS` order, with the
/// bytes one row takes (`_COLUMNS` dtype and trailing shape).
const COLUMNS: [(&str, usize); 10] = [
    ("pos", 24),               // float64 x3
    ("hidden", 1),             // bool
    ("class_bits", 2),         // uint16
    ("sprite_key_id", 4),      // int32
    ("sprite_size", 8),        // float32 x2
    ("monster_angle", 8),      // float64
    ("model_base_matrix", 64), // float32 x16
    ("render_alpha", 4),       // float32
    ("sprite_fixed_yaw", 4),   // float32
    ("model_recipe_id", 4),    // int32
];
const POS: usize = 0;
const HIDDEN: usize = 1;
const CLASS_BITS: usize = 2;
const SPRITE_KEY_ID: usize = 3;
const SPRITE_SIZE: usize = 4;
const MONSTER_ANGLE: usize = 5;
const MODEL_BASE_MATRIX: usize = 6;
const RENDER_ALPHA: usize = 7;
const SPRITE_FIXED_YAW: usize = 8;
const MODEL_RECIPE_ID: usize = 9;
/// The dirty bit of `visible` (after the table columns).
const VISIBLE: usize = COLUMNS.len();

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

/// One column: `count` rows of little-endian bytes, as `ndarray.tobytes()`.
#[derive(Clone, Debug, Default)]
struct Column {
    bytes: Vec<u8>,
}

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
#[derive(Default)]
struct Classes {
    registry: Option<Arc<Registry>>,
    facts: Vec<Arc<ClassFacts>>,
    /// type token -> index into `facts`, for tokens whose class does not
    /// depend on the properties.
    by_kind: HashMap<Box<str>, u32>,
}

impl Classes {
    fn index(&mut self, kind: &str, props: &Map) -> u32 {
        // A plain Prop may be adopted as prop_physics by its properties.
        let adoptable = kind == "prop";
        if !adoptable {
            if let Some(&i) = self.by_kind.get(kind) {
                return i;
            }
        }
        let registry = self.registry.get_or_insert_with(|| {
            let mut registry = Registry::core(EntityEnv::default());
            // The shipped plugins are loaded in the editor (and the oracle).
            let _ = fio_entities::plugins::register_shipped_plugins(&mut registry);
            Arc::new(registry)
        });
        let facts = rows::class_of(registry, kind, props);
        let i = match self.facts.iter().position(|f| **f == facts) {
            Some(i) => i as u32,
            None => {
                self.facts.push(Arc::new(facts));
                (self.facts.len() - 1) as u32
            }
        };
        if !adoptable {
            self.by_kind.insert(kind.into(), i);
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

/// The entity table and its change-detection state. Lives in the
/// [`Frame`] it publishes into (Python: the `RenderState`'s persistent
/// `entity_table`).
#[derive(Default)]
pub struct EntityTable {
    count: usize,
    columns: [Column; COLUMNS.len()],
    visible: Vec<u8>,
    /// Bit per column (and [`VISIBLE`]) written since the last publication.
    dirty: u16,
    /// Bumped by every change to a column or the visible slots: a reader
    /// that is not a `Frame` (the renderer) knows an unchanged table by it.
    version: u64,
    /// Per row, a live monster's eight view recipes
    /// (`sprite_direction_ids`), or -1s.
    directions: Vec<[i32; 8]>,
    /// Packed actor-wound amount/pattern for the sprite shader. Kept outside
    /// the oracle columns: this is a renderer-only derived attribute.
    sprite_wound: Vec<f32>,
    /// `monster_alert`: the icon over each row's head (0: none), and how
    /// many rows have one.
    alert: Vec<u8>,
    alerted: usize,
    sources: Vec<Source>,
    /// Typed mirrors of what later frames read back per row.
    class_bits: Vec<u16>,
    class_index: Vec<u32>,
    light_offset: Vec<[f64; 3]>,
    /// A Prop row whose `collect_collected` is set.
    collected: Vec<bool>,
    /// The flag was already set in the editor's frame. Python un-collects
    /// every Prop when Play starts (`Prop.reset_collection`, then
    /// `PropSession.start` rebuilds `collected_ids` from the properties);
    /// until the Prop session is ported a flag authored into the map is
    /// still set in Play here, and such a row is not in `collected_ids`.
    authored_collected: Vec<bool>,
    /// The values of [`SPRITE_INPUTS`] the row's sprite was resolved from
    /// (empty: never resolved).
    sprite_inputs: Vec<Vec<Option<Value>>>,
    /// `Prop._rotate_angle` / `_rotate_axis` as last drawn, per row.
    turns: Vec<ModelTurn>,
    /// Whether any row is drawn turned (so leaving Play can put them back).
    any_turned: bool,
    /// A model turned while editing: the panel's Rotate preview.
    preview: Option<(Handle, ModelTurn)>,
    /// The Props drawn with a runtime alpha or sprite yaw (`crate::pickups`).
    prop_states: Vec<fio_world::Handle>,
    /// The things drawn at a blended body pose last frame
    /// (`overlay_body_positions`' `records`).
    blended: Vec<Handle>,
    /// Scratch for [`EntityTable::overlay_bodies`].
    poses: Poses,
    any_collected: bool,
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
    /// Whether the last publication was of a Play frame.
    play: bool,
    published: bool,
    /// Reconcile scratch, kept to avoid reallocating.
    scratch: Vec<u8>,
    old_slots: HashMap<Handle, u32>,
    /// The rows written since the current refresh began, for readers that
    /// patch what they built rather than rebuild it (the model pass): see
    /// [`EntityTable::changes_since`].
    changes: Changes,
}

/// [`EntityTable::changes_since`]'s log: the rows a refresh wrote (in write
/// order, a row repeated only when other rows were written between), the
/// version the refresh started at, and whether it changed more than rows
/// (the row set or the visible slots).
#[derive(Clone, Debug, Default)]
struct Changes {
    rows: Vec<u32>,
    base: u64,
    all: bool,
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

impl Clone for EntityTable {
    /// A copy of the table's rows and intern tables (`EntityTable.adopt`).
    fn clone(&self) -> Self {
        EntityTable {
            count: self.count,
            columns: self.columns.clone(),
            visible: self.visible.clone(),
            dirty: u16::MAX,
            version: self.version,
            directions: self.directions.clone(),
            sprite_wound: self.sprite_wound.clone(),
            alert: self.alert.clone(),
            alerted: self.alerted,
            sources: self.sources.clone(),
            class_bits: self.class_bits.clone(),
            class_index: self.class_index.clone(),
            light_offset: self.light_offset.clone(),
            collected: self.collected.clone(),
            authored_collected: self.authored_collected.clone(),
            sprite_inputs: self.sprite_inputs.clone(),
            turns: self.turns.clone(),
            any_turned: self.any_turned,
            preview: self.preview,
            prop_states: self.prop_states.clone(),
            blended: self.blended.clone(),
            poses: Poses::default(),
            any_collected: self.any_collected,
            light_offsets: self.light_offsets,
            sprites: self.sprites.clone(),
            models: self.models.clone(),
            neon_keys: self.neon_keys,
            classes: Classes {
                registry: self.classes.registry.clone(),
                facts: self.classes.facts.clone(),
                by_kind: self.classes.by_kind.clone(),
            },
            rows_read: self.rows_read,
            play: self.play,
            published: false,
            scratch: Vec::new(),
            old_slots: HashMap::new(),
            changes: Changes {
                all: true,
                ..Changes::default()
            },
        }
    }
}

/// Scratch of [`EntityTable::overlay_bodies`].
#[derive(Default)]
struct Poses {
    rows: Vec<usize>,
    origins: Vec<[f64; 3]>,
    turns: Vec<[f64; 4]>,
    now: Vec<Handle>,
}

#[inline]
fn pos_bits(world: &World, row: usize) -> [u64; 3] {
    world.things.pos[row].to_array().map(f64::to_bits)
}

impl EntityTable {
    /// `EntityTable.count`.
    pub fn count(&self) -> usize {
        self.count
    }

    /// A published column's bytes for the first `count` rows.
    pub fn column(&self, name: &str) -> Option<&[u8]> {
        if name == "visible" {
            return Some(&self.visible);
        }
        COLUMNS
            .iter()
            .position(|(n, _)| *n == name)
            .map(|i| self.columns[i].bytes.as_slice())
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
        (self.version, self.changes.base) = (at, at);
    }

    /// Bumped by every change to a column or the visible slots.
    pub fn version(&self) -> u64 {
        self.version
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
        self.directions.get(slot).copied().filter(|d| d[0] >= 0)
    }

    fn f32s<const N: usize>(&self, col: usize, slot: usize) -> [f32; N] {
        let b = &self.columns[col].bytes[slot * N * 4..(slot + 1) * N * 4];
        std::array::from_fn(|i| {
            f32::from_le_bytes([b[i * 4], b[i * 4 + 1], b[i * 4 + 2], b[i * 4 + 3]])
        })
    }

    /// `pos[slot]`.
    pub fn pos(&self, slot: usize) -> [f64; 3] {
        let b = &self.columns[POS].bytes[slot * 24..slot * 24 + 24];
        std::array::from_fn(|i| f64::from_le_bytes(b[i * 8..i * 8 + 8].try_into().unwrap()))
    }
    /// `hidden[slot]`.
    pub fn hidden(&self, slot: usize) -> bool {
        self.columns[HIDDEN].bytes[slot] != 0
    }
    /// `class_bits[slot]`.
    pub fn class_bits(&self, slot: usize) -> u16 {
        self.class_bits[slot]
    }
    /// `sprite_key_id[slot]` (-1: none).
    pub fn sprite_key(&self, slot: usize) -> i32 {
        self.column_i32(SPRITE_KEY_ID, slot)
    }
    /// `sprite_size[slot]` (width, height).
    pub fn sprite_size(&self, slot: usize) -> [f32; 2] {
        self.f32s::<2>(SPRITE_SIZE, slot)
    }
    /// `monster_angle[slot]` (degrees, 0 = +Z, 90 = +X).
    pub fn monster_angle(&self, slot: usize) -> f64 {
        let b = &self.columns[MONSTER_ANGLE].bytes[slot * 8..slot * 8 + 8];
        f64::from_le_bytes(b.try_into().unwrap())
    }
    /// `model_base_matrix[slot]` (column-major).
    pub fn model_base_matrix(&self, slot: usize) -> [f32; 16] {
        self.f32s::<16>(MODEL_BASE_MATRIX, slot)
    }
    /// `render_alpha[slot]`.
    pub fn render_alpha(&self, slot: usize) -> f32 {
        self.f32s::<1>(RENDER_ALPHA, slot)[0]
    }
    /// `sprite_fixed_yaw[slot]` (-10000: faces the camera).
    pub fn sprite_fixed_yaw(&self, slot: usize) -> f32 {
        self.f32s::<1>(SPRITE_FIXED_YAW, slot)[0]
    }
    /// Packed actor-wound amount and per-actor pattern.
    pub fn sprite_wound(&self, slot: usize) -> f32 {
        self.sprite_wound[slot]
    }
    /// `alert_slots()` with `monster_alert`: the monsters with an icon over
    /// their heads (1 heard, 2 seen, 3 investigating, 4 lost). Nothing is
    /// read while there is none.
    pub fn alerts(&self) -> impl Iterator<Item = (usize, u8)> + '_ {
        let rows = if self.alerted > 0 {
            &self.alert[..]
        } else {
            &[]
        };
        let shown = rows.iter().enumerate().filter(|(_, &a)| a != 0);
        shown.map(|(row, &a)| (row, a))
    }
    /// `model_recipe_id[slot]` (-1: none).
    pub fn model_recipe_id(&self, slot: usize) -> i32 {
        self.column_i32(MODEL_RECIPE_ID, slot)
    }
    /// The visible slots (`visible_thing_slots`).
    pub fn visible_slots(&self) -> impl Iterator<Item = usize> + '_ {
        self.visible
            .chunks_exact(8)
            .map(|b| i64::from_le_bytes(b.try_into().unwrap()) as usize)
    }

    /// Write `bytes` at `slot` of column `col`, marking it dirty on change.
    #[inline]
    fn put<const N: usize>(&mut self, col: usize, slot: usize, bytes: [u8; N]) {
        debug_assert_eq!(COLUMNS[col].1, N);
        let at = &mut self.columns[col].bytes[slot * N..slot * N + N];
        if at != bytes {
            at.copy_from_slice(&bytes);
            self.dirty |= 1 << col;
            self.version += 1;
            self.note_row(slot);
        }
    }

    /// Log a written row (see [`EntityTable::changes_since`]).
    #[inline]
    fn note_row(&mut self, slot: usize) {
        if self.changes.rows.last() != Some(&(slot as u32)) {
            self.changes.rows.push(slot as u32);
        }
    }

    /// Start the change log of a refresh.
    fn start_changes(&mut self) {
        self.changes.rows.clear();
        self.changes.all = false;
        self.changes.base = self.version;
    }

    /// The rows written since the table was at `version`, when the table
    /// can say: `Some(rows)` (possibly repeated, never missing one) when
    /// `version` is the current one or the one the last refresh started
    /// at and that refresh changed rows only; `None` when the reader must
    /// look at every row (it is further behind, or the row set or the
    /// visible slots changed).
    pub fn changes_since(&self, version: u64) -> Option<&[u32]> {
        if version == self.version {
            Some(&[])
        } else if version == self.changes.base && !self.changes.all {
            Some(&self.changes.rows)
        } else {
            None
        }
    }

    /// `self.pos[slot] = thing.pos`, plus the row's light offset once any
    /// row has had one.
    fn write_pos(&mut self, world: &World, row: usize) {
        let mut pos = world.things.pos[row].to_array();
        if self.light_offsets {
            let offset = self.light_offset[row];
            for (p, o) in pos.iter_mut().zip(offset) {
                *p += o;
            }
        }
        let mut bytes = [0u8; 24];
        for (chunk, v) in bytes.chunks_exact_mut(8).zip(pos) {
            chunk.copy_from_slice(&v.to_le_bytes());
        }
        self.put(POS, row, bytes);
    }

    /// `refresh_rows` for one slot: `_resolve_row`, then the position.
    fn resolve_row(&mut self, world: &World, row: usize) {
        let props = &world.things.props[row];
        let class_index = self.classes.index(&world.things.kind[row], props);
        let sprite_inputs_same =
            self.class_index[row] == class_index && self.same_sprite_inputs(row, props);
        self.class_index[row] = class_index;
        let class = Arc::clone(&self.classes.facts[class_index as usize]);
        let class = &*class;

        let bits = rows::class_bits(class, props);
        self.class_bits[row] = bits;
        self.put(CLASS_BITS, row, bits.to_le_bytes());
        let hidden = props.get("hidden").is_some_and(Value::truthy);
        self.put(HIDDEN, row, [u8::from(hidden)]);

        let size = rows::sprite_size(class, bits, props);
        let mut bytes = [0u8; 8];
        bytes[..4].copy_from_slice(&size[0].to_le_bytes());
        bytes[4..].copy_from_slice(&size[1].to_le_bytes());
        self.put(SPRITE_SIZE, row, bytes);
        // `_render_alpha` / `_carry_sprite_yaw`: runtime Prop state, at rest
        // (a Prop's are put over these in `update`). A monster stood along
        // another up in a gravity volume (`fio_ai::gravity`): a code no
        // fixed yaw can be, which the sprite shader turns into that up.
        self.put(RENDER_ALPHA, row, 1.0f32.to_le_bytes());
        let fixed_yaw = match bits & ENT_MONSTER {
            0 => None,
            _ => fio_ai::gravity::sprite_up_code(props),
        };
        self.put(
            SPRITE_FIXED_YAW,
            row,
            fixed_yaw.map_or(-10000.0f32, |c| c as f32).to_le_bytes(),
        );
        let truthy = |k: &str| props.get(k).is_some_and(Value::truthy);
        let alert = match bits & ENT_MONSTER {
            0 => 0,
            _ if truthy("dead") || truthy("hidden") => 0,
            _ => props.get("alert_icon").and_then(Value::as_i64).unwrap_or(0) as u8,
        };
        self.alerted += usize::from(alert != 0);
        self.alerted -= usize::from(self.alert[row] != 0);
        self.alert[row] = alert;
        let wounds = props
            .get("_wounds")
            .and_then(Value::as_i64)
            .unwrap_or(0)
            .clamp(0, 15);
        let handle = world.things.handle(row);
        let pattern = (handle.slot.wrapping_mul(0x9e37_79b9) ^ handle.gen.rotate_left(13)) % 16;
        let packed_wound = if wounds > 0 {
            2.0 * (wounds as f32 + 16.0 * pattern as f32)
        } else {
            0.0
        };
        if self.sprite_wound[row].to_bits() != packed_wound.to_bits() {
            self.sprite_wound[row] = packed_wound;
            self.version += 1;
            self.note_row(row);
        }

        // -- sprite identity, in Python's interning order --
        // A row re-resolved with the properties its sprite is chosen from
        // unchanged (a monster turning, a prop collected) keeps its id: the
        // recipes are a pure function of those, and are interned already.
        let is_prop = bits & ENT_PROP != 0;
        if !sprite_inputs_same {
            let mut sprite = match rows::sprite_candidates(class, props) {
                Some(recipe) if !recipe.is_empty() => self.sprites.intern(recipe),
                _ => SPRITE_NONE,
            };
            // `_resolve_pickup`: the default look is Neon, so a weapon
            // pickup shows its Neon face.
            if is_prop {
                if let Some(icon) = rows::icon_of(props) {
                    let keys = match self.neon_keys {
                        Some(keys) => keys,
                        None => {
                            let mut keys = [0; 5];
                            for (icon, key) in keys.iter_mut().enumerate() {
                                *key = self.sprites.intern(rows::neon_recipe(icon));
                            }
                            self.neon_keys = Some(keys);
                            keys
                        }
                    };
                    sprite = keys[icon];
                }
            }
            self.put(SPRITE_KEY_ID, row, sprite.to_le_bytes());
            let live_monster =
                bits & ENT_MONSTER != 0 && !props.get("dead").is_some_and(Value::truthy);
            if !live_monster && self.directions[row] != [-1; 8] {
                self.directions[row] = [-1; 8];
                self.version += 1;
                self.note_row(row);
            }
            if live_monster {
                // `sprite_direction_ids`, then `_intern_fight_frames`.
                let mut ids = [-1; 8];
                for rotation in 1..=8u8 {
                    ids[usize::from(rotation - 1)] = self.sprites.intern(
                        rows::monster_sprite_candidates(props, MonsterState::Live, Some(rotation)),
                    );
                }
                if self.directions[row] != ids {
                    self.directions[row] = ids;
                    self.version += 1;
                    self.note_row(row);
                }
                let last = rows::monster_sprite_candidates(props, MonsterState::Shooting, Some(8));
                let dead = rows::monster_sprite_candidates(props, MonsterState::Dead, None);
                if self.sprites.get(&last).is_none() || self.sprites.get(&dead).is_none() {
                    self.sprites.intern(rows::monster_sprite_candidates(
                        props,
                        MonsterState::Shooting,
                        None,
                    ));
                    for rotation in 1..=8 {
                        self.sprites.intern(rows::monster_sprite_candidates(
                            props,
                            MonsterState::Shooting,
                            Some(rotation),
                        ));
                    }
                    self.sprites.intern(dead);
                }
            }
            self.remember_sprite_inputs(row, props);
        }
        self.put(
            MONSTER_ANGLE,
            row,
            rows::float_property(props, "angle", 0.0).to_le_bytes(),
        );

        // -- model --
        let (recipe_id, matrix) = match rows::model_recipe(class, props) {
            Some(recipe) => (
                self.models.intern(recipe),
                rows::model_matrix(class, props, self.turns[row]),
            ),
            None => {
                let mut cleared = [0.0f32; 16];
                cleared[15] = 1.0;
                (-1, cleared)
            }
        };
        self.put(MODEL_RECIPE_ID, row, recipe_id.to_le_bytes());
        let mut bytes = [0u8; 64];
        for (chunk, v) in bytes.chunks_exact_mut(4).zip(matrix) {
            chunk.copy_from_slice(&v.to_le_bytes());
        }
        self.put(MODEL_BASE_MATRIX, row, bytes);

        // -- light offset, then the position --
        match rows::light_offset(class, bits, props) {
            Some(offset) => {
                self.light_offset[row] = offset;
                self.light_offsets = true;
            }
            None => self.light_offset[row] = [0.0; 3],
        }
        self.write_pos(world, row);

        let collected = is_prop && props.get("collect_collected").is_some_and(Value::truthy);
        if !self.play {
            self.authored_collected[row] = collected;
        } else if !collected {
            self.authored_collected[row] = false;
        }
        if collected != self.collected[row] {
            self.collected[row] = collected;
            self.dirty |= 1 << VISIBLE;
            self.version += 1;
            self.changes.all = true;
        }
    }

    /// Whether the properties the row's sprite recipes read are the ones it
    /// last resolved them from.
    fn same_sprite_inputs(&self, row: usize, props: &Map) -> bool {
        let seen = &self.sprite_inputs[row];
        seen.len() == SPRITE_INPUTS.len()
            && SPRITE_INPUTS
                .iter()
                .zip(seen)
                .all(|(key, was)| props.get(key) == was.as_ref())
    }

    fn remember_sprite_inputs(&mut self, row: usize, props: &Map) {
        let seen = &mut self.sprite_inputs[row];
        seen.clear();
        seen.extend(SPRITE_INPUTS.iter().map(|key| props.get(key).cloned()));
    }

    /// A model whose Rotate turn moved: its matrix alone
    /// (`_model_transform_columns` with the new `_rotate_angle`).
    fn turn_row(&mut self, world: &World, row: usize, turn: ModelTurn) {
        if self.turns[row] == turn {
            return;
        }
        self.turns[row] = turn;
        if self.column_i32(MODEL_RECIPE_ID, row) < 0 {
            return;
        }
        let matrix = rows::model_matrix(
            &self.classes.facts[self.class_index[row] as usize],
            &world.things.props[row],
            turn,
        );
        let mut bytes = [0u8; 64];
        for (chunk, v) in bytes.chunks_exact_mut(4).zip(matrix) {
            chunk.copy_from_slice(&v.to_le_bytes());
        }
        self.put(MODEL_BASE_MATRIX, row, bytes);
    }

    fn column_i32(&self, col: usize, row: usize) -> i32 {
        let at = &self.columns[col].bytes[row * 4..row * 4 + 4];
        i32::from_le_bytes([at[0], at[1], at[2], at[3]])
    }

    /// Resize every per-row buffer to `n` rows, carrying the rows whose
    /// thing is still in the world to their new slots (`_reconcile`: a
    /// survivor keeps its resolved columns). Returns nothing; rows that did
    /// not survive are left with a source no thing matches.
    fn reconcile(&mut self, world: &World) {
        let n = world.things.len();
        let old_n = self.count;
        self.old_slots.clear();
        for (slot, source) in self.sources.iter().enumerate() {
            self.old_slots.insert(source.handle, slot as u32);
        }
        const GONE: u32 = u32::MAX;
        // new slot -> old slot (or GONE)
        let from: Vec<u32> = (0..n)
            .map(|row| {
                self.old_slots
                    .get(&world.things.handle(row))
                    .copied()
                    .unwrap_or(GONE)
            })
            .collect();

        for (col, (_, width)) in COLUMNS.iter().enumerate() {
            let width = *width;
            self.scratch.clear();
            self.scratch.resize(n * width, 0);
            let old = &self.columns[col].bytes;
            for (slot, &src) in from.iter().enumerate() {
                if src != GONE {
                    let src = src as usize;
                    self.scratch[slot * width..(slot + 1) * width]
                        .copy_from_slice(&old[src * width..(src + 1) * width]);
                }
            }
            std::mem::swap(&mut self.columns[col].bytes, &mut self.scratch);
        }
        let no_source = Source {
            handle: Handle {
                slot: u32::MAX,
                gen: u32::MAX,
            },
            revision: 0,
            pos: [0; 3],
        };
        let carry = |from: &[u32], old: &[Source]| -> Vec<Source> {
            from.iter()
                .map(|&src| {
                    if src == GONE {
                        no_source
                    } else {
                        old[src as usize]
                    }
                })
                .collect()
        };
        self.sources = carry(&from, &self.sources);
        macro_rules! carry_typed {
            ($field:ident, $fill:expr) => {{
                let old = std::mem::take(&mut self.$field);
                self.$field = from
                    .iter()
                    .map(|&src| {
                        if src == GONE {
                            $fill
                        } else {
                            old[src as usize]
                        }
                    })
                    .collect();
            }};
        }
        carry_typed!(class_bits, 0);
        carry_typed!(class_index, 0);
        carry_typed!(light_offset, [0.0; 3]);
        carry_typed!(collected, false);
        carry_typed!(authored_collected, false);
        carry_typed!(turns, ModelTurn::default());
        carry_typed!(directions, [-1; 8]);
        carry_typed!(sprite_wound, 0.0);
        carry_typed!(alert, 0);
        self.alerted = self.alert.iter().filter(|&&a| a != 0).count();
        {
            let mut old = std::mem::take(&mut self.sprite_inputs);
            self.sprite_inputs = from
                .iter()
                .map(|&src| {
                    if src == GONE {
                        Vec::new()
                    } else {
                        std::mem::take(&mut old[src as usize])
                    }
                })
                .collect();
        }
        self.count = n;
        // The row set changed: every column's published length or order may
        // have, and so may the visible slots.
        let _ = old_n;
        self.dirty = u16::MAX;
        self.version += 1;
        self.changes.all = true;
    }

    /// `EntityTable.begin_frame` for this frame's things, then the visible
    /// slots of `prepare_render_state`.
    pub fn begin_frame(&mut self, world: &World, session: Option<&PlaySession>) {
        let things = &world.things;
        let n = things.len();
        self.rows_read = 0;
        self.start_changes();
        self.note_play(session.is_some());
        let same_rows = n == self.count
            && self
                .sources
                .iter()
                .enumerate()
                .all(|(row, source)| source.handle == things.handle(row));
        if !same_rows {
            self.reconcile(world);
        }
        for row in 0..n {
            self.refresh_row(world, row);
        }
        self.runtime_rows(world, session);
    }

    /// [`EntityTable::begin_frame`] for a frame in which only the things in
    /// `slots` changed (the World's things journal: `_apply_changes`): only
    /// those rows are read. A change to the row set (a thing added or
    /// removed) reconciles the whole table.
    pub fn begin_frame_changes(
        &mut self,
        world: &World,
        session: Option<&PlaySession>,
        slots: &[u32],
    ) {
        let things = &world.things;
        let structural = things.len() != self.count
            || slots.iter().any(|&s| match things.slot_row(s) {
                Some(row) => self.sources[row].handle != things.handle(row),
                None => true,
            });
        if structural {
            return self.begin_frame(world, session);
        }
        self.rows_read = 0;
        self.start_changes();
        self.note_play(session.is_some());
        for &s in slots {
            if let Some(row) = things.slot_row(s) {
                self.refresh_row(world, row);
            }
        }
        self.runtime_rows(world, session);
    }

    /// Whether Play is running: entering or leaving it changes which
    /// collected Props are visible.
    fn note_play(&mut self, play: bool) {
        if play != self.play {
            self.play = play;
            if self.any_collected {
                self.dirty |= 1 << VISIBLE;
                self.version += 1;
                self.changes.all = true;
            }
        }
    }

    /// Re-read one row from its thing if it changed (`refresh_rows`): the
    /// whole row on a property write, the position alone on a bare move.
    fn refresh_row(&mut self, world: &World, row: usize) {
        let things = &world.things;
        let source = self.sources[row];
        let handle = things.handle(row);
        let revision = things.revision[row];
        if source.handle != handle || source.revision != revision {
            self.rows_read += 1;
            self.resolve_row(world, row);
            self.sources[row] = Source {
                handle,
                revision,
                pos: pos_bits(world, row),
            };
        } else {
            let pos = pos_bits(world, row);
            if source.pos != pos {
                self.rows_read += 1;
                self.write_pos(world, row);
                self.sources[row].pos = pos;
            }
        }
    }

    /// `logic_render.overlay_body_positions`: each physics body that moved
    /// in Soma's last step drawn where it is between that step and the next
    /// (`Soma::render_poses`) -- `pos` and `model_base_matrix` only, never
    /// the thing -- and the rows blended last frame and not this one put
    /// back where their things are.
    fn overlay_bodies(&mut self, world: &World, session: Option<&PlaySession>) {
        let things = &world.things;
        let mut poses = std::mem::take(&mut self.poses);
        poses.now.clear();
        match session {
            Some(s) => {
                let props = &s.props;
                props
                    .soma
                    .render_poses(&mut poses.rows, &mut poses.origins, &mut poses.turns);
                for k in 0..poses.rows.len() {
                    let Some(&handle) = props.things.get(poses.rows[k]) else {
                        continue;
                    };
                    let Some(row) = things.row(handle) else {
                        continue;
                    };
                    poses.now.push(handle);
                    let mut bytes = [0u8; 24];
                    for (chunk, v) in bytes.chunks_exact_mut(8).zip(poses.origins[k]) {
                        chunk.copy_from_slice(&v.to_le_bytes());
                    }
                    self.put(POS, row, bytes);
                    let facts = &self.classes.facts[self.class_index[row] as usize];
                    let scale = rows::turnable_scale(facts, &things.props[row], self.turns[row]);
                    let matrix = rows::body_matrix(poses.turns[k], scale.unwrap_or([1.0; 3]));
                    let mut bytes = [0u8; 64];
                    for (chunk, v) in bytes.chunks_exact_mut(4).zip(matrix) {
                        chunk.copy_from_slice(&v.to_le_bytes());
                    }
                    self.put(MODEL_BASE_MATRIX, row, bytes);
                }
            }
            None => {
                poses.rows.clear();
            }
        }
        for i in 0..self.blended.len() {
            let handle = self.blended[i];
            if poses.now.contains(&handle) {
                continue;
            }
            let Some(row) = things.row(handle) else {
                continue;
            };
            // `pos[slot] = entity.pos`, then `_model_transform_columns`.
            let mut bytes = [0u8; 24];
            for (chunk, v) in bytes.chunks_exact_mut(8).zip(things.pos[row].to_array()) {
                chunk.copy_from_slice(&v.to_le_bytes());
            }
            self.put(POS, row, bytes);
            let matrix = match rows::model_recipe(
                &self.classes.facts[self.class_index[row] as usize],
                &things.props[row],
            ) {
                Some(_) => rows::model_matrix(
                    &self.classes.facts[self.class_index[row] as usize],
                    &things.props[row],
                    self.turns[row],
                ),
                None => {
                    let mut cleared = [0.0f32; 16];
                    cleared[15] = 1.0;
                    cleared
                }
            };
            let mut bytes = [0u8; 64];
            for (chunk, v) in bytes.chunks_exact_mut(4).zip(matrix) {
                chunk.copy_from_slice(&v.to_le_bytes());
            }
            self.put(MODEL_BASE_MATRIX, row, bytes);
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
        let bodies = session.is_some_and(|s| !s.props.soma.stepped.is_empty());
        busy || bodies
            || self.any_turned
            || self.preview.is_some()
            || !self.prop_states.is_empty()
            || !self.blended.is_empty()
    }

    /// The runtime state's columns, then the visible slots.
    fn runtime_rows(&mut self, world: &World, session: Option<&PlaySession>) {
        let play = session.is_some();
        let things = &world.things;
        let n = things.len();
        // The Rotate animation's turns (runtime state, not a property).
        match session.map(|s| s.gameplay.state.rotations.items()) {
            Some(items) if !items.is_empty() => {
                for item in items {
                    if let Some(row) = things.row(item.handle) {
                        self.turn_row(world, row, item.turn());
                    }
                }
                self.any_turned = true;
            }
            None if self.preview.is_some() => {
                let (h, turn) = self.preview.unwrap();
                let at = things.row(h);
                for row in 0..n {
                    let turn = if Some(row) == at {
                        turn
                    } else {
                        ModelTurn::default()
                    };
                    self.turn_row(world, row, turn);
                }
                self.any_turned = true;
            }
            _ if self.any_turned => {
                // `_stop_rotations`: every model back as it was placed.
                for row in 0..n {
                    self.turn_row(world, row, ModelTurn::default());
                }
                self.any_turned = false;
            }
            _ => {}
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
                if let Some(row) = things.row(handle) {
                    self.put(RENDER_ALPHA, row, 1.0f32.to_le_bytes());
                    self.put(SPRITE_FIXED_YAW, row, (-10000.0f32).to_le_bytes());
                }
            }
            self.prop_states.clear();
            for state in states {
                if let Some(row) = things.row(state.handle) {
                    self.put(RENDER_ALPHA, row, state.alpha.to_le_bytes());
                    self.put(SPRITE_FIXED_YAW, row, state.fixed_yaw.to_le_bytes());
                }
                self.prop_states.push(state.handle);
            }
        }
        self.overlay_bodies(world, session);
        if self.dirty & (1 << VISIBLE) != 0 {
            // `etable.all_slots`, or `things_without_collected` in Play.
            self.any_collected = self.collected.iter().any(|&c| c);
            self.visible.clear();
            for slot in 0..n {
                if !(play && self.collected[slot] && !self.authored_collected[slot]) {
                    self.visible.extend_from_slice(&(slot as i64).to_le_bytes());
                }
            }
        }
    }

    /// Hand the columns written since the last publication to `frame`.
    fn write(&mut self, frame: &mut Frame) {
        frame.entity_count = self.count;
        let dirty = if self.published { self.dirty } else { u16::MAX };
        for (col, (name, _)) in COLUMNS.iter().enumerate() {
            if dirty & (1 << col) != 0 {
                frame.set(name, self.columns[col].bytes.clone());
            }
        }
        if dirty & (1 << VISIBLE) != 0 {
            frame.set("visible", self.visible.clone());
        }
        self.dirty = 0;
        self.published = true;
    }
}

/// Publish the entity table for the frame just simulated (or, with no
/// session, the editor's frame) into `frame`, whose persistent table it
/// updates in place.
pub fn publish(world: &World, session: Option<&PlaySession>, frame: &mut Frame) {
    let mut table = std::mem::take(&mut frame.entity_table);
    table.begin_frame(world, session);
    table.write(frame);
    frame.entity_table = table;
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

    fn i32s(table: &EntityTable, name: &str) -> Vec<i32> {
        table
            .column(name)
            .unwrap()
            .chunks_exact(4)
            .map(|c| i32::from_le_bytes(c.try_into().unwrap()))
            .collect()
    }

    fn f64s(table: &EntityTable, name: &str) -> Vec<f64> {
        table
            .column(name)
            .unwrap()
            .chunks_exact(8)
            .map(|c| f64::from_le_bytes(c.try_into().unwrap()))
            .collect()
    }

    fn visible(table: &EntityTable) -> Vec<i64> {
        table
            .column("visible")
            .unwrap()
            .chunks_exact(8)
            .map(|c| i64::from_le_bytes(c.try_into().unwrap()))
            .collect()
    }

    /// The row layout and intern order the oracle shows for Key_Test:
    /// lights share recipe 0, the key is 1, the PlayerStart draws no sprite
    /// and owns model recipe 0.
    #[test]
    fn publishes_rows_in_thing_order_with_first_sight_ids() {
        let w = world(&[LIGHT, KEY, START, LIGHT].join(","));
        let mut frame = Frame::default();
        publish(&w, None, &mut frame);
        assert_eq!(frame.entity_count, 4);
        for (name, width) in COLUMNS {
            assert_eq!(frame.get(name).unwrap().len(), 4 * width, "{name}");
        }
        let table = &frame.entity_table;
        assert_eq!(i32s(table, "sprite_key_id"), [0, 1, -1, 0]);
        assert_eq!(i32s(table, "model_recipe_id"), [-1, -1, 0, -1]);
        assert_eq!(visible(table), [0, 1, 2, 3]);
        assert_eq!(f64s(table, "pos")[3..6], [4.0, 5.0, 6.0]);
        assert_eq!(f64s(table, "monster_angle"), [0.0, 0.0, 270.0, 0.0]);
        assert_eq!(frame.get("hidden").unwrap(), [0, 0, 0, 0]);
        let bits: Vec<u16> = frame
            .get("class_bits")
            .unwrap()
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        assert_eq!(bits, [520, 304, 76, 520], "as the oracle's Key_Test dump");
    }

    /// `_resolve_pickup` under the default (Neon) look: the flat face is
    /// interned first, then the five Neon faces, and the row shows gun2's.
    #[test]
    fn weapon_pickup_shows_its_neon_face() {
        let w = world(&[LIGHT, GUN].join(","));
        let mut table = EntityTable::default();
        table.begin_frame(&w, None);
        assert_eq!(i32s(&table, "sprite_key_id"), [0, 3]);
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
        assert_eq!(i32s(&table, "sprite_key_id"), [0]);
        let size: Vec<f32> = table
            .column("sprite_size")
            .unwrap()
            .chunks_exact(4)
            .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
            .collect();
        assert_eq!(size, [128.0, 128.0]);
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
        let mut full = EntityTable::default();
        full.begin_frame(&w, None);
        for (name, _) in COLUMNS {
            assert_eq!(changes.column(name), full.column(name), "{name}");
        }
        assert_eq!(changes.sprite_directions(1), full.sprite_directions(1));
        assert!(
            changes.sprite_directions(1).is_some(),
            "a live monster has eight views"
        );
        assert!(changes.sprite_directions(0).is_none());
        // A thing added changes the row set: the whole table is reconciled.
        let rec = w.thing_record(0);
        let added = w.add_thing_record(&rec);
        changes.begin_frame_changes(&w, None, &[added.slot]);
        assert_eq!(changes.count(), 4);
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
        assert_eq!(t.changes_since(v0), None, "two refreshes behind");
        assert!(t.changes_since(v1).is_some());
        // A thing added: every row.
        let v2 = t.version();
        let rec = w.thing_record(0);
        let added = w.add_thing_record(&rec);
        t.begin_frame_changes(&w, None, &[added.slot]);
        assert_eq!(t.changes_since(v2), None);
        assert_eq!(t.clone().changes_since(t.version()), Some(&[][..]));
    }

    #[test]
    fn unchanged_rows_are_not_read_again() {
        let mut w = world(&[LIGHT, MONSTER, START].join(","));
        let mut frame = Frame::default();
        publish(&w, None, &mut frame);
        assert_eq!(frame.entity_table.rows_read(), 3);
        publish(&w, None, &mut frame);
        assert_eq!(frame.entity_table.rows_read(), 0);
        assert_eq!(frame.entity_table.dirty, 0);

        // A move rewrites `pos` alone.
        let monster = w.things.handle(1);
        w.set_thing_pos(monster, DVec3::from_array([10.0, 0.0, -5.0]));
        let mut table = std::mem::take(&mut frame.entity_table);
        table.begin_frame(&w, None);
        assert_eq!(table.rows_read(), 1);
        assert_eq!(table.dirty, 1 << POS);
        assert_eq!(f64s(&table, "pos")[3..6], [10.0, 0.0, -5.0]);
        table.dirty = 0;

        // A property write re-resolves the row; only what changed is dirty.
        w.set_thing_property(monster, "angle", Value::Float(90.0));
        table.begin_frame(&w, None);
        assert_eq!(table.rows_read(), 1);
        assert_eq!(table.dirty, 1 << MONSTER_ANGLE);
        assert_eq!(f64s(&table, "monster_angle")[1], 90.0);
        table.dirty = 0;

        w.set_thing_property(monster, "is_shooting", Value::Bool(true));
        table.begin_frame(&w, None);
        assert_eq!(table.dirty, 1 << SPRITE_KEY_ID);
        assert_eq!(
            i32s(&table, "sprite_key_id")[1],
            10,
            "the shooting frame interned with the fight frames"
        );
        assert_eq!(table.interned().0, 20, "nothing new is interned in a fight");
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
        assert_eq!(i32s(&table, "sprite_key_id"), [0, -1, 1]);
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
        let pos = f64s(&table, "pos");
        assert_eq!(pos[3..6], [11.0, 22.0, 33.0]);
        assert!(
            pos[0].is_sign_negative(),
            "resolved before any offset: as authored"
        );
        assert!(pos[6].is_sign_positive(), "resolved after: -0.0 + 0.0");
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
        let mut frame = Frame::default();
        publish(&w, None, &mut frame);
        let session = PlaySession::start(&mut w).unwrap();
        publish(&w, Some(&session), &mut frame);
        assert_eq!(visible(&frame.entity_table), [0, 1, 2]);
        let key = w.things.handle(1);
        w.set_thing_property(key, "collect_collected", Value::Bool(true));
        publish(&w, Some(&session), &mut frame);
        assert_eq!(visible(&frame.entity_table), [0, 2]);
        assert_eq!(frame.entity_count, 3);
        publish(&w, None, &mut frame);
        assert_eq!(
            visible(&frame.entity_table),
            [0, 1, 2],
            "the editor draws every row"
        );
    }

    /// The Rotate animation turns the model matrix each tick and leaves the
    /// other columns alone.
    #[test]
    fn rotating_model_turns_its_matrix() {
        let reel = r#"{"type":"prop","pos":[0,0,0],"properties":{"name":"R","id":"r","model_path":"assets/models/none.glb","rotate_enabled":true,"rotate_autostart":true,"rotate_axis":"z","rotate_speed":90.0}}"#;
        let mut w = world(&[START, reel].join(","));
        let mut frame = Frame::default();
        publish(&w, None, &mut frame);
        let placed = frame.get("model_base_matrix").unwrap().to_vec();
        let mut session = PlaySession::start(&mut w).unwrap();
        assert_eq!(session.gameplay.state.rotations.items().len(), 1);
        session.tick(&mut w, Default::default());
        let mut table = std::mem::take(&mut frame.entity_table);
        table.dirty = 0;
        table.begin_frame(&w, Some(&session));
        assert_eq!(table.dirty, 1 << MODEL_BASE_MATRIX);
        let turned: Vec<f32> = table.column("model_base_matrix").unwrap()[64..]
            .chunks_exact(4)
            .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
            .collect();
        // glm.rotate(mat4(1), radians(1.5), z): 90 degrees a second, one tick.
        let a = (1.5f64 * (std::f64::consts::PI / 180.0)) as f32;
        assert_eq!(turned[0], det::cos(a));
        assert_eq!(turned[1], det::sin(a));
        assert_eq!(turned[4], -det::sin(a));
        // Leaving Play puts it back as placed.
        table.begin_frame(&w, None);
        assert_eq!(table.column("model_base_matrix").unwrap(), placed);
    }
}
