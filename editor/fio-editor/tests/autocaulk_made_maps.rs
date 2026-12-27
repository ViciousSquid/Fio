//! Autocaulk on maps of the Procedural Map Generator, over many seeds and
//! settings. Which faces are seen is worked out here in another way
//! ([`Truth`]), with nothing of Autocaulk's own: the maps are made of boxes, so
//! the space between them can be cut at every side of every box. From there:
//! - what no air of the map touches is unseen for certain (`Truth::air`);
//! - where a player gets by walking, jumping and falling from the start
//!   (`Truth::stands`), and which faces looks from there meet
//!   (`Truth::looked_at`).
//!
//! The generator's corridors have no ceiling of their own: over their walls
//! the air goes on to the edge of the map, so no map of it is closed. What
//! only somebody out there would see is counted by itself.

#[path = "../../../app/fio-app/src/procedural.rs"]
#[allow(dead_code)]
mod procedural;

use fio_editor::autocaulk::Report;
use fio_editor::Editor;
use fio_geometry::{faces, py};
use fio_json::Value;
use procedural::{create_map, Params, Rules};

type V = [f64; 3];
/// Each side of a box: its name, axis, and whether it is the high one.
const SIDES: [(&str, usize, bool); 6] = [
    ("south", 2, false),
    ("north", 2, true),
    ("east", 0, true),
    ("west", 0, false),
    ("top", 1, true),
    ("down", 1, false),
];

struct Truth {
    /// Where the space is cut, along each axis.
    cuts: [Vec<f64>; 3],
    n: [usize; 3],
    solid: Vec<bool>,
    /// What can be flown to.
    air: Vec<bool>,
    /// The floors a player gets to: the lowest box of air there, and the
    /// height of the ceiling.
    stands: Vec<([usize; 3], f64)>,
    /// A player can walk out of the map.
    leaves: bool,
}

/// So much higher a player gets by a jump, and so much room it takes.
const JUMP: f64 = 60.0;
const TALL: f64 = 60.0;

impl Truth {
    fn of(boxes: &[(V, V)], start: V) -> Truth {
        let cuts: [Vec<f64>; 3] = [0, 1, 2].map(|k| {
            let mut c: Vec<f64> = boxes.iter().flat_map(|b| [b.0[k], b.1[k]]).collect();
            c.sort_by(f64::total_cmp);
            c.dedup();
            // One more box all round: the void.
            c.insert(0, c[0] - 64.0);
            c.push(c[c.len() - 1] + 64.0);
            c
        });
        let n = [0, 1, 2].map(|k| cuts[k].len() - 1);
        let none = vec![false; n[0] * n[1] * n[2]];
        let mut t = Truth { cuts, n, solid: none.clone(), air: none, stands: Vec::new(), leaves: false };
        let mut solid = t.solid.clone();
        for (lo, hi) in boxes {
            t.each(*lo, *hi, &mut |c| solid[t.at(c)] = true);
        }
        t.solid = solid;
        let first = t.cell(start);
        let mut open = vec![first];
        while let Some(c) = open.pop() {
            let i = t.at(c);
            if t.solid[i] || std::mem::replace(&mut t.air[i], true) {
                continue;
            }
            for k in 0..3 {
                open.extend(t.beside(c, k));
            }
        }
        t.walk(first);
        t
    }

    fn at(&self, c: [usize; 3]) -> usize {
        (c[0] * self.n[1] + c[1]) * self.n[2] + c[2]
    }

    fn cell(&self, p: V) -> [usize; 3] {
        [0, 1, 2].map(|k| self.cuts[k].partition_point(|c| *c <= p[k]).clamp(1, self.n[k]) - 1)
    }

    fn beside(&self, c: [usize; 3], k: usize) -> impl Iterator<Item = [usize; 3]> {
        let (low, high) = (c[k] > 0, c[k] + 1 < self.n[k]);
        let to = move |by: isize| {
            let mut to = c;
            to[k] = to[k].wrapping_add_signed(by);
            to
        };
        [low.then(|| to(-1)), high.then(|| to(1))].into_iter().flatten()
    }

