//! The property editor's previews: a mover, a door, or a model's Rotate
//! played in the views while editing (`MainWindow.start_mover_preview`,
//! `_advance_mover_preview`, `editor/rotate_preview.py`). Only where the
//! object is drawn moves; the map is never written, so stopping puts it
//! back as it was made. GPU-free: `preview_ui.rs` runs it.

use fio_geometry::brush::Solve;
use fio_geometry::placement::{authored_box, Runtime};
use fio_json::{Map, Value};
use fio_physics::MoverRuntime;
use fio_sim::entity_rows::ModelTurn;
use fio_sim::model_rotate::{self, RotateMotion};
use fio_sim::movers::{hang_of, swing_settings, Hang};
use fio_world::{Handle, Kind, ObjectRef, World};

/// One step, seconds (`dt = 0.016`): the mover previews run in whole steps.
pub const STEP: f64 = 0.016;
/// `RotatePreview.TURN_HOLD`.
const TURN_HOLD: f64 = 0.6;

struct Node {
    pos: [f64; 3],
    speed: f64,
    wait: f64,
}

enum Motion {
    Spin {
        axis: [f64; 3],
        speed: f64,
        angle: f64,
    },
    Path {
        chain: Vec<Node>,
        speed: f64,
        at: usize,
        t: f64,
        from: [f64; 3],
        wait: Option<f64>,
    },
    /// Out and back along `way`, or a swinging door on its hinge.
    Slide {
        way: [f64; 3],
        distance: f64,
        speed: f64,
        time: f64,
        /// How it hangs, the way it opens and how far, degrees.
        swing: Option<(Hang, f64, f64)>,
    },
}

/// Each preview's generations are its own, so another's is never taken
/// for one already drawn.
static STARTED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// A mover or door brush, moving.
pub struct BrushPreview {
    pub brush: Handle,
    centre: [f64; 3],
    motion: Motion,
    now: Option<Runtime>,
    generation: u64,
    /// Time not yet stepped.
    owed: f64,
}

/// A brush's edges in the world where `now` carries and turns it.
pub fn carried_edges(rec: &Map, now: &Runtime) -> Vec<([f64; 3], [f64; 3])> {
    let b = authored_box(rec, &Solve);
    let home = fio_math::DVec3::new(b[0], b[1], b[2]);
    let axis = fio_math::DVec3::new(now.axis[0], now.axis[1], now.axis[2]);
    let place = |p: [f32; 3]| {
        let p = fio_geometry::planes::rotate_point(
            fio_math::DVec3::new(p[0].into(), p[1].into(), p[2].into()),
            now.angle,
            axis,
            home,
        ) - home;
        [
            p.x + now.centre[0],
            p.y + now.centre[1],
            p.z + now.centre[2],
        ]
    };
    crate::view_aids::brush_edges(rec)
        .into_iter()
        .map(|(a, b)| (place(a), place(b)))
        .collect()
}

fn num(m: &Map, key: &str) -> Option<f64> {
    m.get(key).and_then(Value::as_f64)
}

fn way(v: Option<&Value>) -> [f64; 3] {
    const UP: [f64; 3] = [0.0, 1.0, 0.0];
    let v = match v {
        Some(Value::Str(s)) => match s.as_str() {
            "down" => [0.0, -1.0, 0.0],
            "north" => [0.0, 0.0, 1.0],
            "south" => [0.0, 0.0, -1.0],
            "east" => [1.0, 0.0, 0.0],
            "west" => [-1.0, 0.0, 0.0],
            _ => UP,
        },
        Some(Value::Array(a)) if a.len() == 3 => [0, 1, 2].map(|k| a[k].as_f64().unwrap_or(0.0)),
        _ => UP,
    };
    let n = v.iter().map(|x| x * x).sum::<f64>().sqrt();
    if n > 0.0 {
        v.map(|x| x / n)
    } else {
        v
    }
}

fn lerp(a: [f64; 3], b: [f64; 3], t: f64) -> [f64; 3] {
    [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * t)
}

