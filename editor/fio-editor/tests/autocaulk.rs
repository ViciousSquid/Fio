//! Autocaulk on small maps: which faces go, which stay, and what it takes for
//! the inside. Every rule of `fio_editor::autocaulk` has a map here, built to
//! be hard in that one way, and the shape found is compared with the right
//! one ([`shape_is`]).

use fio_editor::autocaulk::picture::{INSIDE, OUTSIDE};
use fio_editor::autocaulk::{Report, Told};
use fio_editor::{Command, Editor, Outcome};
use fio_geometry::faces;
use fio_json::{Map, Value};
use fio_math::DVec3;
use std::sync::{Arc, Mutex};

type V = [f64; 3];
const TAGS: [&str; 6] = ["south", "north", "west", "east", "down", "top"];
/// How thick a wall is.
const T: f64 = 16.0;

struct Level {
    brushes: Vec<String>,
    things: Vec<String>,
    /// The end of the document, from its list of things on.
    rest: String,
}

impl Level {
    fn new() -> Level {
        Level { brushes: Vec::new(), things: Vec::new(), rest: String::new() }
    }

    /// A box between two corners; `more` is the rest of its record.
    fn block(&mut self, name: &str, lo: V, hi: V, more: &str) {
        self.wearing(name, lo, hi, "wall.jpg", more);
    }

    fn wearing(&mut self, name: &str, lo: V, hi: V, texture: &str, more: &str) {
        let of = |f: &dyn Fn(usize) -> f64| format!("[{}, {}, {}]", f(0), f(1), f(2));
        let faces: Vec<String> = TAGS.iter().map(|t| format!("\"{t}\": \"{texture}\"")).collect();
        self.brushes.push(format!(
            "{{\"id\": \"{name}\", \"name\": \"{name}\", \"pos\": {}, \"size\": {}, \"textures\": {{{}}}{more}}}",
            of(&|k| (lo[k] + hi[k]) / 2.0),
            of(&|k| hi[k] - lo[k]),
            faces.join(", ")
        ));
    }

    /// An upright wall between two points of the ground, at any angle.
    fn wall(&mut self, name: &str, a: [f64; 2], b: [f64; 2], high: [f64; 2]) {
        let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
        let l = dx.hypot(dz);
        let (dx, dz) = (dx / l, dz / l);
        let mid = [(a[0] + b[0]) / 2.0, (high[0] + high[1]) / 2.0, (a[1] + b[1]) / 2.0];
        let mut planes = String::new();
        for (n, d) in [
            ([dx, 0.0, dz], l / 2.0),
            ([-dx, 0.0, -dz], l / 2.0),
            ([-dz, 0.0, dx], T / 2.0),
            ([dz, 0.0, -dx], T / 2.0),
            ([0.0, 1.0, 0.0], (high[1] - high[0]) / 2.0),
            ([0.0, -1.0, 0.0], (high[1] - high[0]) / 2.0),
        ] {
            let comma = if planes.is_empty() { "" } else { ", " };
            planes += &format!("{comma}{{\"n\": {n:?}, \"d\": {d:?}, \"texture\": \"wall.jpg\"}}");
        }
        self.brushes.push(format!(
            "{{\"id\": \"{name}\", \"name\": \"{name}\", \"pos\": {mid:?}, \"size\": [{l:?}, {:?}, {l:?}], \
             \"geometry\": {{\"planes\": [{planes}]}}}}",
            high[1] - high[0]
        ));
    }

    /// Six slabs round the space between `lo` and `hi`, the walls between
    /// floor and ceiling, those along x between the others.
    fn room(&mut self, name: &str, lo: V, hi: V) {
        let (a, b) = (lo.map(|v| v - T), hi.map(|v| v + T));
        self.block(&format!("{name} floor"), a, [b[0], lo[1], b[2]], "");
        self.block(&format!("{name} ceiling"), [a[0], hi[1], a[2]], b, "");
        self.block(&format!("{name} -x"), [a[0], lo[1], a[2]], [lo[0], hi[1], b[2]], "");
        self.block(&format!("{name} +x"), [hi[0], lo[1], a[2]], [b[0], hi[1], b[2]], "");
        self.block(&format!("{name} -z"), [lo[0], lo[1], a[2]], [hi[0], hi[1], lo[2]], "");
        self.block(&format!("{name} +z"), [lo[0], lo[1], hi[2]], [hi[0], hi[1], b[2]], "");
    }

    fn drop(&mut self, name: &str) {
        let n = self.brushes.len();
        self.brushes.retain(|b| !b.contains(&format!("\"id\": \"{name}\"")));
        assert_eq!(self.brushes.len(), n - 1, "{name}");
    }

    fn thing(&mut self, kind: &str, at: V, more: &str) {
        let n = self.things.len();
        self.things.push(format!(
            "{{\"type\": \"{kind}\", \"pos\": [{}, {}, {}], \"properties\": {{\"type\": \"{kind}\", \"id\": \"t{n}\"{more}}}}}",
            at[0], at[1], at[2]
        ));
    }

    fn open(&self) -> Editor {
        let text = format!(
            "{{\"version\": 5, \"brushes\": [{}], \"things\": [{}{}}}",
            self.brushes.join(","),
            self.things.join(","),
            if self.rest.is_empty() { "]" } else { &self.rest }
        );
        Editor::load_doc(
            &fio_json::parse_bytes(text.as_bytes()).unwrap(),
            fio_editor::default_registry(None),
            fio_entities::EntityContext::deterministic(),
            || "2026-01-01T00:00:00".into(),
        )
        .unwrap()
    }
}

/// One closed room with a player in it.
fn sealed() -> Level {
    let mut l = Level::new();
    l.room("room", [0.0, 0.0, 0.0], [512.0, 256.0, 512.0]);
    l.thing("playerstart", [256.0, 40.0, 256.0], "");
    l
}

fn row(ed: &Editor, name: &str) -> usize {
    let named = |r: &Map| r.get("name").and_then(Value::as_str) == Some(name);
    ed.world.brushes.records.iter().position(named).unwrap_or_else(|| panic!("{name}"))
}

/// The sides of a box that are drawn: "south north".
fn drawn(ed: &Editor, name: &str) -> String {
    let rec = &ed.world.brushes.records[row(ed, name)];
    let is = |t: &&&str| !faces::is_nodraw_texture(&faces::box_material(rec, t).texture);
    TAGS.iter().filter(is).copied().collect::<Vec<_>>().join(" ")
}

/// No nodraw face is seen, whatever happened.
fn ran(ed: &mut Editor) -> Report {
    let r = ed.autocaulk();
    assert_eq!((r.seen, r.seen_at.as_ref()), (0, None), "{}", r.text());
    r
}

