//! Placing a Deathmatch Bot Navigation Node joins it, once, to the nodes
//! near it that a bot can walk or ride to (`plugins/deathmatch/authoring.py`
//! `connect_neighbours`, over `moving_navigation.py`'s authored geometry:
//! brushes, no terrain).

use crate::pynum::float;
use fio_geometry::brush::Solve;
use fio_geometry::placement::world_box;
use fio_json::{Map, Value};
use fio_math::det;
use fio_world::{ObjectRef, World};

/// Half the bot's box, and the step it climbs.
const HULL: [f64; 3] = [25.0, 50.0, 25.0];
const STEP: f64 = 18.0;
/// Neighbours a new node is joined to at most.
const MOST: usize = 6;

type P = [f64; 3];

#[derive(Clone, Copy)]
struct Block {
    row: usize,
    at: P,
    size: P,
    mover: bool,
    door: bool,
}

fn three(v: &Value) -> Option<P> {
    match v {
        Value::Array(a) if a.len() >= 3 => Some([number(Some(&a[0]))?, number(Some(&a[1]))?, number(Some(&a[2]))?]),
        _ => None,
    }
}

/// How far apart on the ground.
fn flat(a: P, b: P) -> f64 {
    (det::powi(a[0] - b[0], 2) + det::powi(a[2] - b[2], 2)).sqrt()
}

fn on(b: &Map, k: &str) -> bool {
    b.get(k).is_some_and(Value::truthy)
}

/// A number, or a text that is one (`float(value)`).
fn number(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Str(s) => s.trim().parse().ok(),
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        v => float(v),
    }
}

/// `_blocks_player`, of an authored brush.
fn blocks_player(b: &Map) -> bool {
    use fio_geometry::kinds::{passes_mask, PASS_PLAYER};
    !on(b, "disabled") && passes_mask(b) & PASS_PLAYER == 0 && fio_physics::classify::is_solid_world_brush(b)
}

/// `NavigationWorld.clear`: a standing body slides from `a` to `b` freely.
fn clear(a: P, b: P, blocks: &[Block]) -> bool {
    !blocks.iter().any(|block| {
        let (mut lo, mut hi) = (0.0f64, 1.0f64);
        (0..3).all(|k| {
            let half = block.size[k] / 2.0 + HULL[k] - if k == 1 { 1.0 } else { 0.0 };
            let (centre, origin) = (block.at[k], a[k] + if k == 1 { HULL[1] } else { 0.0 });
            let d = b[k] - a[k];
            if d.abs() < 1e-9 {
                return origin >= centre - half && origin <= centre + half;
            }
            let (p, q) = ((centre - half - origin) / d, (centre + half - origin) / d);
            (lo, hi) = (lo.max(p.min(q)), hi.min(p.max(q)));
            lo <= hi
        })
    })
}

/// `surfaces`: the floors under (x, z) a body can stand on, low to high;
/// `footprint`: under any part of the body.
fn surfaces(at: P, blocks: &[Block], footprint: bool) -> Vec<P> {
    let margin = if footprint { HULL } else { [0.0; 3] };
    let over = |b: &&Block| [0, 2].iter().all(|&k| (at[k] - b.at[k]).abs() < b.size[k] / 2.0 + margin[k] + 1e-6);
    let mut tops: Vec<f64> = blocks.iter().filter(over).map(|b| b.at[1] + b.size[1] / 2.0).collect();
    tops.sort_by(f64::total_cmp);
    tops.dedup();
    tops.into_iter().map(|y| [at[0], y, at[2]]).filter(|p| clear(*p, *p, blocks)).collect()
}

/// The surface nearest `y` in height, within a step of it.
fn step_to(at: P, y: f64, blocks: &[Block]) -> Option<P> {
    let near = surfaces(at, blocks, true).into_iter().filter(|p| (p[1] - y).abs() <= STEP + 0.01);
    near.min_by(|a, b| (a[1] - y).abs().total_cmp(&(b[1] - y).abs()))
}

