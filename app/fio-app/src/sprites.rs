//! The sprite pass's data, from the entity table (`engine/renderer/forward/
//! passes.py::draw_sprites_instanced`, `core/tables.py::_sprite_gl_ids`,
//! `engine/monster_facing.py`).
//!
//! The renderer reads the [`EntityTable`]'s columns and nothing else: which
//! rows the sprite pass draws (`classify_slots`, the truth table of
//! [`render_kind`]), each row's centre, size, facing and opacity, and its
//! recipe's texture. Each step is redone only when what it is made from
//! changes:
//!
//! * the split into passes, when the table's version or Edit/Play does;
//! * a recipe's texture, once, the first time the recipe is seen
//!   (`_resolve_sprite_recipe`: the first candidate that loads);
//! * the instances, when the table, the split or the eye moves: a live
//!   monster's view depends on where the eye is, and the pass is blended
//!   with depth writes off, so it is drawn back to front by XZ distance, as
//!   Python's.
//!
//! An idle frame (nothing edited, the camera still) touches none of it.
//!
//! ## Weapon pickups (`engine/pickup_look.py`, `core/pickup_pass.py`)
//!
//! A weapon pickup wears the face the `[Appearance]` pickup look chooses
//! (Neon tile or Flat badge), turns about its vertical axis with the play
//! clock (`Rotates`), and a collectible billboard is lit by the world
//! (`collect_lit`). Python draws those rows with one more program slotted
//! into the sprite pass's back-to-front order; here every sprite instance
//! carries the pickup columns (`spin`, `edge`, `light`; zero for any other
//! sprite) and one program draws them all, which gives the same order
//! with no splitting. The light at a lit pickup is worked out again only
//! when a light, the table or the look changed, and a line of sight is
//! traced only for a pair whose ends moved since it was last traced.
//!
//! ## Play's projectiles and bullet marks (`play_passes.draw_projectiles`,
//! `overlays.draw_bullet_marks`)
//!
//! Rockets (additive) and the monsters' projectiles (blended) are camera
//! facing billboards of their own list ([`Sprites::play`]), the bullet
//! marks 2-unit black cubes ([`Sprites::marks`]), and each armed
//! projectile's light a light row ([`Sprites::rocket_lights`]) added to
//! the renderer's light list after the entities' (Python's session Light
//! thing). All three are made again only when the simulation changed them.

use crate::cells::Cells;
use crate::monster_looks::Look;
pub use fio_sim::entity_rows::{is_lit_pickup, spin_phase, PickupRow};
use fio_sim::entity_rows::{render_kind, ENT_BRIGHT, ENT_MONSTER, KIND_SPRITE, WEAPON_ICONS};
use fio_sim::entity_table::EntityTable;
use fio_sim::play_camera::{Body, InHand, Pose};

/// One billboard: what `sprite.vert` reads per instance, and the pickup
/// pass's columns (`PICKUP_INSTANCE_FLOATS`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct SpriteInstance {
    pub pos: [f32; 3],
    pub size: [f32; 2],
    /// `sprite_fixed_yaw`: radians, or below -9999 to face the camera;
    /// -20001 - k: upright along another up; -40000 - 1000 * turn: lying
    /// on the ground.
    pub fixed_yaw: f32,
    pub alpha: f32,
    /// The texture (bucket and layer, as a brush face's).
    pub tex: u32,
    /// The pickup pass's `iSpin`: shape ([`SPIN_SQUARE`], [`SPIN_ROUND`],
    /// 0 still, -1 a suit in the colour of `edge`), angle, thickness, lit
    /// (1: by the world; [`BODY`]: by water's caustics only). All 0: an
    /// ordinary sprite.
    pub spin: [f32; 4],
    /// `pickup_edge`: the plate's or coin's edge colour (0-1).
    pub edge: [f32; 3],
    /// `pickup_light`: the light at a lit pickup.
    pub light: [f32; 3],
    /// Orange selection tint and its blend amount (zero when not picked).
    pub pick: [f32; 4],
    /// How far from `pos` the quad stands along its own right and up (what
    /// a player wears, on the picture of them).
    pub offset: [f32; 2],
}

impl SpriteInstance {
    /// A camera-facing billboard (`draw_billboards`): alpha 1, no pickup
    /// columns.
    pub fn billboard(pos: [f32; 3], size: [f32; 2], tex: u32) -> SpriteInstance {
        SpriteInstance {
            pos,
            size,
            fixed_yaw: -10000.0,
            alpha: 1.0,
            tex,
            ..bytemuck::Zeroable::zeroed()
        }
    }
}

// -- the pickup look (engine/pickup_look.py) --------------------------------

/// `SPIN_SQUARE`: a Neon tile, a square plate.
pub const SPIN_SQUARE: u8 = 1;
/// Not a pickup: a suit in the colour of `edge` ([`crate::monster_looks`]).
const TINTED: f32 = -1.0;
/// A monster or a player: lit where it stands, each pixel by itself, so that
/// a shadow runs over whoever walks through it.
const BODY: f32 = 2.0;
/// ... one that shines of itself (`lit_by_world` off): drawn bright, but
/// water's caustics fall on it.
const BRIGHT_BODY: f32 = 3.0;
/// More on an Angel's packed wound: 256 steps of 2 (the shader).
const ANGELS_WOUND: f32 = 512.0;
/// How many balls of spit shine at once, and how many with the splats.
const SPIT_LIGHTS: usize = 24;
const SPIT_GLOWS: usize = 40;
/// A splat shines so long, then less and less for as long again (seconds).
const SPLAT_SHINES: f64 = 4.0;
const SPLAT_DIMS: f64 = 3.0;

/// The green light of spit at `p`.
fn spit_light(p: [f32; 3], level: f32, radius: f32) -> [f32; 16] {
    let mut row = [0.0; 16];
    row[..3].copy_from_slice(&p);
    row[3] = level;
    row[4..7].copy_from_slice(&[0.30, 1.0, 0.12]);
    row[7] = radius;
    row[8..11].copy_from_slice(&p);
    row
}

/// The light of somebody who glows in `colour`, from the middle of them.
fn body_light(p: [f64; 3], colour: [f32; 3]) -> [f32; 16] {
    let mut row = spit_light(p.map(|v| v as f32), 2.6, 340.0);
    row[4..7].copy_from_slice(&colour);
    row
}

/// How bright a splat of `age` seconds still is (0-1), in few enough steps
/// that the lights are not packed again every frame.
fn splat_glow(age: f64) -> f32 {
    let left = 1.0 - (age - SPLAT_SHINES) / SPLAT_DIMS;
    ((left.clamp(0.0, 1.0) * 24.0).ceil() / 24.0) as f32
}

/// `SPIN_ROUND`: a Flat badge, a coin.
pub const SPIN_ROUND: u8 = 2;
/// `SPIN_RATE`: one turn in 2.4 seconds.
pub const SPIN_RATE: f64 = 2.0 * std::f64::consts::PI / 2.4;
/// `SPIN_THICKNESS` by shape (7 pixels of a 96-pixel face).
pub fn spin_thickness(shape: u8) -> f32 {
    match shape {
        SPIN_SQUARE => (7.0 / 92.0) as f32,
        SPIN_ROUND => (7.0 / 88.0) as f32,
        _ => 0.0,
    }
}
/// `BASE_AMBIENT`: the light a lit surface has with no light near it.
pub const BASE_AMBIENT: f64 = 0.1;

/// `_rgb(*values)`: 0-255 to 0-1, rounded to 4 places (as float32).
fn rgb(v: [u8; 3]) -> [f32; 3] {
    v.map(|c| ((c as f64 / 255.0 * 10000.0).round_ties_even() / 10000.0) as f32)
}

/// `WEAPON_ICONS`' edge colours: (flat badge's disc, neon tile's border).
const EDGES: [([u8; 3], [u8; 3]); 5] = [
    ([196, 152, 105], [255, 196, 62]),
    ([13, 98, 127], [62, 227, 255]),
    ([240, 240, 236], [245, 248, 255]),
    ([41, 179, 226], [96, 196, 255]),
    ([112, 15, 48], [255, 72, 150]),
];

/// `EDGE_COLOURS[neon, icon]`.
pub fn edge_colour(neon: bool, icon: usize) -> [f32; 3] {
    let (flat, lit) = EDGES[icon];
    rgb(if neon { lit } else { flat })
}

/// `PickupLook`: `[Appearance] pickup_style` (Neon or Flat) and
/// `pickup_rotates`. Spinning coins unless the settings say otherwise (the
/// owner's choice; Python's default is Neon).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PickupLook {
    pub neon: bool,
    pub rotates: bool,
}

impl Default for PickupLook {
    fn default() -> Self {
        PickupLook {
            neon: false,
            rotates: true,
        }
    }
}

impl PickupLook {
    /// `pickup_look_from(config)` over the settings file's text.
    pub fn from_ini(text: &str) -> PickupLook {
        let style =
            crate::settings::get_ini(text, "Appearance", "pickup_style").unwrap_or_default();
        // normalize_pickup_style: a name or a label; the default otherwise.
        let neon = style.trim().eq_ignore_ascii_case("neon");
        let rotates = crate::settings::get_ini(text, "Appearance", "pickup_rotates")
            .and_then(|v| crate::settings::parse_bool(&v))
            .unwrap_or(true);
        PickupLook { neon, rotates }
    }

    /// The spin shape a weapon pickup has under this look.
    pub fn shape(self) -> u8 {
        match (self.rotates, self.neon) {
            (false, _) => 0,
            (true, true) => SPIN_SQUARE,
            (true, false) => SPIN_ROUND,
        }
    }
}

/// `spin_angles(clock, phases)` for one row: the phase plus the clock's
/// turn, in float32 as the column holds it.
pub fn spin_angle(clock: f64, phase: f32) -> f32 {
    let turned = (clock * SPIN_RATE) % (2.0 * std::f64::consts::PI);
    phase + turned as f32
}

/// `(1 - d / r)^2` inside a light's reach, 0 past it (`falloff`).
pub fn falloff(d: f64, r: f64) -> f64 {
    if r > 0.0 {
        let f = (1.0 - d / r).clamp(0.0, 1.0);
        f * f
    } else {
        0.0
    }
}

/// One light a lit pickup may be lit by: where, colour times intensity,
/// reach, and whether walls stop it (it casts shadows).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PickupLight {
    pub pos: [f64; 3],
    pub rgb: [f64; 3],
    pub radius: f64,
    pub shadows: bool,
}

impl PickupLight {
    /// From a renderer light row (`scene::LightRow`).
    pub fn of_row(r: &[f32; 16], shadows: bool) -> PickupLight {
        let i = r[3] as f64;
        PickupLight {
            pos: [r[0], r[1], r[2]].map(f64::from),
            rgb: [r[4], r[5], r[6]].map(|c| c as f64 * i),
            radius: r[7] as f64,
            shadows,
        }
    }
}

/// What the pickups of a frame are drawn with besides the table: the
/// look, the play clock, the lights and a line of sight.
pub struct PickupFrame<'a> {
    /// `prop_runtime.pickup_clock` in Play, 0 while editing.
    pub clock: f64,
    /// The lights (`light_slots`, less the hidden ones in Play).
    pub lights: &'a crate::pickup_lights::PickupLights,
    /// `spatial_grid.has_line_of_sight` in Play (None: no walls).
    pub sight: Option<&'a dyn Fn([f64; 3], [f64; 3]) -> bool>,
}

/// Preloaded sprite keys (`play_passes.THING_SPRITES`, `KEY_SPRITES`): a
/// candidate naming only its key finds its image here.
const KEYED: [(&str, &str); 6] = [
    ("Monster", "monster.png"),
    ("Prop", "pickup.png"),
    ("key_blue_key", "bluekey.png"),
    ("key_red_key", "redkey.png"),
    ("key_yellow_key", "yellowkey.png"),
    ("key_green_key", "greenkey.png"),
];

/// The picture a recipe tries first.
fn first_image(recipe: &fio_sim::entity_rows::SpriteRecipe) -> Option<String> {
    let (key, name, folder, _) = recipe.first()?;
    KEYED
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, f)| format!("assets/sprites/{f}"))
        .or_else(|| sprite_path(name, folder))
}

/// The project-relative path `load_texture(name, subfolder)` reads:
/// `assets/<subfolder>/<name>`, or a plugin's own folder as it is.
pub fn sprite_path(name: &str, subfolder: &str) -> Option<String> {
    if name.is_empty() {
        return None;
    }
    let folder = subfolder.replace('\\', "/");
    let folder = folder.trim_matches('/');
    Some(if folder.starts_with("plugins/") {
        format!("{folder}/{name}")
    } else if folder.is_empty() {
        format!("assets/{name}")
    } else {
        format!("assets/{folder}/{name}")
    })
}

/// `view_rotations` for one row: the zero-based view of a monster facing
/// `angle` (degrees, 0 = +Z, 90 = +X) seen from `eye`; front when the eye
/// is straight above or on it.
pub fn view_rotation(pos: [f64; 3], angle: f64, eye: [f64; 3]) -> usize {
    let (dx, dz) = (eye[0] - pos[0], eye[2] - pos[2]);
    if dx * dx + dz * dz < 1e-12 {
        return 0;
    }
    let relative = dx.atan2(dz).to_degrees() - angle;
    ((relative + 22.5) / 45.0).floor().rem_euclid(8.0) as usize
}

/// What every row is drawn under, but for its own: whether it is Play, the
/// pickups' look, the spinning ones' clock (0: none spins), the row the
/// console picked, whether monsters are seen from above, and the pictures
/// that have come.
type Under = (bool, PickupLook, u64, Option<u32>, bool, u64);

/// The first player's place among the rows of a [`List`]: after them all.
const FIRST_PLAYER: u32 = u32::MAX - 16;
/// And the first of what is in no table's row: the bodies left behind, shots
/// and what is over a head. Drawn apart they would cover whoever stands
/// before them.
const FIRST_LOOSE: u32 = 1 << 31;

/// What a [`List`] draws that is in no table's row: so many bodies, then
/// what goes just before whoever is where it is.
type Loose<'a> = (usize, &'a [SpriteInstance]);

/// The sprites as one eye sees them, back to front by their distance across
/// the ground, ties in table order, as Python's stable sort leaves them.
///
/// A row that changed is taken out and put back where it goes now; the rest
/// stand. Only an eye that moved has every row's distance found again.
#[derive(Clone, Debug, Default)]
struct List {
    eye: Option<[f64; 3]>,
    /// Each drawn row's distance (squared, negated) and row.
    order: Vec<(f64, u32)>,
    instances: Vec<SpriteInstance>,
    /// By row: the distance it stands at in `order` (NaN: not there).
    at: Vec<f64>,
    /// The players' bodies as last drawn, and their distances.
    players: Vec<(f64, SpriteInstance)>,
    /// Likewise what is loose.
    loose: Vec<(f64, SpriteInstance)>,
    /// The instances written since the renderer took them.
    changed: Option<std::ops::Range<usize>>,
}

/// Whether two rows stand in this order, back to front.
fn behind(a: &(f64, u32), b: &(f64, u32)) -> std::cmp::Ordering {
    a.0.total_cmp(&b.0).then(a.1.cmp(&b.1))
}

/// How far across the ground `pos` is from `eye`: squared, negated.
fn depth_of(pos: [f64; 3], eye: [f64; 3]) -> f64 {
    let d = -((pos[0] - eye[0]).powi(2) + (pos[2] - eye[2]).powi(2));
    // (NaN says "not there" in `List::at`.)
    if d.is_nan() {
        f64::NEG_INFINITY
    } else {
        d
    }
}

impl List {
    fn mark(&mut self, r: std::ops::Range<usize>) {
        self.changed = Some(match self.changed.take() {
            Some(c) => c.start.min(r.start)..c.end.max(r.end),
            None => r,
        });
    }

    /// Everything afresh. Whether anything differs.
    fn fill(
        &mut self,
        eye: [f64; 3],
        mut rows: Vec<(f64, u32, SpriteInstance)>,
        count: usize,
    ) -> bool {
        self.eye = Some(eye);
        // (In the players' order, which `put_players` goes by.)
        let players = rows.iter().filter(|r| r.1 >= FIRST_PLAYER);
        self.players = players.map(|r| (r.0, r.2)).collect();
        let loose = rows
            .iter()
            .filter(|r| (FIRST_LOOSE..FIRST_PLAYER).contains(&r.1));
        self.loose = loose.map(|r| (r.0, r.2)).collect();
        rows.sort_unstable_by(|a, b| behind(&(a.0, a.1), &(b.0, b.1)));
        self.at.clear();
        self.at.resize(count, f64::NAN);
        self.order.clear();
        for (d, row, _) in &rows {
            self.order.push((*d, *row));
            if let Some(at) = self.at.get_mut(*row as usize) {
                *at = *d;
            }
        }
        let same = rows.len() == self.instances.len()
            && rows.iter().zip(&self.instances).all(|(a, b)| a.2 == *b);
        if !same {
            self.instances.clear();
            self.instances.extend(rows.iter().map(|r| r.2));
            self.mark(0..rows.len());
        }
        !same
    }

    /// `row` is drawn as `now` (None: not at all). Whether that is news.
    fn put(&mut self, row: u32, was: Option<f64>, now: Option<(f64, SpriteInstance)>) -> bool {
        let from = was.and_then(|d| self.order.binary_search_by(|o| behind(o, &(d, row))).ok());
        match (from, now) {
            (None, None) => false,
            (Some(i), None) => {
                self.order.remove(i);
                self.instances.remove(i);
                // (Shorter: what lay after it moved up.)
                self.mark(i..self.instances.len());
                true
            }
            (None, Some((d, new))) => {
                let i = self.order.partition_point(|o| behind(o, &(d, row)).is_lt());
                self.order.insert(i, (d, row));
                self.instances.insert(i, new);
                self.mark(i..self.instances.len());
                true
            }
            (Some(i), Some((d, new))) => {
                // Where it goes among the others: those between move by one.
                let key = (d, row);
                let to = if behind(&key, &self.order[i]).is_lt() {
                    self.order[..i].partition_point(|o| behind(o, &key).is_lt())
                } else {
                    i + self.order[i + 1..].partition_point(|o| behind(o, &key).is_lt())
                };
                self.order[i] = key;
                if to == i && self.instances[i] == new {
                    return false;
                }
                self.instances[i] = new;
                if to < i {
                    self.order[to..=i].rotate_right(1);
                    self.instances[to..=i].rotate_right(1);
                } else {
                    self.order[i..=to].rotate_left(1);
                    self.instances[i..=to].rotate_left(1);
                }
                self.mark(i.min(to)..i.max(to) + 1);
                true
            }
        }
    }