/// The shape found is the right one: a place of the ground is inside if it is
/// `right`, all over the map. (Not asked within a few units of an edge.)
fn shape_is(l: &Level, right: impl Fn(f64, f64) -> bool) -> Report {
    let mut ed = l.open();
    let plan = Arc::new(ed.caulk_job().work(&|_| {}));
    let mut wrong = Vec::new();
    for x in -20..=120 {
        for z in -20..=120 {
            let (x, z) = (x as f64 * 10.0 + 1.0, z as f64 * 10.0 + 1.0);
            let want = right(x, z);
            let edge = [(7.0, 0.0), (-7.0, 0.0), (0.0, 7.0), (0.0, -7.0)];
            if edge.iter().any(|(a, b)| right(x + a, z + b) != want) {
                continue;
            }
            if plan.picture.inside(DVec3::new(x, 0.0, z)) != want {
                wrong.push((x, z, want));
            }
        }
    }
    assert!(wrong.is_empty(), "{} places, such as {:?}", wrong.len(), &wrong[..wrong.len().min(8)]);
    let r = ed.apply_caulk(&plan);
    assert_eq!(r.seen, 0, "{}", r.text());
    r
}

fn within(x: f64, z: f64, lo: [f64; 2], hi: [f64; 2]) -> bool {
    x > lo[0] && x < hi[0] && z > lo[1] && z < hi[1]
}

#[test]
fn shape_of_two_rooms_and_a_corridor() {
    let l = two_rooms();
    shape_is(&l, |x, z| {
        within(x, z, [0.0, 0.0], [256.0, 256.0])
            || within(x, z, [512.0, 0.0], [768.0, 256.0])
            || within(x, z, [255.0, 64.0], [513.0, 192.0])
    });
}

/// Holes in the walls, and a lid that lies too high all round: still a room.
#[test]
fn shape_of_a_leaky_room() {
    let mut l = sealed();
    l.drop("room +x");
    l.drop("room ceiling");
    l.block("low", [512.0, 0.0, -T], [528.0, 256.0, 200.0], "");
    l.block("high", [512.0, 0.0, 290.0], [528.0, 256.0, 528.0], "");
    l.block("lid", [-T, 266.0, -T], [528.0, 282.0, 528.0], "");
    let r = shape_is(&l, |x, z| {
        within(x, z, [0.0, 0.0], [512.0, 512.0]) || within(x, z, [511.0, 200.0], [520.0, 290.0])
    });
    assert!(r.leak.is_some_and(|l| !l.open));
    // The back of the lid and of the floor.
    assert!(r.void > 8, "{}", r.void);
}

/// Six walls at 60 degrees, crossing at the corners.
#[test]
fn shape_of_a_room_with_angled_walls() {
    let mut l = Level::new();
    let at = |i: usize, far: f64| {
        let a = (i as f64) * std::f64::consts::TAU / 6.0 + 0.2;
        [400.0 + far * a.cos(), 400.0 + far * a.sin()]
    };
    for i in 0..6 {
        l.wall(&format!("w{i}"), at(i, 310.0), at(i + 1, 310.0), [0.0, 256.0]);
    }
    l.block("floor", [60.0, -T, 60.0], [740.0, 0.0, 740.0], "");
    l.block("roof", [60.0, 256.0, 60.0], [740.0, 272.0, 740.0], "");
    l.thing("playerstart", [400.0, 40.0, 400.0], "");
    // How far the middle of a side is.
    let far = 310.0 * (std::f64::consts::PI / 6.0).cos() - T / 2.0;
    shape_is(&l, |x, z| {
        (0..6).all(|i| {
            let a = (i as f64 + 0.5) * std::f64::consts::TAU / 6.0 + 0.2;
            (x - 400.0) * a.cos() + (z - 400.0) * a.sin() < far
        })
    });
}

/// A room over a part of another, and a shaft between them.
#[test]
fn shape_of_rooms_above_each_other() {
    let mut l = Level::new();
    l.room("under", [0.0, 0.0, 0.0], [300.0, 200.0, 300.0]);
    l.room("over", [100.0, 216.0, 100.0], [700.0, 416.0, 260.0]);
    l.drop("under ceiling");
    l.drop("over floor");
    // The floor between, with a hole from x 200 to 280.
    l.block("a", [-T, 200.0, -T], [200.0, 216.0, 316.0], "");
    l.block("b", [280.0, 200.0, -T], [716.0, 216.0, 316.0], "");
    l.block("c", [200.0, 200.0, -T], [280.0, 216.0, 110.0], "");
    l.block("d", [200.0, 200.0, 250.0], [280.0, 216.0, 316.0], "");
    l.thing("playerstart", [50.0, 40.0, 50.0], "");
    let r = shape_is(&l, |x, z| {
        within(x, z, [0.0, 0.0], [300.0, 300.0]) || within(x, z, [100.0, 100.0], [700.0, 260.0])
    });
    assert!(r.leak.is_none());
}

/// A yard with high walls and no roof, and a room beside it: both inside, and
/// the ground outside the walls is not.
#[test]
fn shape_of_a_courtyard_open_to_the_sky() {
    let mut l = Level::new();
    l.block("ground", [-150.0, -T, -150.0], [1150.0, 0.0, 850.0], "");
    for (n, a, b) in [
        ("-x", [-T, 0.0, -T], [0.0, 400.0, 716.0]),
        ("+x", [700.0, 0.0, -T], [716.0, 400.0, 250.0]),
        ("+x 2", [700.0, 0.0, 350.0], [716.0, 400.0, 716.0]),
        ("over", [700.0, 128.0, 250.0], [716.0, 400.0, 350.0]),
        ("-z", [0.0, 0.0, -T], [700.0, 400.0, 0.0]),
        ("+z", [0.0, 0.0, 700.0], [700.0, 400.0, 716.0]),
        ("hut +x", [1000.0, 0.0, 184.0], [1016.0, 200.0, 416.0]),
        ("hut -z", [716.0, 0.0, 184.0], [1000.0, 200.0, 200.0]),
        ("hut +z", [716.0, 0.0, 400.0], [1000.0, 200.0, 416.0]),
        ("hut roof", [716.0, 200.0, 184.0], [1016.0, 216.0, 416.0]),
    ] {
        l.block(n, a, b, "");
    }
    l.thing("playerstart", [350.0, 40.0, 350.0], "");
    let r = shape_is(&l, |x, z| {
        within(x, z, [0.0, 0.0], [700.0, 700.0])
            || within(x, z, [716.0, 200.0], [1000.0, 400.0])
            || within(x, z, [699.0, 250.0], [717.0, 350.0])
    });
    assert!(r.leak.is_some_and(|l| l.open));
}

