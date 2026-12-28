//! The Procedural Map Generator (`editor/procedural_generator.py`): rooms on
//! a 64-unit grid joined by corridors, their walls, ceilings and corner
//! posts, raised floors reached by steps, and what is in them, down to the
//! exit that makes the next level.
//!
//! The same settings and seed make the map Python makes, value for value
//! (`tests/procedural.rs`), but for what [`Rules::Fixed`] mends.

use fio_ai::rng::PyRandom;
use fio_geometry::py;
use fio_json::{Map, Value};
use fio_math::det;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};

const CELL: i64 = 64;
const GROUND_Y: i64 = -32;
const FLOOR_THICK: i64 = 64;
const WALL_HEIGHT: i64 = 256;
const ENTITY_Y: i64 = 32;
const PLAYER_Y: i64 = 96;
const STEP_RISE: i64 = 16;
const STEP_TREAD: i64 = 32;
const MEZZANINE_THICK: i64 = 16;
const UPPER_FLOOR_HEADROOM: i64 = 224;
const MONSTER_RADIUS: i64 = 64;
const NODRAW: &str = "tools/nodraw.jpg";
const DEFAULT_TEXTURE: &str = "default.png";

const RANDOM_WALLS: [&str; 7] = [
    "sci_fi_metal_panel01.jpg",
    "sci_fi_mtlwall.jpg",
    "sci_fi_texture_275.jpg",
    "scifi_light_blu.png",
    "concrete02.png",
    "Stone_09-512x512.png",
    "sci_fi_metal_wall_panel.jpg",
];
const RANDOM_FLOORS: [&str; 4] = [
    "cobblestone.jpg",
    "concrete02.png",
    "Metal_08-512x512.png",
    "Tile_03-512x512.png",
];

/// `WORLD_SIZES`: Small, Medium, Large.
pub const WORLD_SIZES: [i64; 3] = [1024, 2048, 4096];

/// `PARAM_LIMITS`.
pub mod limits {
    pub const ROOM_COUNT: (i64, i64) = (8, 24);
    pub const MIN_ROOM: (i64, i64) = (192, 320);
    pub const MAX_ROOM: (i64, i64) = (256, 512);
    pub const MONSTER_COUNT: (i64, i64) = (1, 64);
    pub const HEALTH_COUNT: (i64, i64) = (1, 64);
    pub const FLOOR_ROOM_COUNT: (i64, i64) = (0, 16);
    pub const FLOOR_HEIGHT: (i64, i64) = (super::STEP_RISE, 512);
}

/// The generator's settings, in range (`sanitize_params`).
#[derive(Clone, Debug, PartialEq)]
pub struct Params {
    pub room_count: i64,
    pub min_room: i64,
    pub max_room: i64,
    pub wall_tex: String,
    pub floor_tex: String,
    pub random_wall_texture: bool,
    pub random_floor_texture: bool,
    pub spawn_monsters: bool,
    pub monster_count: i64,
    pub world_width: i64,
    pub world_height: i64,
    pub spawn_health: bool,
    pub health_count: i64,
    pub enable_floors: bool,
    pub floor_room_count: i64,
    pub floor_height: i64,
}

impl Default for Params {
    fn default() -> Params {
        Params {
            room_count: 14,
            min_room: 256,
            max_room: 384,
            wall_tex: DEFAULT_TEXTURE.into(),
            floor_tex: DEFAULT_TEXTURE.into(),
            random_wall_texture: false,
            random_floor_texture: false,
            spawn_monsters: true,
            monster_count: 4,
            world_width: 2048,
            world_height: 2048,
            spawn_health: true,
            health_count: 6,
            enable_floors: false,
            floor_room_count: 2,
            floor_height: 128,
        }
    }
}

/// `_texture_name`: a name inside the textures folder, else the default.
fn texture_name(v: &Value) -> String {
    let name = if v.truthy() {
        py::py_str(v)
    } else {
        String::new()
    };
    let name = name.trim().replace('\\', "/");
    if name.is_empty()
        || name.starts_with('/')
        || name.contains(':')
        || name.split('/').any(|p| p == "..")
    {
        return DEFAULT_TEXTURE.into();
    }
    name
}