    /// For a table of `count` rows.
    fn make_room(&mut self, count: usize) {
        self.at.resize(count.max(self.at.len()), f64::NAN);
    }

    /// One row of the table.
    fn put_row(&mut self, row: u32, now: Option<(f64, SpriteInstance)>) -> bool {
        let was = Some(self.at[row as usize]).filter(|d| !d.is_nan());
        self.at[row as usize] = now.map_or(f64::NAN, |(d, _)| d);
        self.put(row, was, now)
    }

    /// The players' bodies.
    fn put_players(&mut self, eye: [f64; 3], players: &[SpriteInstance]) -> bool {
        let now = |i: usize| (player_depth(&players[i], eye), players[i]);
        let mut was = std::mem::take(&mut self.players);
        let news = self.put_all(FIRST_PLAYER, &mut was, players, now);
        self.players = was;
        news
    }

    /// What is in no row.
    fn put_loose(&mut self, eye: [f64; 3], loose: Loose<'_>) -> bool {
        let now = |i: usize| (loose_depth(loose, i, eye), loose.1[i]);
        let mut was = std::mem::take(&mut self.loose);
        let news = self.put_all(FIRST_LOOSE, &mut was, loose.1, now);
        self.loose = was;
        news
    }

    /// `all` are drawn from row `first` on, where `was` were.
    fn put_all(
        &mut self,
        first: u32,
        was: &mut Vec<(f64, SpriteInstance)>,
        all: &[SpriteInstance],
        now: impl Fn(usize) -> (f64, SpriteInstance),
    ) -> bool {
        let mut news = false;
        for i in 0..was.len().max(all.len()) {
            if was.get(i).is_some_and(|w| all.get(i) == Some(&w.1)) {
                continue;
            }
            let new = (i < all.len()).then(|| now(i));
            news |= self.put(first + i as u32, was.get(i).map(|w| w.0), new);
            match (new, i < was.len()) {
                (Some(n), true) => was[i] = n,
                (Some(n), false) => was.push(n),
                (None, _) => {}
            }
        }
        was.truncate(all.len());
        news
    }
}

/// Where the loose sprite `i` goes: what is worn or said by somebody is at
/// their place, and before them.
fn loose_depth((bodies, all): Loose<'_>, i: usize, eye: [f64; 3]) -> f64 {
    let d = player_depth(&all[i], eye);
    if i < bodies {
        d
    } else {
        d + 1.0 - d * 1e-4
    }
}

fn player_depth(p: &SpriteInstance, eye: [f64; 3]) -> f64 {
    depth_of(p.pos.map(f64::from), eye)
}

/// How far a soldier goes in one walk cycle (two steps, four pictures).
const WALK_CYCLE: f64 = 104.0;
/// Still for this long (seconds), it stands.
const WALK_HOLD: f64 = 0.1;
/// Further than this at once is not a step (a portal, a respawn).
const WALK_JUMP: f64 = 48.0;
/// The player among the walkers, whose others go by table slot.
const PLAYER_SLOT: u32 = u32::MAX;