/// With nobody in it, the rooms are inside, also one with a hole.
#[test]
fn shape_of_a_map_without_a_player_start() {
    let mut l = two_rooms();
    l.things.clear();
    l.drop("a -x");
    l.block("a -x 1", [-T, 0.0, -T], [0.0, 256.0, 100.0], "");
    l.block("a -x 2", [-T, 0.0, 130.0], [0.0, 256.0, 272.0], "");
    shape_is(&l, |x, z| {
        within(x, z, [0.0, 0.0], [256.0, 256.0])
            || within(x, z, [512.0, 0.0], [768.0, 256.0])
            || within(x, z, [255.0, 64.0], [513.0, 192.0])
            || within(x, z, [-T / 2.0, 100.0], [1.0, 130.0])
    });
}

/// Walls of clip far outside the walls and a lid of it over all, as a careful
/// builder puts them: the shape and the faces are as they are without.
#[test]
fn shape_does_not_change_by_clip_round_the_map() {
    let mut l = Level::new();
    l.room("room", [200.0, 0.0, 200.0], [800.0, 256.0, 800.0]);
    l.drop("room ceiling");
    // The ceiling has a wide shaft in it, and lies a little too high.
    l.block("lid 1", [184.0, 262.0, 184.0], [450.0, 290.0, 816.0], "");
    l.block("lid 2", [600.0, 262.0, 184.0], [816.0, 290.0, 816.0], "");
    l.block("lid 3", [450.0, 262.0, 184.0], [600.0, 290.0, 450.0], "");
    l.block("lid 4", [450.0, 262.0, 570.0], [600.0, 290.0, 816.0], "");
    l.thing("playerstart", [300.0, 40.0, 300.0], "");
    let right = |x: f64, z: f64| within(x, z, [200.0, 200.0], [800.0, 800.0]);
    let without = shape_is(&l, right);
    let clip = "tools/clip.jpg";
    l.wearing("clip lid", [0.0, 900.0, 0.0], [1000.0, 960.0, 1000.0], clip, "");
    l.wearing("clip -x", [150.0, -T, 150.0], [184.0, 900.0, 850.0], clip, "");
    l.wearing("clip +x", [816.0, -T, 150.0], [850.0, 900.0, 850.0], clip, "");
    l.wearing("clip -z", [150.0, -T, 150.0], [850.0, 900.0, 184.0], clip, "");
    l.wearing("clip +z", [150.0, -T, 816.0], [850.0, 900.0, 850.0], clip, "");
    let with = shape_is(&l, right);
    assert_eq!((with.void, with.covered), (without.void, without.covered));
    assert!(with.void > 8, "{}", with.void);
}

/// A tower is looked at from the side.
#[test]
fn a_tower_is_drawn_from_the_side() {
    let mut l = Level::new();
    l.room("tower", [0.0, 0.0, 0.0], [200.0, 1000.0, 260.0]);
    l.thing("playerstart", [100.0, 40.0, 100.0], "");
    let p = l.open().caulk_job().work(&|_| {}).picture;
    assert!(p.from_the_side() && p.h > 3 * p.w, "{} {}", p.w, p.h);
    assert!(p.inside(DVec3::new(0.0, 900.0, 200.0)) && !p.inside(DVec3::new(0.0, 1030.0, 200.0)));
    let p = sealed().open().caulk_job().picture();
    assert!(!p.from_the_side() && p.w == p.h);
}

#[test]
fn a_closed_rooms_outer_faces_go_and_its_inner_ones_stay() {
    let mut ed = sealed().open();
    let r = ran(&mut ed);
    assert_eq!(drawn(&ed, "room floor"), "top");
    assert_eq!(drawn(&ed, "room ceiling"), "down");
    for (wall, side) in [("-x", "east"), ("+x", "west"), ("-z", "north south"), ("+z", "north south")] {
        let left = drawn(&ed, &format!("room {wall}"));
        assert!(side.contains(&left) && !left.is_empty() && !left.contains(' '), "{wall}: {left}");
    }
    // 36 faces, six of them seen; the walls' ends lie against each other.
    assert_eq!(r.applied(), 30);
    assert!(r.void >= 14 && r.covered >= 12, "{r:?}");
    assert_eq!((r.put_back, r.already, r.leak.is_none()), (0, 0, true));
    assert_eq!(r.triangles, (72, 12));
}

#[test]
fn it_is_one_undo_step_and_the_same_every_time() {
    let l = sealed();
    let (mut a, mut b) = (l.open(), l.open());
    let before = a.world.brushes.records.clone();
    let (ra, rb) = (ran(&mut a), ran(&mut b));
    assert_eq!(ra, rb);
    assert_eq!(a.world.brushes.records, b.world.brushes.records);
    assert_eq!(a.history.undo_len(), 1);
    // Again: nothing more to do, and no step for it.
    let r = ran(&mut a);
    assert_eq!((r.applied(), r.already), (0, 30));
    assert_eq!(a.history.undo_len(), 1);
    a.undo();
    assert_eq!(a.world.brushes.records, before);
}

fn two_rooms() -> Level {
    let mut l = Level::new();
    l.room("a", [0.0, 0.0, 0.0], [256.0, 256.0, 256.0]);
    l.room("b", [512.0, 0.0, 0.0], [768.0, 256.0, 256.0]);
    // The two walls between, with a doorway each from z 64 to 192, 128 high.
    for (room, x) in [("a +x", 256.0), ("b -x", 496.0)] {
        l.drop(room);
        l.block(&format!("{room} left"), [x, 0.0, -T], [x + T, 256.0, 64.0], "");
        l.block(&format!("{room} right"), [x, 0.0, 192.0], [x + T, 256.0, 256.0 + T], "");
        l.block(&format!("{room} over"), [x, 128.0, 64.0], [x + T, 256.0, 192.0], "");
    }
    l.block("hall floor", [272.0, -T, 48.0], [496.0, 0.0, 208.0], "");
    l.block("hall ceiling", [272.0, 128.0, 48.0], [496.0, 144.0, 208.0], "");
    l.block("hall -z", [272.0, 0.0, 48.0], [496.0, 128.0, 64.0], "");
    l.block("hall +z", [272.0, 0.0, 192.0], [496.0, 128.0, 208.0], "");
    l.thing("playerstart", [128.0, 40.0, 128.0], "");
    l
}

#[test]
fn two_rooms_and_the_corridor_between_them_are_inside() {
    let mut ed = two_rooms().open();
    let r = ran(&mut ed);
    assert!(r.leak.is_none(), "{}", r.text());
    assert_eq!(drawn(&ed, "hall floor"), "top");
    assert_eq!(drawn(&ed, "hall ceiling"), "down");
    assert_eq!(drawn(&ed, "b floor"), "top");
    assert_eq!(drawn(&ed, "b +x"), "west");
    // The wall over the doorway: its side to the room, and its underside.
    assert_eq!(drawn(&ed, "a +x over"), "west down");
}