/// `walkable`: ground all the way, no step too high, no wall.
fn walkable(a: P, b: P, blocks: &[Block]) -> bool {
    let steps = (flat(a, b) / 8.0).ceil().max(1.0);
    if steps > 4096.0 {
        return false;
    }
    let Some(mut previous) = step_to(a, a[1], blocks) else { return false };
    for i in 1..=steps as usize {
        let t = i as f64 / steps;
        let sample = [a[0] + (b[0] - a[0]) * t, previous[1], a[2] + (b[2] - a[2]) * t];
        let Some(point) = step_to(sample, previous[1], blocks) else { return false };
        let y = previous[1].max(point[1]);
        if !clear([previous[0], y, previous[2]], [point[0], y, point[2]], blocks) {
            return false;
        }
        previous = point;
    }
    (previous[1] - b[1]).abs() <= STEP + 0.01
}

/// `stops(authored=True)`: where a mover will have been, in order.
fn stops(w: &World, block: &Block) -> Vec<P> {
    let b = &w.brushes.records[block.row];
    if on(b, "hidden") || on(b, "disabled") || number(b.get("speed")).unwrap_or(64.0) <= 0.0 {
        return Vec::new();
    }
    let node_named = |name: &str| {
        (0..w.things.len()).find(|&r| fio_world::store::type_token(&w.things.kind[r]) == "pathnode" && &*w.things.names[r] == name)
    };
    if let Some(path) = b.get("path_target").and_then(Value::as_str).filter(|p| !p.is_empty()) {
        let (mut points, mut seen) = (vec![block.at], Vec::new());
        let mut name = path.to_string();
        while !name.is_empty() && points.len() < 33 {
            let Some(r) = node_named(&name) else { break };
            let p = w.things.pos[r];
            points.push([p.x, p.y, p.z]);
            if seen.contains(&name) {
                break;
            }
            let next = w.things.props[r].get("next_node").and_then(Value::as_str).unwrap_or("").trim().to_string();
            seen.push(std::mem::replace(&mut name, next));
        }
        return points;
    }
    if on(b, "move_once") {
        return Vec::new();
    }
    let raw = b.get("direction").and_then(three).unwrap_or([0.0, 1.0, 0.0]);
    let long = (raw[0] * raw[0] + raw[1] * raw[1] + raw[2] * raw[2]).sqrt();
    let reach = number(b.get("distance")).unwrap_or(128.0).max(0.0);
    if long < 1e-9 || reach < 1.0 {
        return Vec::new();
    }
    let end = std::array::from_fn(|k| block.at[k] + raw[k] * reach / long);
    vec![block.at, end, block.at]
}

/// `transfer(authored=True) is not None`: some mover carries a bot from `a`
/// to `b`.
fn ridden(w: &World, a: P, b: P, all: &[Block]) -> bool {
    let rest = |omit: usize| all.iter().filter(move |b| b.row != omit && !b.door).copied();
    (0..w.brushes.len()).filter(|&r| on(&w.brushes.records[r], "is_mover")).any(|r| {
        let Some(m) = block(w, r) else { return false };
        if m.size[0] < HULL[0] * 2.0 + 4.0 || m.size[2] < HULL[2] * 2.0 + 4.0 {
            return false;
        }
        let half = m.size[1] / 2.0;
        let solid = !m.door && blocks_player(&w.brushes.records[r]);
        let with = |at: P| -> Vec<Block> { rest(r).chain(solid.then_some(Block { at, ..m })).collect() };
        let corridor: Vec<Block> = rest(r).collect();
        let stops = stops(w, &m);
        (0..stops.len().saturating_sub(1)).any(|i| {
            let from = stops[i];
            if (a[1] - from[1] - half).abs() > STEP + 2.0 || flat(a, from) > 1024.0 {
                return false;
            }
            let side = |k: usize| {
                let room = m.size[k] / 2.0 - HULL[k] - 3.0;
                (a[k] - from[k]).min(room).max(-room)
            };
            let offset = [side(0), half, side(2)];
            let ride = |p: P| -> P { std::array::from_fn(|k| p[k] + offset[k]) };
            (i + 1..stops.len()).any(|j| {
                let to = stops[j];
                let far = (0..3).map(|k| det::powi(from[k] - to[k], 2)).sum::<f64>().sqrt();
                far >= 1.0
                    && (b[1] - to[1] - half).abs() <= STEP + 2.0
                    && flat(b, to) <= 1024.0
                    && walkable(a, ride(from), &with(from))
                    && walkable(ride(to), b, &with(to))
                    && stops[i..=j].windows(2).all(|l| clear(ride(l[0]), ride(l[1]), &corridor))
            })
        })
    })
}

