//! Deterministic brush and world factories (`tests/helpers/worlds.py`).
#![allow(dead_code)]

use fio_geometry::Solve;
use fio_json::{Map, Value};
use fio_math::DVec3;
use fio_physics::{MoveInput, Player, Scene, SpatialGrid, Still};
use fio_world::{Handle, World};

pub const FACE_TAGS: [&str; 6] = ["north", "south", "east", "west", "top", "down"];

/// `box_brush(name, pos, size, **props)`.
pub fn box_brush(name: &str, pos: [f64; 3], size: [f64; 3], props: &[(&str, Value)]) -> Map {
    let mut b = Map::new();
    b.insert("id", Value::Str(format!("id-{name}")));
    b.insert("name", Value::Str(name.into()));
    b.insert("pos", Value::vec3(pos));
    b.insert("size", Value::vec3(size));
    let mut tex = Map::new();
    for t in FACE_TAGS {
        tex.insert(t, Value::Str("Dev/512.jpg".into()));
    }
    b.insert("textures", Value::Object(tex));
    for (k, v) in props {
        b.insert(*k, v.clone());
    }
    b
}

pub fn t() -> Value {
    Value::Bool(true)
}

/// `angled_brush(name, pos, size, clip_normal, clip_offset)`.
pub fn angled_brush(
    name: &str,
    pos: [f64; 3],
    size: [f64; 3],
    clip_normal: [f64; 3],
    clip_offset: Option<f64>,
) -> Map {
    let mut b = box_brush(name, pos, size, &[]);
    let n = DVec3::from_array(clip_normal);
    let n = n / n.length();
    let offset = clip_offset.unwrap_or_else(|| {
        let m = size[0].min(size[1]).min(size[2]);
        let q = DVec3::from_array(pos) + n * (m * 0.25);
        n.dot(q)
    });
    assert!(
        fio_geometry::clip_brush(&mut b, n, offset, false, None, None),
        "fixture: clip did not cut {name}"
    );
    b
}

/// `room(size, wall, height, floor_y)`: floor, ceiling, N, S, E, W.
pub fn room(size: f64, wall: f64, height: f64, floor_y: f64) -> Vec<Map> {
    let half = size * 0.5;
    let mid_y = floor_y + height * 0.5;
    vec![
        box_brush(
            "floor",
            [0.0, floor_y - wall * 0.5, 0.0],
            [size, wall, size],
            &[],
        ),
        box_brush(
            "ceiling",
            [0.0, floor_y + height + wall * 0.5, 0.0],
            [size, wall, size],
            &[],
        ),
        box_brush(
            "north_wall",
            [0.0, mid_y, half + wall * 0.5],
            [size, height, wall],
            &[],
        ),
        box_brush(
            "south_wall",
            [0.0, mid_y, -half - wall * 0.5],
            [size, height, wall],
            &[],
        ),
        box_brush(
            "east_wall",
            [half + wall * 0.5, mid_y, 0.0],
            [wall, height, size],
            &[],
        ),
        box_brush(
            "west_wall",
            [-half - wall * 0.5, mid_y, 0.0],
            [wall, height, size],
            &[],
        ),
    ]
}

pub fn default_room() -> Vec<Map> {
    room(1024.0, 32.0, 256.0, 0.0)
}

/// `pillar_grid(count_x, count_z, spacing, size)`.
pub fn pillar_grid(nx: usize, nz: usize, spacing: f64, size: [f64; 3]) -> Vec<Map> {
    let mut out = Vec::new();
    for ix in 0..nx {
        for iz in 0..nz {
            out.push(box_brush(
                &format!("pillar_{ix}_{iz}"),
                [
                    (ix as f64 - (nx as f64 - 1.0) / 2.0) * spacing,
                    size[1] * 0.5,
                    (iz as f64 - (nz as f64 - 1.0) / 2.0) * spacing,
                ],
                size,
                &[],
            ));
        }
    }
    out
}

pub fn world_of(brushes: Vec<Map>) -> World {
    let mut doc = Map::new();
    doc.insert(
        "brushes",
        Value::Array(brushes.into_iter().map(Value::Object).collect()),
    );
    doc.insert("things", Value::Array(vec![]));
    World::from_level(&Value::Object(doc)).unwrap()
}

pub fn handle(world: &World, name: &str) -> Handle {
    let id = format!("id-{name}");
    let row = world
        .brushes
        .ids
        .iter()
        .position(|i| &**i == id)
        .unwrap_or_else(|| panic!("no brush {name}"));
    world.brushes.handle(row)
}

pub fn name_of(world: &World, h: Handle) -> String {
    world
        .brushes
        .record(h)
        .and_then(|r| r.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

pub fn grid_of(world: &mut World) -> SpatialGrid {
    let mut g = SpatialGrid::new();
    g.populate(world, &Still, &Solve);
    g
}

/// Names of every brush filed in any cell.
pub fn filed_names(world: &World, grid: &SpatialGrid) -> std::collections::BTreeSet<String> {
    grid.cells()
        .values()
        .flatten()
        .map(|&r| name_of(world, grid.handle(r)))
        .collect()
}

/// Drive `Player.update` frames the way the Python tests do.
pub struct Run<'a> {
    pub world: &'a World,
    pub grid: Option<&'a SpatialGrid>,
    pub movers: Vec<Handle>,
    pub doors: Vec<Handle>,
    pub gravity: Option<f64>,
}

impl<'a> Run<'a> {
    pub fn new(world: &'a World) -> Self {
        Run {
            world,
            grid: None,
            movers: vec![],
            doors: vec![],
            gravity: None,
        }
    }
    pub fn frames(&self, p: &mut Player, n: usize, input: MoveInput) {
        let scene = Scene {
            world: self.world,
            grid: self.grid,
            moving: &fio_physics::Moving::new(&self.movers, &self.doors),
            runtime: &Still,
            terrain: None,
            solver: &Solve,
            gravity: self.gravity,
            zero_g: false,
        };
        for _ in 0..n {
            p.update(1.0 / 60.0, input, &scene);
        }
    }
}

pub fn mv(x: f32, z: f32) -> MoveInput {
    MoveInput {
        x,
        z,
        ..Default::default()
    }
}

pub fn hspeed(p: &Player) -> f64 {
    (p.velocity.x as f64).hypot(p.velocity.z as f64)
}

pub fn feet(p: &Player) -> f64 {
    p.pos.y as f64 - p.half.y as f64
}