impl Params {
    /// `sanitize_params`: settings from map data, defaulted and in range.
    pub fn from_value(v: Option<&Value>) -> Params {
        let mut p = Params::default();
        let Some(src) = v.and_then(Value::as_object) else {
            return p;
        };
        let whole = |key: &str, held: &mut i64, (lo, hi): (i64, i64)| {
            let v = match src.get(key) {
                Some(Value::BigInt(s)) => Some(if s.starts_with('-') {
                    i64::MIN
                } else {
                    i64::MAX
                }),
                Some(v) => py::py_int(v),
                None => None,
            };
            *held = v.unwrap_or(*held).clamp(lo, hi);
        };
        whole("room_count", &mut p.room_count, limits::ROOM_COUNT);
        whole("min_room", &mut p.min_room, limits::MIN_ROOM);
        whole("max_room", &mut p.max_room, limits::MAX_ROOM);
        whole("monster_count", &mut p.monster_count, limits::MONSTER_COUNT);
        whole("health_count", &mut p.health_count, limits::HEALTH_COUNT);
        whole(
            "floor_room_count",
            &mut p.floor_room_count,
            limits::FLOOR_ROOM_COUNT,
        );
        whole("floor_height", &mut p.floor_height, limits::FLOOR_HEIGHT);
        p.max_room = p.max_room.max(p.min_room);
        let size = |key: &str, held: &mut i64| {
            let v = src.get(key).and_then(py::py_float).filter(|v| !v.is_nan());
            let v = v.unwrap_or(*held as f64);
            let off = |s: &i64| (*s as f64 - v).abs();
            let near = WORLD_SIZES
                .into_iter()
                .reduce(|a, b| if off(&b) < off(&a) { b } else { a });
            *held = near.expect("a size");
        };
        size("world_width", &mut p.world_width);
        size("world_height", &mut p.world_height);
        let flag = |key: &str, held: &mut bool| *held = src.get(key).map_or(*held, Value::truthy);
        flag("random_wall_texture", &mut p.random_wall_texture);
        flag("random_floor_texture", &mut p.random_floor_texture);
        flag("spawn_monsters", &mut p.spawn_monsters);
        flag("spawn_health", &mut p.spawn_health);
        flag("enable_floors", &mut p.enable_floors);
        let texture = |key: &str, held: &mut String| {
            if let Some(v) = src.get(key) {
                *held = texture_name(v);
            }
        };
        texture("wall_tex", &mut p.wall_tex);
        texture("floor_tex", &mut p.floor_tex);
        p
    }

    /// The settings as a map keeps them, in Python's order.
    pub fn to_value(&self) -> Value {
        object([
            ("room_count", self.room_count.into()),
            ("min_room", self.min_room.into()),
            ("max_room", self.max_room.into()),
            ("wall_tex", self.wall_tex.as_str().into()),
            ("floor_tex", self.floor_tex.as_str().into()),
            ("random_wall_texture", self.random_wall_texture.into()),
            ("random_floor_texture", self.random_floor_texture.into()),
            ("spawn_monsters", self.spawn_monsters.into()),
            ("monster_count", self.monster_count.into()),
            ("world_width", self.world_width.into()),
            ("world_height", self.world_height.into()),
            ("spawn_health", self.spawn_health.into()),
            ("health_count", self.health_count.into()),
            ("enable_floors", self.enable_floors.into()),
            ("floor_room_count", self.floor_room_count.into()),
            ("floor_height", self.floor_height.into()),
        ])
    }
}

/// How true to Python a map is made.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Rules {
    /// Exactly as Python makes it.
    Python,
    /// Steps and raised floors take the random textures the rest of the map
    /// has, and what would be made inside a staircase (the exit, a monster,
    /// a pickup) stands on it instead. The player starts facing the longest
    /// open view, never a wall (Python's always faces the same way).
    Fixed,
}

/// A seed as the generator window draws one (0 to 999999).
pub fn new_seed() -> i64 {
    use std::hash::{BuildHasher, Hasher};
    let state = std::collections::hash_map::RandomState::new();
    (state.build_hasher().finish() % 1_000_000) as i64
}

pub(crate) fn object<const N: usize>(entries: [(&str, Value); N]) -> Value {
    Value::Object(entries.into_iter().collect())
}

pub(crate) fn list(v: impl IntoIterator<Item = Value>) -> Value {
    Value::Array(v.into_iter().collect())
}

struct Room {
    cell: (i64, i64),
    cells: (i64, i64),
    ceiling: i64,
}

impl Room {
    fn at(&self) -> (i64, i64) {
        (self.cell.0 * CELL, self.cell.1 * CELL)
    }
    fn size(&self) -> (i64, i64) {
        (self.cells.0 * CELL, self.cells.1 * CELL)
    }
    fn centre(&self) -> (f64, f64) {
        let ((x, z), (w, h)) = (self.at(), self.size());
        (x as f64 + w as f64 / 2.0, z as f64 + h as f64 / 2.0)
    }