fn block(w: &World, row: usize) -> Option<Block> {
    let b = &w.brushes.records[row];
    let (mover, door) = (on(b, "is_mover"), on(b, "is_door"));
    let mut at = three(b.get("pos")?)?;
    if mover || door {
        let c = world_box(b, &Solve, None);
        at = [c[0], c[1], c[2]];
    }
    Some(Block { row, at, size: three(b.get("size")?)?, mover, door })
}

/// The `links` a node just placed in row `node` is to have: `None` when it
/// joins no others by itself.
pub fn links_of_new_node(w: &World, node: usize) -> Option<String> {
    let p = &w.things.props[node];
    if p.get("auto_link").is_some_and(|v| !v.truthy()) {
        return None;
    }
    let reach = p.get("link_range").map_or(Some(512.0), |v| number(Some(v))).filter(|r| r.is_finite()).unwrap_or(512.0);
    let place = |r: usize| -> P {
        let p = w.things.pos[r];
        [p.x, p.y, p.z]
    };
    let here = place(node);
    let mut near: Vec<(f64, &str, usize)> = (0..w.things.len())
        .filter(|&r| r != node && fio_world::store::type_token(&w.things.kind[r]) == "deathmatchnode")
        .map(|r| (flat(place(r), here), &*w.things.names[r], r))
        .filter(|n| n.0 <= reach)
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(b.1)));
    let mut linked: Vec<String> = match p.get("links") {
        Some(Value::Str(s)) => s.replace(',', " ").split_whitespace().map(str::to_string).collect(),
        _ => Vec::new(),
    };
    let all: Vec<Block> = if near.is_empty() {
        Vec::new()
    } else {
        (0..w.brushes.len()).filter(|&r| blocks_player(&w.brushes.records[r])).filter_map(|r| block(w, r)).collect()
    };
    let still: Vec<Block> = all.iter().filter(|b| !b.mover && !b.door).copied().collect();
    // A node may be sketched before its floor is made: on the ground, then.
    let floors = |at: P| {
        let s = surfaces(at, &still, false);
        if s.is_empty() {
            vec![[at[0], 0.0, at[2]]]
        } else {
            s
        }
    };
    let source = floors(here);
    let mut added = 0;
    for (_, name, r) in near {
        let target = floors(place(r));
        let pairs = || source.iter().flat_map(|a| target.iter().map(move |b| (*a, *b)));
        let possible = pairs().any(|(a, b)| walkable(a, b, &still))
            || (still.is_empty() && clear(source[0], target[0], &still))
            || pairs().any(|(a, b)| ridden(w, a, b, &all));
        if possible && !linked.iter().any(|l| l == name) {
            linked.push(name.to_string());
            added += 1;
            if added == MOST {
                break;
            }
        }
    }
    Some(linked.join(","))
}

/// The entity of a type a map has one of at most, when `ty` is such a type
/// and the map has it (`singleton_instance`).
pub fn singleton(w: &World, ty: &str) -> Option<ObjectRef> {
    let kinds: &[&str] = match fio_world::store::type_token(ty).as_str() {
        "bigworld" | "bigworldsettings" => &["bigworld", "bigworldsettings"],
        "deathmatchsettings" => &["deathmatchsettings"],
        _ => return None,
    };
    let row = w.things.kind.iter().position(|k| kinds.contains(&fio_world::store::type_token(k).as_str()))?;
    Some(ObjectRef::Thing(w.things.handle(row)))
}
