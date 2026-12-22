//! The property editor's movement previews (`main_window.start_mover_preview`
//! ..`update_mover_preview`, `editor/rotate_preview.py`): a mover's, door's
//! or model's motion worked out from the map as it is now, so a setting
//! changed while it plays is followed. Nothing here writes the map: a step
//! answers where the object is drawn.

use crate::forms::{flag, number, text_of, vec3};
use fio_json::{Map, Value};
use fio_math::det;
use fio_geometry::placement::Runtime;
use fio_sim::model_rotate::Rotation;
use fio_sim::movers::{door_direction, swing_settings, unit_direction};
use fio_world::{Handle, World};

const UP: [f64; 3] = [0.0, 1.0, 0.0];
/// `RotatePreview.TURN_HOLD`: a Turn's pause at each end, seconds.
const TURN_HOLD: f64 = 0.6;

#[derive(Clone, Debug)]
enum Motion {
    /// A Rotate mover, degrees.
    Spin(f64),
    /// To and fro along its direction, or a swinging leaf: the sine's phase.
    Slide(f64),
    /// Along the path nodes, once.
    Path {
        nodes: Vec<Handle>,
        at: usize,
        from: [f64; 3],
        travelled: f64,
        wait: Option<f64>,
    },
}

/// One mover or door playing.
#[derive(Clone, Debug)]
pub struct BrushPreview {
    pub brush: Handle,
    motion: Motion,
}

/// The nodes a mover's path visits: from `path_target` by `next_node`,
/// until a node is missing or comes again.
fn chain(w: &World, b: &Map) -> Vec<Handle> {
    let mut out: Vec<Handle> = Vec::new();
    let mut name = text_of(b, "path_target", "");
    while !name.is_empty() {
        let node = (0..w.things.len()).find(|&r| {
            crate::props::token(&w.things.kind[r]) == "pathnode" && text_of(&w.things.props[r], "name", "") == name
        });
        let Some(r) = node.filter(|&r| !out.contains(&w.things.handle(r))) else { break };
        out.push(w.things.handle(r));
        name = text_of(&w.things.props[r], "next_node", "");
    }
    out
}

fn direction(b: &Map, key: &str) -> [f64; 3] {
    match b.get(key) {
        Some(Value::Str(name)) => door_direction(name),
        Some(Value::Array(_)) => unit_direction(vec3(b, key, UP)),
        _ => UP,
    }
}

fn number_of(b: &Map, first: &str, then: &str, default: f64) -> f64 {
    number(b, first, number(b, then, default))
}

/// `mover_table.swing_pose(brush, progress)`.
fn swing_pose(b: &Map, bx: [f64; 6], progress: f64) -> Option<Runtime> {
    let (angle, hinge_end, fixed) = swing_settings(b)?;
    let side = if fixed != 0 { f64::from(fixed) } else { 1.0 };
    let [cx, cy, cz, hx, _, hz] = bx;
    let mut hinge = [cx, cy, cz];
    let along_x = hx >= hz;
    let (tx, tz) = if along_x { (0.0, 1.0) } else { (1.0, 0.0) };
    if along_x {
        hinge[0] += hinge_end * hx;
        hinge[2] += side * hz;
    } else {
        hinge[2] += hinge_end * hz;
        hinge[0] += side * hx;
    }
    let (vx, vz) = (cx - hinge[0], cz - hinge[2]);
    let push = (vz * tx - vx * tz) * side;
    let theta = if push >= 0.0 { angle } else { -angle } * progress;
    let (c, s) = (det::cos(theta.to_radians()), det::sin(theta.to_radians()));
    Some(Runtime::spun([hinge[0] + vx * c + vz * s, cy, hinge[2] - vx * s + vz * c], UP, theta))
}

impl BrushPreview {
    /// `start_mover_preview(brush)`.
    pub fn start(w: &World, brush: Handle) -> Option<Self> {
        let b = &w.brushes.records[w.brushes.row(brush)?];
        let mover = flag(b, "is_mover", false);
        if !mover && !flag(b, "is_door", false) {
            return None;
        }
        let nodes = chain(w, b);
        let motion = if mover && flag(b, "rotate", false) {
            Motion::Spin(0.0)
        } else if !nodes.is_empty() {
            let bx = authored(b);
            Motion::Path { nodes, at: 0, from: [bx[0], bx[1], bx[2]], travelled: 0.0, wait: None }
        } else {
            Motion::Slide(0.0)
        };
        Some(BrushPreview { brush, motion })
    }