    /// Down from a box of air to the floor, and up to the ceiling.
    fn stand(&self, mut c: [usize; 3]) -> Option<([usize; 3], f64)> {
        let solid = |c: [usize; 3]| self.solid[self.at(c)];
        if solid(c) {
            return None;
        }
        while c[1] > 0 && !solid([c[0], c[1] - 1, c[2]]) {
            c[1] -= 1;
        }
        let mut top = c[1];
        while top < self.n[1] && !solid([c[0], top, c[2]]) {
            top += 1;
        }
        let high = self.cuts[1][top];
        (c[1] > 0 && high - self.cuts[1][c[1]] >= TALL).then_some((c, high))
    }

    fn walk(&mut self, from: [usize; 3]) {
        let mut been = std::collections::HashSet::new();
        let mut todo: Vec<_> = self.stand(from).into_iter().collect();
        while let Some((c, high)) = todo.pop() {
            if !been.insert(c) {
                continue;
            }
            self.stands.push((c, high));
            let edge = |k: usize| c[k] == 0 || c[k] == self.n[k] - 1;
            self.leaves |= edge(0) || edge(2);
            let floor = self.cuts[1][c[1]];
            for k in [0, 2] {
                for to in self.beside(c, k) {
                    // Over anything a jump gets over, if there is room.
                    for y in c[1]..self.n[1] {
                        let to = [to[0], y, to[2]];
                        if self.cuts[1][y] > (floor + JUMP).min(high - TALL) {
                            break;
                        }
                        if let Some(s) = self.stand(to).filter(|s| s.1 >= self.cuts[1][y] + TALL) {
                            todo.push(s);
                        }
                    }
                }
            }
        }
        self.stands.sort_by_key(|s| s.0);
    }

    /// The boxes between two corners.
    fn each(&self, lo: V, hi: V, f: &mut dyn FnMut([usize; 3])) {
        let r = [0, 1, 2].map(|k| {
            let c = &self.cuts[k];
            c.partition_point(|v| *v < lo[k])..c.partition_point(|v| *v < hi[k])
        });
        for x in r[0].clone() {
            for y in r[1].clone() {
                for z in r[2].clone() {
                    f([x, y, z]);
                }
            }
        }
    }

    /// Whether any of this side of a box is towards the air.
    fn in_the_air(&self, (lo, hi): (V, V), k: usize, high: bool) -> bool {
        let (mut a, mut b) = (lo, hi);
        let c = &self.cuts[k];
        match high {
            true => (a[k], b[k]) = (hi[k], c[c.partition_point(|v| *v <= hi[k])]),
            false => (a[k], b[k]) = (c[c.partition_point(|v| *v < lo[k]) - 1], lo[k]),
        }
        let mut any = false;
        self.each(a, b, &mut |c| any |= self.air[self.at(c)]);
        any
    }

    /// Nothing is between two places.
    fn clear(&self, a: V, b: V) -> bool {
        let mut c = self.cell(a);
        let end = self.cell(b);
        let way = [0, 1, 2].map(|k| b[k] - a[k]);
        loop {
            if self.solid[self.at(c)] {
                return false;
            }
            if c == end {
                return true;
            }
            // Out of this box by the side that comes first.
            let when = |k: usize| match way[k] {
                w if w > 0.0 => (self.cuts[k][c[k] + 1] - a[k]) / w,
                w if w < 0.0 => (self.cuts[k][c[k]] - a[k]) / w,
                _ => f64::INFINITY,
            };
            let k = (0..3).min_by(|i, j| when(*i).total_cmp(&when(*j))).unwrap();
            if when(k) > 1.0 || (way[k] < 0.0 && c[k] == 0) {
                return true;
            }
            c[k] = if way[k] > 0.0 { c[k] + 1 } else { c[k] - 1 };
            if c[k] == self.n[k] {
                return true;
            }
        }
    }