impl BrushPreview {
    /// `start_mover_preview(brush)`; `None` for a brush that does not move.
    pub fn start(world: &World, brush: Handle) -> Option<BrushPreview> {
        let rec = world.brushes.record(brush)?;
        let on = |k: &str| rec.get(k).is_some_and(Value::truthy);
        let door = on("is_door");
        if !door && !on("is_mover") {
            return None;
        }
        let b = authored_box(rec, &Solve);
        let (centre, half) = ([b[0], b[1], b[2]], [b[3], b[4], b[5]]);
        let speed = num(rec, "speed");
        let motion = if on("is_mover") && on("rotate") {
            let axis = match rec.get("rot_axis").and_then(Value::as_array) {
                Some(a) if a.len() == 3 => [0, 1, 2].map(|k| a[k].as_f64().unwrap_or(0.0)),
                _ => [0.0, 1.0, 0.0],
            };
            Motion::Spin {
                axis,
                speed: speed.unwrap_or(45.0),
                angle: 0.0,
            }
        } else if let Some(chain) = chain(world, rec) {
            Motion::Path {
                chain,
                speed: speed.unwrap_or(64.0),
                at: 0,
                t: 0.0,
                from: centre,
                wait: None,
            }
        } else if door {
            let distance = num(rec, "door_distance")
                .or(num(rec, "distance"))
                .unwrap_or(128.0);
            let swing = swing_settings(rec).map(|(angle, end, fixed)| {
                let side = if fixed != 0 { f64::from(fixed) } else { 1.0 };
                (hang_of(rec, half, end, &Solve), side, angle)
            });
            Motion::Slide {
                way: way(rec.get("door_direction").or(rec.get("direction"))),
                distance: match swing {
                    // The sine runs over the arc the leaf's free edge travels.
                    Some((hang, _, angle)) => (hang.width() * angle.to_radians()).max(1.0),
                    None => (distance - num(rec, "door_lip").unwrap_or(0.0)).max(1.0),
                },
                speed: num(rec, "door_speed").or(speed).unwrap_or(64.0),
                time: 0.0,
                swing,
            }
        } else {
            Motion::Slide {
                way: way(rec.get("direction")),
                distance: num(rec, "distance").unwrap_or(128.0),
                speed: speed.unwrap_or(64.0),
                time: 0.0,
                swing: None,
            }
        };
        let generation = STARTED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) << 32;
        Some(BrushPreview {
            brush,
            centre,
            motion,
            now: None,
            generation,
            owed: 0.0,
        })
    }

    /// `elapsed` seconds went by. False when the preview is over (the end of
    /// its path).
    pub fn advance(&mut self, elapsed: f64) -> bool {
        // A long wait (a menu, another window) is not caught up with.
        self.owed += elapsed.clamp(0.0, 0.1);
        while self.owed >= STEP {
            self.owed -= STEP;
            if !self.step() {
                return false;
            }
        }
        true
    }

    /// `_advance_mover_preview`.
    pub fn step(&mut self) -> bool {
        let mut more = true;
        let place = match &mut self.motion {
            Motion::Spin { axis, speed, angle } => {
                *angle = (*angle + *speed * STEP).rem_euclid(360.0);
                Runtime::spun(self.centre, *axis, *angle)
            }
            Motion::Slide { distance: 0.0, .. } => return true,
            Motion::Slide {
                way,
                distance,
                speed,
                time,
                swing,
            } => {
                use std::f64::consts::PI;
                *time += STEP;
                let progress = ((*time * (*speed / *distance) * PI - PI / 2.0).sin() + 1.0) / 2.0;
                match swing {
                    Some((hang, side, most)) => {
                        let (centre, angle) = hang.pose(self.centre, *side, *most * progress);
                        Runtime::spun(centre, [0.0, 1.0, 0.0], angle)
                    }
                    None => Runtime::moved(
                        [0, 1, 2].map(|k| self.centre[k] + way[k] * (progress * *distance)),
                    ),
                }
            }
            Motion::Path {
                chain,
                speed,
                at,
                t,
                from,
                wait,
            } => {
                if let Some(left) = wait {
                    *left -= STEP;
                    if *left > 0.0 {
                        return true;
                    }
                    (*wait, *t, *from) = (None, 0.0, chain[*at].pos);
                    *at += 1;
                }
                match chain.get(*at) {
                    // The end: it waited at the last node.
                    None => {
                        more = false;
                        Runtime::moved(*from)
                    }
                    Some(node) => {
                        let far = (0..3)
                            .map(|k| (node.pos[k] - from[k]).powi(2))
                            .sum::<f64>()
                            .sqrt();
                        *t = if far < 1.0 {
                            1.0
                        } else {
                            *t + *speed * node.speed * STEP / far
                        };
                        let place = lerp(*from, node.pos, t.min(1.0));
                        if *t >= 1.0 {
                            if node.wait > 0.0 {
                                *wait = Some(node.wait);
                            } else {
                                (*t, *from) = (0.0, node.pos);
                                *at += 1;
                                more = *at < chain.len();
                            }
                        }
                        Runtime::moved(place)
                    }
                }
            }
        };
        self.now = Some(place);
        self.generation += 1;
        more
    }

    pub fn place(&self) -> Option<Runtime> {
        self.now
    }
}