    /// `random_point_in_room`.
    fn point(&self, rng: &mut PyRandom, wall: i64) -> (f64, f64) {
        let ((x, z), (w, h)) = (self.at(), self.size());
        let (x0, x1, z0, z1) = (x + wall, x + w - wall, z + wall, z + h - wall);
        if x0 >= x1 || z0 >= z1 {
            return self.centre();
        }
        let x = rng.uniform(x0 as f64, x1 as f64);
        (x, rng.uniform(z0 as f64, z1 as f64))
    }
}

type Cell = (i64, i64);
const DIRS: [Cell; 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];

struct Grid {
    w: i64,
    h: i64,
    solid: Vec<bool>,
    rooms: Vec<Room>,
}

impl Grid {
    fn holds(&self, (x, y): Cell) -> bool {
        (0..self.w).contains(&x) && (0..self.h).contains(&y)
    }
    fn index(&self, (x, y): Cell) -> usize {
        (x * self.h + y) as usize
    }
    fn is_solid(&self, c: Cell) -> bool {
        self.holds(c) && self.solid[self.index(c)]
    }
    fn is_open(&self, c: Cell) -> bool {
        self.holds(c) && !self.solid[self.index(c)]
    }
    fn carve(&mut self, c: Cell) {
        if self.holds(c) {
            let i = self.index(c);
            self.solid[i] = false;
        }
    }

    fn add_room(&mut self, rng: &mut PyRandom, cell: Cell, cells: Cell) {
        let all =
            || (0..cells.0).flat_map(move |x| (0..cells.1).map(move |y| (cell.0 + x, cell.1 + y)));
        if !all().all(|c| self.is_solid(c)) {
            return;
        }
        all().for_each(|c| self.carve(c));
        let ceiling = rng.randint(192, 320);
        self.rooms.push(Room {
            cell,
            cells,
            ceiling,
        });
    }

    /// `_astar_segment`: nothing blocks the way, so there always is one.
    fn way(&self, start: Cell, goal: Cell) -> Vec<Cell> {
        let mut frontier = BinaryHeap::from([Reverse((0, start))]);
        let mut from: HashMap<Cell, Cell> = HashMap::new();
        let mut cost = HashMap::from([(start, 0)]);
        while let Some(Reverse((_, at))) = frontier.pop() {
            if at == goal {
                break;
            }
            for d in [(0, 1), (1, 0), (0, -1), (-1, 0)] {
                let next = (at.0 + d.0, at.1 + d.1);
                if !self.holds(next) {
                    continue;
                }
                let c = cost[&at] + 1;
                if cost.get(&next).is_none_or(|&held| c < held) {
                    cost.insert(next, c);
                    let left = (next.0 - goal.0).abs() + (next.1 - goal.1).abs();
                    frontier.push(Reverse((c + left, next)));
                    from.insert(next, at);
                }
            }
        }
        let mut path = vec![goal];
        while let Some(&p) = from.get(path.last().expect("the goal")) {
            path.push(p);
            if p == start {
                break;
            }
        }
        path
    }

    fn carve_path(&mut self, cells: &[Cell]) {
        for &(x, y) in cells {
            self.carve((x, y));
            for d in DIRS {
                self.carve((x + d.0, y + d.1));
            }
        }
    }

    fn connect_rooms(&mut self, rng: &mut PyRandom) {
        if self.rooms.len() < 2 {
            return;
        }
        let mid = |r: &Room| (r.cell.0 + r.cells.0 / 2, r.cell.1 + r.cells.1 / 2);
        let centres: Vec<Cell> = self.rooms.iter().map(mid).collect();
        for pair in centres.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let extra = rng.randint(0, 2);
            let mut stops = vec![a];
            for _ in 0..extra {
                let x = rng.randint(a.0.min(b.0), a.0.max(b.0));
                stops.push((x, rng.randint(a.1.min(b.1), a.1.max(b.1))));
            }
            stops.push(b);
            for leg in stops.windows(2) {
                let way = self.way(leg[0], leg[1]);
                self.carve_path(&way);
            }
        }
        let count = rng.randint(3, 6);
        self.add_dead_ends(rng, count as usize);
    }

    fn add_dead_ends(&mut self, rng: &mut PyRandom, count: usize) {
        let mut made = 0;
        for _ in 0..200 {
            if made >= count {
                break;
            }
            let cells = (0..self.w).flat_map(|x| (0..self.h).map(move |y| (x, y)));
            let edge = |c: &Cell| {
                self.is_open(*c) && DIRS.iter().any(|d| self.is_solid((c.0 + d.0, c.1 + d.1)))
            };
            let from: Vec<Cell> = cells.filter(edge).collect();
            if from.is_empty() {
                break;
            }
            let mut path = vec![*rng.choice(&from)];
            let mut dirs = DIRS;
            rng.shuffle(&mut dirs);
            for _ in 0..rng.randint(2, 5) {
                let (x, y) = path[path.len() - 1];
                let next = dirs
                    .iter()
                    .map(|d| (x + d.0, y + d.1))
                    .find(|c| self.is_solid(*c));
                let Some(next) = next else { break };
                path.push(next);
            }
            if path.len() > 1 {
                self.carve_path(&path);
                made += 1;
            }
        }
    }
}