    /// How many pixels of a picture 3840 wide, 90 degrees across, that side of
    /// a box fills at the most, from `eye` and places round about it.
    fn pixels(&self, (lo, hi): (V, V), k: usize, high: bool, eye: V, dice: &mut Dice) -> f64 {
        const LOOKS: usize = 20_000;
        let plane = if high { hi[k] + 0.01 } else { lo[k] - 0.01 };
        let area: f64 = (0..3).filter(|a| *a != k).map(|a| hi[a] - lo[a]).product();
        let mut most = 0.0f64;
        for n in 0..100 {
            let r = if n == 0 { 0.0 } else { 32.0 };
            let e = eye.map(|v| v + r * (2.0 * dice.next() - 1.0));
            if !self.clear(eye, e) {
                continue;
            }
            let mut all = 0.0;
            for _ in 0..LOOKS {
                let mut to = [0, 1, 2].map(|a| lo[a] + (hi[a] - lo[a]) * dice.next());
                to[k] = plane;
                let far = (0..3).map(|a| (to[a] - e[a]).powi(2)).sum::<f64>().sqrt();
                let toward = (e[k] - plane) * if high { 1.0 } else { -1.0 } / far;
                if toward > 0.0 && self.clear(e, to) {
                    all += toward / (far * far);
                }
            }
            most = most.max(all / LOOKS as f64 * area);
        }
        most / (2.0f64 / 3840.0).powi(2)
    }

    /// Whether one of `looks` looks, from anywhere a player can be to
    /// anywhere on this side of a box, meets it; from where. Not where
    /// another side is `drawn_over` it, in the same plane: that one is seen.
    fn looked_at(&self, (lo, hi): (V, V), k: usize, high: bool, looks: usize, dice: &mut Dice, drawn_over: &dyn Fn(V) -> bool) -> Option<V> {
        let plane = if high { hi[k] } else { lo[k] };
        let out = if high { 0.01 } else { -0.01 };
        for _ in 0..looks {
            let (c, top) = self.stands[(dice.next() * self.stands.len() as f64) as usize];
            let mut eye = [0, 1, 2].map(|k| {
                let (a, b) = (self.cuts[k][c[k]], self.cuts[k][c[k] + 1]);
                a + (b - a) * (0.02 + 0.96 * dice.next())
            });
            let floor = self.cuts[1][c[1]];
            eye[1] = floor + 10.0 + dice.next() * ((top - floor).min(84.0 + JUMP) - 14.0);
            // One in four leans over the edge of the floor: a body half on it
            // stays up. Nothing may be before its feet or its eyes.
            if dice.next() < 0.25 {
                let to = [eye[0] + 48.0 * dice.next() - 24.0, eye[1], eye[2] + 48.0 * dice.next() - 24.0];
                let low = |p: V| [p[0], floor + 1.0, p[2]];
                if !self.clear(eye, to) || !self.clear(low(eye), low(to)) || !self.clear(low(to), to) {
                    continue;
                }
                eye = to;
            }
            if (eye[k] - plane) * out <= 0.0 {
                continue;
            }
            // Half of the looks go near a border of the side: what little is
            // seen of one through a slit is mostly there.
            let slim = dice.next() < 0.5;
            let mut to = [0, 1, 2].map(|k| {
                let (at, end) = (dice.next(), dice.next());
                let at = match slim && end < 0.7 {
                    true if end < 0.35 => at.powi(4),
                    true => 1.0 - at.powi(4),
                    false => at,
                };
                lo[k] + (hi[k] - lo[k]) * (0.001 + 0.998 * at)
            });
            to[k] = plane + out;
            if self.clear(eye, to) && !drawn_over(to) {
                return Some(eye);
            }
        }
        None
    }
}