#[test]
fn a_hole_is_found_and_what_is_seen_through_it_stays() {
    let mut l = sealed();
    l.drop("room +x");
    // A hole of 64 in the wall, and a brush out in the void before it.
    l.block("low", [512.0, 0.0, -T], [528.0, 96.0, 528.0], "");
    l.block("high", [512.0, 160.0, -T], [528.0, 256.0, 528.0], "");
    l.block("left", [512.0, 96.0, -T], [528.0, 160.0, 224.0], "");
    l.block("right", [512.0, 96.0, 288.0], [528.0, 160.0, 528.0], "");
    l.block("out there", [800.0, 64.0, 200.0], [832.0, 192.0, 312.0], "");
    let mut ed = l.open();
    let r = ran(&mut ed);
    let leak = r.leak.as_ref().unwrap();
    assert!(!leak.open);
    let near = |p: DVec3| p.distance(DVec3::new(520.0, 128.0, 256.0)) < 40.0;
    assert!(leak.holes.iter().any(|h| near(*h)), "{leak:?}");
    assert!(r.text().contains("The map is not closed"), "{}", r.text());
    assert!(drawn(&ed, "out there").contains("west"));
    assert_eq!(drawn(&ed, "room floor"), "top");
}

#[test]
fn an_open_map_keeps_what_anybody_could_see() {
    let mut l = sealed();
    l.drop("room ceiling");
    l.block("crate", [100.0, 0.0, 100.0], [164.0, 64.0, 164.0], "");
    let mut ed = l.open();
    let r = ran(&mut ed);
    assert!(r.leak.as_ref().unwrap().open, "{}", r.text());
    // The walls' tops and backs: nobody inside is before them.
    assert_eq!(drawn(&ed, "room floor"), "top");
    assert_eq!(drawn(&ed, "crate"), "south north west east top");
}

/// A step up, or a jump over a gap, and a player is out: what is seen from
/// out there stays.
#[test]
fn whoever_can_step_or_jump_out_sees_the_outer_side() {
    for (from, edge, to) in [(105.0, 512.0, 512.0), (105.0, 524.0, 524.0), (105.0, 536.0, 536.0), (120.0, 512.0, 640.0)] {
        let mut l = Level::new();
        l.block("ground", [-1500.0, -80.0, -1500.0], [2000.0, -16.0, 1500.0], "");
        l.room("a", [0.0; 3], [512.0, 256.0, 512.0]);
        l.drop("a +x");
        l.block("deck", [256.0, 0.0, 0.0], [edge, from, 512.0], "");
        l.block("out", [to, -16.0, 0.0], [to + 96.0, 120.0, 512.0], "");
        l.thing("playerstart", [400.0, from + 48.0, 256.0], "");
        let mut ed = l.open();
        ran(&mut ed);
        assert!(drawn(&ed, "a -x").contains("west"), "{edge} {to}: {}", drawn(&ed, "a -x"));
    }
}

/// Who leans over the edge of a platform sees its sides, but not under it.
#[test]
fn the_side_of_a_ledge_is_seen_from_its_edge() {
    let mut l = Level::new();
    l.block("platform", [-300.0, -64.0, -300.0], [300.0, 0.0, 300.0], "");
    l.thing("playerstart", [0.0, 48.0, 0.0], "");
    let mut ed = l.open();
    ran(&mut ed);
    assert_eq!(drawn(&ed, "platform"), "south north west east top");
}

#[test]
fn a_door_is_no_wall_and_keeps_its_faces() {
    let mut l = Level::new();
    l.room("room", [0.0, 0.0, 0.0], [512.0, 256.0, 256.0]);
    // A wall across the room with a doorway, a door in it, and beyond it a
    // part nobody starts in.
    l.block("left", [240.0, 0.0, 0.0], [256.0, 256.0, 96.0], "");
    l.block("right", [240.0, 0.0, 160.0], [256.0, 256.0, 256.0], "");
    l.block("over", [240.0, 128.0, 96.0], [256.0, 256.0, 160.0], "");
    l.block("door", [240.0, 0.0, 96.0], [256.0, 128.0, 160.0], ", \"is_door\": true");
    l.thing("playerstart", [100.0, 40.0, 128.0], "");
    let mut ed = l.open();
    let r = ran(&mut ed);
    assert!(r.leak.is_none());
    assert_eq!(drawn(&ed, "door"), "south north west east down top");
    // What it covers while it is shut is seen when it opens.
    assert!(drawn(&ed, "over").contains("down"));
    assert_eq!(drawn(&ed, "room +x"), "west");
}

#[test]
fn both_ends_of_a_portal_are_inside() {
    let mut l = Level::new();
    l.room("a", [0.0, 0.0, 0.0], [256.0, 256.0, 256.0]);
    l.room("b", [2000.0, 0.0, 0.0], [2256.0, 256.0, 256.0]);
    l.room("shut", [4000.0, 0.0, 0.0], [4256.0, 256.0, 256.0]);
    l.thing("playerstart", [128.0, 40.0, 128.0], "");
    l.thing("portal", [8.0, 64.0, 128.0], ", \"name\": \"one\", \"portal_target\": \"two\"");
    l.thing("portal", [2008.0, 64.0, 128.0], ", \"name\": \"two\", \"portal_target\": \"one\"");
    let mut ed = l.open();
    let r = ran(&mut ed);
    assert!(r.leak.is_none(), "{}", r.text());
    assert_eq!(drawn(&ed, "b floor"), "top");
    assert_eq!(drawn(&ed, "b ceiling"), "down");
    // Nobody gets there.
    assert_eq!(drawn(&ed, "shut floor"), "");
}

#[test]
fn a_crate_loses_its_underside_and_the_floor_stays_whole() {
    let mut l = sealed();
    l.block("crate", [100.0, 0.0, 100.0], [164.0, 64.0, 164.0], "");
    // One a thousandth above the floor, and one three units: that is seen.
    l.block("near", [200.0, 0.001, 100.0], [264.0, 64.0, 164.0], "");
    l.block("above", [300.0, 3.0, 100.0], [364.0, 64.0, 164.0], "");
    let mut ed = l.open();
    ran(&mut ed);
    assert_eq!(drawn(&ed, "crate"), "south north west east top");
    assert_eq!(drawn(&ed, "near"), "south north west east top");
    assert_eq!(drawn(&ed, "above"), "south north west east down top");
    assert_eq!(drawn(&ed, "room floor"), "top");
}

#[test]
fn a_brush_through_the_wall_keeps_the_faces_that_are_partly_seen() {
    let mut l = sealed();
    l.block("beam", [400.0, 100.0, 200.0], [700.0, 132.0, 232.0], "");
    let mut ed = l.open();
    let r = ran(&mut ed);
    assert!(r.leak.is_none());
    // Only its end out in the void goes.
    assert_eq!(drawn(&ed, "beam"), "south north west down top");
}

