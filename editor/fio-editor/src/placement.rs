//! `editor/placement.py`: where a new object goes. Qt-free in Python too.

use crate::pynum::float;
use fio_geometry::brush::Solve;
use fio_geometry::placement::{ray_box_entry, world_box, CentreHalf};
use fio_json::{Map, Value};
use fio_math::det;
use fio_math::DVec3;

pub const PLACE_AHEAD: f64 = 160.0;
pub const WALL_MARGIN: f64 = 24.0;
pub const POINT_HALF: f64 = 8.0;
pub const MAX_PUSH: f64 = 4096.0;

/// `_solid_boxes(brushes)`.
pub fn solid_boxes(brushes: &[Map]) -> Vec<CentreHalf> {
    brushes
        .iter()
        .filter(|b| fio_physics::classify::is_solid_world_brush(b))
        .map(|b| world_box(b, &Solve, None))
        .collect()
}

/// `floor_below(x, z, top_y, brushes)` (no terrain).
pub fn floor_below(x: f64, z: f64, top_y: f64, boxes: &[CentreHalf]) -> Option<f64> {
    let mut best: Option<f64> = None;
    for b in boxes {
        if (x - b[0]).abs() <= b[3] && (z - b[2]).abs() <= b[5] {
            let top = b[1] + b[4];
            if top <= top_y && best.is_none_or(|v| top > v) {
                best = Some(top);
            }
        }
    }
    best
}

/// `standing_feet(x, z, feet_y, height, brushes)` (no terrain).
pub fn standing_feet(x: f64, z: f64, feet_y: f64, height: f64, brushes: &[Map]) -> f64 {
    let mut feet = feet_y;
    let column: Vec<(f64, f64)> = solid_boxes(brushes)
        .iter()
        .filter(|b| (x - b[0]).abs() <= b[3] && (z - b[2]).abs() <= b[5])
        .map(|b| (b[1] - b[4], b[1] + b[4]))
        .collect();
    let eps = 1e-6;
    for _ in 0..column.len() + 1 {
        let mut raised = feet;
        for &(bottom, top) in &column {
            if bottom < feet + height - eps && top > feet + eps {
                raised = raised.max(top);
            }
        }
        if raised == feet {
            break;
        }
        feet = raised;
    }
    feet
}

/// `placement_ahead(camera_pos, yaw_degrees, brushes, grid=grid)` (no terrain).
pub fn placement_ahead(camera: [f64; 3], yaw_degrees: f64, brushes: &[Map], grid: f64) -> [f64; 3] {
    let [ox, oy, oz] = camera;
    let yaw = yaw_degrees.to_radians();
    let (dx, dz) = (det::cos(yaw), det::sin(yaw));
    let mut reach = PLACE_AHEAD;
    let boxes = solid_boxes(brushes);
    for b in &boxes {
        if let Some(t) = ray_box_entry(b, DVec3::new(ox, oy, oz), DVec3::new(dx, 0.0, dz), 1e-6) {
            if t < reach + WALL_MARGIN {
                reach = (t - WALL_MARGIN).max(0.0);
            }
        }
    }
    let (mut x, mut z) = (ox + dx * reach, oz + dz * reach);
    if grid > 0.0 {
        x = (x / grid).round_ties_even() * grid;
        z = (z / grid).round_ties_even() * grid;
    }
    let y = floor_below(x, z, oy, &boxes).unwrap_or(oy);
    [x, y, z]
}

/// Rust only (the Asset Browser's Audio `+`): a point thing of half size
/// `half` placed `reach` ahead of `eye` along `dir` (any length), stopped
/// short of the first solid brush the ray meets (by `half` and a little),
/// then nudged out of any brush it still overlaps ([`clear_of_solid`]).
pub fn placement_along_view(
    eye: [f64; 3],
    dir: [f64; 3],
    reach: f64,
    half: [f64; 3],
    brushes: &[Map],
) -> [f64; 3] {
    let d = DVec3::from(dir);
    let len = d.length();
    let d = if len > 1e-9 {
        d / len
    } else {
        DVec3::new(1.0, 0.0, 0.0)
    };
    let o = DVec3::from(eye);
    let margin = half.iter().cloned().fold(0.0, f64::max) + 8.0;
    let mut dist = reach;
    for b in &solid_boxes(brushes) {
        if let Some(t) = ray_box_entry(b, o, d, 1e-6) {
            if t < dist + margin {
                dist = (t - margin).max(0.0);
            }
        }
    }
    let p = o + d * dist;
    clear_of_solid([p.x, p.y, p.z], half, brushes, None)
}