/// A picture from `eye`, drawn as Play does it, the simplest way there is: for
/// each pixel how far it is to the nearest face that is drawn and looks at the
/// eye. All round, `n` pixels.
fn picture(boxes: &[(V, V)], drawn: &[(String, bool)], eye: V, n: usize) -> Vec<f64> {
    let golden = std::f64::consts::PI * (3.0 - 5f64.sqrt());
    let pixel = |i: usize| {
        let y = 1.0 - (2 * i + 1) as f64 / n as f64;
        let (r, a) = ((1.0 - y * y).sqrt(), golden * i as f64 + 0.1234);
        let dir = [r * a.cos(), y, r * a.sin()];
        let mut near = f64::INFINITY;
        for (b, (lo, hi)) in boxes.iter().enumerate() {
            let (mut from, mut to, mut side) = (0.0, f64::INFINITY, None);
            for (s, (_, k, high)) in SIDES.iter().enumerate() {
                let t = (if *high { hi[*k] } else { lo[*k] } - eye[*k]) / dir[*k];
                match (dir[*k] < 0.0) == *high {
                    true if t >= from => (from, side) = (t, Some(s)),
                    true => {}
                    false => to = to.min(t),
                }
            }
            if let Some(s) = side.filter(|_| from <= to && from < near) {
                near = if drawn[b * 6 + s].1 { from } else { near };
            }
        }
        near
    };
    (0..n).map(pixel).collect()
}

/// Numbers between 0 and 1, the same ones every time.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }
}

fn open(map: &Value) -> Editor {
    Editor::load_doc(
        map,
        fio_editor::default_registry(None),
        fio_entities::EntityContext::deterministic(),
        || "2026-01-01T00:00:00".into(),
    )
    .unwrap()
}

/// Settings that are different for every seed: all sizes, few and many rooms,
/// with and without raised floors.
fn settings(seed: i64) -> Params {
    Params {
        room_count: 8 + seed * 7 % 17,
        min_room: [192, 256, 320][seed as usize % 3],
        max_room: [256, 384, 512][seed as usize / 3 % 3],
        world_width: procedural::WORLD_SIZES[seed as usize % 3],
        world_height: procedural::WORLD_SIZES[seed as usize / 2 % 3],
        enable_floors: seed % 4 != 0,
        floor_room_count: 1 + seed % 7,
        floor_height: 16 + seed * 37 % 300,
        ..Params::default()
    }
}

/// The map of a seed. The generator gives outer faces nodraw itself: here
/// every face has a texture, so all of them are to be found.
fn made(seed: i64) -> Value {
    let map = create_map(&settings(seed), seed, Rules::Fixed, |_| true);
    let text = fio_json::dumps_compact(&map).replace("tools/nodraw.jpg", "wall.jpg");
    fio_json::parse_bytes(text.as_bytes()).unwrap()
}

/// Every face of the map, "brush side", and whether it is still drawn.
fn drawn(ed: &Editor) -> Vec<(String, bool)> {
    let one = |r: &fio_json::Map| {
        let id = r.get("id").map(py::py_str).unwrap_or_default();
        SIDES.map(|(tag, ..)| {
            let bare = faces::is_nodraw_texture(&faces::box_material(r, tag).texture);
            (format!("{id} {tag}"), !bare)
        })
    };
    ed.world.brushes.records.iter().flat_map(one).collect()
}

#[derive(Default, Debug)]
struct Score {
    maps: usize,
    /// Maps a player can walk out of.
    left_on_foot: usize,
    faces: usize,
    hidden: usize,
    /// No air touches them: they are to go.
    buried: usize,
    /// In the air, but no look of a player meets them; how many were hidden.
    outside: usize,
    outside_hidden: usize,
    /// A look met them, but they lost their texture.
    wrongly_hidden: Vec<String>,
    /// Buried, but they kept it.
    wrongly_left: Vec<String>,
    /// Time of all, and of the slowest.
    time: f64,
    slowest: f64,
    /// Pixels of pictures of the map before and after, and how many of them
    /// are not the same.
    pixels: usize,
    changed: usize,
}

/// So many looks are for a face that is in the air, and so many for one that
/// is and lost its texture.
const LOOKS: usize = 2_000;
const CLOSER: usize = 60_000;
/// So many pictures a map, and so many pixels each.
const VIEWS: usize = 60;
const PIXELS: usize = 6_000;