/// The PathNodes a mover's `path_target` leads through, each once.
fn chain(world: &World, rec: &Map) -> Option<Vec<Node>> {
    let things = &world.things;
    let named = |name: &str| {
        things
            .of_kind(Kind::PathNode)
            .find(|&r| things.props[r].get("name").and_then(Value::as_str) == Some(name))
    };
    let mut rows: Vec<usize> = Vec::new();
    let mut next = rec
        .get("path_target")
        .and_then(Value::as_str)
        .unwrap_or_default();
    while let Some(r) = Some(next)
        .filter(|n| !n.is_empty())
        .and_then(named)
        .filter(|r| !rows.contains(r))
    {
        rows.push(r);
        next = things.props[r]
            .get("next_node")
            .and_then(Value::as_str)
            .unwrap_or_default();
    }
    let node = |&r: &usize| Node {
        pos: [things.pos[r].x, things.pos[r].y, things.pos[r].z],
        speed: num(&things.props[r], "speed").unwrap_or(1.0),
        wait: num(&things.props[r], "wait_time").unwrap_or(0.0),
    };
    (!rows.is_empty()).then(|| rows.iter().map(node).collect())
}

impl MoverRuntime for BrushPreview {
    fn runtime(&self, brush: Handle) -> Option<Runtime> {
        self.now.filter(|_| brush == self.brush)
    }

    fn generation(&self) -> u64 {
        self.generation
    }

    fn moved_since(&self, generation: u64) -> Option<Vec<Handle>> {
        // (Its own, by the number it started with.)
        let own = generation >> 32 == self.generation >> 32;
        own.then(|| vec![self.brush])
    }
}

/// Lifts drawn where a scout rides them, each with what is attached to it
/// (`fio_sim::groups`: the members of its brush group, and the Lights on it).
pub struct Carried {
    lifts: Vec<Lift>,
    generation: u64,
}

struct Lift {
    id: String,
    /// The lift and its followers, and the centre each was made at.
    brushes: Vec<(Handle, [f64; 3])>,
    /// The slots of its Lights.
    lights: Vec<u32>,
    by: [f64; 3],
}

impl Carried {
    /// These movers, by UUID, where they were made. `None`: there are none.
    pub fn of<'a>(world: &World, ids: impl Iterator<Item = &'a str>) -> Option<Carried> {
        let lifts: Vec<Lift> = ids.filter_map(|id| Lift::of(world, id)).collect();
        let generation = STARTED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) << 32;
        (!lifts.is_empty()).then_some(Carried { lifts, generation })
    }

    /// The lift `id` is so far from where it was made.
    pub fn place(&mut self, id: &str, by: [f64; 3]) {
        if let Some(l) = self.lifts.iter_mut().find(|l| l.id == id && l.by != by) {
            l.by = by;
            self.generation += 1;
        }
    }

    /// The brushes that are elsewhere now, and where.
    pub fn away(&self) -> impl Iterator<Item = (Handle, Runtime)> + '_ {
        let lifts = self.lifts.iter().filter(|l| l.by != [0.0; 3]);
        lifts.flat_map(|l| l.brushes.iter().map(|&(h, home)| (h, l.now(home))))
    }

    /// The slots of the Lights that go along, and how far.
    pub fn lights(&self) -> Vec<(u32, [f64; 3])> {
        let lifts = self.lifts.iter().filter(|l| l.by != [0.0; 3]);
        let all = lifts.flat_map(|l| l.lights.iter().map(|&slot| (slot, l.by)));
        all.collect()
    }
}