/// `thing_half_extents(thing)` from its properties.
pub fn thing_half_extents(props: &Map) -> [f64; 3] {
    let kind = props.get("type").and_then(Value::as_str).unwrap_or("");
    let num = |v: Option<&Value>, fb: f64| {
        v.and_then(|x| match x {
            Value::Str(s) => s.trim().parse().ok(),
            other => float(other),
        })
        .unwrap_or(fb)
    };
    if kind == "playerstart" {
        return [25.0, 50.0, 25.0];
    }
    if props.contains_key("sprite_width") || props.contains_key("sprite_height") {
        let w = num(props.get("sprite_width"), 2.0 * POINT_HALF);
        let h = num(props.get("sprite_height"), 2.0 * POINT_HALF);
        return [w / 2.0, h / 2.0, w / 2.0];
    }
    if kind == "portal" {
        let w = num(props.get("width"), 2.0 * POINT_HALF);
        let h = num(props.get("height"), 2.0 * POINT_HALF);
        return [w / 2.0, h / 2.0, w / 2.0];
    }
    if let Some(Value::Array(c)) = props.get("collision_size") {
        let vals: Option<Vec<f64>> = c.iter().map(float).collect();
        if let Some(v) = vals {
            if v.len() >= 3 && v.iter().any(|x| *x > 0.0) {
                return [
                    v[0].max(2.0 * POINT_HALF) / 2.0,
                    v[1].max(2.0 * POINT_HALF) / 2.0,
                    v[2].max(2.0 * POINT_HALF) / 2.0,
                ];
            }
        }
    }
    if let Some(Value::Array(s)) = props.get("sprite_size") {
        if s.len() >= 2 {
            if let (Some(w), Some(h)) = (float(&s[0]), float(&s[1])) {
                return [w / 2.0, h / 2.0, w / 2.0];
            }
        }
    }
    [POINT_HALF; 3]
}

fn overlaps(c: &[f64; 3], half: &[f64; 3], b: &CentreHalf) -> bool {
    let eps = 1e-6;
    (c[0] - b[0]).abs() < half[0] + b[3] - eps
        && (c[1] - b[1]).abs() < half[1] + b[4] - eps
        && (c[2] - b[2]).abs() < half[2] + b[5] - eps
}

fn push(
    centre: [f64; 3],
    half: &[f64; 3],
    boxes: &[CentreHalf],
    axis: usize,
    sign: f64,
) -> Option<[f64; 3]> {
    let mut pos = centre;
    let start = pos[axis];
    for _ in 0..boxes.len() + 2 {
        let mut moved = false;
        for b in boxes {
            if overlaps(&pos, half, b) {
                let face = b[axis] + sign * b[3 + axis];
                pos[axis] = face + sign * half[axis];
                moved = true;
            }
        }
        if !moved {
            return ((pos[axis] - start).abs() <= MAX_PUSH).then_some(pos);
        }
    }
    None
}