#[test]
fn small_gaps_between_walls_do_not_let_the_void_in() {
    for gap in [0.001, 0.02, 0.3, 1.0] {
        let mut l = sealed();
        l.drop("room ceiling");
        l.block("lid", [-T, 256.0 + gap, -T], [528.0, 272.0 + gap, 528.0], "");
        let mut ed = l.open();
        let r = ran(&mut ed);
        assert!(r.leak.is_none(), "{gap}: {}", r.text());
        assert_eq!(drawn(&ed, "lid"), "down", "{gap}");
        assert_eq!(drawn(&ed, "room floor"), "top", "{gap}");
    }
}

/// A crate on a slab, with `more` on the slab and `rest` in the map: whether
/// the crate's underside stays.
fn seen_under(texture: &str, more: &str, rest: &str) -> (bool, String) {
    let mut l = sealed();
    l.wearing("slab", [100.0, 0.0, 100.0], [164.0, 16.0, 164.0], texture, more);
    l.block("crate", [100.0, 16.0, 100.0], [164.0, 64.0, 164.0], "");
    l.rest = rest.into();
    let mut ed = l.open();
    ed.see_through_textures.insert("fence.png".into());
    ran(&mut ed);
    (drawn(&ed, "crate").contains("down"), drawn(&ed, "slab"))
}

#[test]
fn what_is_seen_through_moves_or_is_not_there_hides_nothing() {
    assert!(!seen_under("wall.jpg", "", "").0);
    for more in [", \"shader\": \"Glass\"", ", \"is_mover\": true", ", \"hidden\": true"] {
        assert!(seen_under("wall.jpg", more, "").0, "{more}");
    }
    let (seen, slab) = seen_under("fence.png", "", "");
    assert!(seen);
    assert_eq!(slab, "south north west east down top");
}

#[test]
fn what_a_wire_can_hide_hides_nothing() {
    let wire = |target: &str| {
        format!(
            ", {{\"type\": \"logic_relay\", \"pos\": [50, 50, 50], \"properties\": {{\"type\": \"logic_relay\", \
             \"id\": \"r\", \"name\": \"r\"}}, \"io_connections\": [{{\"output\": \"OnTrigger\", \"target\": \"{target}\", \
             \"input\": \"Hide\"}}]}}]"
        )
    };
    assert!(seen_under("wall.jpg", "", &wire("slab")).0);
    assert!(!seen_under("wall.jpg", "", &wire("room")).0);
    // By the VisGroup it is in.
    let group = |g: &str| {
        let groups = "\"visgroups\": [{\"id\": \"g\", \"name\": \"Props\", \"ids\": [\"slab\"]}]";
        format!("{}, {groups}", wire(g))
    };
    assert!(seen_under("wall.jpg", "", &group("Props")).0);
    assert!(!seen_under("wall.jpg", "", &group("Others")).0);
}

#[test]
fn what_a_logicswap_can_take_away_hides_nothing() {
    let swap = |rows: &str, target: &str| {
        format!(
            ", {{\"type\": \"logic_swap\", \"pos\": [50, 50, 50], \"properties\": {{\"type\": \"logic_swap\", \"id\": \"s\", \
             \"name\": \"s\", \"targets\": [\"{target}\"], \"looks\": [{{\"name\": \"a\", \"rows\": [{rows}]}}]}}}}], \
             \"visgroups\": [{{\"id\": \"g\", \"name\": \"Props\", \"ids\": [\"slab\"]}}]"
        )
    };
    let to = |to: &str| format!("{{\"what\": \"texture\", \"from\": \"\", \"to\": \"{to}\"}}");
    assert!(seen_under("wall.jpg", "", &swap(&to("fence.png"), "slab")).0);
    assert!(seen_under("wall.jpg", "", &swap(&to("fence.png"), "g")).0);
    assert!(!seen_under("wall.jpg", "", &swap(&to("other.jpg"), "slab")).0);
    assert!(!seen_under("wall.jpg", "", &swap(&to("fence.png"), "room")).0);
    let show = "{\"what\": \"show\", \"from\": \"\", \"to\": \"g\"}";
    assert!(seen_under("wall.jpg", "", &swap(show, "room")).0);
}

#[test]
fn it_works_on_the_selection_alone() {
    let mut ed = sealed().open();
    let h = ed.world.brushes.handle(row(&ed, "room floor"));
    ed.selection = [fio_world::ObjectRef::Brush(h)].into_iter().collect();
    let r = ran(&mut ed);
    assert!(r.selection);
    assert_eq!(r.applied(), 5);
    assert_eq!(drawn(&ed, "room floor"), "top");
    assert_eq!(drawn(&ed, "room ceiling"), "south north west east down top");
}

#[test]
fn tool_textures_are_left_as_they_are() {
    let mut l = sealed();
    l.wearing("clip", [100.0, 0.0, 100.0], [164.0, 64.0, 164.0], "tools/clip.jpg", "");
    l.block("crate", [100.0, 64.0, 100.0], [164.0, 128.0, 164.0], "");
    let mut ed = l.open();
    let before = ed.world.brushes.records[row(&ed, "clip")].clone();
    ran(&mut ed);
    assert_eq!(ed.world.brushes.records[row(&ed, "clip")], before);
    // Clip is not seen, so what stands on it is seen from below.
    assert!(drawn(&ed, "crate").contains("down"));
    assert_eq!(drawn(&ed, "room floor"), "top");
}

#[test]
fn clip_is_no_wall_against_the_void() {
    let mut l = sealed();
    l.drop("room +x");
    l.wearing("clip", [512.0, 0.0, -T], [528.0, 256.0, 528.0], "tools/clip.jpg", "");
    let r = ran(&mut l.open());
    assert!(r.leak.is_some(), "{}", r.text());
}

#[test]
fn a_map_with_nobody_in_it_has_its_closed_rooms_inside() {
    let mut l = sealed();
    l.things.clear();
    let mut ed = l.open();
    let r = ran(&mut ed);
    assert_eq!((r.applied(), r.no_room), (30, false), "{}", r.text());
}

#[test]
fn the_picture_grows_in_the_order_it_is_found_and_changes_nothing() {
    let ed = sealed().open();
    let before = ed.world.brushes.records.clone();
    let told = Mutex::new(Vec::new());
    let plan = ed.caulk_job().work(&|t| told.lock().unwrap().push(t));
    let told = told.into_inner().unwrap();
    let mut now = ed.caulk_job().picture();
    assert_eq!(now.share(), 0.0);
    for t in &told {
        if let Told::Found { inside, spans, .. } = t {
            for s in spans {
                assert!(now.mark(s, if *inside { INSIDE } else { OUTSIDE }) > 0);
            }
        }
    }
    // What was told is the whole picture, the brushes first.
    assert!(matches!(told[0], Told::Found { inside: false, cells: 0, .. }));
    assert_eq!(now.share(), plan.picture.share());
    assert!(now.bits.iter().all(|b| *b != 0));
    assert!(ed.caulk_fits(&plan));
    assert_eq!(ed.world.brushes.records, before);
}