/// Which way `angle` (a PlayerStart's, degrees) looks, on the ground.
fn heading(angle: f64) -> (f64, f64) {
    let a = angle.to_radians();
    (-det::cos(a), -det::sin(a))
}

/// How far one looks at `angle` from `eye` before a brush is in the way,
/// each a unit bigger all round: a look along a wall's face meets it.
fn clear(brushes: &[Value], eye: [f64; 3], angle: f64) -> f64 {
    let (dx, dz) = heading(angle);
    let dir = [dx, 0.0, dz];
    let num = |b: &Value, k: &str, i: usize| b.get(k).and_then(|v| v.as_array()?[i].as_f64()).unwrap_or(0.0);
    let mut near = f64::INFINITY;
    for b in brushes {
        let (mut t0, mut t1) = (0.0f64, near);
        for i in 0..3 {
            let (centre, half) = (num(b, "pos", i) - eye[i], num(b, "size", i) / 2.0 + 1.0);
            let (lo, hi) = (centre - half, centre + half);
            if dir[i] == 0.0 {
                if lo > 0.0 || hi < 0.0 {
                    t1 = -1.0;
                }
                continue;
            }
            let (a, b) = (lo / dir[i], hi / dir[i]);
            (t0, t1) = (t0.max(a.min(b)), t1.min(a.max(b)));
        }
        if t0 < t1 {
            near = t0;
        }
    }
    near
}

/// The angle of a PlayerStart with its eyes at `eye` that has the longest
/// open view: the player never starts facing a wall. The view is as wide as
/// 20 degrees, so that it is not the slit past a corner.
pub(crate) fn clearest_angle(brushes: &[Value], eye: [f64; 3]) -> f64 {
    let view = |a: f64| {
        [-10.0, 0.0, 10.0]
            .map(|off| clear(brushes, eye, a + off))
            .into_iter()
            .fold(f64::INFINITY, f64::min)
    };
    let mut best = (0.0, view(0.0));
    for i in 1..72 {
        let a = f64::from(i) * 5.0;
        let far = view(a);
        if far > best.1 {
            best = (a, far);
        }
    }
    best.0
}

const FACES: [&str; 6] = ["north", "south", "east", "west", "top", "down"];

/// A brush: `textures`' faces in Python's order, nodraw where not `shown`.
fn brush(pos: [Value; 3], size: [i64; 3], shown: &[(&str, &str)], id: String) -> Value {
    let face = |f: &'static str| {
        let t = shown.iter().find(|s| s.0 == f).map_or(NODRAW, |s| s.1);
        (f, Value::from(t))
    };
    object([
        ("pos", list(pos)),
        ("size", list(size.map(Value::from))),
        ("operation", "add".into()),
        ("textures", object(FACES.map(face))),
        ("lock", true.into()),
        ("id", id.into()),
    ])
}