fn measure(seed: i64, score: &mut Score) -> Report {
    let map = made(seed);
    let mut ed = open(&map);
    let records = &ed.world.brushes.records;
    let boxes: Vec<(V, V)> = (records.iter())
        .map(|r| {
            assert!(r.get("geometry").is_none(), "{seed}: not a box");
            let (p, s) = (py::pos_of(r), py::size_of(r));
            ((p - s * 0.5).to_array(), (p + s * 0.5).to_array())
        })
        .collect();
    let things = map.get("things").and_then(Value::as_array).unwrap();
    let start = things.iter().find(|t| t.get("type").and_then(Value::as_str) == Some("playerstart"));
    let start = py::pos_of(start.and_then(Value::as_object).unwrap());
    let truth = Truth::of(&boxes, start.to_array());
    assert!(truth.stands.len() > 20, "seed {seed}: the player gets nowhere");
    let at = std::time::Instant::now();
    let report = ed.autocaulk();
    let time = at.elapsed().as_secs_f64();
    score.time += time;
    score.slowest = score.slowest.max(time);
    score.maps += 1;
    score.left_on_foot += truth.leaves as usize;
    let drawn = drawn(&ed);
    // The same views, before and after.
    let all: Vec<(String, bool)> = drawn.iter().map(|d| (d.0.clone(), true)).collect();
    let mut dice = Dice(seed as u64);
    let eyes: Vec<V> = (0..VIEWS)
        .map(|_| {
            let (c, top) = truth.stands[(dice.next() * truth.stands.len() as f64) as usize];
            let mid = |k: usize| (truth.cuts[k][c[k]] + truth.cuts[k][c[k] + 1]) * 0.5;
            let floor = truth.cuts[1][c[1]];
            [mid(0), floor + (top - floor).min(84.0 + JUMP * dice.next()) - 6.0, mid(2)]
        })
        .collect();
    let changed = fio_par::map(&eyes, 1, |e| {
        let (a, b) = (picture(&boxes, &all, *e, PIXELS), picture(&boxes, &drawn, *e, PIXELS));
        a.iter().zip(&b).filter(|(a, b)| a != b).count()
    });
    score.pixels += VIEWS * PIXELS;
    score.changed += changed.iter().sum::<usize>();
    // 0: buried, 1: in the air but nobody sees it, 2: seen.
    let kinds = fio_par::map_range(drawn.len(), 64, |i| {
        let (_, k, high) = SIDES[i % 6];
        let b = boxes[i / 6];
        if !truth.in_the_air(b, k, high) {
            return (0, None);
        }
        let looks = if drawn[i].1 { LOOKS } else { CLOSER };
        let plane = |b: &(V, V)| if high { b.1[k] } else { b.0[k] };
        let same: Vec<&(V, V)> = (boxes.iter().enumerate())
            .filter(|(j, o)| *j != i / 6 && plane(o) == plane(&b) && drawn[j * 6 + i % 6].1)
            .map(|(_, o)| o)
            .collect();
        let over = |p: V| same.iter().any(|o| (0..3).all(|a| a == k || (o.0[a] <= p[a] && p[a] <= o.1[a])));
        let dice = &mut Dice(seed as u64 * 1_000_003 + i as u64);
        let from = truth.looked_at(b, k, high, looks, dice, &over);
        (1 + from.is_some() as usize, from)
    });
    for (i, ((name, drawn), (kind, from))) in drawn.into_iter().zip(kinds).enumerate() {
        score.faces += 1;
        score.hidden += !drawn as usize;
        score.buried += (kind == 0) as usize;
        score.outside += (kind == 1) as usize;
        score.outside_hidden += (kind == 1 && !drawn) as usize;
        let what = || format!("seed {seed}: {name} {:?} from {from:?}", boxes[i / 6]);
        match (kind, drawn) {
            (2, false) => {
                let (_, k, high) = SIDES[i % 6];
                let px = truth.pixels(boxes[i / 6], k, high, from.unwrap(), &mut Dice(i as u64));
                println!("  {} fills {px:.3} pixels at the most", what());
                score.wrongly_hidden.push(what())
            }
            (0, true) => score.wrongly_left.push(what()),
            _ => {}
        }
    }
    report
}