/// `clear_of_solid(pos, half, brushes, depth_axis=...)` (no terrain).
pub fn clear_of_solid(
    pos: [f64; 3],
    half: [f64; 3],
    brushes: &[Map],
    depth_axis: Option<usize>,
) -> [f64; 3] {
    let boxes = solid_boxes(brushes);
    if !boxes.iter().any(|b| overlaps(&pos, &half, b)) {
        return pos;
    }
    let mut order: Vec<(usize, f64)> = Vec::new();
    if let Some(d) = depth_axis.filter(|d| *d == 0 || *d == 2) {
        order.push((d, 1.0));
        order.push((d, -1.0));
    }
    order.push((1, 1.0));
    for axis in [0usize, 2] {
        for sign in [1.0, -1.0] {
            if !order.contains(&(axis, sign)) {
                order.push((axis, sign));
            }
        }
    }
    let mut best: Option<(f64, [f64; 3])> = None;
    for (axis, sign) in order {
        let Some(moved) = push(pos, &half, &boxes, axis, sign) else {
            continue;
        };
        let distance: f64 = (0..3).map(|k| (moved[k] - pos[k]).abs()).sum();
        if best.is_none_or(|(d, _)| distance < d - 1e-6) {
            best = Some((distance, moved));
        }
    }
    if let Some((_, p)) = best {
        return p;
    }
    let mut up = pos;
    for _ in 0..boxes.len() + 2 {
        let hit: Vec<&CentreHalf> = boxes.iter().filter(|b| overlaps(&up, &half, b)).collect();
        if hit.is_empty() {
            break;
        }
        up[1] = hit.iter().map(|b| b[1] + b[4]).fold(f64::MIN, f64::max) + half[1];
    }
    up
}

/// `place_thing_clear`: the moved position, or `None` when it stays put.
pub fn place_clear(
    pos: [f64; 3],
    half: [f64; 3],
    brushes: &[Map],
    depth_axis: Option<usize>,
) -> Option<[f64; 3]> {
    let moved = clear_of_solid(pos, half, brushes, depth_axis);
    if (0..3).all(|k| (moved[k] - pos[k]).abs() < 1e-9) {
        None
    } else {
        Some(moved)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boxb(pos: [f64; 3], size: [f64; 3]) -> Map {
        let mut m = Map::new();
        m.insert("pos", Value::vec3(pos));
        m.insert("size", Value::vec3(size));
        m
    }

    #[test]
    fn along_view_stops_short_and_nudges_out() {
        let half = [POINT_HALF; 3];
        // A wall whose near face is at x = 100.
        let wall = vec![boxb([116.0, 0.0, 0.0], [32.0, 256.0, 256.0])];
        // Far from it: the whole reach.
        assert_eq!(
            placement_along_view([0.0, 0.0, 0.0], [2.0, 0.0, 0.0], 64.0, half, &wall),
            [64.0, 0.0, 0.0]
        );
        // Reaching past it: stopped short by half + 8.
        assert_eq!(
            placement_along_view([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], 200.0, half, &wall),
            [84.0, 0.0, 0.0]
        );
        // Starting inside a floor slab (top at y = 0): pushed out the
        // shortest way, up onto it, clear by its half size.
        let floor = vec![boxb([0.0, -8.0, 0.0], [512.0, 16.0, 512.0])];
        let p = placement_along_view([0.0, -4.0, 0.0], [1.0, 0.0, 0.0], 64.0, half, &floor);
        assert_eq!(p, [64.0, 8.0, 0.0]);
    }

    // tests/editor/test_created_clear_of_solid.py (shape): a point inside a
    // floor slab is pushed the shortest way out; already clear stays put.
    #[test]
    fn clear_of_solid_pushes_shortest_way() {
        let floor = vec![boxb([0.0, -8.0, 0.0], [512.0, 16.0, 512.0])];
        assert_eq!(
            place_clear([0.0, 40.0, 0.0], [8.0; 3], &floor, Some(1)),
            None
        );
        let p = place_clear([0.0, -4.0, 0.0], [8.0; 3], &floor, Some(1)).unwrap();
        assert_eq!(p, [0.0, 8.0, 0.0]);
        // Depth axis wins a tie: a thin wall along z.
        let wall = vec![boxb([0.0, 0.0, 0.0], [512.0, 512.0, 16.0])];
        let p = place_clear([0.0, 0.0, 0.0], [8.0; 3], &wall, Some(2)).unwrap();
        assert_eq!(p, [0.0, 0.0, 16.0]);
    }

    #[test]
    fn standing_feet_climbs_a_stack() {
        let bs = vec![
            boxb([0.0, 8.0, 0.0], [64.0, 16.0, 64.0]),
            boxb([0.0, 24.0, 0.0], [64.0, 16.0, 64.0]),
        ];
        assert_eq!(standing_feet(0.0, 0.0, 0.0, 100.0, &bs), 32.0);
        assert_eq!(standing_feet(100.0, 0.0, 0.0, 100.0, &bs), 0.0);
    }
}