#[test]
fn a_face_it_should_not_have_hidden_gets_its_texture_back() {
    // An open side the plan is told nothing of: the ceiling is taken away
    // after the plan was made, so what lies over it is seen.
    let mut l = sealed();
    l.block("above", [0.0, 272.0, 0.0], [512.0, 300.0, 512.0], "");
    let mut ed = l.open();
    let before = ed.world.brushes.records.clone();
    let plan = Arc::new(ed.caulk_job().work(&|_| {}));
    let i = row(&ed, "room ceiling");
    let h = ed.world.brushes.handle(i);
    let gone = TAGS.map(|t| format!("\"{t}\": \"tools/nodraw.jpg\"")).join(",");
    let gone = fio_json::parse_bytes(format!("{{{gone}}}").as_bytes()).unwrap();
    ed.begin("Ceiling");
    ed.edit_brush(h, |r| {
        r.insert("textures", gone);
    });
    ed.commit();
    let r = ed.apply_caulk(&plan);
    assert_eq!(r.seen, 0);
    assert!(r.put_back >= 1, "{}", r.text());
    assert!(drawn(&ed, "above").contains("down"));
    ed.undo();
    assert_eq!(ed.world.brushes.records[row(&ed, "above")], before[row(&ed, "above")]);
}

#[test]
fn the_editor_says_what_it_did() {
    let mut ed = sealed().open();
    let Outcome::Toast(Ok(said)) = ed.apply(&Command::Autocaulk) else { panic!() };
    assert!(said.starts_with("Autocaulk: 30 faces no longer drawn: "), "{said}");
    assert!(said.contains("no nodraw face can be seen"), "{said}");
}

// -- the clip step ------------------------------------------------------------------

/// Where a body of 50 by 100 can be, tried unit by unit along the floor with
/// nothing of the tool's: `solid` are boxes.
fn room_left(solid: &[(V, V)], size: f64) -> Vec<(i32, i32)> {
    let mut out = Vec::new();
    for x in 0..size as i32 {
        for z in (0..size as i32).step_by(4) {
            let (a, b) = ([x as f64 - 24.9, 0.1, z as f64 - 24.9], [x as f64 + 24.9, 99.9, z as f64 + 24.9]);
            let hit = |(lo, hi): &(V, V)| (0..3).all(|k| lo[k] < b[k] && hi[k] > a[k]);
            if !solid.iter().any(hit) {
                out.push((x, z));
            }
        }
    }
    out
}

fn solids(ed: &Editor) -> Vec<(V, V)> {
    let there = |r: &&Map| !r.get("no_collision").is_some_and(Value::truthy);
    let all = ed.world.brushes.records.iter().filter(there);
    all.map(|r| {
        let (p, s) = (fio_geometry::py::pos_of(r), fio_geometry::py::size_of(r));
        ((p - s * 0.5).to_array(), (p + s * 0.5).to_array())
    })
    .collect()
}

fn clips(ed: &mut Editor) -> fio_editor::autocaulk::clip::ClipReport {
    let plan = Arc::new(ed.clip_job().work(&|_| {}));
    ed.apply_clipping(&plan)
}

/// Pipes along a wall: one clip brush, and as much room as before.
#[test]
fn clip_brushes_stand_for_pipes_along_a_wall() {
    let mut l = sealed();
    for i in 0..6 {
        let x = 100.0 + i as f64 * 20.0;
        l.block(&format!("pipe {i}"), [x, 0.0, 0.0], [x + 10.0, 200.0, 10.0], "");
    }
    let mut ed = l.open();
    let before = room_left(&solids(&ed), 512.0);
    let r = clips(&mut ed);
    assert_eq!((r.made, r.covered, r.changed), (1, 6, 0), "{r:?}");
    assert_eq!(r.solid, (12, 7));
    let after = room_left(&solids(&ed), 512.0);
    // No side gives more than 4 units.
    assert!(before.len() - after.len() <= 4 * 2 * (110 + 2 * 50 + 10), "{} {}", before.len(), after.len());
    // Again there is nothing to do, and one undo takes it all back.
    assert_eq!(clips(&mut ed).made, 0);
    ed.undo();
    assert_eq!(solids(&ed).len(), 12);
}

/// Two rows of posts with a way between them: the way stays as it is.
#[test]
fn clip_brushes_leave_the_ways_between() {
    let mut l = sealed();
    for i in 0..5 {
        let z = 60.0 + i as f64 * 24.0;
        l.block(&format!("a{i}"), [180.0, 0.0, z], [190.0, 160.0, z + 10.0], "");
        l.block(&format!("b{i}"), [246.0, 0.0, z], [256.0, 160.0, z + 10.0], "");
    }
    let mut ed = l.open();
    let r = clips(&mut ed);
    assert_eq!((r.made, r.covered, r.changed), (2, 10, 0), "{r:?}");
    let room = room_left(&solids(&ed), 512.0);
    assert!((60..180).step_by(4).all(|z| room.contains(&(218, z))));
}

/// Steps are walked on, a pickup lies between the posts, a door is near, and a
/// wall stops shots: none of that is clipped.
#[test]
fn clip_brushes_keep_off_steps_things_doors_and_walls() {
    let mut l = sealed();
    for i in 0..6 {
        let x = 20.0 + i as f64 * 24.0;
        l.block(&format!("step {i}"), [x, 0.0, 0.0], [x + 24.0, 12.0 * (i + 1) as f64, 80.0], "");
    }
    for (i, x) in [300.0, 340.0].into_iter().enumerate() {
        l.block(&format!("post {i}"), [x, 0.0, 10.0], [x + 10.0, 120.0, 20.0], "");
    }
    l.thing("pickup", [325.0, 30.0, 15.0], "");
    for (i, x) in [400.0, 412.0].into_iter().enumerate() {
        l.block(&format!("frame {i}"), [x, 0.0, 400.0], [x + 8.0, 120.0, 408.0], "");
    }
    l.block("door", [398.0, 0.0, 396.0], [440.0, 120.0, 412.0], ", \"is_door\": true");
    l.block("wall a", [60.0, 0.0, 300.0], [76.0, 256.0, 400.0], "");
    l.block("wall b", [60.0, 0.0, 400.0], [76.0, 256.0, 500.0], "");
    let mut ed = l.open();
    let r = clips(&mut ed);
    assert_eq!((r.made, r.covered), (0, 0), "{r:?}");
    assert_eq!(r.text(), "Clipping: nothing to simplify.");
}