fn many(seeds: impl Iterator<Item = i64>) {
    let mut s = Score::default();
    for seed in seeds {
        let was = (s.wrongly_hidden.len(), s.wrongly_left.len());
        let r = measure(seed, &mut s);
        assert_eq!(r.seen, 0, "seed {seed}: {}", r.text());
        if was != (s.wrongly_hidden.len(), s.wrongly_left.len()) || s.maps % 25 == 0 {
            let (a, b) = (s.wrongly_hidden.len() - was.0, s.wrongly_left.len() - was.1);
            println!("seed {seed}: wrongly hidden {a}, wrongly left {b}; {} maps so far", s.maps);
        }
    }
    let share = |n: usize, of: usize| n as f64 * 100.0 / of.max(1) as f64;
    let right = 100.0 - share(s.wrongly_left.len(), s.buried);
    println!(
        "{} maps ({} to be left on foot), {} faces, {} hidden, {:.1} s a map, slowest {:.1} s\n\
         wrongly hidden: {}\n\
         buried: {}, wrongly left {} ({right:.3}% found)\n\
         in the air but unseen: {}, hidden {} ({:.1}%)\n\
         pictures before and after: {} pixels, {} changed",
        s.maps, s.left_on_foot, s.faces, s.hidden, s.time / s.maps as f64, s.slowest,
        s.wrongly_hidden.len(),
        s.buried, s.wrongly_left.len(),
        s.outside, s.outside_hidden, share(s.outside_hidden, s.outside),
        s.pixels, s.changed,
    );
    for (what, list) in [("wrongly hidden", &s.wrongly_hidden), ("wrongly left", &s.wrongly_left)] {
        list.iter().take(12).for_each(|w| println!("  {what}: {w}"));
    }
    assert!(s.wrongly_hidden.is_empty(), "{:?}", &s.wrongly_hidden[..s.wrongly_hidden.len().min(5)]);
    assert_eq!(s.changed, 0, "pixels are not the same");
    assert!(right > 99.0, "{right}% of the buried faces found");
}

#[test]
#[cfg_attr(debug_assertions, ignore = "takes an hour in a debug build: CI runs it in release")]
fn twenty_made_maps() {
    // (And two that were hard: a way out over a roof, and a slit that shows a
    // strip of a wall.)
    many((0..20).chain([5073, 7256]));
}

/// `cargo test --release -p fio-editor --test autocaulk_made_maps -- --ignored --nocapture`
#[test]
#[ignore = "takes minutes"]
fn five_hundred_made_maps() {
    let env = |n: &str, or: i64| std::env::var(n).ok().and_then(|v| v.parse().ok()).unwrap_or(or);
    let from = env("FROM", 1000);
    many(from..from + env("MANY", 500));
}