/// `generate_brushes_from_grid`.
fn grid_brushes(grid: &Grid, wall: &str, floor: &str) -> Vec<Value> {
    let mut out = Vec::new();
    let margin = 1024;
    let (w, d) = (grid.w * CELL, grid.h * CELL);
    let mid = |y: i64| [(w as f64 / 2.0).into(), y.into(), (d as f64 / 2.0).into()];
    let ground = [w + margin, FLOOR_THICK, d + margin];
    out.push(brush(
        mid(GROUND_Y),
        ground,
        &[("top", floor)],
        "ground_plane".into(),
    ));
    out.push(brush(
        mid(600),
        ground,
        &[("down", floor)],
        "global_ceiling".into(),
    ));

    let mut ceilings: HashMap<Cell, i64> = HashMap::new();
    for r in &grid.rooms {
        for x in 0..r.cells.0 {
            for y in 0..r.cells.1 {
                ceilings.insert((r.cell.0 + x, r.cell.1 + y), r.ceiling);
            }
        }
    }
    let ceiling = |c: Cell| ceilings.get(&c).copied().unwrap_or(WALL_HEIGHT);
    let half = CELL as f64 / 2.0;
    for x in 0..grid.w {
        for y in 0..grid.h {
            if !grid.is_open((x, y)) {
                continue;
            }
            let tall = ceiling((x, y));
            let (wx, wz) = (
                (x as f64 + 0.5) * CELL as f64,
                (y as f64 + 0.5) * CELL as f64,
            );
            for (dx, dy, face, seen) in [
                (0, 1, "north", "south"),
                (1, 0, "east", "west"),
                (0, -1, "south", "north"),
                (-1, 0, "west", "east"),
            ] {
                let next = (x + dx, y + dy);
                if grid.is_open(next) {
                    continue;
                }
                let border = if grid.holds(next) { "" } else { "_border" };
                let pos = [
                    (wx + dx as f64 * half).into(),
                    (tall as f64 / 2.0).into(),
                    (wz + dy as f64 * half).into(),
                ];
                let id = format!("wall_{x}_{y}_{face}{border}");
                out.push(brush(pos, [CELL, tall, CELL], &[(seen, wall)], id));
            }
        }
    }
    for r in &grid.rooms {
        let ((cx, cz), (w, h)) = (r.centre(), r.size());
        let id = format!("room_ceil_{}_{}", r.cell.0, r.cell.1);
        out.push(brush(
            [cx.into(), r.ceiling.into(), cz.into()],
            [w, 64, h],
            &[("down", floor)],
            id,
        ));
    }
    // Corner posts, where walls meet.
    let mut posts = 0;
    for vx in 0..=grid.w {
        for vz in 0..=grid.h {
            let around = [(vx - 1, vz - 1), (vx, vz - 1), (vx - 1, vz), (vx, vz)];
            let [sw, se, nw, ne] = around.map(|c| grid.is_open(c));
            let open = [sw, se, nw, ne].iter().filter(|o| **o).count();
            if open == 0 || open == 4 || (open == 2 && !((sw && ne) || (se && nw))) {
                continue;
            }
            let tall = around
                .iter()
                .filter(|c| grid.is_open(**c))
                .map(|c| ceiling(*c))
                .max();
            let tall = tall.expect("an open cell");
            let shown: Vec<(&str, &str)> = [
                ("west", sw || nw),
                ("east", se || ne),
                ("south", sw || se),
                ("north", nw || ne),
            ]
            .into_iter()
            .filter(|s| s.1)
            .map(|s| (s.0, wall))
            .collect();
            let pos = [
                (vx * CELL).into(),
                (tall as f64 / 2.0).into(),
                (vz * CELL).into(),
            ];
            out.push(brush(
                pos,
                [64, tall, 64],
                &shown,
                format!("corner_pillar_{posts}"),
            ));
            posts += 1;
        }
    }
    out
}

/// A raised floor and the steps to it, in a room of its own.
struct Mezzanine {
    along_x: bool,
    start: i64,
    across: f64,
    steps: i64,
    stair_width: i64,
    platform: (f64, f64),
}

fn step_count(height: i64) -> i64 {
    ((height as f64 / STEP_RISE as f64).round_ties_even() as i64).max(1)
}