    /// Where it is `dt` later; `None`: over (or no longer there to move).
    pub fn step(&mut self, w: &World, dt: f64) -> Option<Runtime> {
        let b = &w.brushes.records[w.brushes.row(self.brush)?];
        let door = flag(b, "is_door", false);
        if !door && !flag(b, "is_mover", false) {
            return None;
        }
        let bx = authored(b);
        let home = [bx[0], bx[1], bx[2]];
        match &mut self.motion {
            Motion::Spin(angle) => {
                *angle = (*angle + number(b, "speed", 45.0) * dt).rem_euclid(360.0);
                let axis = b.get("rot_axis").filter(|v| v.truthy()).map_or(UP, |_| vec3(b, "rot_axis", UP));
                Some(Runtime::spun(home, axis, *angle))
            }
            Motion::Slide(phase) => {
                let (speed, mut distance, dir) = if door {
                    let lip = number(b, "door_lip", 0.0);
                    let key = if b.contains_key("door_direction") { "door_direction" } else { "direction" };
                    (
                        number_of(b, "door_speed", "speed", 64.0),
                        (number_of(b, "door_distance", "distance", 128.0) - lip).max(1.0),
                        direction(b, key),
                    )
                } else {
                    (number(b, "speed", 64.0), number(b, "distance", 128.0), direction(b, "direction"))
                };
                let swing = swing_settings(b).filter(|_| door);
                if let Some((angle, _, _)) = swing {
                    // The sine runs over the arc the leaf's free edge travels.
                    distance = (2.0 * bx[3].max(bx[5]) * angle.to_radians()).max(1.0);
                }
                if distance == 0.0 {
                    return Some(Runtime::moved(home));
                }
                *phase += dt * (speed / distance) * std::f64::consts::PI;
                let progress = (det::sin(*phase - std::f64::consts::FRAC_PI_2) + 1.0) / 2.0;
                if swing.is_some() {
                    return swing_pose(b, bx, progress);
                }
                Some(Runtime::moved(std::array::from_fn(|k| home[k] + dir[k] * progress * distance)))
            }
            Motion::Path { nodes, at, from, travelled, wait } => {
                let mut left = dt;
                loop {
                    let r = w.things.row(*nodes.get(*at)?)?;
                    let (p, n) = (w.things.pos[r], &w.things.props[r]);
                    let to = [p.x, p.y, p.z];
                    let leg: [f64; 3] = std::array::from_fn(|k| to[k] - from[k]);
                    let length = (leg[0] * leg[0] + leg[1] * leg[1] + leg[2] * leg[2]).sqrt();
                    if wait.is_none() {
                        let speed = number(b, "speed", 64.0) * number(n, "speed", 1.0);
                        *travelled += speed * left;
                        if *travelled < length {
                            // (One that does not move would never arrive.)
                            let t = if length > 0.0 { (*travelled / length).max(0.0) } else { 1.0 };
                            return Some(Runtime::moved(std::array::from_fn(|k| from[k] + leg[k] * t)));
                        }
                        // What is left of the step goes on to the next leg.
                        left = if speed > 0.0 { ((*travelled - length) / speed).min(left) } else { 0.0 };
                        *wait = Some(number(n, "wait_time", 0.0));
                    }
                    let rest = wait.unwrap_or(0.0) - left;
                    if rest > 0.0 {
                        *wait = Some(rest);
                        return Some(Runtime::moved(to));
                    }
                    left = -rest;
                    (*from, *travelled, *wait) = (to, 0.0, None);
                    *at += 1;
                }
            }
        }
    }
}

fn authored(b: &Map) -> [f64; 6] {
    fio_geometry::placement::authored_box(b, &fio_geometry::brush::Solve)
}

/// `shake_settings(props)`: how hard (0..1) and how long, seconds.
pub fn shake_settings(p: &Map) -> (f64, f64) {
    let (lo, hi) = fio_sim::explosions::SHAKE_DURATION_RANGE;
    (number(p, "intensity", 0.5).clamp(0.0, 1.0), number(p, "duration", 1.0).clamp(lo, hi))
}