/// The four walk pictures beside a soldier's `idle_<view>.png` (Rust-only;
/// `tools/make_walk_frames.py`): `walk_<1..4>_<view>.png`; beside its
/// `shoot_<view>.png`, shooting as it walks: `shoot_walk_<1..4>_<view>.png`.
pub fn walk_images(idle: &str) -> Option<[String; 4]> {
    let (folder, name) = idle.rsplit_once('/')?;
    let name = name.strip_suffix(".png")?;
    let (view, walk) = match name.strip_prefix("idle_") {
        Some(view) => (view, "walk"),
        None => (name.strip_prefix("shoot_")?, "shoot_walk"),
    };
    matches!(view, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8")
        .then(|| std::array::from_fn(|n| format!("{folder}/{walk}_{}_{view}.png", n + 1)))
}

/// What a monster wearing `path` looks like from straight above (Rust-only;
/// `tools/make_overhead_sprites.py`): the picture beside it standing still
/// and, for one with legs, its four steps. `None`: not a monster's own
/// standing, shooting or dead picture.
pub fn top_images(path: &str) -> Option<(String, Option<[String; 4]>)> {
    let (folder, name) = path.rsplit_once('/')?;
    let monster = folder.strip_prefix("assets/sprites/monsters/")?;
    let pose = name.strip_suffix(".png")?;
    let pose = pose.split_once('_').map_or(pose, |(pose, _)| pose);
    let walk = match pose {
        // (One that turns with who looks at it lies as it is.)
        "fly" => return Some((path.to_string(), None)),
        "idle" => Some("walk"),
        "shoot" => Some("shoot_walk"),
        "dead" => None,
        _ => return None,
    };
    let steps = walk
        .filter(|_| monster.starts_with("human"))
        .map(|w| std::array::from_fn(|n| format!("{folder}/top_{w}_{}.png", n + 1)));
    Some((format!("{folder}/top_{pose}.png"), steps))
}

/// A sprite recipe's pictures from above, loaded once Overhead first shows
/// it and worn once all can be drawn.
#[derive(Clone, Debug)]
struct Top {
    paths: Vec<String>,
    /// The still picture, then the steps.
    ids: Vec<u32>,
    ready: bool,
}

/// A sprite recipe's walk pictures. They load after every other picture and
/// are worn once all four can be drawn: until then the soldier slides, as it
/// did before it had them.
#[derive(Clone, Debug)]
enum Walk {
    None,
    Named([String; 4]),
    Loading([u32; 4]),
    Ready([u32; 4]),
}

/// One soldier's steps.
#[derive(Clone, Copy, Debug)]
struct Gait {
    at: [f64; 2],
    walked: f64,
    /// When it last moved (`None`: standing).
    moved: Option<f64>,
}

impl Gait {
    /// Now at `at`: which walk picture it wears, if it is walking.
    fn step(&mut self, at: [f64; 2], stepping: bool, now: f64) -> Option<u8> {
        let far = (at[0] - self.at[0]).hypot(at[1] - self.at[1]);
        self.at = at;
        if far > 1e-3 && far <= WALK_JUMP {
            if self.moved.is_none() {
                self.walked = 0.0;
            }
            // In the air the legs keep still.
            self.walked += if stepping { far } else { 0.0 };
            self.moved = Some(now);
        } else if self
            .moved
            .is_some_and(|t| !(0.0..WALK_HOLD).contains(&(now - t)))
        {
            self.moved = None;
        }
        self.moved
            .map(|_| (self.walked / WALK_CYCLE * 4.0) as u64 as u8 % 4)
    }
}

/// The pictures a player who looks like `look` may need, to load together:
/// standing up, or from above.
fn body_images(look: &Look, pose: Pose) -> Vec<String> {
    let names: Vec<String> = match pose {
        Pose::Marine { .. } => (1..=8)
            .flat_map(|v| {
                let steps = (1..=4)
                    .flat_map(move |n| [format!("walk_{n}_{v}"), format!("shoot_walk_{n}_{v}")]);
                [format!("idle_{v}"), format!("shoot_{v}")]
                    .into_iter()
                    .chain(steps)
            })
            .chain(["dead".to_string()])
            .collect(),
        // Whatever is in hand: a change of weapon is no time to load.
        Pose::Ground { .. } => ["top", "top_pistol"]
            .iter()
            .flat_map(|top| {
                let steps = (1..=4).flat_map(move |n| {
                    [format!("{top}_walk_{n}"), format!("{top}_shoot_walk_{n}")]
                });
                [format!("{top}_idle"), format!("{top}_shoot")]
                    .into_iter()
                    .chain(steps)
            })
            .chain(["top_unarmed_idle".to_string()])
            .chain((1..=4).map(|n| format!("top_unarmed_walk_{n}")))
            .collect(),
    };
    let mut paths: Vec<String> = names.iter().map(|n| look.picture(n)).collect();
    // (A flyer's are few, each for several of those.)
    paths.sort();
    paths.dedup();
    paths
}

/// The picture of the player's body seen from `eye`, on its `walk`th step
/// picture if walking.
fn body_image(look: &Look, b: &Body, eye: [f64; 3], walk: Option<u8>) -> String {
    let (firing, view, top) = match b.pose {
        Pose::Marine { dead: true, .. } => return look.picture("dead"),
        Pose::Marine { firing, .. } => {
            let view = view_rotation(b.pos, b.angle.to_degrees(), eye) + 1;
            (firing, format!("_{view}"), "")
        }
        Pose::Ground { frame, held } => {
            let top = match held {
                InHand::Nothing => "top_unarmed_",
                InHand::Pistol => "top_pistol_",
                InHand::Long => "top_",
            };
            (
                frame == "player_shoot_g" && held != InHand::Nothing,
                String::new(),
                top,
            )
        }
    };
    let name = match (walk, firing) {
        (Some(n), true) => format!("{top}shoot_walk_{}{view}", n + 1),
        (None, true) => format!("{top}shoot{view}"),
        (Some(n), false) => format!("{top}walk_{}{view}", n + 1),
        (None, false) => format!("{top}idle{view}"),
    };
    look.picture(&name)
}

/// `b` standing still, not firing (dead, if they are).
fn standing(b: &Body) -> Body {
    let pose = match b.pose {
        Pose::Marine { dead, grounded, .. } => Pose::Marine {
            firing: false,
            dead,
            grounded,
        },
        Pose::Ground { held, .. } => Pose::Ground {
            frame: "player1",
            held,
        },
    };
    Body { pose, ..*b }
}

/// A player as others see them.
#[derive(Clone, Debug)]
pub struct Figure {
    /// 0, or 1 for Player 2.
    pub player: u32,
    pub body: Body,
    pub look: Look,
    /// It leaves a flyer's trail though it may walk.
    pub trail: bool,
}

/// How the player's body stands: [`SpriteInstance::fixed_yaw`].
fn body_yaw(b: &Body) -> f32 {
    if let Pose::Ground { .. } = b.pose {
        let turn = b.angle.rem_euclid(std::f64::consts::TAU);
        return (-40000.0 - 1000.0 * turn) as f32;
    }
    let [x, y, z] = b.up;
    let k = if y > 0.7 {
        return -10000.0;
    } else if y < -0.7 {
        1
    } else if z.abs() > x.abs() {
        2 + i32::from(z < 0.0)
    } else {
        4 + i32::from(x < 0.0)
    };
    -20001.0 - k as f32
}

/// Somebody alive in Play as they were last drawn.
#[derive(Clone, Debug)]
struct Living {
    path: std::sync::Arc<str>,
    tex: u32,
    size: [f32; 2],
}

/// How many bodies lie about of those who have come back to life, unless the
/// settings say fewer (`Knob::Bodies`): one more, and the oldest goes.
pub const BODIES: usize = 250;
/// How far a body may lie above or in what carries it.
const CARRIES: f64 = 24.0;

/// Somebody who has died and sinks into their remains (`melting`).
struct Sinking {
    of: Living,
    dead: std::sync::Arc<str>,
    dead_size: [f32; 2],
    how: Sinks,
}

enum Sinks {
    /// Just died.
    Asked,
    /// The two pictures are being read and matched. (In a Mutex only so the
    /// sprites stay `Sync`; never locked.)
    Read(std::sync::Mutex<std::sync::mpsc::Receiver<Option<crate::melting::Body>>>),
    /// On its way since `born`, painted on the `slot`th canvas, of the
    /// texture `tex`, last as it was at `at`.
    Flows {
        body: crate::melting::Body,
        slot: usize,
        tex: u32,
        born: f64,
        at: f64,
        shown: bool,
    },
}

#[derive(Default)]
pub struct Sprites {
    /// The player, where the play camera shows them (`play_camera`): drawn
    /// among the sprites.
    player: Vec<SpriteInstance>,
    player_version: u64,
    /// The mirrors the view may show (`mirror_views`): the eye behind each
    /// glass and the players' bodies as it sees them; then the same for the
    /// portals' views; a version that moves with them.
    mirrors: Vec<([f64; 3], Vec<SpriteInstance>)>,
    mirrors_version: u64,
    /// The instances as each mirror sees them, one list after the other, and
    /// a version that moves with those.
    pub mirrored: Vec<SpriteInstance>,
    pub mirror_ranges: Vec<std::ops::Range<u32>>,
    pub mirrored_version: u64,
    /// The portal views (aperture, destination) whose lists follow the
    /// mirrors' in `mirrored`.
    pub portal_views: Vec<(usize, usize)>,
    /// Where split screen's second player's start among them; its own view's
    /// list is the last of all.
    pub portal_second: usize,
    /// Which looks' pictures are loaded, standing up and from above.
    bodies: std::collections::HashSet<(Look, bool)>,
    /// The beat of the wings of the players' looks, by variant.
    beat_of: std::collections::HashMap<&'static str, Vec<String>>,
    /// The soldiers' steps by slot, the walk picture each wears now, and a
    /// list of those to draw again.
    gaits: std::collections::HashMap<u32, Gait>,
    walking: std::collections::HashMap<u32, u8>,
    /// The rows with a step under way, those that came since, and the table's
    /// version the others were last looked at (None: look at all).
    stepping: std::collections::BTreeSet<u32>,
    arrived: Vec<u32>,
    walkers_seen: Option<u64>,
    /// The numbering of the table's rows all that is kept by row is in.
    rows_version: u64,
    /// The walk pictures of each sprite recipe.
    walk_by_recipe: Vec<Walk>,
    /// The recipes whose walk pictures, and whose pictures from above, are
    /// still to come; and a version that moves as they do.
    walks_waiting: Vec<u32>,
    tops_waiting: Vec<u32>,
    /// The beat of a flyer's wings, for a recipe that has one, those whose
    /// pictures are still to come, the rows that show one, and how many beats
    /// Play has come (0 while editing).
    beat_by_recipe: std::collections::BTreeMap<u32, Top>,
    beats_waiting: Vec<u32>,
    beating: std::collections::BTreeSet<u32>,
    /// Per recipe: whoever looks so leaves nothing behind in Play.
    leaves_nothing: Vec<bool>,
    /// How each Angel in Play was last drawn alive, by row (a player's as
    /// `gaits`' are), and those that have died since and go in on themselves.
    winged: std::collections::BTreeMap<u32, SpriteInstance>,
    /// The pictures of each recipe of a monster, and whether it is dead.
    monster_by_recipe: Vec<Option<(std::sync::Arc<str>, bool)>>,
    /// How everybody else in Play looks alive, by row as `winged`, and those
    /// who have died and sink into their remains.
    living: std::collections::BTreeMap<u32, Living>,
    sinking: std::collections::BTreeMap<u32, Sinking>,
    /// Those who lie dead, as they are drawn. Whoever comes back to life
    /// elsewhere leaves this behind, in `remains`.
    lying: std::collections::BTreeMap<u32, SpriteInstance>,
    /// The bodies left behind, the oldest first: at most `most`.
    remains: std::collections::VecDeque<SpriteInstance>,
    /// How many of the oldest have gone since, round and round: so each keeps
    /// its place among what is loose.
    gone: usize,
    /// What is in no table's row, the bodies first.
    loose: Vec<SpriteInstance>,
    loose_bodies: usize,
    /// None are left behind (Settings > Corpses remain, off).
    no_bodies: bool,
    /// How many are, at most (None: [`BODIES`]).
    most: Option<usize>,
    /// Who lies dead in one of these is not drawn and leaves no body
    /// (`PlaySession::pits`).
    pub pits: Vec<fio_sim::swallow::Pit>,
    imploding: Vec<Imploding>,
    /// Everybody in Play as last drawn alive, by row as `winged`: who is
    /// blown to pieces swells up from there.
    stood: std::collections::BTreeMap<u32, SpriteInstance>,
    /// Those who burst, and since when.
    bursting: Vec<(SpriteInstance, f64)>,
    /// The time of the last of `Explosions::gibs` that was looked at.
    burst_at: f64,
    beat: u64,
    pictures_version: u64,
    /// Seen from straight above (Overhead): the monsters lie flat, in their
    /// pictures from above, by recipe.
    above: bool,
    top_by_recipe: Vec<Option<Top>>,
    /// The `[Appearance]` pickup look the rows are drawn under.
    pub look: PickupLook,
    /// The rows of icons that spin and those the world lights.
    spins: std::collections::BTreeSet<u32>,
    /// The Sml health in play, and whether some of it is new.
    waves: crate::health_wave::Waves,
    waves_new: bool,
    waves_eye: [f64; 3],
    waves_clock: f64,
    /// (with where each is filed).
    lit: std::collections::BTreeMap<u32, [f64; 3]>,
    lit_cells: Cells<u32>,
    /// The texture of the flat face, by icon.
    flat_tex: [Option<Option<u32>>; 5],
    /// The light at each lit pickup row (by slot), the lights and walls it
    /// was worked out under, and the lines of sight traced: (pickup, light) positions
    /// to whether they see each other.
    pickup_light: std::collections::HashMap<u32, [f32; 3]>,
    light_key: Option<(u64, bool)>,
    sight_seen: std::collections::HashMap<([u64; 3], [u64; 3]), bool>,
    /// Lines of sight traced (tests, diagnostics).
    pub traced: usize,
    /// Play's projectiles: the rockets (the first `rockets`, drawn
    /// additive) then the others (blended), and a version.
    pub play: Vec<SpriteInstance>,
    pub rockets: usize,
    pub play_version: u64,
    /// The bullet marks' cubes (36 vertices each), and a version.
    pub marks: Vec<[f32; 3]>,
    pub marks_version: u64,
    marks_seen: Option<u64>,
    /// The light each armed projectile carries, as renderer light rows,
    /// and a version.
    pub rocket_lights: Vec<[f32; 16]>,
    pub rocket_lights_version: u64,
    /// Textures of Play's billboards by path (None: does not load).
    play_tex: std::collections::HashMap<String, Option<u32>>,
    /// (table version, play) the split was made for.
    split_for: Option<(u64, bool)>,
    /// Rows the editor's view filters leave out ([`Sprites::leave_out`]).
    left_out: std::collections::HashSet<u32>,
    /// Rows of the sprite pass, in order.
    pub sprite_rows: Vec<u32>,
    /// The rows to draw again at the next update.
    touched: Vec<u32>,
    /// Rows looked at by the last update (tests: 0 on an idle frame).
    pub rows_read: usize,
    #[cfg(debug_assertions)]
    checks: crate::light_table::Checks,
    /// Texture per sprite recipe (None: nothing loads, the row is not drawn).
    tex_by_recipe: Vec<Option<u32>>,
    /// The suit's colour of each (one that takes a colour).
    tint_by_recipe: Vec<Option<[f32; 3]>>,
    /// The picture of each new recipe that drew nothing: what the console's
    /// Missing list asks about (the app drains it).
    pub missed: Vec<String>,
    /// What the lists were made under (None: make them again).
    under: Option<Under>,
    /// The sprites as the camera sees them, then as each of `mirrors` does.
    list: List,
    mirror_lists: Vec<List>,
    /// Bumped when `instances` change (the GPU copy follows it).
    pub version: u64,
}

impl Sprites {
    /// Start its versions at `at` (`Scene::count_afresh`).
    pub(crate) fn count_from(&mut self, at: u64) {
        for version in [
            &mut self.player_version,
            &mut self.mirrors_version,
            &mut self.mirrored_version,
            &mut self.pictures_version,
            &mut self.play_version,
            &mut self.marks_version,
            &mut self.rocket_lights_version,
            &mut self.version,
        ] {
            *version = at;
        }
    }

    /// The colour of a recipe's monster, if it takes one.
    pub(crate) fn tint_of(&self, key: i32) -> Option<[f32; 3]> {
        self.tint_by_recipe
            .get(usize::try_from(key).ok()?)
            .copied()?
    }

    /// Whether a recipe's monster always faces who looks at it, its wings
    /// beating.
    pub(crate) fn beats(&self, key: i32) -> bool {
        u32::try_from(key).is_ok_and(|k| self.beat_by_recipe.contains_key(&k))
    }

    /// Show the players as `figures`.
    pub fn set_players(
        &mut self,
        figures: &[Figure],
        eye: [f64; 3],
        now: f64,
        textures: Option<&mut crate::textures::Textures>,
    ) {
        self.above = figures
            .iter()
            .any(|f| matches!(f.body.pose, Pose::Ground { .. }));
        if self.mirrors.is_empty() {
            // (A mirror may show them walking all the same.)
            for p in 0..fio_sim::players::MAX_PLAYERS as u32 {
                if !figures.iter().any(|f| f.player == p) {
                    self.gaits.remove(&(PLAYER_SLOT - p));
                }
            }
        }
        let player = self.figures(figures, eye, now, textures);
        if player != self.player {
            self.player = player;
            self.player_version += 1;
        }
    }

    /// `figures` as `eye` sees them: each one's body, as they look.
    fn figures(
        &mut self,
        figures: &[Figure],
        eye: [f64; 3],
        now: f64,
        textures: Option<&mut crate::textures::Textures>,
    ) -> Vec<SpriteInstance> {
        let mut out = Vec::new();
        let Some(t) = textures else {
            return out;
        };
        for f in figures {
            let b = &f.body;
            let look = f.look.or_plain(|p| t.has(p));
            let ground = matches!(b.pose, Pose::Ground { .. });
            let grounded = ground || matches!(b.pose, Pose::Marine { grounded: true, .. });
            let at = [b.pos[0], b.pos[2]];
            let new = Gait {
                at,
                walked: 0.0,
                moved: None,
            };
            let gait = self.gaits.entry(PLAYER_SLOT - f.player).or_insert(new);
            let walk = gait.step(at, grounded, now);
            // (Only the suit's colour: the same pictures.)
            let pictures = Look {
                tint: [255; 3],
                ..look
            };
            if self.bodies.insert((pictures, ground)) {
                t.preload_paths(body_images(&look, b.pose).iter().map(String::as_str));
                if let Some(beat) = look.beats().then(|| look.picture("idle_1")) {
                    let all = crate::monster_looks::beat(&beat, |p| t.has(p)).unwrap_or_default();
                    t.preload_paths(all.iter().map(String::as_str));
                    self.beat_of.insert(look.variant, all);
                }
            }
            // Until a step's or a shot's picture has loaded the player
            // stands, and that picture is always there: never unseen.
            let mut path = body_image(&look, b, eye, walk);
            let still = body_image(&look, &standing(b), eye, None);
            let dead = matches!(b.pose, Pose::Marine { dead: true, .. });
            if dead && look.beats() {
                self.implodes(PLAYER_SLOT - f.player);
                continue;
            }
            if let Some(all) = self
                .beat_of
                .get(look.variant)
                .filter(|b| !dead && !b.is_empty())
            {
                path = all[crate::monster_looks::beat_at(all.len(), now, f.player)].clone();
            }
            let own = t
                .resolve_path(&path)
                .filter(|id| path != still && t.is_shown(*id));
            let Some(tex) = own.or_else(|| t.show_now(&still)) else {
                continue;
            };
            let tint = look.colour();
            // (A flyer is as wide as high, one that a game brought as wide as
            // its picture.)
            let size = if look.flies() {
                let (w, h) = t.size_of(tex);
                if look.beats() {
                    // (An Angel is lower than a flyer and wider, as those
                    // among the monsters are: 132 high where that is 160.)
                    let high = b.size[1] * 132.0 / 160.0;
                    [high * f64::from(w) / f64::from(h.max(1)), high]
                } else {
                    [b.size[1]; 2]
                }
            } else {
                b.size
            };
            let mut size = size.map(|v| v as f32);
            let mut tex = tex;
            let row = PLAYER_SLOT - f.player;
            let mut lies = false;
            if dead {
                match self.sinks(row, &path.as_str().into(), size) {
                    Some(is) => (tex, size) = is,
                    None => lies = true,
                }
            } else if !ground && !look.beats() {
                let path = still.as_str().into();
                self.lives(row, Living { path, tex, size });
            }
            let sprite = SpriteInstance {
                fixed_yaw: body_yaw(b),
                alpha: b.alpha as f32,
                spin: [if tint.is_some() { TINTED } else { 0.0 }, 0.0, 0.0, BODY],
                edge: tint.unwrap_or_default(),
                ..SpriteInstance::billboard(b.pos.map(|v| v as f32), size, tex)
            };
            if look.beats() {
                self.winged.insert(PLAYER_SLOT - f.player, sprite);
            }
            if lies {
                self.stood.remove(&row);
            } else if !dead && !ground {
                self.stood.insert(row, sprite);
            }
            if lies {
                if self.in_a_pit(&sprite) {
                    self.lying.remove(&row);
                    continue;
                }
                self.lying.insert(row, sprite);
            }
            out.push(sprite);
        }
        out
    }

    /// The other eyes the world is seen from this frame -- the reflections
    /// the view may show, then the portals' views -- and the players as each
    /// sees them. After [`Sprites::set_players`], whose steps they take.
    pub fn set_views(
        &mut self,
        views: &[([f64; 3], Vec<Figure>)],
        now: f64,
        mut textures: Option<&mut crate::textures::Textures>,
    ) {
        if views.is_empty() && self.mirrors.is_empty() {
            return;
        }
        let mirrors: Vec<_> = views
            .iter()
            .map(|(eye, f)| (*eye, self.figures(f, *eye, now, textures.as_deref_mut())))
            .collect();
        if mirrors != self.mirrors {
            self.mirrors = mirrors;
            self.mirrors_version += 1;
        }
    }

    /// Start loading the walk pictures of recipes resolved since the last
    /// call, and take those that have arrived. Looks at what is still to come
    /// alone.
    pub fn load_walks(&mut self, textures: &mut crate::textures::Textures) {
        if self.above {
            self.load_tops(textures);
        }
        self.load_beats(textures);
        fio_prof::tally::rows(self.walks_waiting.len());
        let mut named = Vec::new();
        for &recipe in &self.walks_waiting {
            let walk = &mut self.walk_by_recipe[recipe as usize];
            match walk {
                Walk::Named(paths) if paths.iter().all(|p| textures.has(p)) => {
                    named.extend(paths.iter().cloned());
                }
                // Not every monster walks.
                Walk::Named(_) => *walk = Walk::None,
                Walk::Loading(ids) if ids.iter().all(|&id| textures.is_shown(id)) => {
                    *walk = Walk::Ready(*ids);
                    self.pictures_version += 1;
                }
                _ => {}
            }
        }
        if !named.is_empty() {
            // (Nobody walks while a map opens.)
            let now = !textures.shown_first;
            textures.preload_paths_some_now(named.iter().map(String::as_str), |_| now);
        }
        let walks = &mut self.walk_by_recipe;
        self.walks_waiting.retain(|&recipe| {
            let walk = &mut walks[recipe as usize];
            if let Walk::Named(paths) = walk {
                let ids = paths.each_ref().map(|p| textures.lookup_path(p));
                *walk = match ids {
                    [Some(a), Some(b), Some(c), Some(d)] => Walk::Loading([a, b, c, d]),
                    _ => Walk::None,
                };
            }
            matches!(walk, Walk::Loading(_))
        });
    }

    /// The same for the beats of wings.
    fn load_beats(&mut self, textures: &mut crate::textures::Textures) {
        fio_prof::tally::rows(self.beats_waiting.len());
        for recipe in std::mem::take(&mut self.beats_waiting) {
            let Some(b) = self.beat_by_recipe.get_mut(&recipe) else {
                continue;
            };
            if b.ids.is_empty() {
                let all = crate::monster_looks::beat(&b.paths[0], |p| textures.has(p));
                b.paths = all.unwrap_or_default();
                textures.preload_paths(b.paths.iter().map(String::as_str));
                b.ids = (b.paths.iter())
                    .filter_map(|p| textures.lookup_path(p))
                    .collect();
            }
            if b.ids.iter().all(|&id| textures.is_shown(id)) {
                b.ready = !b.ids.is_empty();
                self.pictures_version += 1;
            } else {
                self.beats_waiting.push(recipe);
            }
        }
    }

    /// The same for the pictures from above.
    fn load_tops(&mut self, textures: &mut crate::textures::Textures) {
        fio_prof::tally::rows(self.tops_waiting.len());
        let mut named = Vec::new();
        for &recipe in &self.tops_waiting {
            let top = &mut self.top_by_recipe[recipe as usize];
            match top {
                Some(t) if t.ids.is_empty() => {
                    if t.paths.iter().all(|p| textures.has(p)) {
                        named.extend(t.paths.iter().cloned());
                    } else {
                        *top = None;
                    }
                }
                Some(t) if t.ids.iter().all(|&id| textures.is_shown(id)) => {
                    t.ready = true;
                    self.pictures_version += 1;
                }
                _ => {}
            }
        }
        if !named.is_empty() {
            textures.preload_paths(named.iter().map(String::as_str));
        }
        let tops = &mut self.top_by_recipe;
        self.tops_waiting.retain(|&recipe| {
            let top = &mut tops[recipe as usize];
            if let Some(t) = top.as_mut().filter(|t| t.ids.is_empty()) {
                let ids: Option<Vec<u32>> =
                    t.paths.iter().map(|p| textures.lookup_path(p)).collect();
                match ids {
                    Some(ids) => t.ids = ids,
                    None => *top = None,
                }
            }
            top.as_ref().is_some_and(|t| !t.ready)
        });
    }

    /// The soldiers' steps, from how far each has come since the last frame:
    /// those the table says moved, and those with a step under way.
    /// `now`: Play's clock; `None` while editing.
    pub fn step_walkers(&mut self, table: &EntityTable, now: Option<f64>) {
        self.rows_read = 0;
        self.renumber(table);
        let beat = now.map_or(0, |t| (t * crate::monster_looks::BEAT_RATE) as u64);
        if std::mem::replace(&mut self.beat, beat) != beat {
            self.touched.extend(&self.beating);
        }
        let Some(now) = now else {
            if !self.gaits.is_empty() {
                self.gaits.clear();
                self.touched
                    .extend(self.walking.drain().map(|(row, _)| row));
                self.stepping.clear();
            }
            self.walkers_seen = None;
            return;
        };
        let moved = self.walkers_seen.and_then(|v| table.changes_since(v));
        self.walkers_seen = Some(table.version());
        let arrived = std::mem::take(&mut self.arrived);
        let mut rows: Vec<u32> = match moved {
            None => self.sprite_rows.clone(),
            Some(moved) => {
                let there = |row: &u32| self.sprite_rows.binary_search(row).is_ok();
                let rows = moved.iter().chain(&self.stepping).chain(&arrived);
                rows.copied().filter(there).collect()
            }
        };
        rows.sort_unstable();
        rows.dedup();
        self.rows_read += rows.len();
        fio_prof::tally::rows(rows.len());
        for row in rows {
            if table.sprite_directions(row as usize).is_none() {
                self.stepping.remove(&row);
                continue;
            }
            let p = table.pos(row as usize);
            let at = [p[0], p[2]];
            let gait = self.gaits.entry(row).or_insert(Gait {
                at,
                walked: 0.0,
                moved: None,
            });
            if gait.at == at && gait.moved.is_none() {
                continue;
            }
            let was = self.walking.get(&row).copied();
            let is = gait.step(at, true, now);
            match gait.moved {
                Some(_) => self.stepping.insert(row),
                None => self.stepping.remove(&row),
            };
            if was != is {
                match is {
                    Some(n) => self.walking.insert(row, n),
                    None => self.walking.remove(&row),
                };
                self.touched.push(row);
            }
        }
    }

    /// The rows numbered anew: the soldiers' steps go with them.
    fn renumber(&mut self, table: &EntityTable) {
        let version = table.rows_version();
        let was = std::mem::replace(&mut self.rows_version, version);
        if was == version {
            return;
        }
        // (Further behind than one, where they went is not known.)
        let next = was + 1 == version;
        let now = |row: u32| table.renumbered(row).filter(|_| next);
        // (The players' are at the far end, above every row.)
        self.gaits = std::mem::take(&mut self.gaits)
            .into_iter()
            .filter_map(|(row, gait)| match row >= FIRST_PLAYER {
                true => Some((row, gait)),
                false => Some((now(row)?, gait)),
            })
            .collect();
        self.walking = std::mem::take(&mut self.walking)
            .into_iter()
            .filter_map(|(row, step)| Some((now(row)?, step)))
            .collect();
        self.stepping = self.stepping.iter().filter_map(|&row| now(row)).collect();
        self.beating = self.beating.iter().filter_map(|&row| now(row)).collect();
        fn anew<T>(was: &mut std::collections::BTreeMap<u32, T>, now: impl Fn(u32) -> Option<u32>) {
            *was = std::mem::take(was)
                .into_iter()
                .filter_map(|(row, i)| match row >= FIRST_PLAYER {
                    true => Some((row, i)),
                    false => Some((now(row)?, i)),
                })
                .collect();
        }
        anew(&mut self.winged, now);
        anew(&mut self.stood, now);
        anew(&mut self.living, now);
        anew(&mut self.sinking, now);
        anew(&mut self.lying, now);
        self.waves.renumber(now);
        for rows in [&mut self.sprite_rows, &mut self.arrived, &mut self.touched] {
            *rows = rows.iter().filter_map(|&row| now(row)).collect();
        }
    }

    /// Bring the instances up to date for `table` seen from `eye`; true
    /// when they changed. `load` maps a project-relative image path to its
    /// texture, or None when it does not load.
    pub fn update(
        &mut self,
        table: &EntityTable,
        play: bool,
        eye: [f64; 3],
        load: impl FnMut(&str) -> Option<u32>,
    ) -> bool {
        self.update_with(table, play, eye, None, load)
    }

    /// [`Sprites::update`] with the weapon pickups' frame (`frame`: None
    /// draws them as plain sprites under the look, still and unlit).
    pub fn update_with(
        &mut self,
        table: &EntityTable,
        play: bool,
        eye: [f64; 3],
        frame: Option<&PickupFrame<'_>>,
        load: impl FnMut(&str) -> Option<u32>,
    ) -> bool {
        self.update_with_pick(table, play, eye, frame, None, load)
    }

    /// update_with with the Play entity selected by the console pick
    /// command (its entity-table slot).
    pub fn update_with_pick(
        &mut self,
        table: &EntityTable,
        play: bool,
        eye: [f64; 3],
        frame: Option<&PickupFrame<'_>>,
        picked_slot: Option<u32>,
        mut load: impl FnMut(&str) -> Option<u32>,
    ) -> bool {
        self.split(table, play);
        if let Some(f) = frame {
            self.light_pickups(table, f, play);
        }
        if std::mem::take(&mut self.waves_new) {
            self.waves.find();
        }
        // It runs by the clock and towards the player, in mirrors as well.
        if let Some(f) = frame {
            (self.waves_eye, self.waves_clock) = (eye, f.clock);
            self.touched.extend(self.waves.rows());
        }
        // The clock matters only while a pickup spins.
        let clock = match frame {
            Some(f) if !self.spins.is_empty() && self.look.rotates => {
                (f.clock * SPIN_RATE).to_bits()
            }
            _ => 0,
        };
        let above = self.above;
        let under = (
            play,
            self.look,
            clock,
            picked_slot,
            above,
            self.pictures_version,
        );
        let whole = match self.under {
            Some(was) if was != under => {
                if was.2 != clock {
                    self.touched.extend(&self.spins);
                }
                if was.3 != picked_slot {
                    self.touched.extend(was.3.into_iter().chain(picked_slot));
                }
                let rest = |u: Under| (u.0, u.1, u.4, u.5);
                rest(was) != rest(under)
            }
            was => was.is_none(),
        };
        self.under = Some(under);
        // Recipes seen for the first time (an append-only table).
        let recipes = table.sprite_recipes();
        while self.tex_by_recipe.len() < recipes.len() {
            let recipe = &recipes[self.tex_by_recipe.len()];
            let tex = recipe.iter().find_map(|(key, name, folder, _)| {
                let keyed = KEYED.iter().find(|(k, _)| k == key).map(|(_, f)| *f);
                if let Some(t) = keyed.and_then(|f| load(&format!("assets/sprites/{f}"))) {
                    return Some((t, None));
                }
                let path = sprite_path(name, folder)?;
                Some((load(&path)?, Some(path)))
            });
            let (tex, path) = tex.map_or((None, None), |(t, p)| (Some(t), p));
            let walk = path.as_deref().and_then(walk_images);
            let own = path.as_deref().and_then(crate::monster_looks::own_colour);
            let brought = path.as_deref().and_then(crate::monster_looks::own_flyer);
            self.leaves_nothing.push(
                path.as_deref()
                    .is_some_and(crate::monster_looks::leaves_nothing),
            );
            let key = recipe.first().map_or("", |r| &*r.0);
            self.monster_by_recipe.push(
                path.as_deref()
                    .filter(|_| key.starts_with("msprite_"))
                    .map(|p| (p.into(), key.contains("_dead_"))),
            );
            self.tint_by_recipe.push(own.map(|own| {
                let tint = recipe
                    .first()
                    .and_then(|r| fio_sim::entity_rows::tint_of_key(&r.0))
                    .unwrap_or(own.map(|c| f32::from(c) / 255.0));
                match brought {
                    Some(_) => crate::monster_looks::seen_in(tint),
                    None => tint,
                }
            }));
            self.top_by_recipe
                .push(path.as_deref().and_then(top_images).map(|(still, steps)| {
                    Top {
                        paths: [still]
                            .into_iter()
                            .chain(steps.into_iter().flatten())
                            .collect(),
                        ids: Vec::new(),
                        ready: false,
                    }
                }));
            let id = self.walk_by_recipe.len() as u32;
            if walk.is_some() {
                self.walks_waiting.push(id);
            }
            if let Some(first) = path.filter(|p| crate::monster_looks::beat(p, |_| false).is_some())
            {
                let beat = Top {
                    paths: vec![first],
                    ids: Vec::new(),
                    ready: false,
                };
                self.beat_by_recipe.insert(id, beat);
                self.beats_waiting.push(id);
            }
            if self.top_by_recipe.last().is_some_and(Option::is_some) {
                self.tops_waiting.push(id);
            }
            self.walk_by_recipe
                .push(walk.map_or(Walk::None, Walk::Named));
            // No picture at all: the first it names, for the Missing list.
            if tex.is_none() {
                self.missed.extend(first_image(recipe));
            }
            self.tex_by_recipe.push(tex);
        }
        let mut touched = std::mem::take(&mut self.touched);
        touched.sort_unstable();
        touched.dedup();
        let mut draw = |s: &mut Self, list: &mut List, eye, above, players: &[SpriteInstance]| {
            s.draw(
                table,
                eye,
                above,
                frame,
                picked_slot,
                players,
                list,
                (&touched, whole),
                &mut load,
            )
        };
        let mut list = std::mem::take(&mut self.list);
        let player = std::mem::take(&mut self.player);
        let news = draw(self, &mut list, eye, above, &player);
        (self.player, self.list) = (player, list);
        // The same as each mirror sees them, one list after the other.
        let mirrors = std::mem::take(&mut self.mirrors);
        let mut lists = std::mem::take(&mut self.mirror_lists);
        let mut mirrored = lists.len() != mirrors.len();
        lists.resize_with(mirrors.len(), List::default);
        for (list, (eye, players)) in lists.iter_mut().zip(&mirrors) {
            mirrored |= draw(self, list, *eye, false, players);
        }
        (self.mirrors, self.mirror_lists) = (mirrors, lists);
        if mirrored {
            self.lay_out_mirrors();
        }
        touched.clear();
        self.touched = touched;
        self.version += u64::from(news);
        news
    }

    /// The mirrors' lists one after the other.
    fn lay_out_mirrors(&mut self) {
        self.mirrored.clear();
        self.mirror_ranges.clear();
        for list in &self.mirror_lists {
            let from = self.mirrored.len() as u32;
            self.mirrored.extend(&list.instances);
            self.mirror_ranges.push(from..self.mirrored.len() as u32);
        }
        self.mirrored_version += 1;
    }

    /// Beside the bodies, `others` are drawn that are in no table's row: each
    /// where it goes among the rest, in every list.
    fn put_loose(&mut self, others: impl IntoIterator<Item = SpriteInstance>) {
        let n = self.remains.len();
        self.loose_bodies = n;
        self.loose.clear();
        let first = if n > 0 { (n - self.gone % n) % n } else { 0 };
        self.loose
            .extend((0..n).map(|i| self.remains[(first + i) % n]));
        self.loose.extend(others);
        let loose = (n, &self.loose[..]);
        if let Some(eye) = self.list.eye {
            self.version += u64::from(self.list.put_loose(eye, loose));
        }
        let mut mirrored = false;
        for list in &mut self.mirror_lists {
            mirrored |= list.eye.is_some_and(|eye| list.put_loose(eye, loose));
        }
        if mirrored {
            self.lay_out_mirrors();
        }
    }

    /// What is in no table's row: the bodies left behind, then shots and signs.
    pub fn loose(&self) -> &[SpriteInstance] {
        &self.loose
    }

    /// The sprites as the camera sees them, back to front.
    pub fn instances(&self) -> &[SpriteInstance] {
        &self.list.instances
    }

    /// The instances written since the last call, for the renderer: none of
    /// those outside have changed. (Past the end where the list got shorter.)
    pub fn take_changed(&mut self) -> std::ops::Range<usize> {
        self.list.changed.take().unwrap_or(0..0)
    }

    /// Bring `list` up to date as `eye` sees it, with the players' bodies:
    /// the rows `touched`, or `whole`. `above`: the monsters lying flat, from
    /// straight above. Whether anything it draws differs.
    #[allow(clippy::too_many_arguments)]
    fn draw(
        &mut self,
        table: &EntityTable,
        eye: [f64; 3],
        above: bool,
        frame: Option<&PickupFrame<'_>>,
        picked_slot: Option<u32>,
        players: &[SpriteInstance],
        list: &mut List,
        (touched, whole): (&[u32], bool),
        load: &mut impl FnMut(&str) -> Option<u32>,
    ) -> bool {
        // An eye that moved is another distance from every one of them. Many
        // changed at once: quicker laid out again than one by one.
        let moved = list.eye.map(|e| e.map(f64::to_bits)) != Some(eye.map(f64::to_bits));
        if whole || moved || touched.len() * PATCH_SHARE > self.sprite_rows.len().max(PATCH_LEAST) {
            let mut rows = Vec::with_capacity(self.sprite_rows.len() + players.len());
            let sprite_rows = std::mem::take(&mut self.sprite_rows);
            self.rows_read += sprite_rows.len();
            fio_prof::tally::rows(sprite_rows.len());
            for &row in &sprite_rows {
                let i = self.sprite_of(table, row, eye, above, frame, picked_slot, load);
                rows.extend(i.map(|i| (depth_of(table.pos(row as usize), eye), row, i)));
            }
            self.sprite_rows = sprite_rows;
            for (p, row) in players.iter().zip(FIRST_PLAYER..) {
                rows.push((player_depth(p, eye), row, *p));
            }
            let loose = (self.loose_bodies, &self.loose[..]);
            for (i, l) in self.loose.iter().enumerate() {
                rows.push((loose_depth(loose, i, eye), FIRST_LOOSE + i as u32, *l));
            }
            return list.fill(eye, rows, table.count());
        }
        let mut news = false;
        self.rows_read += touched.len();
        fio_prof::tally::rows(touched.len());
        list.make_room(table.count());
        for &row in touched {
            let now = match self.sprite_rows.binary_search(&row) {
                Ok(_) => self.sprite_of(table, row, eye, above, frame, picked_slot, load),
                Err(_) => None,
            };
            news |= list.put_row(
                row,
                now.map(|i| (depth_of(table.pos(row as usize), eye), i)),
            );
        }
        news |= list.put_players(eye, players);
        news |= list.put_loose(eye, (self.loose_bodies, &self.loose));
        #[cfg(debug_assertions)]
        if self.checks.due() {
            let (mut fresh, looked) = (List::default(), self.rows_read);
            let all = (&[][..], true);
            fio_prof::tally::aside(|| {
                self.draw(
                    table,
                    eye,
                    above,
                    frame,
                    picked_slot,
                    players,
                    &mut fresh,
                    all,
                    load,
                )
            });
            self.rows_read = looked;
            assert_eq!(
                fresh.instances, list.instances,
                "sprites patched and made afresh"
            );
        }
        news
    }

    /// One row as `eye` sees it, or None when no picture of it loads.
    #[allow(clippy::too_many_arguments)]
    fn sprite_of(
        &mut self,
        table: &EntityTable,
        row: u32,
        eye: [f64; 3],
        above: bool,
        frame: Option<&PickupFrame<'_>>,
        picked_slot: Option<u32>,
        load: &mut impl FnMut(&str) -> Option<u32>,
    ) -> Option<SpriteInstance> {
        let slot = row as usize;
        let pos = table.pos(slot);
        let mut key = table.sprite_key(slot);
        if let Some(views) = table.sprite_directions(slot) {
            key = views[view_rotation(pos, table.monster_angle(slot), eye)];
        }
        let pickup = frame.and_then(|_| table.pickup(slot));
        let mut tex = usize::try_from(key)
            .ok()
            .and_then(|k| self.tex_by_recipe.get(k))
            .copied()
            .flatten();
        if let Some(&n) = self.walking.get(&(slot as u32)) {
            let walk = usize::try_from(key)
                .ok()
                .and_then(|k| self.walk_by_recipe.get(k));
            if let Some(Walk::Ready(ids)) = walk {
                tex = Some(ids[usize::from(n)]);
            }
        }
        let play = self.split_for.is_some_and(|s| s.1);
        let kind = usize::try_from(key).ok();
        if play && kind.is_some_and(|k| self.leaves_nothing.get(k) == Some(&true)) {
            self.implodes(row);
            return None;
        }
        let mut winged = false;
        if let Some(b) = u32::try_from(key)
            .ok()
            .and_then(|k| self.beat_by_recipe.get(&k))
        {
            winged = play;
            self.beating.insert(row);
            if b.ready {
                let phase = table.handle(slot).map_or(0, |h| h.slot);
                let at = (self.beat + 5 * u64::from(phase)) % b.ids.len() as u64;
                tex = Some(b.ids[at as usize]);
            }
        }
        let (mut size, mut yaw) = (table.sprite_size(slot), table.sprite_fixed_yaw(slot));
        // One standing along another up (a gravity volume) stays so.
        let top = usize::try_from(key)
            .ok()
            .filter(|_| above && yaw > -20001.0)
            .and_then(|k| self.top_by_recipe.get(k)?.as_ref())
            .filter(|t| t.ready);
        if let Some(t) = top {
            let step = self.walking.get(&(slot as u32));
            let step = step.and_then(|&n| t.ids.get(1 + usize::from(n)));
            tex = Some(*step.unwrap_or(&t.ids[0]));
            // The player's size, whatever the monster's own (owner).
            size = [fio_sim::play_camera::GROUND_SPRITE as f32; 2];
            let turn = table.monster_angle(slot).to_radians();
            yaw = (-40000.0 - 1000.0 * turn.rem_euclid(std::f64::consts::TAU)) as f32;
        }
        let who = kind.filter(|_| play && !above);
        let who = who.and_then(|k| self.monster_by_recipe.get(k)?.clone());
        let mut lies = false;
        let alive = matches!(who, Some((_, false)));
        if let Some((path, dead)) = who {
            match (dead, tex) {
                (true, _) => match self.sinks(row, &path, size) {
                    Some(is) => (tex, size) = (Some(is.0), is.1),
                    None => lies = true,
                },
                (false, Some(tex)) => self.lives(row, Living { path, tex, size }),
                _ => {}
            }
        }
        let (mut spin, mut edge, mut light) = ([0.0f32; 4], [0.0f32; 3], [0.0f32; 3]);
        let mut alpha = table.render_alpha(slot);
        if let Some(p) = pickup {
            if let Some(icon) = p.icon {
                let icon = usize::from(icon);
                // `set_pickup_look`: the table resolved the Neon face;
                // the Flat look wears the shipped badge.
                if !self.look.neon {
                    tex = *self.flat_tex[icon].get_or_insert_with(|| load(WEAPON_ICONS[icon].1));
                }
                let shape = self.look.shape();
                if shape != 0 {
                    let clock = frame.map_or(0.0, |f| f.clock);
                    spin = [
                        f32::from(shape),
                        spin_angle(clock, p.phase),
                        spin_thickness(shape),
                        0.0,
                    ];
                }
                edge = edge_colour(self.look.neon, icon);
            } else if let Some(rim) = p.coin {
                // A game's own: a coin whatever the look.
                let clock = frame.map_or(0.0, |f| f.clock);
                let turn = if self.look.rotates {
                    spin_angle(clock, p.phase)
                } else {
                    0.0
                };
                let round = f32::from(SPIN_ROUND);
                spin = [round, turn, spin_thickness(SPIN_ROUND), 0.0];
                edge = rgb(rim);
                // It comes back with a pulse, not faded in.
                let there = f64::from(table.render_alpha(slot));
                if there < 1.0 {
                    let pulse = coin_pulse(there * fio_sim::pickups::RESPAWN_FADE_DURATION);
                    size = size.map(|s| s * pulse as f32);
                    alpha = 1.0;
                }
            }
            if p.lit {
                spin[3] = 1.0;
                light = self
                    .pickup_light
                    .get(&(slot as u32))
                    .copied()
                    .unwrap_or([BASE_AMBIENT as f32; 3]);
            }
        }
        // A suit that takes a colour (the shader).
        let tint = usize::try_from(key)
            .ok()
            .and_then(|k| self.tint_by_recipe.get(k).copied().flatten());
        if let (Some(tint), None) = (tint, pickup) {
            spin[0] = TINTED;
            edge = tint;
        }
        if pickup.is_none() && table.class_bits(slot) & ENT_MONSTER != 0 {
            let bright = table.class_bits(slot) & ENT_BRIGHT != 0;
            spin[3] = if bright { BRIGHT_BODY } else { BODY };
        }
        // (An Angel's eye stays clean: the shader is told whose wounds they are.)
        let mut wound = table.sprite_wound(slot);
        let path = kind.and_then(|k| self.monster_by_recipe.get(k)?.as_ref());
        if wound > 0.0 && path.is_some_and(|(p, _)| p.contains("/angel/")) {
            wound += ANGELS_WOUND;
        }
        let mut at = pos;
        if let (Some(f), true) = (frame, pickup.is_some_and(|p| p.waves)) {
            at[1] += self.waves.rise(row, f.clock, self.waves_eye);
        }
        let sprite = SpriteInstance {
            pos: at.map(|v| v as f32),
            size,
            fixed_yaw: yaw,
            alpha: alpha + wound,
            tex: tex?,
            spin,
            edge,
            light,
            pick: if picked_slot == Some(row) {
                [1.0, 0.55, 0.1, 0.65]
            } else {
                [0.0; 4]
            },
            offset: [0.0; 2],
        };
        if winged {
            self.winged.insert(row, sprite);
        }
        if lies {
            self.stood.remove(&row);
        } else if alive {
            self.stood.insert(row, sprite);
        }
        if lies {
            if self.in_a_pit(&sprite) {
                self.lying.remove(&row);
                return None;
            }
            self.lying.insert(row, sprite);
        }
        Some(sprite)
    }

    /// The Angel drawn as `row` has died: it goes in on itself from here.
    fn implodes(&mut self, row: u32) {
        self.imploding.extend(
            self.winged
                .remove(&row)
                .map(|of| Imploding { of, born: None }),
        );
    }

    /// Whoever is drawn as `row` is alive, and looks so.
    fn lives(&mut self, row: u32, is: Living) {
        self.sinking.remove(&row);
        self.living.insert(row, is);
        if let Some(body) = self.lying.remove(&row) {
            self.leave(body);
        }
    }

    fn in_a_pit(&self, body: &SpriteInstance) -> bool {
        let at = |k: usize| f64::from(body.pos[k]);
        let within = |(lo, hi): &fio_sim::swallow::Pit| {
            (0..3).all(|k| lo[k] <= at(k) && at(k) <= hi[k])
        };
        self.pits.iter().any(within)
    }

    /// `body` lies there from now on.
    pub fn leave(&mut self, body: SpriteInstance) {
        if self.no_bodies || self.in_a_pit(&body) {
            return;
        }
        let most = self.most.unwrap_or(BODIES);
        if self.remains.len() >= most {
            self.remains.pop_front();
            self.gone = (self.gone + 1) % most;
        }
        self.remains.push_back(body);
    }

    /// Brushes have moved, from between these corners by so much: the bodies
    /// that lay on them have too.
    pub fn carry(&mut self, moved: &[([f64; 3], [f64; 3], [f64; 3])]) {
        if moved.is_empty() {
            return;
        }
        for body in &mut self.remains {
            let [x, y, z] = body.pos.map(f64::from);
            let feet = y - f64::from(body.size[1]) / 2.0;
            let under = moved.iter().find(|(lo, hi, _)| {
                (lo[0]..=hi[0]).contains(&x)
                    && (lo[2]..=hi[2]).contains(&z)
                    && (feet - hi[1]).abs() <= CARRIES
            });
            if let Some((_, _, by)) = under {
                body.pos = std::array::from_fn(|k| body.pos[k] + by[k] as f32);
            }
        }
    }

    /// Whether whoever comes back to life leaves a body. Those that lie about
    /// go too when it is switched off.
    pub fn keep_bodies(&mut self, on: bool) {
        self.no_bodies = !on;
        if !on {
            self.remains.clear();
            self.gone = 0;
        }
    }

    /// No more than `most` (not 0) lie about from now on: of those that do,
    /// the oldest go at once.
    pub fn most_bodies(&mut self, most: usize) {
        if self.most.replace(most) != Some(most) {
            let over = self.remains.len().saturating_sub(most);
            self.remains.drain(..over);
            self.gone = 0;
        }
    }

    /// No bodies lie about any more: another game, or an earlier one.
    pub fn forget_bodies(&mut self) {
        self.lying.clear();
        self.remains.clear();
        self.gone = 0;
    }

    /// Whoever is drawn as `row` is dead, in the picture `dead` and `size`:
    /// the texture and size to draw while they sink into it. None: they lie
    /// there, or were never seen alive.
    fn sinks(
        &mut self,
        row: u32,
        dead: &std::sync::Arc<str>,
        size: [f32; 2],
    ) -> Option<(u32, [f32; 2])> {
        if let Some(of) = self.living.remove(&row) {
            let new = Sinking {
                of,
                dead: dead.clone(),
                dead_size: size,
                how: Sinks::Asked,
            };
            self.sinking.insert(row, new);
        }
        let s = self.sinking.get(&row)?;
        Some(match s.how {
            Sinks::Flows {
                tex, shown: true, ..
            } => (tex, s.dead_size),
            _ => (s.of.tex, s.of.size),
        })
    }

    /// Paint those who sink into their remains as they are at `now`, seconds
    /// of Play (None: not playing). Before the rows are drawn.
    pub fn sink(&mut self, t: &mut crate::textures::Textures, now: Option<f64>) {
        let Some(now) = now else {
            self.living.clear();
            self.sinking.clear();
            return;
        };
        if self.sinking.is_empty() {
            return;
        }
        let mut free: Vec<usize> = (0..crate::melting::MOST).collect();
        for s in self.sinking.values() {
            if let Sinks::Flows { slot, .. } = s.how {
                free.retain(|f| *f != slot);
            }
        }
        let touched = &mut self.touched;
        self.sinking.retain(|&row, s| {
            let mut news = false;
            let stays = s.step(t, now, &mut free, &mut news);
            if (news || !stays) && row < FIRST_PLAYER {
                touched.push(row);
            }
            stays
        });
    }

    /// The pictures Play will want at any moment, to load before it can
    /// start: what the players look like (first, so there is room for them),
    /// and every way `world`'s monsters, and those it spawns, may be seen.
    pub fn precache(world: &fio_world::World, looks: &[Look], t: &mut crate::textures::Textures) {
        use fio_sim::entity_rows::{monster_sprite_candidates, MonsterState};
        let mut paths: Vec<String> = Vec::new();
        for look in looks {
            for pose in [
                Pose::Marine {
                    firing: false,
                    dead: false,
                    grounded: true,
                },
                Pose::Ground {
                    frame: "player1",
                    held: InHand::Long,
                },
            ] {
                paths.extend(body_images(look, pose));
            }
        }
        let now = !t.shown_first;
        t.preload_paths_some_now(paths.iter().map(String::as_str), |_| now);
        let text =
            |p: &fio_json::Map, k: &str| p.get(k).map(fio_logic::pystr::py_str).unwrap_or_default();
        let words = [
            "monster_type",
            "variant",
            "helmet",
            "custom_idle",
            "custom_shoot",
            "custom_dead",
        ];
        let mut kinds = std::collections::BTreeMap::new();
        for p in &world.things.props {
            let spawned = p
                .get("spawn_properties")
                .and_then(fio_json::Value::as_object);
            for p in [Some(p), spawned].into_iter().flatten() {
                if p.contains_key("monster_type") {
                    kinds.entry(words.map(|k| text(p, k))).or_insert(p);
                }
            }
        }
        paths.clear();
        if !kinds.is_empty() {
            paths.extend(["rocket", "projectile"].map(|n| format!("assets/sprites/{n}.png")));
        }
        for p in kinds.into_values() {
            let turns = (1..=8).flat_map(|v| {
                [
                    (MonsterState::Live, Some(v)),
                    (MonsterState::Shooting, Some(v)),
                ]
            });
            for (state, turn) in turns.chain([(MonsterState::Dead, None)]) {
                let recipe = monster_sprite_candidates(p, state, turn);
                let found = recipe
                    .iter()
                    .filter_map(|(_, name, folder, _)| sprite_path(name, folder))
                    .find(|p| t.has(p));
                let beat =
                    (found.as_deref()).and_then(|p| crate::monster_looks::beat(p, |p| t.has(p)));
                paths.extend(beat.into_iter().flatten());
                let walk = found
                    .as_deref()
                    .and_then(walk_images)
                    .filter(|w| w.iter().all(|p| t.has(p)));
                let above = found
                    .as_deref()
                    .and_then(top_images)
                    .map(|(still, steps)| [still].into_iter().chain(steps.into_iter().flatten()));
                paths.extend(above.into_iter().flatten().filter(|p| t.has(p)));
                paths.extend(found.into_iter().chain(walk.into_iter().flatten()));
            }
        }
        t.preload_paths_some_now(paths.iter().map(String::as_str), |_| now);
    }

    /// The image each recipe not resolved yet tries first: decoded together
    /// (`Textures::preload_paths`, every core) before `update` resolves
    /// them, which then finds them loaded. Empty once all are resolved.
    pub fn pending_images(&self, table: &EntityTable) -> Vec<String> {
        let recipes = table.sprite_recipes();
        recipes
            .get(self.tex_by_recipe.len()..)
            .unwrap_or(&[])
            .iter()
            .filter_map(|recipe| first_image(recipe))
            .collect()
    }

    /// Of [`Self::pending_images`], those a map shows as it opens: every
    /// thing's own (the 2D views have the hidden and the parked ones too),
    /// and a monster's from all sides if the 3D view shows it.
    pub fn shown_images(table: &EntityTable) -> std::collections::HashSet<String> {
        let mut seen = vec![false; table.sprite_recipes().len()];
        for row in table.visible_slots() {
            let views = table.sprite_directions(row).filter(|_| !table.hidden(row));
            for id in views.into_iter().flatten().chain([table.sprite_key(row)]) {
                if let Some(s) = seen.get_mut(id as usize) {
                    *s = true;
                }
            }
        }
        let shown = table.sprite_recipes().iter().zip(seen).filter(|(_, s)| *s);
        shown
            .filter_map(|(recipe, _)| first_image(recipe))
            .collect()
    }

    /// `light_pickups`: the light at each lit pickup (`PickupLighting`),
    /// worked out again for the rows that changed and, when lights did, for
    /// those one of them reaches; a line of sight (to a light that casts
    /// shadows, in Play) is traced only for a pair not traced at these
    /// positions before.
    fn light_pickups(&mut self, table: &EntityTable, f: &PickupFrame<'_>, play: bool) {
        let walls = play && f.sight.is_some();
        let version = f.lights.version();
        let balls = match self.light_key {
            Some((seen, was)) if was == walls => f.lights.since(seen),
            _ => None,
        };
        self.light_key = Some((version, walls));
        let mut rows: Vec<u32> = match balls {
            None => self.lit.keys().copied().collect(),
            Some(balls) => {
                let lit = |row: &&u32| self.lit.contains_key(row);
                let mut rows: Vec<u32> = self.touched.iter().filter(lit).copied().collect();
                for (pos, radius) in balls {
                    // (A little over: the pickup's place is taken in float32.)
                    let reach = radius.max(0.0) + 1.0;
                    self.rows_read += self.lit_cells.near(pos, reach, |keys| {
                        rows.extend(keys.iter().filter(|row| {
                            let at = self.lit[*row];
                            let d2: f64 = (0..3).map(|k| (at[k] - pos[k]).powi(2)).sum();
                            d2 <= reach * reach
                        }));
                    });
                }
                rows
            }
        };
        rows.sort_unstable();
        rows.dedup();
        if self.sight_seen.len() > 65536 {
            self.sight_seen.clear();
        }
        self.rows_read += rows.len();
        fio_prof::tally::rows(rows.len());
        let (mut ids, mut near) = (Vec::new(), Vec::new());
        for row in rows {
            // float32 positions, as the table's columns.
            let at = table.pos(row as usize).map(|v| v as f32 as f64);
            f.lights.reaching(at, &mut ids, &mut near);
            let mut light = [BASE_AMBIENT; 3];
            for l in &near {
                let d = ((0..3).map(|k| (at[k] - l.pos[k]).powi(2)).sum::<f64>()).sqrt();
                let w = falloff(d, l.radius);
                if w <= 0.0 {
                    continue;
                }
                if let (true, Some(sight)) = (l.shadows, f.sight) {
                    let pair = (at.map(f64::to_bits), l.pos.map(f64::to_bits));
                    let seen = match self.sight_seen.get(&pair) {
                        Some(&v) => v,
                        None => {
                            self.traced += 1;
                            let v = sight(at, l.pos);
                            self.sight_seen.insert(pair, v);
                            v
                        }
                    };
                    if !seen {
                        continue;
                    }
                }
                for k in 0..3 {
                    light[k] += w * l.rgb[k];
                }
            }
            let light = light.map(|v| v as f32);
            if self.pickup_light.insert(row, light) != Some(light) {
                self.touched.push(row);
            }
        }
    }

    /// Play's projectiles, bullet marks and the lights armed projectiles
    /// carry, from the session (`_publish_projectile_render_snapshot`,
    /// `mark_positions`); `None` (editing) clears them. Each list is made
    /// again only when the simulation changed it. Over them, the "!" and
    /// "?" of `table`'s alerted monsters.
    pub fn update_play(
        &mut self,
        session: Option<&fio_sim::session::PlaySession>,
        table: &EntityTable,
        mut load: impl FnMut(&str) -> Option<u32>,
    ) {
        let Some(s) = session else {
            self.winged.clear();
            self.imploding.clear();
            self.stood.clear();
            self.bursting.clear();
            self.burst_at = 0.0;
            self.living.clear();
            self.sinking.clear();
            self.forget_bodies();
            if !self.loose.is_empty() {
                self.put_loose([]);
            }
            if !self.play.is_empty() || self.rockets != 0 {
                self.play.clear();
                self.rockets = 0;
                self.play_version += 1;
            }
            if !self.marks.is_empty() {
                self.marks.clear();
                self.marks_version += 1;
            }
            self.marks_seen = None;
            if !self.rocket_lights.is_empty() {
                self.rocket_lights.clear();
                self.rocket_lights_version += 1;
            }
            return;
        };
        // The bullet marks: a 2-unit cube about each.
        let marks_version = s.gunfire.marks_version;
        if self.marks_seen != Some(marks_version) || self.marks.len() != s.gunfire.marks.len() * 36
        {
            self.marks_seen = Some(marks_version);
            self.marks = s
                .gunfire
                .marks
                .iter()
                .flat_map(|m| {
                    CUBE.iter()
                        .map(move |c| [m.pos.x + c[0], m.pos.y + c[1], m.pos.z + c[2]])
                })
                .collect();
            self.marks_version += 1;
        }
        let store = &s.monsters.combat.projectiles;
        let armed = s.gunfire.armed();
        fio_prof::tally::rows(store.len());
        let hops: Vec<(u32, f64)> = (self.waves.rows().filter(|row| self.shows(**row)))
            .map(|&row| (row, self.waves.rise(row, self.waves_clock, self.waves_eye)))
            .collect();
        let mut tex = |path: &str| -> Option<u32> {
            if let Some(t) = self.play_tex.get(path) {
                return *t;
            }
            let t = load(path);
            self.play_tex.insert(path.to_string(), t);
            t
        };
        let mut play = Vec::new();
        let mut lights = Vec::new();
        let mut plain: Vec<usize> = Vec::new();
        // Rockets: armed rows flown ROCKET_HIDDEN_NEAR, drawn additive.
        let rocket_tex = tex("assets/sprites/rocket.png");
        for i in 0..store.len() {
            match armed.get(i).copied().flatten() {
                Some(a) => {
                    if store.distance[i] >= ROCKET_HIDDEN_NEAR {
                        if let Some(t) = rocket_tex {
                            play.push(SpriteInstance::billboard(
                                s.drawn_shot(i),
                                ROCKET_SPRITE_SIZE,
                                t,
                            ));
                        }
                    }
                    if let Some((colour, intensity, radius)) = a.light {
                        let c = colour.map(|v| (v as f64 / 255.0).clamp(0.0, 1.0) as f32);
                        let p = s.drawn_shot(i);
                        lights.push([
                            p[0],
                            p[1],
                            p[2],
                            intensity as f32,
                            c[0],
                            c[1],
                            c[2],
                            radius as f32,
                            p[0],
                            p[1],
                            p[2],
                            0.0,
                            0.0,
                            0.0,
                            0.0,
                            0.0,
                        ]);
                    }
                }
                // (A flyer's own, not in its eyes.)
                None if store.distance[i] < ROCKET_HIDDEN_NEAR
                    && fio_ai::projectile::owner_player(store.owner_id[i]).is_some() => {}
                None => {
                    // Spit shines green on what it passes.
                    if store.weapon[i].is_empty() && lights.len() < SPIT_LIGHTS {
                        lights.push(spit_light(s.drawn_shot(i), 1.5, 190.0));
                    }
                    plain.push(i);
                }
            }
        }
        // ... and so does the splat it leaves, for a while (the newest first).
        for splat in s.gunfire.spit.iter().rev() {
            let glow = splat_glow(s.clock - splat.born);
            if glow <= 0.0 || lights.len() >= SPIT_GLOWS {
                break;
            }
            let p = [0, 1, 2].map(|k| (splat.centre[k] - splat.forward[k] * 26.0) as f32);
            lights.push(spit_light(p, 1.2 * glow, 210.0));
        }
        // Whoever glows lights up what is about them.
        for (row, colour) in table.glowing() {
            // (A pickup only while it is there.)
            let away = |t: &(fio_world::Handle, f64)| table.row(t.0) == Some(row);
            if s.pickups.coming_back().iter().any(away) {
                continue;
            }
            lights.push(body_light(table.pos(row), colour));
        }
        for (n, p) in s.players.iter().enumerate() {
            if let Some(colour) = p.glow.filter(|_| !p.vitals.dead) {
                let at = s.body_seen(n).map_or_else(|| p.pos(), |b| b.pos);
                lights.push(body_light(at, colour));
            }
        }
        let rockets = play.len();
        // The others: the default sprite's first, then each monster's own
        // Projectile Sprite in the order the monsters set them.
        let default_tex =
            tex("assets/sprites/projectile.png").or_else(|| tex("assets/sprites/monster.png"));
        let sprites = &s.monsters.combat.projectile_sprites;
        let own = |i: usize| sprites.iter().position(|(o, _)| *o == store.owner_id[i]);
        if let Some(t) = default_tex {
            for &i in plain.iter().filter(|&&i| own(i).is_none()) {
                play.push(SpriteInstance::billboard(
                    s.drawn_shot(i),
                    PROJECTILE_SPRITE_SIZE,
                    t,
                ));
            }
        }
        let mut batches: Vec<(&str, Vec<usize>)> = Vec::new();
        for (k, (_, sprite)) in sprites.iter().enumerate() {
            let rows: Vec<usize> = plain
                .iter()
                .copied()
                .filter(|&i| own(i) == Some(k))
                .collect();
            if rows.is_empty() {
                continue;
            }
            match batches.iter_mut().find(|b| b.0 == sprite.as_str()) {
                Some(b) => b.1.extend(rows),
                None => batches.push((sprite.as_str(), rows)),
            }
        }
        for (sprite, mut rows) in batches {
            rows.sort_unstable();
            let path = sprite.replace('\\', "/");
            let path = if path.starts_with("assets/") {
                path
            } else {
                format!("assets/{path}")
            };
            let Some(t) = tex(&path).or(default_tex) else {
                continue;
            };
            for i in rows {
                play.push(SpriteInstance::billboard(
                    s.drawn_shot(i),
                    PROJECTILE_SPRITE_SIZE,
                    t,
                ));
            }
        }
        // What each alerted monster has noticed, over its head.
        let alerts = table.alerts().filter(|_| !s.no_alert_marks);
        for (row, icon) in alerts {
            let Some(name) = ALERT_ICONS.get(usize::from(icon).wrapping_sub(1)) else {
                continue;
            };
            let Some(t) = tex(name) else {
                continue;
            };
            let tall = f64::from(table.sprite_size(row)[1]);
            let at = alert_icon_pos(table.pos(row), tall, table.rank(row), s.render_clock());
            play.push(SpriteInstance::billboard(at, ALERT_ICON_SIZE, t));
        }
        // The picture over whoever has one, and pickups going into whoever
        // took them.
        let place = |slot: usize| s.body_seen(slot).map(|b| (b.pos, b.size[1]));
        let monsters = table.worn().map(|(row, _, above)| {
            let tall = f64::from(table.sprite_size(row)[1]);
            (above, Some((table.pos(row), tall)))
        });
        let players = s.players.iter().enumerate();
        let players =
            players.map(|(n, p)| (&*p.above, if p.vitals.dead { None } else { place(n) }));
        for (worn, there) in monsters.chain(players) {
            let (false, Some((at, tall))) = (worn.is_empty(), there) else {
                continue;
            };
            let (above, body) = over_and_on(worn);
            if let Some(t) = Some(body).filter(|b| !b.is_empty()).and_then(&mut tex) {
                play.push(SpriteInstance {
                    offset: [0.0, tall as f32 * 0.1],
                    ..SpriteInstance::billboard(at.map(|v| v as f32), ON_BODY_SIZE, t)
                });
            }
            if above.is_empty() {
                continue;
            }
            // (Of one that counts down the next is loaded before it is due.)
            if let Some(next) = counts_down(above) {
                tex(&next);
            }
            let Some(t) = tex(above) else {
                continue;
            };
            let rise = tall * 0.5 + ALERT_ICON_GAP + f64::from(ABOVE_SIZE[1]) * 0.5;
            let at = [at[0], at[1] + rise, at[2]].map(|v| v as f32);
            play.push(SpriteInstance::billboard(at, ABOVE_SIZE, t));
        }
        // Everybody's shadow on the floor: players, also those whose eyes these
        // are, and monsters.
        if let Some(t) = tex(BLOB) {
            let living = self.stood.keys().map(|row| *row as usize);
            let living = living.filter(|row| *row < table.len() && table.visible(*row));
            let monsters = living.map(|row| {
                let size = table.sprite_size(row).map(f64::from);
                (table.pos(row), size)
            });
            let players = s.players.iter().enumerate().filter(|(_, p)| !p.vitals.dead);
            let players = players.filter_map(|(n, _)| s.body_seen(n).map(|b| (b.pos, b.size)));
            for (at, size) in monsters.chain(players) {
                play.extend(blob(&s.grid, at, size, t));
            }
            // Small ones under the Sml health, the smaller the higher it is.
            for &(row, rise) in &hops {
                let there = table.render_alpha(row as usize).clamp(0.0, 1.0);
                let size = table.sprite_size(row as usize).map(f64::from);
                let shadow = blob(&s.grid, table.pos(row as usize), size, t);
                play.extend(shadow.map(|b| hop(b, rise, there)));
            }
        }
        // What hits took, over the heads of those they hit.
        for (who, lines) in s.hurt_numbers.shown() {
            use fio_sim::hurt_numbers::Whose;
            let there = match who {
                Whose::Player(n) => place(n)
                    .map(|(at, tall)| (at, tall, !over_and_on(&s.players[n].above).0.is_empty())),
                Whose::Monster(h) => table.row(h).filter(|r| table.visible(*r)).map(|r| {
                    let wears = table
                        .worn()
                        .any(|(row, _, worn)| row == r && !over_and_on(worn).0.is_empty());
                    (table.pos(r), f64::from(table.sprite_size(r)[1]), wears)
                }),
            };
            let Some((at, tall, wears)) = there else {
                continue;
            };
            // (All eleven are loaded at once, before the next hit.)
            let signs: [_; 11] = std::array::from_fn(|n| tex(&hurt_picture(n)));
            let wears = if wears { ABOVE_SIZE[1] } else { 0.0 };
            let foot = (tall * 0.5 + ALERT_ICON_GAP) as f32 + wears;
            let at = at.map(|v| v as f32);
            for line in lines {
                let up = foot + HURT_SIZE[1] * (2.5 - line.down as f32);
                let digits = line.took.to_string();
                let across = HURT_SIZE[0] * digits.len() as f32 * 0.5;
                let digits = digits.bytes().map(|d| usize::from(d - b'0'));
                for (n, sign) in std::iter::once(10).chain(digits).enumerate() {
                    if let Some(t) = signs[sign] {
                        play.push(SpriteInstance {
                            alpha: line.alpha as f32,
                            offset: [HURT_SIZE[0] * n as f32 - across, up],
                            ..SpriteInstance::billboard(at, HURT_SIZE, t)
                        });
                    }
                }
            }
        }
        // Where a pickup that says so was: the seconds until it is back.
        for &(h, left) in s.pickups.coming_back() {
            let Some(row) = table.row(h) else { continue };
            if !table.counts(row) || left <= 0.0 {
                continue;
            }
            // (All ten are loaded at once, before the next is due.)
            let digits: [_; 10] = std::array::from_fn(|n| tex(&count_picture(n)));
            let at = table.pos(row).map(|v| v as f32);
            let high = match table.sprite_size(row)[1] as f32 {
                h if h > 0.0 => h,
                _ => COUNT_HIGH,
            };
            for (n, size, across) in count_of(left, high) {
                if let Some(t) = digits[n] {
                    play.push(SpriteInstance {
                        alpha: AWAY_ALPHA,
                        offset: [across, 0.0],
                        ..SpriteInstance::billboard(at, size, t)
                    });
                }
            }
        }
        // Angels that have died.
        let now = s.render_clock();
        // (One blown to pieces has nothing left to go in on itself.)
        self.imploding.retain(|i| {
            let near = |g: &([f64; 3], f64)| {
                (0..3).all(|k| (g.0[k] - f64::from(i.of.pos[k])).abs() < 48.0)
            };
            !s.explosions.gibs.iter().any(|g| now - g.1 < 1.0 && near(g))
        });
        self.imploding.retain_mut(|i| {
            let gone = (now - *i.born.get_or_insert(now)) / IMPLODES;
            if (0.0..1.0).contains(&gone) {
                let mut of = i.of;
                of.spin[1] = gone.max(1e-3) as f32;
                play.push(of);
            }
            (0.0..1.0).contains(&gone)
        });
        // Whoever is blown to pieces swells up and bursts.
        let gibs = &s.explosions.gibs;
        for (at, when) in gibs.iter().filter(|g| g.1 > self.burst_at) {
            let far = |of: &SpriteInstance| {
                (0..3).map(|k| (at[k] - f64::from(of.pos[k])).powi(2)).sum::<f64>()
            };
            let who = self.stood.iter().map(|(row, of)| (far(of), *row));
            let who = who.min_by(|a, b| a.0.total_cmp(&b.0));
            let who = who.filter(|w| w.0 < BURST_NEAR * BURST_NEAR);
            let of = who.and_then(|w| self.stood.remove(&w.1));
            self.bursting.extend(of.map(|of| (of, *when)));
        }
        self.burst_at = gibs.iter().map(|g| g.1).fold(self.burst_at.min(now), f64::max);
        self.bursting.retain(|(of, born)| {
            let on = (now - born) / BURSTS;
            if (0.0..1.0).contains(&on) {
                play.push(swollen(*of, on as f32));
            }
            on < 1.0
        });
        for taken in &s.pickups.taken_in {
            let Some(row) = table.row(taken.coin) else {
                continue;
            };
            let to = match taken.by {
                fio_sim::pickups::Taker::Monster(h) => table.row(h).map(|r| table.pos(r)),
                fio_sim::pickups::Taker::Player(id) => {
                    let n = s.players.iter().position(|p| p.id == id);
                    n.and_then(place).map(|p| p.0)
                }
            };
            let recipe = table.sprite_recipes().get(table.sprite_key(row) as usize);
            let path = recipe.and_then(|r| sprite_path(&r.first()?.1, &r.first()?.2));
            // What it is as it lies there: a coin, a weapon's coin or tile, or
            // a picture that only faces one.
            let pickup = table.pickup(row);
            let icon = pickup.and_then(|p| p.icon).map(usize::from);
            let flat = icon.filter(|_| !self.look.neon);
            let path = flat.map(|i| WEAPON_ICONS[i].1.to_string()).or(path);
            let (Some(to), Some(t)) = (to, path.and_then(|p| tex(&p))) else {
                continue;
            };
            let coin = pickup.and_then(|p| p.coin);
            let shape = match (coin, icon) {
                (Some(_), _) => SPIN_ROUND,
                (None, Some(_)) => self.look.shape(),
                (None, None) => 0,
            };
            let edge = coin
                .map(rgb)
                .or(icon.map(|i| edge_colour(self.look.neon, i)));
            // (As light or as dark as it lay there.)
            let light = self.pickup_light.get(&(row as u32)).copied();
            let light = light.filter(|_| pickup.is_some_and(|p| p.lit));
            let gone = (1.0 - taken.left / fio_sim::pickups::TAKES_IN).clamp(0.0, 1.0);
            let (at, way) = (table.pos(row), gone * gone * (3.0 - 2.0 * gone));
            let at: [f64; 3] = std::array::from_fn(|k| at[k] + (to[k] - at[k]) * way);
            let size = table
                .sprite_size(row)
                .map(|s| s * (1.0 - gone * gone) as f32);
            // (Faster round and round. One that does not turn has no angle:
            // the shader takes it for how far an Angel has gone.)
            let turn = if shape == 0 {
                0.0
            } else {
                spin_angle(
                    s.drawn_pickup_clock() + 1.5 * gone,
                    pickup.map_or(0.0, |p| p.phase),
                )
            };
            let lit = f32::from(u8::from(light.is_some()));
            play.push(SpriteInstance {
                spin: [f32::from(shape), turn, spin_thickness(shape), lit],
                edge: edge.unwrap_or_default(),
                light: light.unwrap_or_default(),
                ..SpriteInstance::billboard(at.map(|v| v as f32), size, t)
            });
        }
        // All but the rockets' glow goes among the other sprites, by how far it
        // is.
        self.put_loose(play.split_off(rockets));
        if play != self.play || rockets != self.rockets {
            self.play = play;
            self.rockets = rockets;
            self.play_version += 1;
        }
        if lights != self.rocket_lights {
            self.rocket_lights = lights;
            self.rocket_lights_version += 1;
        }
    }

    /// Draw none of `rows`: what the editor's view filters hide.
    pub fn leave_out(&mut self, rows: &std::collections::HashSet<u32>) {
        if self.left_out != *rows {
            self.left_out.clone_from(rows);
            self.split_for = None;
        }
    }

    /// `classify_slots` over the rows that changed since the last call, or
    /// all of them, noting them in `touched`.
    fn split(&mut self, table: &EntityTable, play: bool) {
        self.renumber(table);
        let version = table.version();
        let changes = match self.split_for {
            Some((seen, p)) if p == play => table.changes_since(seen),
            _ => None,
        };
        self.split_for = Some((version, play));
        let Some(rows) = changes else {
            self.sprite_rows.clear();
            self.spins.clear();
            self.waves.clear();
            self.lit.clear();
            self.lit_cells.clear();
            self.pickup_light.clear();
            (self.under, self.light_key, self.walkers_seen) = (None, None, None);
            self.rows_read += table.count();
            fio_prof::tally::rows(table.count());
            for row in 0..table.count() as u32 {
                if self.is_sprite(table, row, play) {
                    self.sprite_rows.push(row);
                    self.note_pickup(table, row, true);
                }
            }
            return;
        };
        self.rows_read += rows.len();
        fio_prof::tally::rows(rows.len());
        for &row in rows {
            let is = self.is_sprite(table, row, play);
            if table.handle(row as usize).is_none() {
                // Its thing has gone, and what was kept of it goes too.
                self.gaits.remove(&row);
                self.walking.remove(&row);
                self.stepping.remove(&row);
                self.beating.remove(&row);
                self.living.remove(&row);
                self.sinking.remove(&row);
                self.lying.remove(&row);
                self.pickup_light.remove(&row);
                self.waves.forget(row);
            }
            match (self.sprite_rows.binary_search(&row), is) {
                (Err(at), true) => {
                    self.sprite_rows.insert(at, row);
                    self.arrived.push(row);
                }
                (Ok(at), false) => {
                    self.sprite_rows.remove(at);
                }
                (Err(_), false) => continue,
                (Ok(_), true) => {}
            }
            self.note_pickup(table, row, is);
            self.touched.push(row);
        }
        #[cfg(debug_assertions)]
        if self.checks.due() {
            let rows = 0..table.count() as u32;
            let there = rows.filter(|&r| self.is_sprite(table, r, play));
            let fresh: Vec<u32> = fio_prof::tally::aside(|| there.collect());
            assert_eq!(fresh, self.sprite_rows, "the sprites' rows");
        }
    }

    /// Whether `row` is among the pictures of the world.
    pub fn shows(&self, row: u32) -> bool {
        self.sprite_rows.binary_search(&row).is_ok()
    }

    fn is_sprite(&self, table: &EntityTable, row: u32, play: bool) -> bool {
        let slot = row as usize;
        // (Hidden in Play is not to be seen, whatever it is drawn as. Python
        // hid models only: a hidden monster stood there still.)
        table.visible(slot)
            && !(play && table.hidden(slot))
            && !self.left_out.contains(&row)
            && render_kind(table.class_bits(slot), table.hidden(slot), !play) & KIND_SPRITE != 0
    }

    /// `row`, a sprite's if `shown`, spins or is lit as its pickup says.
    fn note_pickup(&mut self, table: &EntityTable, row: u32, shown: bool) {
        let pickup = table.pickup(row as usize).filter(|_| shown);
        match pickup.is_some_and(|p| p.icon.is_some() || p.coin.is_some()) {
            true => self.spins.insert(row),
            false => self.spins.remove(&row),
        };
        let at = table.pos(row as usize);
        if self.split_for.is_some_and(|s| s.1) && pickup.is_some_and(|p| p.waves) {
            self.waves_new |= self.waves.put(row, at);
        }
        let was = match pickup.is_some_and(|p| p.lit) {
            true => self.lit.insert(row, at),
            false => self.lit.remove(&row),
        };
        let now = self.lit.get(&row).copied();
        if was != now {
            if let Some(at) = was {
                self.lit_cells.remove(at, 0.0, row);
            }
            if let Some(at) = now {
                self.lit_cells.insert(at, 0.0, row);
            }
        }
    }
}

/// So many rows changed for one of the list's, the list is laid out again
/// whole; and the least length that is reckoned with.
const PATCH_SHARE: usize = 16;
const PATCH_LEAST: usize = 256;

/// `LogicCombat.ROCKET_HIDDEN_NEAR`: a rocket is drawn once it has flown
/// this far (the muzzle flash is, before).
pub const ROCKET_HIDDEN_NEAR: f32 = 48.0;
/// `play_passes.ROCKET_SPRITE_SIZE`.
pub const ROCKET_SPRITE_SIZE: [f32; 2] = [18.0, 18.0];
/// `MONSTER_PROJECTILE_SPRITE_SIZE`.
pub const PROJECTILE_SPRITE_SIZE: [f32; 2] = [40.0, 40.0];

/// `ALERT_ICON_FILES`: heard, seen, investigating, lost.
const ALERT_ICONS: [&str; 4] = [
    "assets/sprites/alert_heard.png",
    "assets/sprites/alert_seen.png",
    "assets/sprites/alert_investigating.png",
    "assets/sprites/alert_lost.png",
];
/// `ALERT_ICON_SIZE`.
pub const ALERT_ICON_SIZE: [f32; 2] = [36.0, 48.0];
/// `ALERT_ICON_GAP`, `ALERT_ICON_BOB`, `ALERT_ICON_BOB_HZ`.
const ALERT_ICON_GAP: f64 = 10.0;
const ALERT_ICON_BOB: f64 = 4.0;
const ALERT_ICON_BOB_HZ: f64 = 1.2;

/// `icon_batches`' centre for the monster of `row` at `pos`, its sprite
/// `tall`: just over its top, bobbing on its own phase.
pub fn alert_icon_pos(pos: [f64; 3], tall: f64, row: usize, clock: f64) -> [f32; 3] {
    let rise = tall * 0.5 + ALERT_ICON_GAP + f64::from(ALERT_ICON_SIZE[1]) * 0.5;
    let phase = std::f64::consts::TAU * ALERT_ICON_BOB_HZ * clock + row as f64 * 1.7;
    [
        pos[0] as f32,
        (pos[1] + rise + ALERT_ICON_BOB * phase.sin()) as f32,
        pos[2] as f32,
    ]
}

/// How long an Angel takes to go in on itself when it dies, in seconds.
const IMPLODES: f64 = 0.6;

/// The soft round shadow under everybody who lives.
const BLOB: &str = "assets/sprites/blob_shadow.png";
/// Its strength on the ground, and how far above that nothing is left of it.
const BLOB_DARK: f64 = 0.85;
const BLOB_HIGH: f64 = 420.0;
/// It lies so far above the floor (over the thin gravel, tape and rugs that
/// nobody stands on), and on a slope no farther than this.
const BLOB_LIFT: f64 = 4.0;
const BLOB_SLOPE: f64 = 24.0;

/// The shadow of somebody `wide` and `tall` whose middle is at `at`: on the
/// floor under them, the fainter and the larger the higher they are.
fn blob(
    grid: &fio_physics::grid::SpatialGrid,
    at: [f64; 3],
    [wide, tall]: [f64; 2],
    tex: u32,
) -> Option<SpriteInstance> {
    let under = |x: f64, z: f64| {
        grid.raycast_down(at[0] + x, at[2] + z, at[1], fio_geometry::kinds::PASS_SHOTS)
    };
    let floor = under(0.0, 0.0)?;
    let high = (at[1] - tall * 0.5 - floor).max(0.0) / BLOB_HIGH;
    if high >= 1.0 {
        return None;
    }
    // (Where the floor slopes it lies as high as the upper side of it.)
    let r = wide * 0.3;
    let near = [(r, 0.0), (-r, 0.0), (0.0, r), (0.0, -r)];
    let near = near.into_iter().filter_map(|(x, z)| under(x, z));
    let near = near.filter(|y| *y - floor < BLOB_SLOPE);
    // (On a curve, which no ray here meets, somebody stands a little higher.)
    let foot = at[1] - tall * 0.5;
    let stands = foot - floor < BLOB_SLOPE;
    let near = near.chain(stands.then_some(foot));
    let y = near.fold(floor, f64::max) + BLOB_LIFT;
    let size = (wide * (1.0 + 0.6 * high)) as f32;
    Some(SpriteInstance {
        fixed_yaw: -40000.0,
        alpha: (BLOB_DARK * (1.0 - high) * (1.0 - high)) as f32,
        ..SpriteInstance::billboard([at[0] as f32, y as f32, at[2] as f32], [size; 2], tex)
    })
}

/// The shadow of a small thing on its hop, `rise` units up: right under it,
/// smaller and fainter the higher it is, and no more there than it is itself.
fn hop(of: SpriteInstance, rise: f64, there: f32) -> SpriteInstance {
    let up = (rise / crate::health_wave::HIGH).clamp(0.0, 1.0) as f32;
    SpriteInstance {
        size: of.size.map(|v| v * 1.15 * (1.0 - 0.6 * up)),
        alpha: (1.5 * of.alpha * there * (1.0 - 0.35 * up)).min(1.0),
        ..of
    }
}

/// How long somebody who is blown to pieces swells up, in seconds.
const BURSTS: f64 = 0.18;
/// How far from where they were last drawn that may be.
const BURST_NEAR: f64 = 72.0;

/// `of` on its way (0 to 1) to bursting: ever faster it gets bigger, wider
/// than high, and red; at the very end it is gone.
fn swollen(of: SpriteInstance, on: f32) -> SpriteInstance {
    let more = on * on;
    let mut is = of;
    is.size = [of.size[0] * (1.0 + 1.1 * more), of.size[1] * (1.0 + 0.6 * more)];
    // (It stays on its feet for most of it.)
    is.pos[1] += of.size[1] * 0.2 * more;
    is.pick = [0.62, 0.02, 0.01, 0.75 * more];
    is.alpha = of.alpha * (1.0 - ((on - 0.75) / 0.25).max(0.0));
    is
}

/// An Angel that has died: how it was last drawn, and since when (`None`:
/// not drawn yet).
#[derive(Clone, Copy, Debug)]
struct Imploding {
    of: SpriteInstance,
    born: Option<f64>,
}

impl Sinking {
    /// On to `now`. False: they lie there, or it can not be done. `news`:
    /// they are drawn in another texture from here.
    fn step(
        &mut self,
        t: &mut crate::textures::Textures,
        now: f64,
        free: &mut Vec<usize>,
        news: &mut bool,
    ) -> bool {
        use crate::melting::{Body, TAKES};
        match &mut self.how {
            Sinks::Asked => {
                let (Some(alive), Some(dead)) = (t.picture(&self.of.path), t.picture(&self.dead))
                else {
                    return false;
                };
                let part = std::array::from_fn(|k| self.of.size[k] / self.dead_size[k].max(1.0));
                let (give, take) = std::sync::mpsc::channel();
                let made = std::thread::Builder::new()
                    .name("fio-sinks".into())
                    .spawn(move || {
                        let both = alive().zip(dead());
                        // (Whoever asked may have gone.)
                        let _ = give.send(both.and_then(|(a, d)| Body::of(&a, &d, part)));
                    });
                self.how = Sinks::Read(std::sync::Mutex::new(take));
                made.is_ok()
            }
            Sinks::Read(take) => {
                let take = take.get_mut().unwrap_or_else(|e| e.into_inner());
                let body = match take.try_recv() {
                    Err(std::sync::mpsc::TryRecvError::Empty) => return true,
                    Ok(Some(body)) => body,
                    _ => return false,
                };
                let Some((slot, tex)) = free.pop().and_then(|n| Some((n, t.canvas(n)?))) else {
                    return false;
                };
                t.paint(tex, body.at(0.0));
                self.how = Sinks::Flows {
                    body,
                    slot,
                    tex,
                    born: now,
                    at: now,
                    shown: false,
                };
                true
            }
            Sinks::Flows {
                body,
                tex,
                born,
                at,
                shown,
                ..
            } => {
                if !*shown {
                    // (Its first picture is on its way to the screen.)
                    *shown = t.is_shown(*tex);
                    *news = *shown;
                    *born = now;
                    return true;
                }
                let gone = (now - *born) / TAKES;
                if now != *at {
                    *at = now;
                    t.paint(*tex, body.at(gone as f32));
                }
                (0.0..1.0).contains(&gone)
            }
        }
    }
}

/// How solid the seconds are where a pickup was: a little see-through, unlike
/// those over a player's head (owner).
const AWAY_ALPHA: f32 = 0.8;

/// A picture on somebody's body: the flag they carry.
const ON_BODY_SIZE: [f32; 2] = [84.0, 84.0];
/// How large the picture above somebody's head is.
const ABOVE_SIZE: [f32; 2] = [44.0, 44.0];

/// How large a coin is `t` seconds after it has come back: from a dot to a
/// little more than it is, and down to that.
fn coin_pulse(t: f64) -> f64 {
    const GROWS: f64 = 0.3;
    const SETTLES: f64 = 0.2;
    let ease = |t: f64| t * t * (3.0 - 2.0 * t);
    match t {
        t if t < GROWS => 1.1 * ease(t.max(0.0) / GROWS),
        t if t < GROWS + SETTLES => 1.1 - 0.1 * ease((t - GROWS) / SETTLES),
        _ => 1.0,
    }
}

/// How high the numbers are over a pickup with no size of its own, a model.
const COUNT_HIGH: f32 = 48.0;

/// The picture of the digit `n` of the seconds a pickup is still away.
pub fn count_picture(n: usize) -> String {
    format!("assets/sprites/count/{n}.png")
}

/// The size of a digit of what a hit took.
const HURT_SIZE: [f32; 2] = [12.0, 20.0];

/// The picture of the digit `n` of what a hit took; 10: the minus.
pub fn hurt_picture(n: usize) -> String {
    match n {
        10 => "assets/sprites/count/hurt_minus.png".into(),
        n => format!("assets/sprites/count/hurt_{n}.png"),
    }
}

/// The digits of `left` seconds where a pickup `high` was: each one, its size
/// and how far to the right of the middle it stands.
fn count_of(left: f64, high: f32) -> Vec<(usize, [f32; 2], f32)> {
    let digits = (left.ceil().clamp(0.0, 9999.0) as u32).to_string();
    let many = digits.len() as f32;
    // As large as the pickup: a digit is 48 by 80 of its 128, and what does
    // not fit beside another makes all of them smaller.
    let unit = high / 128.0 * (2.75 / many).min(1.0);
    let each = |(k, d): (usize, u8)| {
        let across = (k as f32 - (many - 1.0) * 0.5) * 47.0 * unit;
        (usize::from(d - b'0'), [48.0 * unit, 80.0 * unit], across)
    };
    digits.bytes().enumerate().map(each).collect()
}

/// What `above` gave somebody: the picture over their head and, after a bar,
/// the one on their body.
fn over_and_on(worn: &str) -> (&str, &str) {
    let (above, body) = worn.split_once('|').unwrap_or((worn, ""));
    (above.trim(), body.trim())
}

/// The picture after `path` in a row that counts down: `.../9.png` after
/// `.../10.png`.
fn counts_down(path: &str) -> Option<String> {
    let (folder, name) = path.rsplit_once('/')?;
    let (n, end) = name.split_once('.')?;
    let next = n.parse::<u32>().ok()?.checked_sub(1)?;
    Some(format!("{folder}/{next}.{end}"))
}

/// `CUBE_POSITIONS * 2`: a 2-unit cube's 36 corners about its centre.
const CUBE: [[f32; 3]; 36] = {
    const P: [[f32; 3]; 36] = [
        [-1., -1., -1.],
        [1., -1., -1.],
        [1., 1., -1.],
        [1., 1., -1.],
        [-1., 1., -1.],
        [-1., -1., -1.],
        [-1., -1., 1.],
        [1., 1., 1.],
        [1., -1., 1.],
        [1., 1., 1.],
        [-1., -1., 1.],
        [-1., 1., 1.],
        [-1., 1., 1.],
        [-1., -1., -1.],
        [-1., 1., -1.],
        [-1., -1., -1.],
        [-1., 1., 1.],
        [-1., -1., 1.],
        [1., 1., 1.],
        [1., 1., -1.],
        [1., -1., -1.],
        [1., -1., -1.],
        [1., -1., 1.],
        [1., 1., 1.],
        [-1., -1., -1.],
        [1., -1., 1.],
        [1., -1., -1.],
        [1., -1., 1.],
        [-1., -1., -1.],
        [-1., -1., 1.],
        [-1., 1., -1.],
        [1., 1., -1.],
        [1., 1., 1.],
        [1., 1., 1.],
        [-1., 1., 1.],
        [-1., 1., -1.],
    ];
    P
};

#[cfg(test)]
mod tests {
    use super::*;

    /// `icon_batches` of a 128 tall monster at slot 3, at 0.7 s.
    #[test]
    fn alert_icons_bob_as_python() {
        let at = alert_icon_pos([10.0, 64.0, -20.0], 128.0, 3, 0.7);
        assert_eq!((at[0], at[2]), (10.0, -20.0));
        assert!((at[1] - 158.739_15).abs() < 1e-3, "{at:?}");
    }

    /// A player is drawn as the look they chose, standing up and from above.
    #[test]
    fn a_player_looks_as_chosen() {
        let body = |pose| Body {
            pos: [0.0; 3],
            angle: 0.0,
            size: [80.0, 120.0],
            up: [0.0, 1.0, 0.0],
            alpha: 1.0,
            pose,
        };
        let eye = [0.0, 0.0, 300.0];
        let look = Look::new("", "variant2", "");
        let marine = body(Pose::Marine {
            firing: true,
            dead: false,
            grounded: true,
        });
        let at = "assets/sprites/monsters/human";
        assert_eq!(
            body_image(&look, &marine, eye, Some(1)),
            format!("{at}/helmet_variant2/shoot_walk_2_1.png")
        );
        assert_eq!(
            body_image(&Look::default(), &marine, eye, None),
            format!("{at}/shoot_1.png")
        );
        for (frame, walk, name) in [
            ("player1", None, "top_idle"),
            ("player2_g", Some(0), "top_walk_1"),
            ("player_shoot_g", None, "top_shoot"),
        ] {
            let b = body(Pose::Ground {
                frame,
                held: InHand::Long,
            });
            let path = body_image(&Look::new("hazmat", "", ""), &b, eye, walk);
            assert_eq!(path, format!("{at}/hazmat/{name}.png"));
            assert!(body_images(&Look::new("hazmat", "", ""), b.pose).contains(&path));
            // They hold what they have in hand, or nothing.
            for (held, top) in [
                (InHand::Pistol, "top_pistol_"),
                (InHand::Nothing, "top_unarmed_"),
            ] {
                let b = body(Pose::Ground { frame, held });
                let path = body_image(&Look::new("hazmat", "", ""), &b, eye, walk);
                let name = if held == InHand::Nothing {
                    name.replace("shoot", "idle")
                } else {
                    name.to_string()
                };
                assert_eq!(
                    path,
                    format!("{at}/hazmat/{}.png", name.replace("top_", top))
                );
                assert!(body_images(&Look::new("hazmat", "", ""), b.pose).contains(&path));
            }
        }
    }

    /// The first frame of a player whose pictures were never asked for.
    #[test]
    fn a_player_is_never_unseen() {
        let root = std::path::PathBuf::from(format!("{}/../..", env!("CARGO_MANIFEST_DIR")));
        let mut t = crate::textures::Textures::new(&root);
        let body = Body {
            pos: [0.0; 3],
            angle: 0.0,
            size: [80.0, 120.0],
            up: [0.0, 1.0, 0.0],
            alpha: 1.0,
            pose: Pose::Marine {
                firing: true,
                dead: false,
                grounded: true,
            },
        };
        let figure = Figure {
            player: 0,
            body,
            look: Look::new("hazmat", "", ""),
            trail: false,
        };
        let drawn = Sprites::default().figures(&[figure], [0.0, 0.0, 300.0], 0.0, Some(&mut t));
        assert_eq!(drawn.len(), 1);
        assert!(!t.layers[t.layers.len() - 1].mips.is_empty() || !t.ready.is_empty());
    }

    /// The blood on an Angel is told from that on others, so that it leaves
    /// its eye clean; one without wounds has no such mark.
    #[test]
    fn an_angels_wounds_are_marked() {
        let flyer = |id: &str, more: &str| {
            format!(
                r#"{{"type":"monster","pos":[0,0,0],"properties":{{"name":"{id}","id":"{id}","monster_type":"flying"{more}}}}}"#
            )
        };
        let doc = format!(
            r#"{{"version":5,"brushes":[],"things":[{},{}]}}"#,
            flyer("a", r#","variant":"angel""#),
            flyer("b", "")
        );
        let mut w = fio_world::World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
        let both = [0, 1].map(|row| w.things.handle(row));
        let (mut t, mut s) = (EntityTable::default(), Sprites::default());
        let mut marked = |w: &fio_world::World, play| {
            t.begin_frame(w, None);
            s.update(&t, play, [0.0, 0.0, 900.0], |_| Some(7));
            let is = s.instances();
            assert_eq!(is.len(), 2);
            is.iter().filter(|i| i.alpha >= ANGELS_WOUND).count()
        };
        assert_eq!(marked(&w, true), 0);
        for h in both {
            w.set_thing_property(h, "_wounds", fio_json::Value::Int(15));
        }
        assert_eq!(marked(&w, true), 1);
        assert_eq!(marked(&w, false), 1);
    }

    /// An Angel that dies in Play goes in on itself once, and is not drawn
    /// dead; another flyer leaves its remains, and the editor shows both.
    #[test]
    fn a_dead_angel_leaves_nothing() {
        let flyer = |id: &str, more: &str| {
            format!(
                r#"{{"type":"monster","pos":[0,0,0],"properties":{{"name":"{id}","id":"{id}","monster_type":"flying"{more}}}}}"#
            )
        };
        let doc = format!(
            r#"{{"version":5,"brushes":[],"things":[{},{}]}}"#,
            flyer("a", r#","variant":"angel""#),
            flyer("b", "")
        );
        let mut w = fio_world::World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
        let both = [0, 1].map(|row| w.things.handle(row));
        let (mut t, mut s) = (EntityTable::default(), Sprites::default());
        let mut drawn = |w: &fio_world::World, s: &mut Sprites, play| {
            t.begin_frame(w, None);
            s.update(&t, play, [0.0, 0.0, 900.0], |_| Some(7));
            (s.instances().len(), s.imploding.len())
        };
        assert_eq!(drawn(&w, &mut s, true), (2, 0));
        for h in both {
            w.set_thing_property(h, "dead", fio_json::Value::Bool(true));
        }
        assert_eq!(drawn(&w, &mut s, true), (1, 1), "it goes in on itself");
        assert_eq!(drawn(&w, &mut s, true), (1, 1), "once");
        // One that was dead when the game was loaded is simply not there.
        let mut late = Sprites::default();
        assert_eq!(drawn(&w, &mut late, true), (1, 0));
        assert_eq!(drawn(&w, &mut Sprites::default(), false), (2, 0), "edited");

        // A player likewise.
        let root = std::path::PathBuf::from(format!("{}/../..", env!("CARGO_MANIFEST_DIR")));
        let mut t = crate::textures::Textures::new(&root);
        let mut s = Sprites::default();
        for (dead, seen) in [
            (false, (1, 0)),
            (true, (0, 1)),
            (true, (0, 1)),
            (false, (1, 1)),
        ] {
            let body = Body {
                pos: [0.0; 3],
                angle: 0.0,
                size: [80.0, 80.0],
                up: [0.0, 1.0, 0.0],
                alpha: 1.0,
                pose: Pose::Marine {
                    firing: false,
                    dead,
                    grounded: false,
                },
            };
            let figure = Figure {
                player: 0,
                body,
                look: Look::named("Angel"),
                trail: false,
            };
            let bodies = s.figures(&[figure], [0.0, 0.0, 300.0], 0.0, Some(&mut t));
            assert_eq!((bodies.len(), s.imploding.len()), seen);
        }
    }

    /// Whoever comes back to life leaves a body where they lay; of more than
    /// [`BODIES`] the oldest has gone.
    #[test]
    fn bodies_stay_and_the_oldest_goes_first() {
        let doc = r#"{"version":5,"brushes":[],"things":[{"type":"monster","pos":[0,0,0],"properties":{"name":"b","id":"b","monster_type":"flying"}}]}"#;
        let mut w = fio_world::World::from_level(&fio_json::parse(doc).unwrap()).unwrap();
        let h = w.things.handle(0);
        let (mut t, mut s) = (EntityTable::default(), Sprites::default());
        for n in 0..=BODIES + 1 {
            for dead in [false, true] {
                w.set_thing_property(h, "dead", fio_json::Value::Bool(dead));
                w.set_thing_pos(h, fio_math::DVec3::new(n as f64, 0.0, 0.0));
                t.begin_frame(&w, None);
                s.update(&t, true, [0.0, 0.0, 900.0], |_| Some(7));
                // (They have sunk into it.)
                s.sinking.clear();
                s.split_for = None;
                s.update(&t, true, [0.0, 0.0, 901.0], |_| Some(7));
            }
        }
        assert_eq!(s.remains.len(), BODIES);
        assert_eq!((s.remains[0].pos[0], s.lying.len()), (1.0, 1));
        assert_eq!(s.remains[BODIES - 1].pos[0], BODIES as f32);
        // A lift under the first takes it up, and leaves the others.
        let low = f64::from(s.remains[0].pos[1] - s.remains[0].size[1] / 2.0);
        let was = [s.remains[0].pos[1], s.remains[5].pos[1]];
        let lift = ([0.0, low - 16.0, -9.0], [1.5, low, 9.0], [0.0, 64.0, 0.0]);
        s.carry(&[lift, lift]);
        let now = [s.remains[0].pos[1], s.remains[5].pos[1]];
        assert_eq!(now, [was[0] + 64.0, was[1]]);
        // Switched off, they go and none are left; on again, they are.
        let one = s.remains[0];
        // Nobody leaves a body in a pit that deletes what falls in.
        let n = s.remains.len();
        s.pits = vec![([-9999.0; 3], [9999.0; 3])];
        s.leave(s.remains[0]);
        assert_eq!(s.remains.len(), n);
        s.pits.clear();
        s.keep_bodies(false);
        s.leave(one);
        assert_eq!(s.remains.len(), 0);
        s.keep_bodies(true);
        s.leave(one);
        assert_eq!(s.remains.len(), 1);
        s.forget_bodies();
        assert_eq!(s.remains.len() + s.lying.len(), 0);
    }

    /// Low quality has 100: the oldest go at once, and one more is one less.
    #[test]
    fn fewer_bodies_stay_where_the_settings_say_so() {
        let mut s = Sprites::default();
        let at = |n: usize| SpriteInstance {
            pos: [n as f32, 0.0, 0.0],
            ..bytemuck::Zeroable::zeroed()
        };
        let first = |s: &Sprites| (s.remains.len(), s.remains[0].pos[0]);
        (0..260).for_each(|n| s.leave(at(n)));
        assert_eq!(first(&s), (BODIES, 10.0));
        s.most_bodies(100);
        assert_eq!(first(&s), (100, 160.0));
        (260..290).for_each(|n| s.leave(at(n)));
        assert_eq!(first(&s), (100, 190.0));
        s.put_loose([]);
        assert_eq!(s.loose.len(), 100);
        // More again: none come back, and there is room.
        s.most_bodies(BODIES);
        (290..500).for_each(|n| s.leave(at(n)));
        assert_eq!(first(&s), (BODIES, 250.0));
    }

    /// What is loaded before Play: a monster, and one still to be spawned.
    #[test]
    fn every_turn_of_a_monster_is_loaded_first() {
        let root = std::path::PathBuf::from(format!("{}/../..", env!("CARGO_MANIFEST_DIR")));
        let mut t = crate::textures::Textures::new(&root);
        let map = r#"{"brushes": [], "things": [
            {"type": "Monster", "pos": [0, 0, 0], "properties": {"monster_type": "human", "variant": "hazmat"}},
            {"type": "LogicSpawner", "pos": [0, 0, 0], "properties": {"spawn_properties": {"monster_type": "human", "variant": "variant1"}}}]}"#;
        let doc = fio_json::parse_bytes(map.as_bytes()).unwrap();
        let ed = fio_editor::Editor::load_doc_owned(
            doc,
            fio_editor::default_registry(Some(&root)),
            fio_entities::EntityContext::deterministic(),
            String::new,
        )
        .unwrap();
        Sprites::precache(&ed.world, &[Look::default()], &mut t);
        let (_, all, _) = t.progress().expect("loading");
        assert!(all > 60, "{all}");
        t.wait();
        assert!(t.progress().is_none());
        let before = t.layers.len();
        for name in [
            "hazmat/idle_3",
            "hazmat/shoot_7",
            "hazmat/dead",
            "variant1/idle_8",
            "variant1/dead",
            "variant1/top_walk_2",
            "idle_1",
        ] {
            assert!(
                t.resolve_path(&format!("assets/sprites/monsters/human/{name}.png"))
                    .is_some(),
                "{name}"
            );
        }
        assert_eq!(t.layers.len(), before, "all were loaded already");
    }

    /// Python's `pickup_look` (spin_phase, spin_angles, EDGE_COLOURS,
    /// light_at) on the same inputs.
    #[test]
    fn pickup_look_as_python() {
        assert_eq!(
            spin_phase("a1b2c3d4-0000-4000-8000-000000000001"),
            1.6126842f32
        );
        assert_eq!(spin_phase(""), 0.0);
        assert_eq!(spin_phase("abc"), 5.895722389221191f32);
        assert_eq!(spin_angle(12.345, spin_phase("abc")), 6.7989301681518555f32);
        assert_eq!(
            edge_colour(false, 0),
            [0.7685999870300293, 0.5960999727249146, 0.41179999709129333]
        );
        assert_eq!(
            edge_colour(true, 4),
            [1.0, 0.2824000120162964, 0.5881999731063843]
        );
        assert_eq!(
            edge_colour(false, 1),
            [
                0.050999999046325684,
                0.38429999351501465,
                0.49799999594688416
            ]
        );
        // light_at([[0,0,0]], [[100,0,0]], [[1,.5,.25]], [400]).
        let w = falloff(100.0, 400.0);
        let light = [1.0, 0.5, 0.25].map(|c| BASE_AMBIENT + w * c);
        assert_eq!(light, [0.6625, 0.38125, 0.240625]);
        assert_eq!(
            PickupLook::from_ini("[Appearance]\npickup_style = Flat\npickup_rotates = False\n"),
            PickupLook {
                neon: false,
                rotates: false
            }
        );
        assert_eq!(PickupLook::from_ini(""), PickupLook::default());
        assert_eq!(PickupLook::default().shape(), SPIN_ROUND);
        assert!(PickupLook::from_ini("[Appearance]\npickup_style = Neon\n").neon);
    }

    #[test]
    fn paths_as_load_texture() {
        assert_eq!(
            sprite_path("light.png", "sprites").unwrap(),
            "assets/sprites/light.png"
        );
        assert_eq!(
            sprite_path("idle_3.png", "sprites/monsters/human").unwrap(),
            "assets/sprites/monsters/human/idle_3.png"
        );
        assert_eq!(
            sprite_path("flag.png", "plugins/mine/sprites").unwrap(),
            "plugins/mine/sprites/flag.png"
        );
        assert!(sprite_path("", "sprites").is_none());
    }

    #[test]
    fn views_as_monster_facing() {
        // Facing +Z (angle 0), seen from in front (+Z): view 0 (front).
        assert_eq!(view_rotation([0.0; 3], 0.0, [0.0, 0.0, 100.0]), 0);
        // From +X: bearing 90 -> view 2 (left).
        assert_eq!(view_rotation([0.0; 3], 0.0, [100.0, 0.0, 0.0]), 2);
        // From behind: view 4 (back).
        assert_eq!(view_rotation([0.0; 3], 0.0, [0.0, 0.0, -100.0]), 4);
        // Turned to face +X, seen from +X: front again.
        assert_eq!(view_rotation([0.0; 3], 90.0, [100.0, 0.0, 0.0]), 0);
        // Straight above: front.
        assert_eq!(view_rotation([0.0; 3], 45.0, [0.0, 500.0, 0.0]), 0);
    }

    fn table(things: &str, play: bool) -> EntityTable {
        let doc = fio_json::parse(&format!(
            r#"{{"version":5,"brushes":[],"things":[{things}]}}"#
        ))
        .unwrap();
        let world = fio_world::World::from_level(&doc).unwrap();
        let mut t = EntityTable::default();
        let _ = play;
        t.begin_frame(&world, None);
        t
    }

    /// Soldiers walk on in their own steps while another goes: as its row is
    /// left a gap, and when the rows are numbered anew.
    #[test]
    fn a_soldier_keeps_his_own_step_when_another_goes() {
        let soldier = |i: usize| {
            format!(
                r#"{{"type":"monster","pos":[{},0,0],"properties":{{"name":"M{i}","id":"m{i}"}}}}"#,
                i * 200
            )
        };
        let doc = format!(
            r#"{{"version":5,"brushes":[],"things":[{}]}}"#,
            [0, 1, 2, 3].map(soldier).join(",")
        );
        let mut w = fio_world::World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
        let all = [0, 1, 2, 3].map(|row| w.things.handle(row));
        let (mut t, mut s) = (EntityTable::default(), Sprites::default());
        t.begin_frame(&w, None);
        let mut now = 0.0;
        // Each at a pace of his own; how far each of those there has come.
        let mut frame = |w: &mut fio_world::World, t: &mut EntityTable, whole: bool| {
            now += 1.0 / 60.0;
            let mut slots = Vec::new();
            for (i, &h) in all.iter().enumerate() {
                slots.push(h.slot);
                if let Some(row) = w.things.row(h) {
                    let p = w.things.pos[row].to_array();
                    let to = [p[0], p[1], p[2] + 1.0 + i as f64];
                    w.set_thing_pos(h, fio_math::DVec3::from_array(to));
                }
            }
            match whole {
                true => t.begin_frame(w, None),
                false => t.begin_frame_changes(w, None, &slots),
            }
            s.step_walkers(t, Some(now));
            s.update(t, true, [0.0, 0.0, 900.0], |_| None);
            let rows = all.map(|h| t.row(h).map(|row| row as u32));
            let come = rows.map(|row| s.gaits.get(&row?).map(|gait| gait.walked));
            let there = rows.iter().flatten().count();
            if now > 0.05 {
                assert_eq!((s.gaits.len(), s.stepping.len()), (there, there));
            }
            come
        };
        // (The first two frames say where they are.)
        let mut last = [0; 3].map(|_| frame(&mut w, &mut t, false))[2];
        let gone = [(all[0], false), (all[2], true)];
        for step in 0..12 {
            let mut whole = false;
            if step % 6 == 3 {
                let (h, anew) = gone[step / 6];
                w.remove_thing(h);
                whole = anew;
            }
            let come = frame(&mut w, &mut t, whole);
            for i in 0..4 {
                if let (Some(was), Some(is)) = (last[i], come[i]) {
                    assert_eq!(is - was, 1.0 + i as f64, "soldier {i}, step {step}");
                }
            }
            last = come;
        }
        assert_eq!(last.map(|l| l.is_some()), [false, true, false, true]);
        assert_eq!((t.count(), t.len()), (2, 2), "numbered anew");
    }

    #[test]
    fn sprites_are_back_to_front_and_kept_while_nothing_moves() {
        let t = table(
            r#"{"type":"light","pos":[0,0,10],"properties":{"name":"A","id":"a"}},
               {"type":"light","pos":[0,0,100],"properties":{"name":"B","id":"b"}},
               {"type":"speaker","pos":[0,0,50],"properties":{"name":"C","id":"c"}}"#,
            false,
        );
        let mut s = Sprites::default();
        let mut loads = Vec::new();
        assert!(s.update(&t, false, [0.0, 0.0, 0.0], |p| {
            loads.push(p.to_string());
            Some(loads.len() as u32)
        }));
        let z: Vec<f32> = s.instances().iter().map(|i| i.pos[2]).collect();
        assert_eq!(z, [100.0, 50.0, 10.0], "far first");
        assert!(
            loads.iter().all(|p| p.starts_with("assets/sprites/")),
            "{loads:?}"
        );
        let n = loads.len();
        // Nothing changed: nothing is redone (no loads, no rebuild).
        assert!(!s.update(&t, false, [0.0, 0.0, 0.0], |_| panic!("no load")));
        // The eye moves to the far end: the order turns round.
        assert!(s.update(&t, false, [0.0, 0.0, 200.0], |_| panic!("loaded once")));
        let z: Vec<f32> = s.instances().iter().map(|i| i.pos[2]).collect();
        assert_eq!(z, [10.0, 50.0, 100.0]);
        assert_eq!(n, loads.len());
    }

    #[test]
    fn console_pick_tints_only_the_picked_sprite_and_tracks_changes() {
        let t = table(
            r#"{"type":"light","pos":[0,0,10],"properties":{"name":"A","id":"a"}},
               {"type":"light","pos":[0,0,100],"properties":{"name":"B","id":"b"}},
               {"type":"speaker","pos":[0,0,50],"properties":{"name":"C","id":"c"}}"#,
            false,
        );
        let mut sprites = Sprites::default();
        assert!(sprites.update_with_pick(&t, false, [0.0; 3], None, Some(2), |_| Some(1)));
        let picked = sprites
            .instances()
            .iter()
            .find(|i| i.pos[2] == 50.0)
            .unwrap();
        let other = sprites
            .instances()
            .iter()
            .find(|i| i.pos[2] == 100.0)
            .unwrap();
        assert_eq!(picked.pick, [1.0, 0.55, 0.1, 0.65]);
        assert_eq!(other.pick, [0.0; 4]);

        // Changing the pick invalidates the cached instance list.
        assert!(
            sprites.update_with_pick(&t, false, [0.0; 3], None, Some(1), |_| panic!(
                "textures are cached"
            ))
        );
        let picked = sprites
            .instances()
            .iter()
            .find(|i| i.pos[2] == 100.0)
            .unwrap();
        let other = sprites
            .instances()
            .iter()
            .find(|i| i.pos[2] == 50.0)
            .unwrap();
        assert_eq!(picked.pick, [1.0, 0.55, 0.1, 0.65]);
        assert_eq!(other.pick, [0.0; 4]);

        assert!(
            sprites.update_with_pick(&t, false, [0.0; 3], None, None, |_| panic!(
                "textures are cached"
            ))
        );
        assert!(sprites.instances().iter().all(|i| i.pick == [0.0; 4]));
    }

    /// Whoever stands before a body covers it, however many lie about and
    /// whenever they died; what somebody wears is over them, and under whoever
    /// stands before both.
    #[test]
    fn what_is_nearer_covers_what_is_behind_it() {
        let one = |z: f32, tex: u32| SpriteInstance::billboard([0.0, 0.0, z], [100.0; 2], tex);
        let eye = [0.0; 3];
        let mut s = Sprites::default();
        let lives = [one(100.0, 1), one(300.0, 3)];
        let rows = lives
            .iter()
            .zip(0..)
            .map(|(i, row)| (player_depth(i, eye), row, *i));
        s.list.fill(eye, rows.collect(), 2);
        // (The nearest died first, and the farthest last.)
        for (z, tex) in [(50.0, 0), (200.0, 2), (400.0, 5)] {
            s.leave(one(z, tex));
        }
        s.put_loose([one(300.0, 4)]);
        let order = |s: &Sprites| s.instances().iter().map(|i| i.tex).collect::<Vec<_>>();
        assert_eq!(order(&s), [5, 3, 4, 2, 1, 0]);
        // So it stays once there are as many as there can be.
        for n in 0..BODIES + 7 {
            s.leave(one(500.0 + n as f32, 9));
            if n % 100 == 0 || n + 3 > BODIES {
                s.put_loose([]);
            }
        }
        s.put_loose([]);
        assert_eq!(s.instances().len(), BODIES + 2);
        let far: Vec<f32> = s.instances().iter().map(|i| i.pos[2]).collect();
        assert!(far.windows(2).all(|w| w[0] >= w[1]), "back to front");
        s.forget_bodies();
        s.put_loose([]);
        assert_eq!(order(&s), [3, 1]);
    }

    /// Rows and players put at random, moved, taken out and made afresh: the
    /// list is what sorting them all gives, and what lies outside the part
    /// said to have changed has not.
    #[test]
    fn a_list_patched_is_the_list_sorted() {
        const ROWS: usize = 40;
        let mut seed = 5u64;
        let mut roll = move |n: u64| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        let eye = [0.0; 3];
        // (Few places, so that many are as far as each other.)
        let any = |roll: &mut dyn FnMut(u64) -> u64| {
            let at = [roll(6) as f32, 0.0, roll(3) as f32];
            SpriteInstance::billboard(at, [1.0; 2], roll(1000) as u32)
        };
        let mut rows: Vec<Option<SpriteInstance>> = vec![None; ROWS];
        let mut players: Vec<SpriteInstance> = Vec::new();
        let mut loose: Vec<SpriteInstance> = Vec::new();
        let mut list = List::default();
        list.fill(eye, Vec::new(), ROWS);
        let mut drawn: Vec<SpriteInstance> = Vec::new();
        for step in 0..3000 {
            match roll(9) {
                8 => {
                    loose = (0..roll(6)).map(|_| any(&mut roll)).collect();
                    list.put_loose(eye, (loose.len(), &loose));
                }
                0 => {
                    players = (0..roll(4)).map(|_| any(&mut roll)).collect();
                    list.put_players(eye, &players);
                }
                1 if roll(10) == 0 => {
                    let all = rows
                        .iter()
                        .zip(0..)
                        .filter_map(|(i, row)| Some((player_depth(&(*i)?, eye), row, (*i)?)));
                    let bodies = players
                        .iter()
                        .zip(FIRST_PLAYER..)
                        .map(|(p, row)| (player_depth(p, eye), row, *p));
                    let lie = loose.iter().zip(FIRST_LOOSE..);
                    let lie = lie.map(|(p, row)| (player_depth(p, eye), row, *p));
                    assert!(
                        !list.fill(eye, all.chain(lie).chain(bodies).collect(), ROWS),
                        "nothing changed"
                    );
                }
                _ => {
                    let row = roll(ROWS as u64) as usize;
                    rows[row] = (roll(4) > 0).then(|| any(&mut roll));
                    list.put_row(row as u32, rows[row].map(|i| (player_depth(&i, eye), i)));
                }
            }
            let mut want: Vec<(f64, SpriteInstance)> = rows
                .iter()
                .flatten()
                .chain(&loose)
                .chain(&players)
                .map(|i| (player_depth(i, eye), *i))
                .collect();
            want.sort_by(|a, b| a.0.total_cmp(&b.0));
            let want: Vec<SpriteInstance> = want.into_iter().map(|w| w.1).collect();
            assert_eq!(list.instances, want, "step {step}");
            // What a renderer holds that takes the changed part alone.
            let changed = list.changed.take().unwrap_or(0..0);
            drawn.resize(want.len(), SpriteInstance::billboard([9.0; 3], [9.0; 2], 9));
            let part = changed.start.min(want.len())..changed.end.min(want.len());
            drawn[part.clone()].copy_from_slice(&want[part]);
            assert_eq!(drawn, want, "step {step}: {changed:?}");
        }
    }

    #[test]
    fn a_sprite_that_does_not_load_is_not_drawn() {
        let t = table(
            r#"{"type":"light","pos":[0,0,10],"properties":{"name":"A","id":"a"}}"#,
            false,
        );
        let mut s = Sprites::default();
        s.update(&t, false, [0.0; 3], |_| None);
        assert!(s.instances().is_empty());
        assert_eq!(s.sprite_rows.len(), 1);
    }

    #[test]
    fn a_soldier_steps_by_how_far_it_goes() {
        let mut g = Gait {
            at: [0.0; 2],
            walked: 0.0,
            moved: None,
        };
        assert_eq!(g.step([0.0; 2], true, 0.0), None);
        let mut seen = Vec::new();
        for i in 1..=60 {
            let n = g.step([f64::from(i) * 2.0, 0.0], true, f64::from(i) / 60.0);
            if seen.last() != Some(&n.unwrap()) {
                seen.push(n.unwrap());
            }
        }
        // 120 units: once round and a little.
        assert_eq!(seen, [0, 1, 2, 3, 0]);
        // Standing, it keeps the step a moment, then stands.
        assert_eq!(g.step([120.0, 0.0], true, 1.05), Some(0));
        assert_eq!(g.step([120.0, 0.0], true, 1.2), None);
        // Put somewhere else is not walking.
        assert_eq!(g.step([500.0, 0.0], true, 1.3), None);
        // In the air the picture stays.
        let first = g.step([510.0, 0.0], false, 1.31);
        assert_eq!(g.step([550.0, 0.0], false, 1.32), first);
    }

    #[test]
    fn walk_pictures_lie_beside_the_idle_ones() {
        let w = walk_images("assets/sprites/monsters/human/variant1/idle_5.png").unwrap();
        assert_eq!(w[2], "assets/sprites/monsters/human/variant1/walk_3_5.png");
        assert_eq!(walk_images("assets/sprites/monsters/human/idle.png"), None);
        let w = walk_images("assets/sprites/monsters/human/shoot_1.png").unwrap();
        assert_eq!(w[0], "assets/sprites/monsters/human/shoot_walk_1_1.png");
        assert_eq!(walk_images("assets/sprites/monsters/human/dead.png"), None);
        // Every soldier has all of them.
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for folder in [
            "human",
            "human/variant1",
            "human/custom",
            "human/hazmat",
            "human/hazmat/white",
        ] {
            for v in 1..=8 {
                for pose in ["idle", "shoot"] {
                    let still = format!("assets/sprites/monsters/{folder}/{pose}_{v}.png");
                    for p in walk_images(&still).unwrap() {
                        assert!(root.join(&p).is_file(), "{p}");
                    }
                }
            }
        }
    }

    #[test]
    fn every_monster_has_its_pictures_from_above() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for folder in [
            "human",
            "human/variant1",
            "human/custom",
            "human/hazmat",
            "human/hazmat/white",
            "flying",
            "flying/white",
        ] {
            for name in ["idle_3", "shoot_8", "dead"] {
                let own = format!("assets/sprites/monsters/{folder}/{name}.png");
                let (still, steps) = top_images(&own).unwrap();
                let walks = folder.starts_with("human") && name != "dead";
                assert_eq!(steps.is_some(), walks);
                for p in [still].iter().chain(steps.iter().flatten()) {
                    assert!(root.join(p).is_file(), "{p}");
                }
            }
        }
        // A picture of the mapper's own stands up as it did.
        assert_eq!(top_images("assets/sprites/mine/idle_1.png"), None);
        assert_eq!(top_images("assets/sprites/monsters/projectile.png"), None);
    }
}