// -- an open map, and what is in a wall -----------------------------------------------

/// A platform with nothing round it: all of it is inside, its underside goes.
#[test]
fn shape_of_a_platform_without_walls() {
    let mut l = Level::new();
    l.block("platform", [0.0, -100.0, 0.0], [600.0, 0.0, 600.0], "");
    l.block("block", [200.0, 0.0, 200.0], [300.0, 200.0, 300.0], "");
    l.thing("playerstart", [50.0, 40.0, 50.0], "");
    let mut ed = l.open();
    let plan = Arc::new(ed.caulk_job().work(&|_| {}));
    for p in [[50.0, 50.0], [550.0, 550.0], [400.0, 100.0], [100.0, 590.0]] {
        assert!(plan.picture.inside(DVec3::new(p[0], 0.0, p[1])), "{p:?}");
    }
    assert!(!plan.picture.inside(DVec3::new(-15.0, 0.0, 300.0)));
    let r = ed.apply_caulk(&plan);
    assert_eq!(r.seen, 0);
    assert!(r.leak.is_some_and(|l| l.open));
    assert!(!drawn(&ed, "platform").contains("down"));
    assert_eq!(drawn(&ed, "block"), "south north west east top");
}

/// A lamp half in a wall does not make the void behind it inside.
#[test]
fn what_is_in_a_wall_is_nobody_outside() {
    let mut l = sealed();
    l.thing("light", [-T + 1.0, 100.0, 256.0], "");
    l.thing("decal", [512.0 + T, 100.0, 256.0], "");
    shape_is(&l, |x, z| within(x, z, [0.0, 0.0], [512.0, 512.0]));
}

/// The picture settles what is all out in the void, the rooms what has the
/// inside over or under it.
#[test]
fn the_picture_and_the_rooms_decide_together() {
    let mut l = sealed();
    // Far out: nothing of the inside is over, under or before it.
    l.block("rock", [900.0, 0.0, 900.0], [1000.0, 100.0, 1000.0], "");
    // Under the room, where the picture has the inside: the cells say.
    l.block("cellar", [200.0, -300.0, 200.0], [300.0, -200.0, 300.0], "");
    let mut ed = l.open();
    let plan = Arc::new(ed.caulk_job().work(&|_| {}));
    let found = &plan.report;
    assert!(found.by_picture >= 6 && found.by_cells >= 6, "{found:?}");
    let r = ed.apply_caulk(&plan);
    assert_eq!((drawn(&ed, "rock"), drawn(&ed, "cellar")), (String::new(), String::new()));
    assert_eq!(r.applied() + r.put_back, found.by_picture + found.by_cells + found.unsure);
}

// -- clip brushes on whole maps, by other means ------------------------------------------

/// A brush a player runs into: its sides, and its bounds.
struct Body {
    sides: Vec<(DVec3, f64)>,
    lo: DVec3,
    hi: DVec3,
}

fn runs_into(ed: &Editor) -> Vec<Body> {
    let all = ed.world.brushes.records.iter();
    let there = all.filter(|r| fio_physics::classify::blocks_player(r, 0) && !fio_physics::classify::is_mover_or_door(r));
    there
        .filter_map(|r| {
            let s = fio_geometry::brush::get_shape(r, &fio_geometry::brush::Solve)?;
            let (lo, hi) = s.bounds();
            let side = |f: &fio_geometry::convex::Face| {
                let n = f.normal.normalize_or_zero();
                (n, n.dot(s.mesh.verts[f.indices[0] as usize]))
            };
            let sides = s.faces().filter(|f| f.indices.len() > 2).map(|f| side(&f)).collect();
            Some(Body { sides, lo, hi })
        })
        .collect()
}

/// Every place a player's body or a small flyer's fits before, tried on a grid
/// of 3 units round each clip brush, must have one no more than 8 units away
/// after. And what lost its collision lies in a clip brush. Returns how many
/// places were tried, and those that are shut.
fn shut_by_clips(before: &Editor, after: &Editor) -> (usize, Vec<DVec3>) {
    let (old, new) = (runs_into(before), runs_into(after));
    let clip = |r: &Map| r.get("name").and_then(Value::as_str).is_some_and(|n| n.starts_with("Clip "));
    let records = &after.world.brushes.records;
    let made = records.len() - before.world.brushes.len();
    assert!(records.iter().rev().take(made).all(clip));
    let clips = &new[new.len() - made..];
    for (a, b) in before.world.brushes.records.iter().zip(records) {
        let lost = |r: &Map| r.get("no_collision").is_some_and(Value::truthy);
        if lost(b) && !lost(a) {
            let s = fio_geometry::brush::get_shape(a, &fio_geometry::brush::Solve).unwrap();
            let held = |c: &Body| s.verts().iter().all(|v| c.sides.iter().all(|(n, d)| n.dot(*v) <= d + 0.1));
            assert!(clips.iter().any(held), "{:?} is in no clip brush", a.get("name"));
        }
    }
    let free = |all: &[&Body], p: DVec3, half: DVec3| {
        !all.iter().any(|b| {
            let hits = (0..3).all(|k| b.lo[k] < p[k] + half[k] && b.hi[k] > p[k] - half[k]);
            hits && b.sides.iter().all(|(n, d)| n.dot(p) - n.abs().dot(half) < *d)
        })
    };
    let mut ways = Vec::new();
    for x in -1..=1 {
        for y in -1..=1 {
            for z in -1..=1 {
                ways.extend([2.0, 4.0, 6.0, 8.0].map(|far| DVec3::new(x as f64, y as f64, z as f64).normalize_or_zero() * far));
            }
        }
    }
    let (mut tried, mut shut) = (0, Vec::new());
    for (i, c) in clips.iter().enumerate() {
        for (half, most) in [(DVec3::new(24.95, 49.95, 24.95), 1.0), (DVec3::splat(15.95), 3.0)] {
            let (lo, hi) = (c.lo - half, c.hi + half);
            let near = |b: &&Body| (0..3).all(|k| b.lo[k] < hi[k] + half[k] + 32.0 && b.hi[k] > lo[k] - half[k] - 32.0);
            let (old, new): (Vec<&Body>, Vec<&Body>) = (old.iter().filter(near).collect(), new.iter().filter(near).collect());
            let off = DVec3::new(0.7, 1.3, 2.1) * (i % 3) as f64 * 0.5;
            let n = (hi - lo) / 3.0 + DVec3::ONE;
            for x in 0..n.x as i32 {
                for y in 0..n.y as i32 {
                    for z in 0..n.z as i32 {
                        let p = lo + off + DVec3::new(x as f64, y as f64, z as f64) * 3.0;
                        if !free(&[c], p, half) && free(&old, p, half) {
                            tried += 1;
                            if !ways.iter().any(|w| free(&new, p + *w * most, half)) {
                                shut.push(p);
                            }
                        }
                    }
                }
            }
        }
    }
    (tried, shut)
}