/// A model turning (`RotatePreview`): a Turn goes to its angle, holds,
/// comes back, holds, and goes again.
#[derive(Clone, Debug)]
pub struct ModelPreview {
    pub rotation: Rotation,
    hold: f64,
}

impl ModelPreview {
    pub fn start(w: &World, thing: Handle) -> Option<Self> {
        Some(ModelPreview { rotation: Rotation::preview(w, thing)?, hold: 0.0 })
    }

    /// False: over (the model is gone, or no longer turned by Rotate).
    pub fn step(&mut self, w: &World, dt: f64) -> bool {
        if self.hold > 0.0 {
            self.hold -= dt;
            if self.hold <= 0.0 {
                self.rotation.motion.toggle();
            }
            // (Still read, to follow a setting changed while it holds.)
            return self.rotation.preview_step(w, 0.0).is_some();
        }
        let Some(rested) = self.rotation.preview_step(w, dt) else { return false };
        if rested {
            self.hold = TURN_HOLD;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world(brush: &str, things: &str) -> World {
        let map = fio_json::parse(&format!(r#"{{"brushes": [{brush}], "things": [{things}]}}"#)).unwrap();
        crate::mapview::load_doc(&map).unwrap()
    }

    #[test]
    fn a_mover_slides_out_and_back_and_the_map_stays() {
        let w = world(r#"{"id": "m", "pos": [10, 0, 0], "size": [32, 32, 32], "is_mover": true, "speed": 100, "distance": 50, "direction": [0, 0, 2]}"#, "");
        let h = w.brushes.handle(0);
        let before = w.brushes.records[0].clone();
        let mut p = BrushPreview::start(&w, h).unwrap();
        // speed / distance = 2 half waves a second: out at 0.5 s, home at 1 s.
        let out = p.step(&w, 0.5).unwrap();
        assert!((out.centre[2] - 50.0).abs() < 1e-9 && out.centre[0] == 10.0, "{out:?}");
        let home = p.step(&w, 0.5).unwrap();
        assert!(home.centre[2].abs() < 1e-9);
        assert_eq!(w.brushes.records[0], before);
    }

    #[test]
    fn a_path_is_followed_once_with_its_waits() {
        let w = world(
            r#"{"id": "m", "pos": [0, 0, 0], "size": [32, 32, 32], "is_mover": true, "speed": 100, "path_target": "a"}"#,
            r#"{"type": "PathNode", "pos": [100, 0, 0], "properties": {"name": "a", "next_node": "b", "wait_time": 0.5}},
               {"type": "PathNode", "pos": [100, 0, 200], "properties": {"name": "b", "next_node": "a", "speed": 2.0}}"#,
        );
        let mut p = BrushPreview::start(&w, w.brushes.handle(0)).unwrap();
        assert_eq!(p.step(&w, 0.5).unwrap().centre, [50.0, 0.0, 0.0]);
        // Arrives at 1.0 s and waits until 1.5 s.
        assert_eq!(p.step(&w, 0.75).unwrap().centre, [100.0, 0.0, 0.0]);
        // Node b's speed is twice the mover's: 0.5 s of it.
        let there = p.step(&w, 0.75).unwrap().centre;
        assert!((there[2] - 100.0).abs() < 1e-9, "{there:?}");
        assert!(p.step(&w, 1.0).is_none(), "the chain ends where it would repeat");
    }

    #[test]
    fn a_swinging_door_turns_about_its_hinge() {
        let w = world(
            r#"{"id": "d", "pos": [0, 0, 0], "size": [100, 100, 10], "is_door": true, "door_mode": "swing", "door_speed": 1000}"#,
            "",
        );
        let b = &w.brushes.records[0];
        let mut p = BrushPreview::start(&w, w.brushes.handle(0)).unwrap();
        let mut widest = 0.0f64;
        for _ in 0..200 {
            let r = p.step(&w, 0.01).unwrap();
            widest = widest.max(r.angle.abs());
        }
        let angle = swing_settings(b).unwrap().0;
        assert!((widest - angle).abs() < 1.0, "{widest} of {angle}");
    }
}