impl Mezzanine {
    /// `generate_mezzanine_for_room`.
    fn build(
        room: &Room,
        height: i64,
        wall: &str,
        floor: &str,
        index: usize,
        out: &mut Vec<Value>,
    ) -> Mezzanine {
        let ((rx, rz), (rw, rh)) = (room.at(), room.size());
        let steps = step_count(height);
        let along_x = rw >= rh;
        let (length, width, start, across) = if along_x {
            (rw, rh, rx, rz as f64 + rh as f64 / 2.0)
        } else {
            (rh, rw, rz, rx as f64 + rw as f64 / 2.0)
        };
        let stair_width = STEP_TREAD.max(width - 2 * STEP_TREAD);
        let place = |u: f64, y: f64| {
            let (x, z) = if along_x { (u, across) } else { (across, u) };
            [x.into(), y.into(), z.into()]
        };
        let sized = |u: i64, y: i64, v: i64| if along_x { [u, y, v] } else { [v, y, u] };
        for i in 1..=steps {
            let (top, bottom) = (i * STEP_RISE, -FLOOR_THICK);
            let u = start as f64 + (i as f64 - 0.5) * STEP_TREAD as f64;
            let sides = if along_x {
                ["west", "north", "south"]
            } else {
                ["south", "east", "west"]
            };
            let shown = [
                ("top", floor),
                (sides[0], wall),
                (sides[1], wall),
                (sides[2], wall),
            ];
            let pos = place(u, (top + bottom) as f64 / 2.0);
            let size = sized(STEP_TREAD, top - bottom, stair_width);
            out.push(brush(pos, size, &shown, format!("mezz{index}_step_{i}")));
        }
        let run = steps * STEP_TREAD;
        let u = (start + run) as f64 + (length - run) as f64 / 2.0;
        let pos = place(u, height as f64 - MEZZANINE_THICK as f64 / 2.0);
        let size = sized(length - run, MEZZANINE_THICK, width);
        let shown = [("top", floor), ("down", floor)];
        out.push(brush(pos, size, &shown, format!("mezz{index}_platform")));
        let platform = if along_x { (u, across) } else { (across, u) };
        Mezzanine {
            along_x,
            start,
            across,
            steps,
            stair_width,
            platform,
        }
    }

    /// The top of the steps under a body 32 units round at `(x, z)`.
    fn stands_on(&self, x: f64, z: f64) -> i64 {
        let (u, v) = if self.along_x { (x, z) } else { (z, x) };
        let reach = ENTITY_Y as f64;
        let u = u - self.start as f64;
        let run = (self.steps * STEP_TREAD) as f64;
        if (v - self.across).abs() >= self.stair_width as f64 / 2.0 + reach
            || u <= -reach
            || u >= run + reach
        {
            return 0;
        }
        (((u + reach) / STEP_TREAD as f64).ceil() as i64).clamp(1, self.steps) * STEP_RISE
    }
}

pub(crate) fn thing(kind: &str, pos: [Value; 3], properties: Value) -> Value {
    object([
        ("type", kind.into()),
        ("pos", list(pos)),
        ("properties", properties),
        ("io_connections", list([])),
    ])
}

/// A pickup lying at `pos`.
fn pickup(
    name: String,
    id: String,
    kind: &str,
    value: i64,
    custom: &str,
    sprite: &str,
    pos: [Value; 3],
) -> Value {
    let properties = object([
        ("type", "prop".into()),
        ("name", name.into()),
        ("collect_enabled", true.into()),
        ("carry_enabled", false.into()),
        ("collect_type", kind.into()),
        ("collect_value", value.into()),
        ("collect_activation", "walk_over".into()),
        ("collect_respawns", false.into()),
        ("collect_respawn_time", 20.0.into()),
        ("collect_collected", false.into()),
        ("collect_key_name", "".into()),
        ("collect_custom_sprite", custom.into()),
        ("sprite_path", sprite.into()),
        ("id", id.into()),
    ]);
    thing("prop", pos, properties)
}

const HEALTH: &str = "assets/sprites/health.png";