/// The clip step on the map `MAP`.
#[test]
#[ignore]
fn clip_brushes_shut_no_way_on_a_map() {
    let file = std::env::var("MAP").expect("MAP=file.json");
    let open = || {
        let cx = fio_entities::EntityContext::deterministic();
        Editor::open(&file, fio_editor::default_registry(None), cx).expect("a map")
    };
    let (before, mut after) = (open(), open());
    let r = clips(&mut after);
    let (tried, shut) = shut_by_clips(&before, &after);
    println!("{}\n{r:?}\nplaces tried {tried}, shut {}: {:?}", r.text(), shut.len(), &shut[..shut.len().min(12)]);
    assert!(shut.is_empty());
}

/// Faces that had nodraw before and can be seen get the texture of their brush
/// back; an unseen one, and a brush with nothing drawn on it, stay.
#[test]
fn nodraw_that_can_be_seen_gets_a_texture_back() {
    let mut l = sealed();
    l.block("crate", [100.0, 0.0, 100.0], [160.0, 60.0, 160.0], "");
    l.block("nothing", [300.0, 0.0, 100.0], [360.0, 60.0, 160.0], "");
    let mut ed = l.open();
    let nodraw = |ed: &mut Editor, name: &str, tags: &[&str]| {
        let row = ed.world.brushes.records.iter().position(|r| r.get("name").and_then(Value::as_str) == Some(name));
        let h = ed.world.brushes.handle(row.unwrap());
        ed.edit_brush(h, |r| {
            for t in tags {
                let edit = faces::MaterialEdit::default().texture("tools/nodraw.jpg");
                faces::set_face_material(r, t, &edit);
            }
        });
    };
    ed.begin("by hand");
    nodraw(&mut ed, "crate", &["top", "down"]);
    nodraw(&mut ed, "nothing", &["top", "down", "north", "south", "east", "west"]);
    ed.commit();
    let was = ed.world.brushes.records.clone();
    let r = ed.autocaulk();
    assert_eq!((r.given_back, r.seen), (1, 0), "{}", r.text());
    assert_eq!(drawn(&ed, "crate"), "south north west east top");
    assert_eq!(drawn(&ed, "nothing"), "");
    // Once more: nothing. And one undo.
    let again = ed.autocaulk();
    assert_eq!((again.applied(), again.given_back), (0, 0), "{}", again.text());
    ed.undo();
    assert_eq!(ed.world.brushes.records, was);
    // Or not at all.
    let plan = Arc::new(ed.caulk_job_with(false).work(&|_| {}));
    let r = ed.apply_caulk(&plan);
    assert_eq!((r.given_back, drawn(&ed, "crate").as_str()), (0, "south north west east"));
    assert!(r.bare > 0);
}

fn lamp(name: &str, at: V, intensity: f64, radius: f64, more: &str) -> String {
    format!(
        "{{\"type\": \"light\", \"pos\": {at:?}, \"properties\": {{\"type\": \"light\", \"id\": \"{name}\", \"name\": \"{name}\", \
         \"colour\": [255, 240, 220], \"intensity\": {intensity:?}, \"radius\": {radius:?}, \"state\": \"on\"{more}}}}}"
    )
}

/// A hall under twelve lamps that all reach far beyond what they light.
fn hall_of_lamps() -> Level {
    let mut l = sealed();
    for (i, x) in [60.0, 190.0, 320.0, 450.0].into_iter().enumerate() {
        for (j, z) in [80.0, 256.0, 430.0].into_iter().enumerate() {
            l.things.push(lamp(&format!("L{i}{j}"), [x, 200.0, z], 1.5, 700.0, ""));
        }
    }
    l
}

fn lamp_of(ed: &Editor, name: &str) -> [f64; 2] {
    let t = &ed.world.things;
    let row = (0..t.len()).find(|r| t.props[*r].get("name").and_then(Value::as_str) == Some(name)).unwrap();
    ["intensity", "radius"].map(|k| t.props[row].get(k).and_then(Value::as_f64).unwrap())
}

fn less_overlap(ed: &mut Editor) -> fio_editor::autocaulk::lamps::LampReport {
    let plan = ed.caulk_job().work(&|_| {});
    let lamps = Arc::new(ed.lamp_job().work(&plan));
    ed.apply_lamps(&lamps)
}

#[test]
fn lamps_overlap_less_and_the_light_stays() {
    let mut ed = hall_of_lamps().open();
    let r = less_overlap(&mut ed);
    assert!(r.changed >= 6, "{}", r.text());
    assert!(r.reach.1 < r.reach.0 * 0.92, "{}", r.text());
    assert!(r.differs.0 < 0.02 && r.differs.1 < 0.06, "{}", r.text());
    let all = |ed: &Editor| -> Vec<[f64; 2]> {
        (0..4).flat_map(|i| (0..3).map(move |j| format!("L{i}{j}"))).map(|n| lamp_of(ed, &n)).collect()
    };
    let now = all(&ed);
    assert!(now.iter().all(|l| l[1] <= 700.0), "no lamp reaches further: {now:?}");
    // The light there was at first is what a second time looks for as well.
    assert_eq!(less_overlap(&mut ed).changed, 0);
    assert_eq!(all(&ed), now);
    // One step back, and all is as it was.
    ed.undo();
    assert_eq!(all(&ed), [[1.5, 700.0]; 12]);
}

#[test]
fn lamps_that_something_is_about_stay_as_they_are() {
    let mut l = hall_of_lamps();
    l.things.push(lamp("Shadow", [256.0, 60.0, 256.0], 1.0, 600.0, ", \"casts_shadows\": true"));
    l.things.push(lamp("Off", [256.0, 60.0, 276.0], 1.0, 600.0, ", \"follows_sun\": true"));
    l.things.push(lamp("Wired", [256.0, 60.0, 296.0], 1.0, 600.0, ""));
    l.things.push(
        "{\"type\": \"logic_relay\", \"pos\": [0, 40, 0], \"properties\": {\"type\": \"logic_relay\", \"id\": \"R\", \"name\": \"R\"}, \
         \"io_connections\": [{\"output\": \"OnTrigger\", \"target\": \"Wired\", \"input\": \"TurnOff\"}]}"
            .into(),
    );
    let mut ed = l.open();
    let r = less_overlap(&mut ed);
    assert!(r.changed > 0 && r.left == 3, "{r:?}");
    for name in ["Shadow", "Off", "Wired"] {
        assert_eq!(lamp_of(&ed, name), [1.0, 600.0], "{name}");
    }
}