/// The same map moved, and with its brushes in another order: the same faces.
/// Turned or mirrored: the same but for one in twenty.
#[test]
#[cfg_attr(debug_assertions, ignore = "takes an hour in a debug build: CI runs it in release")]
fn the_same_map_lying_another_way_gives_the_same_faces() {
    // How it lies: where x and z come from, their signs, and how far moved.
    let ways: [(bool, V, V); 6] = [
        (false, [1.0; 3], [0.0; 3]),
        (false, [1.0; 3], [1000.0, -512.0, 77.0]),
        (true, [1.0, 1.0, -1.0], [0.0; 3]),
        (false, [-1.0, 1.0, -1.0], [0.0; 3]),
        (false, [-1.0, 1.0, 1.0], [0.0; 3]),
        (true, [1.0; 3], [-3000.0, 64.0, 5000.0]),
    ];
    for seed in [3, 7, 13] {
        let base = made(seed);
        let faces_of = |ed: &Editor, (turn, sign, _): (bool, V, V)| {
            // Each side by the name it had before.
            let mut list: Vec<(String, bool)> = drawn(ed);
            for (i, (name, _)) in list.iter_mut().enumerate() {
                let (_, k, high) = SIDES[i % 6];
                let from = if turn { [2, 1, 0][k] } else { k };
                let was = high == (sign[k] > 0.0);
                let tag = SIDES.iter().find(|s| s.1 == from && s.2 == was).unwrap().0;
                *name = format!("{} {tag}", name.rsplit_once(' ').unwrap().0);
            }
            list.sort();
            list
        };
        let same = (false, [1.0; 3], [0.0; 3]);
        let mut ed = open(&base);
        ed.autocaulk();
        let want = faces_of(&ed, same);
        for (w, way) in ways.into_iter().enumerate() {
            let (turn, sign, by) = way;
            let mut map = base.clone();
            let Value::Object(doc) = &mut map else { panic!() };
            for key in ["brushes", "things"] {
                let Some(Value::Array(list)) = doc.get_mut(key) else { panic!() };
                for v in list.iter_mut() {
                    let Value::Object(rec) = v else { panic!() };
                    let set = |f: &dyn Fn(usize) -> f64| Value::Array([0, 1, 2].map(|k| Value::from(f(k))).to_vec());
                    let from = |k: usize| if turn { [2, 1, 0][k] } else { k };
                    let p = py::pos_of(rec).to_array();
                    rec.insert("pos", set(&|k| p[from(k)] * sign[k] + by[k]));
                    if key == "brushes" {
                        let s = py::size_of(rec).to_array();
                        rec.insert("size", set(&|k| s[from(k)]));
                    }
                }
                // Another order, too.
                list.reverse();
                let half = list.len() / 3;
                list.rotate_left(half);
            }
            let mut ed = open(&map);
            ed.autocaulk();
            let got = faces_of(&ed, way);
            let off: Vec<_> = want.iter().zip(&got).filter(|(a, b)| a != b).take(5).collect();
            // Turned and mirrored it is looked at from other places: a face out
            // in the void may come out differently, the more careful way.
            let many = want.iter().zip(&got).filter(|(a, b)| a != b).count();
            println!("seed {seed}, way {w}: {many} of {} faces differ", want.len());
            let same = !turn && sign == [1.0; 3];
            assert!(many == 0 || (!same && many * 20 <= want.len()), "seed {seed}, way {w}: {off:?}");
        }
    }
}

/// A second run finds nothing more, undo gives the same file again, and any
/// number of cores comes to the same.
#[test]
#[cfg_attr(debug_assertions, ignore = "takes an hour in a debug build: CI runs it in release")]
fn it_can_be_run_again_undone_and_on_any_number_of_cores() {
    for seed in [2, 5, 11] {
        let map = made(seed);
        let mut ed = open(&map);
        let text = |ed: &Editor| fio_json::dumps_compact(&ed.level_data());
        let before = text(&ed);
        let first = ed.autocaulk();
        assert!(first.applied() > 50, "{}", first.text());
        let after = text(&ed);
        let second = ed.autocaulk();
        assert_eq!((second.applied(), second.seen), (0, 0), "{}", second.text());
        assert_eq!(text(&ed), after);
        assert_eq!(ed.history.undo_len(), 1);
        ed.undo();
        assert_eq!(text(&ed), before, "seed {seed}");
        for cores in [1, 2, 7] {
            let mut ed = open(&map);
            let r = fio_par::with_threads(cores, || ed.autocaulk());
            assert_eq!(r, first, "seed {seed}, {cores} cores");
            assert_eq!(text(&ed), after);
        }
    }
}

/// Writes the maps of the seeds `FROM`.. into the folder `TO`, to look at.
#[test]
#[ignore = "writes files"]
fn write_made_maps() {
    let env = |n: &str| std::env::var(n).unwrap();
    let from: i64 = env("FROM").parse().unwrap();
    for seed in from..from + env("MANY").parse::<i64>().unwrap() {
        let to = format!("{}/made_{seed}.json", env("TO"));
        std::fs::write(to, fio_json::dumps_compact(&made(seed))).unwrap();
    }
}