/// `create_map_data(params)` after `random.seed(seed)`. `exists`: whether a
/// texture is in the textures folder (one that is not becomes the default).
pub fn create_map(
    p: &Params,
    seed: i64,
    rules: Rules,
    mut exists: impl FnMut(&str) -> bool,
) -> Value {
    let rng = &mut PyRandom::new(seed as i128);
    let (w, h) = (p.world_width / CELL, p.world_height / CELL);
    let mut grid = Grid {
        w,
        h,
        solid: vec![true; (w * h) as usize],
        rooms: Vec::new(),
    };
    let least = (p.min_room / CELL).max(3);
    let most = (p.max_room / CELL).max(least + 2);
    for _ in 0..300 {
        if grid.rooms.len() as i64 >= p.room_count {
            break;
        }
        let rw = rng.randint(least, most);
        let rh = rng.randint(least, most);
        let rx = rng.randint(1, w - rw - 1);
        let ry = rng.randint(1, h - rh - 1);
        grid.add_room(rng, (rx, ry), (rw, rh));
    }
    grid.connect_rooms(rng);

    let mut raised: Vec<usize> = Vec::new();
    if p.enable_floors && p.floor_room_count > 0 && grid.rooms.len() > 1 {
        let need = step_count(p.floor_height) * STEP_TREAD + STEP_TREAD * 2;
        let long = |i: &usize| grid.rooms[*i].size().0.max(grid.rooms[*i].size().1) >= need;
        raised = (1..grid.rooms.len()).filter(long).collect();
        rng.shuffle(&mut raised);
        raised.truncate(p.floor_room_count as usize);
        for &i in &raised {
            let r = &mut grid.rooms[i];
            r.ceiling = r.ceiling.max(p.floor_height + UPPER_FLOOR_HEADROOM);
        }
    }

    let mut held = |name: &str| {
        if exists(name) {
            name.to_string()
        } else {
            DEFAULT_TEXTURE.to_string()
        }
    };
    let (mut wall, mut floor) = (held(&p.wall_tex), held(&p.floor_tex));
    if p.random_wall_texture {
        wall = held(rng.choice(&RANDOM_WALLS));
    }
    if p.random_floor_texture {
        floor = held(rng.choice(&RANDOM_FLOORS));
    }
    let mut brushes = grid_brushes(&grid, &wall, &floor);
    let (wall, floor) = match rules {
        Rules::Python => (&p.wall_tex, &p.floor_tex),
        Rules::Fixed => (&wall, &floor),
    };
    let mezzanines: Vec<Mezzanine> = raised
        .iter()
        .map(|&i| Mezzanine::build(&grid.rooms[i], p.floor_height, wall, floor, i, &mut brushes))
        .collect();
    let ground = |x: f64, z: f64| match rules {
        Rules::Python => 0,
        Rules::Fixed => mezzanines
            .iter()
            .map(|m| m.stands_on(x, z))
            .max()
            .unwrap_or(0),
    };

    // The start, a weapon on it, and the exit.
    let rooms = &grid.rooms;
    let (px, pz) = rooms[0].centre();
    let start = [px.into(), PLAYER_Y.into(), pz.into()];
    let angle = match rules {
        Rules::Python => 0.0,
        Rules::Fixed => clearest_angle(&brushes, [px, PLAYER_Y as f64, pz]),
    };
    let (gun, gun_name) = if rng.random() < 0.60 {
        ("gun1", "Prop_Gun1")
    } else {
        ("gun2", "Prop_Gun2")
    };
    let exit = if rooms.len() > 2 {
        &rooms[rooms.len() - 2]
    } else {
        &rooms[0]
    };
    let (ex, ez) = (exit.centre().0, exit.centre().1 + 64.0);
    let mut things = vec![
        thing(
            "playerstart",
            start.clone(),
            object([
                ("type", "playerstart".into()),
                ("name", "PlayerStart_1".into()),
                ("angle", angle.into()),
                ("primary", true.into()),
                ("creation_index", 0.into()),
                ("id", "player_start".into()),
            ]),
        ),
        thing(
            "prop",
            start,
            object([
                ("type", "prop".into()),
                ("name", gun_name.into()),
                ("collect_respawns", false.into()),
                ("collect_respawn_time", 20.0.into()),
                ("collect_type", "item".into()),
                ("collect_item", gun.into()),
                ("collect_enabled", true.into()),
                ("carry_enabled", false.into()),
                ("collect_value", 25.into()),
                ("collect_activation", "walk_over".into()),
                ("collect_collected", false.into()),
                ("collect_key_name", "".into()),
                ("collect_custom_sprite", "".into()),
                ("sprite_path", format!("assets/sprites/{gun}.png").into()),
                ("id", "gun_start".into()),
            ]),
        ),
        thing(
            "levelchanger",
            [ex.into(), (ENTITY_Y + ground(ex, ez)).into(), ez.into()],
            object([
                ("type", "levelchanger".into()),
                ("name", "WorldChanger_Exit".into()),
                ("target_map", "".into()),
                ("generate_level", true.into()),
                ("generator_params", p.to_value()),
                ("usable", true.into()),
                ("delay", 0.0.into()),
                ("fade_time", 0.5.into()),
                ("show_radius", false.into()),
                ("radius", 128.0.into()),
                ("id", "exit".into()),
            ]),
        ),
    ];
    for (i, r) in rooms.iter().enumerate() {
        let (x, z) = r.centre();
        let properties = object([
            ("type", "light".into()),
            ("name", format!("Light_Room{i}").into()),
            ("colour", list([255, 255, 200].map(Value::from))),
            ("intensity", 1.2.into()),
            ("radius", 512.0.into()),
            ("state", "on".into()),
            ("show_radius", false.into()),
            ("casts_shadows", false.into()),
            ("id", format!("light_room_{i}").into()),
        ]);
        things.push(thing("light", [x.into(), 160.into(), z.into()], properties));
    }

    let mut monsters: Vec<(f64, f64)> = Vec::new();
    let mut monster_rooms: HashSet<usize> = HashSet::new();
    if p.spawn_monsters {
        let from: Vec<usize> = if rooms.len() > 1 {
            (1..rooms.len()).collect()
        } else {
            vec![0]
        };
        for i in 0..p.monster_count {
            // (Every room is wide enough for a monster.)
            let room = *rng.choice(&from);
            let (x, z) = rooms[room].point(rng, MONSTER_RADIUS);
            let human = *rng.choice(&["flying", "human"]) == "human";
            let up = ground(x, z);
            let y = if human {
                96 + up
            } else {
                let low = 64;
                let high = rooms[room].ceiling - 128;
                rng.randint(low, if high <= low { low + 64 } else { high })
                    .max(if up > 0 { low + up } else { 0 })
            };
            let (kind, title) = if human {
                ("human", "Human")
            } else {
                ("flying", "Flying")
            };
            let properties = object([
                ("type", "monster".into()),
                ("name", format!("Monster_{title}_{i}").into()),
                ("monster_type", kind.into()),
                ("monster_id", i.into()),
                ("health", if human { 70 } else { 50 }.into()),
                ("damage", 12.into()),
                ("triggered", false.into()),
                ("wake_on_sight", true.into()),
                ("awake", false.into()),
                ("patrol", false.into()),
                ("patrol_target", "".into()),
                ("patrol_mode", "loop".into()),
                ("variant", if human { "variant1" } else { "<None>" }.into()),
                ("sprite_width", 160.into()),
                ("sprite_height", 160.into()),
                ("sight", 512.into()),
                ("non_hostile", false.into()),
                ("portal_aware", false.into()),
                ("dead", false.into()),
                ("id", format!("monster_{i}").into()),
            ]);
            things.push(thing("monster", [x.into(), y.into(), z.into()], properties));
            monsters.push((x, z));
            monster_rooms.insert(room);
        }
    }

    // Health, then shotgun shells, in rooms without a monster and away from
    // those by the door. (All rooms may have one: then there are none.)
    let quiet: Vec<usize> = (0..rooms.len())
        .filter(|i| !monster_rooms.contains(i))
        .collect();
    let near = |a: (f64, f64), b: &(f64, f64), d: f64| {
        let (x, z) = (a.0 - b.0, a.1 - b.1);
        (x * x + z * z).sqrt() < d
    };
    let scatter =
        |rng: &mut PyRandom, count: i64, apart: f64, make: &mut dyn FnMut(i64, [Value; 3])| {
            let mut placed: Vec<(f64, f64)> = Vec::new();
            for i in 0..if quiet.is_empty() { 0 } else { count } {
                for _ in 0..50 {
                    let at = rooms[*rng.choice(&quiet)].point(rng, 32);
                    if monsters.iter().any(|m| near(at, m, 128.0))
                        || placed.iter().any(|m| near(at, m, apart))
                    {
                        continue;
                    }
                    make(
                        i,
                        [
                            at.0.into(),
                            (ENTITY_Y + ground(at.0, at.1)).into(),
                            at.1.into(),
                        ],
                    );
                    placed.push(at);
                    break;
                }
            }
        };
    if p.spawn_health {
        scatter(rng, p.health_count, 0.0, &mut |i, pos| {
            let (name, id) = (format!("HealthProp_{i}"), format!("health_prop_{i}"));
            things.push(pickup(name, id, "health", 25, HEALTH, HEALTH, pos));
        });
    }
    if gun == "gun2" {
        scatter(rng, 4, 64.0, &mut |i, pos| {
            let (name, id) = (format!("AmmoProp_{i}"), format!("ammo_prop_{i}"));
            things.push(pickup(
                name,
                id,
                "ammo",
                8,
                "",
                "assets/sprites/ammo.png",
                pos,
            ));
        });
    }
    if p.spawn_health {
        for (j, m) in mezzanines.iter().enumerate() {
            let pos = [
                m.platform.0.into(),
                (p.floor_height + ENTITY_Y).into(),
                m.platform.1.into(),
            ];
            let (name, id) = (
                format!("UpperFloorHealth_{j}"),
                format!("upper_floor_prop_{j}"),
            );
            things.push(pickup(name, id, "health", 25, HEALTH, HEALTH, pos));
        }
    }
    let mut level = Map::new();
    level.insert("version", 3.into());
    level.insert("brushes", Value::Array(brushes));
    level.insert("things", Value::Array(things));
    Value::Object(level)
}