impl Lift {
    fn of(world: &World, id: &str) -> Option<Lift> {
        let rows = &world.brushes.records;
        let text = |m: &Map, k: &str| {
            let t = m.get(k).and_then(Value::as_str).unwrap_or_default();
            t.trim().to_string()
        };
        let own = match world.lookup_id(id)? {
            ObjectRef::Brush(h) => world.brushes.row(h)?,
            ObjectRef::Thing(_) => return None,
        };
        let on = |r: usize, k: &str| rows[r].get(k).is_some_and(Value::truthy);
        let group = text(&rows[own], fio_sim::groups::GROUP_KEY);
        let members = || {
            let all = 0..rows.len();
            all.filter(|&r| text(&rows[r], fio_sim::groups::GROUP_KEY) == group)
        };
        let mut brushes = vec![own];
        // (A group with a door in it goes with that door.)
        let leads = !group.is_empty() && !members().any(|r| on(r, "is_door"));
        if leads {
            brushes.extend(members().filter(|&r| r != own && !on(r, "is_mover")));
        }
        let name = text(&rows[own], "name");
        let things = &world.things;
        let along = |r: &usize| {
            let p = &things.props[*r];
            let on_it = !name.is_empty() && text(p, "parent_mover") == name;
            on_it || (leads && text(p, fio_sim::groups::GROUP_KEY) == group)
        };
        let lights = things.of_kind(Kind::Light).filter(along);
        let home = |r: usize| {
            let b = authored_box(&rows[r], &Solve);
            (world.brushes.handle(r), [b[0], b[1], b[2]])
        };
        Some(Lift {
            id: id.into(),
            lights: lights.map(|r| things.handle(r).slot).collect(),
            brushes: brushes.into_iter().map(home).collect(),
            by: [0.0; 3],
        })
    }

    fn now(&self, home: [f64; 3]) -> Runtime {
        Runtime::moved([0, 1, 2].map(|k| home[k] + self.by[k]))
    }
}

impl MoverRuntime for Carried {
    fn runtime(&self, brush: Handle) -> Option<Runtime> {
        self.away().find(|a| a.0 == brush).map(|a| a.1)
    }

    fn generation(&self) -> u64 {
        self.generation
    }

    fn moved_since(&self, generation: u64) -> Option<Vec<Handle>> {
        let own = generation >> 32 == self.generation >> 32;
        let all = self.lifts.iter().flat_map(|l| &l.brushes);
        own.then(|| all.map(|b| b.0).collect())
    }
}

/// A model turning as its Rotate settings say (`RotatePreview`).
pub struct ModelPreview {
    pub thing: Handle,
    motion: RotateMotion,
    axis: u8,
    /// The settings it runs with: others start it again.
    settings: (model_rotate::Mode, Option<Value>),
    hold: f64,
}

impl ModelPreview {
    /// `start(prop)`; `None` for what does not turn by Rotate. `bounds`:
    /// the model's, for an automatic axis.
    pub fn start(
        props: &Map,
        thing: Handle,
        bounds: impl FnOnce() -> Option<([f64; 3], [f64; 3])>,
    ) -> Option<ModelPreview> {
        if !props.get("model_path").is_some_and(Value::truthy)
            || props.get("physics_enabled").is_some_and(Value::truthy)
        {
            return None;
        }
        let axis = props.get("rotate_axis");
        let named = axis
            .and_then(Value::as_str)
            .is_some_and(|a| matches!(a.to_lowercase().as_str(), "x" | "y" | "z"));
        let mut from_rest = props.clone();
        from_rest.insert("rotate_autostart", Value::Bool(false));
        let mut motion = RotateMotion::new(&from_rest);
        motion.start();
        Some(ModelPreview {
            thing,
            motion,
            axis: model_rotate::axis_index(axis, if named { None } else { bounds() }),
            settings: (model_rotate::rotate_mode(props), axis.cloned()),
            hold: 0.0,
        })
    }

    /// Whether `props` ask for another motion than the one running.
    pub fn outdated(&self, props: &Map) -> bool {
        self.settings
            != (
                model_rotate::rotate_mode(props),
                props.get("rotate_axis").cloned(),
            )
    }

    /// `_tick`, `elapsed` seconds on; the speed is read as it is edited.
    pub fn advance(&mut self, props: &Map, elapsed: f64) {
        let dt = elapsed.clamp(0.0, 0.1);
        self.motion.speed = model_rotate::rotate_speed(props.get("rotate_speed"));
        if self.hold > 0.0 {
            self.hold -= dt;
            if self.hold <= 0.0 {
                // `toggle()`.
                if self.motion.running {
                    self.motion.stop();
                } else {
                    self.motion.start();
                }
            }
        } else if self.motion.step(dt) && self.settings.0 == model_rotate::Mode::Turn {
            self.hold = TURN_HOLD;
        }
    }

    pub fn turn(&self) -> ModelTurn {
        ModelTurn {
            angle: self.motion.angle,
            axis: self.axis,
        }
    }
}
/// `shake_settings(props)`: how hard (0..1) and how long, seconds.
pub fn shake_settings(p: &Map) -> (f64, f64) {
    let (lo, hi) = fio_sim::explosions::SHAKE_DURATION_RANGE;
    let number = crate::forms::number;
    (
        number(p, "intensity", 0.5).clamp(0.0, 1.0),
        number(p, "duration", 1.0).clamp(lo, hi),
    )
}
