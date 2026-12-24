//! Lights, Speakers and decals parented to a mover (`parent_mover`).
//!
//! Python reference: `engine/logic_parenting.py` (`decal_frame`,
//! `decal_angles`, `LogicParenting._init_parented_lights`,
//! `_update_parented_lights`, `_init_parented_decals`,
//! `_update_parented_decals`; the portals are `crate::portals`), stepped by
//! `engine/logic_thread.py::_tick_play_mode`: the lights right after the
//! movers and doors, the decals after the Rotate animations.
//!
//! A light keeps its offset from the mover's centre, and so does a Speaker
//! (Python has none on a mover), whose loop is then heard from where it has
//! gone (`SoundRequest::Move`). A decal follows
//! rigidly: its place and its frame are kept in the mover's own frame and
//! carried by its slide and its turn about any axis, so a sign on a lift's
//! wall, or a mark on a turning door, stays on it. A mover that slides
//! without turning leaves a decal's angles as authored.
//!
//! Everything goes through the write log, so Stop puts each back as it was
//! placed. Only what goes with a mover that has moved is looked at, and what
//! has itself been moved from its place: the mover table and the thing journal
//! tell of both (`MoverTable::take_moved_since`, `crate::watch`).
//!
//! Deviation: Python writes the offset it measures into the light's
//! `parent_offset` and leaves it there after Stop, so a light moved in the
//! editor after a Play snaps back at the next one (and the map saves it).
//! Here the measured offset is the session's own; an authored
//! `parent_offset` that is not zero is used, as in Python.

use fio_geometry::placement::{authored_box, rotation_matrix};
use fio_geometry::py::{py_float, py_str};
use fio_geometry::GeoCache;
use fio_json::{Map, Value};
use fio_math::{det, DVec3};
use fio_physics::MoverRuntime;
use fio_world::fasthash::FastMap;
use fio_world::{Handle, ObjectRef, World};

use crate::movers::MoverTable;
use crate::portals::{rotate_frame, unrotate_frame};
use crate::sounds::{Owner, SoundRequest};
use crate::watch::{Role, Watch, DECAL_ON, LIGHT_ON};
use crate::writes::WriteLog;

type P3 = [f64; 3];
type Turn = [P3; 3];
/// `runtime_spin(brush)`: `(axis, angle)`, `None` while unturned.
type Spin = Option<(P3, f64)>;

/// `_decal_axes(forward)`: `(right, up)` of an unrolled decal.
fn decal_axes([fx, fy, fz]: P3) -> (P3, P3) {
    let (rx, ry, rz) = if fy.abs() > 0.9 {
        (0.0, -fz, fy)
    } else {
        (fz, 0.0, -fx)
    };
    let length = (rx * rx + ry * ry + rz * rz).sqrt().max(1e-9);
    let (rx, ry, rz) = (rx / length, ry / length, rz / length);
    (
        [rx, ry, rz],
        [fy * rz - fz * ry, fz * rx - fx * rz, fx * ry - fy * rx],
    )
}

/// `decal_frame(props)`: the direction a decal is thrown in and its image's
/// up, unit vectors.
pub fn decal_frame(props: &Map) -> (P3, P3) {
    // `float(props.get(key, default) or 0.0)`.
    let angle = |key: &str, default: f64| match props.get(key) {
        None => default,
        Some(v) => py_float(v).unwrap_or(0.0),
    };
    let yaw = angle("yaw", 0.0).to_radians();
    let pitch = angle("pitch", -90.0).to_radians();
    let roll = angle("roll", 0.0).to_radians();
    let forward = [
        det::cos(pitch) * det::cos(yaw),
        det::sin(pitch),
        -det::cos(pitch) * det::sin(yaw),
    ];
    let (right, up) = decal_axes(forward);
    let (c, s) = (det::cos(roll), det::sin(roll));
    (forward, std::array::from_fn(|i| up[i] * c - right[i] * s))
}

/// Python's `sum(a * b for a, b in zip(a, b))`: compensated, as CPython
/// adds floats since 3.12.
fn dot(a: P3, b: P3) -> f64 {
    let (mut total, mut c) = (0.0f64, 0.0f64);
    for k in 0..3 {
        let x = a[k] * b[k];
        let t = total + x;
        c += if total.abs() >= x.abs() {
            (total - t) + x
        } else {
            (x - t) + total
        };
        total = t;
    }
    if c.is_finite() {
        total + c
    } else {
        total
    }
}

/// `decal_angles(forward, up)`: `(yaw, pitch, roll)` in degrees, the inverse
/// of [`decal_frame`].
pub fn decal_angles([fx, fy, fz]: P3, up: P3) -> P3 {
    let length = (fx * fx + fy * fy + fz * fz).sqrt().max(1e-9);
    let (fx, fy, fz) = (fx / length, fy / length, fz / length);
    let pitch = det::asin((-1.0f64).max(fy.min(1.0)));
    let yaw = if fy.abs() < 1.0 - 1e-9 {
        det::atan2(-fz, fx)
    } else {
        0.0
    };
    let (right, up0) = decal_axes([fx, fy, fz]);
    let roll = det::atan2(-dot(up, right), dot(up, up0));
    [yaw.to_degrees(), pitch.to_degrees(), roll.to_degrees()]
}

/// A light, or a Speaker.
#[derive(Clone, Debug)]
struct Light {
    light: Handle,
    speaker: bool,
    mover: Handle,
    offset: P3,
    last: Option<P3>,
}

#[derive(Clone, Debug)]
struct Decal {
    decal: Handle,
    mover: Handle,
    local_pos: P3,
    local_frame: (P3, P3),
    /// The angles as they were placed (`None`: not in the record).
    authored: [Option<Value>; 3],
    last: Option<(P3, Spin)>,
}

const ANGLES: [&str; 3] = ["yaw", "pitch", "roll"];

/// Which rows go with which mover, and which are to be looked at this tick.
#[derive(Clone, Debug, Default)]
struct Due {
    on: FastMap<Handle, Vec<u32>>,
    of: FastMap<Handle, u32>,
    rows: Vec<u32>,
    /// The mover table's generation when it was last asked who moved.
    asked: Option<u64>,
    /// Scratch.
    told: Vec<Handle>,
}

impl Due {
    fn add(&mut self, row: usize, thing: Handle, mover: Handle) {
        self.on.entry(mover).or_default().push(row as u32);
        self.of.insert(thing, row as u32);
    }

    /// The rows whose mover or whose thing has moved since the last call,
    /// ascending, into `rows`.
    fn find(&mut self, movers: &MoverTable, watch: &mut Watch, role: Role) {
        self.rows.clear();
        if movers.take_moved_since(&mut self.asked, &mut self.told) {
            for h in &self.told {
                self.rows.extend(self.on.get(h).into_iter().flatten());
            }
        } else {
            self.rows.extend(self.of.values());
        }
        if watch.take(role, &mut self.told) {
            let rows = self.told.iter().filter_map(|h| self.of.get(h));
            self.rows.extend(rows);
        } else {
            self.rows.extend(self.of.values());
        }
        self.rows.sort_unstable();
        self.rows.dedup();
        fio_prof::tally::rows(self.rows.len());
    }
}

/// `LogicParenting`'s lights and decals.
#[derive(Clone, Debug, Default)]
pub struct Parenting {
    lights: Vec<Light>,
    decals: Vec<Decal>,
    lights_due: Due,
    decals_due: Due,
    /// The Speakers that went somewhere this tick.
    heard: Vec<(Handle, P3)>,
}

/// The first mover brush named what `props` is parented to; `None` (with a
/// warning when it names one that is not there) for nothing.
fn mover_of(world: &World, row: usize, what: &str) -> Option<Handle> {
    let props = &world.things.props[row];
    let parent = props
        .get("parent_mover")
        .filter(|v| v.truthy())
        .map(py_str)?;
    let brushes = &world.brushes;
    let found = (0..brushes.len()).find(|&b| {
        let rec = &brushes.records[b];
        rec.get("is_mover").is_some_and(Value::truthy)
            && rec.get("name").and_then(Value::as_str) == Some(parent.as_str())
    });
    if found.is_none() {
        eprintln!(
            "[{what}] Warning: parent_mover '{}' not found for {} '{}'",
            fio_format::user_files::said(&parent),
            what.to_lowercase(),
            fio_format::user_files::said(&world.things.names[row])
        );
    }
    found.map(|b| brushes.handle(b))
}

/// `_mover_centre(brush)` and `runtime_spin(brush)`.
fn placement(
    world: &World,
    movers: &MoverTable,
    solver: &GeoCache,
    h: Handle,
) -> Option<(P3, Spin)> {
    match movers.runtime(h) {
        Some(r) => Some((r.centre, (r.angle != 0.0).then_some((r.axis, r.angle)))),
        None => {
            let b = authored_box(world.brushes.record(h)?, solver);
            Some(([b[0], b[1], b[2]], None))
        }
    }
}

fn turn_of(spin: Spin) -> Option<Turn> {
    spin.and_then(|(axis, angle)| rotation_matrix(axis, angle))
}

fn sub(a: P3, b: P3) -> P3 {
    std::array::from_fn(|k| a[k] - b[k])
}

fn add(a: P3, b: P3) -> P3 {
    std::array::from_fn(|k| a[k] + b[k])
}

impl Parenting {
    /// `_init_parented_lights()`, `_init_parented_decals()`: each one's place
    /// relative to its mover, from where both stand as Play starts.
    pub fn start(
        world: &World,
        movers: &MoverTable,
        solver: &GeoCache,
        watch: &mut Watch,
    ) -> Parenting {
        let mut out = Parenting::default();
        let t = &world.things;
        for r in 0..t.len() {
            let kind = &*t.kind[r];
            let speaker = kind == "speaker";
            if kind != "light" && kind != "decal" && !speaker {
                continue;
            }
            let what = match kind {
                "light" => "Light",
                "decal" => "Decal",
                _ => "Speaker",
            };
            let Some(mover) = mover_of(world, r, what) else {
                continue;
            };
            let Some((centre, spin)) = placement(world, movers, solver, mover) else {
                continue;
            };
            let from = sub(t.pos[r].to_array(), centre);
            let props = &t.props[r];
            if kind != "decal" {
                let given = props
                    .get("parent_offset")
                    .and_then(Value::as_vec3)
                    .filter(|o| *o != [0.0; 3]);
                out.lights.push(Light {
                    light: t.handle(r),
                    speaker,
                    mover,
                    offset: given.unwrap_or(from),
                    last: None,
                });
            } else {
                let turn = turn_of(spin);
                let (forward, up) = decal_frame(props);
                out.decals.push(Decal {
                    decal: t.handle(r),
                    mover,
                    local_pos: unrotate_frame(turn.as_ref(), from),
                    local_frame: (
                        unrotate_frame(turn.as_ref(), forward),
                        unrotate_frame(turn.as_ref(), up),
                    ),
                    authored: ANGLES.map(|k| props.get(k).cloned()),
                    last: None,
                });
            }
        }
        for (row, l) in out.lights.iter().enumerate() {
            out.lights_due.add(row, l.light, l.mover);
            watch.add(LIGHT_ON, l.light);
        }
        for (row, d) in out.decals.iter().enumerate() {
            out.decals_due.add(row, d.decal, d.mover);
            watch.add(DECAL_ON, d.decal);
        }
        out
    }

    /// The mover a decal is fixed to.
    pub(crate) fn decal_mover(&self, h: Handle) -> Option<Handle> {
        Some(self.decals.iter().find(|d| d.decal == h)?.mover)
    }

    /// `_update_parented_lights()`.
    pub fn update_lights(
        &mut self,
        world: &mut World,
        log: &mut WriteLog,
        movers: &MoverTable,
        solver: &GeoCache,
        watch: &mut Watch,
    ) {
        if self.lights.is_empty() {
            return;
        }
        self.lights_due.find(movers, watch, LIGHT_ON);
        for &i in &self.lights_due.rows {
            let l = &mut self.lights[i as usize];
            let Some((centre, _)) = placement(world, movers, solver, l.mover) else {
                continue;
            };
            let pos = DVec3::from_array(add(centre, l.offset));
            let Some(r) = world.things.row(l.light) else {
                continue;
            };
            if l.last == Some(centre) && world.things.pos[r] == pos {
                continue;
            }
            log.set_thing_pos(world, l.light, pos, false);
            if l.speaker && l.last.is_some_and(|c| c != centre) {
                self.heard.push((l.light, pos.to_array()));
            }
            l.last = Some(centre);
        }
    }

    /// Where the Speakers that moved are heard from now.
    pub(crate) fn tell_sounds(&mut self, sounds: &mut Vec<SoundRequest>) {
        let moved = self.heard.drain(..);
        sounds.extend(moved.map(|(h, at)| SoundRequest::Move(Owner::Thing(h), at)));
    }

    /// `_update_parented_decals()`.
    pub fn update_decals(
        &mut self,
        world: &mut World,
        log: &mut WriteLog,
        movers: &MoverTable,
        solver: &GeoCache,
        watch: &mut Watch,
    ) {
        if self.decals.is_empty() {
            return;
        }
        watch.sync(world);
        self.decals_due.find(movers, watch, DECAL_ON);
        for &i in &self.decals_due.rows {
            let d = &mut self.decals[i as usize];
            let Some((centre, spin)) = placement(world, movers, solver, d.mover) else {
                continue;
            };
            let Some(r) = world.things.row(d.decal) else {
                continue;
            };
            let turn = turn_of(spin);
            let pos = DVec3::from_array(add(centre, rotate_frame(turn.as_ref(), d.local_pos)));
            if d.last == Some((centre, spin)) && world.things.pos[r] == pos {
                continue;
            }
            if d.last.is_none_or(|(_, before)| before != spin) {
                let angles = match &turn {
                    None => d.authored.clone(),
                    Some(t) => decal_angles(
                        rotate_frame(Some(t), d.local_frame.0),
                        rotate_frame(Some(t), d.local_frame.1),
                    )
                    .map(|a| Some(Value::Float(a))),
                };
                let props = &world.things.props[r];
                let differs = ANGLES
                    .iter()
                    .zip(&angles)
                    .any(|(k, v)| v.is_some() && props.get(k) != v.as_ref());
                if differs {
                    let o = ObjectRef::Thing(d.decal);
                    log.begin(world, o, false);
                    if let Some(p) = world.thing_props_mut(d.decal) {
                        for (key, value) in ANGLES.iter().zip(angles) {
                            if let Some(v) = value {
                                p.insert(*key, v);
                            }
                        }
                    }
                    log.flush_one(world, o);
                }
            }
            log.set_thing_pos(world, d.decal, pos, false);
            d.last = Some((centre, spin));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_decals_angles_come_back_from_its_frame() {
        for (yaw, pitch, roll) in [
            (30.0, -20.0, 15.0),
            (-120.0, 45.0, 170.0),
            (0.0, 0.0, -90.0),
        ] {
            let mut p = Map::new();
            for (k, v) in ANGLES.iter().zip([yaw, pitch, roll]) {
                p.insert(*k, Value::Float(v));
            }
            let (f, up) = decal_frame(&p);
            let got = decal_angles(f, up);
            for (a, b) in got.iter().zip([yaw, pitch, roll]) {
                assert!((a - b).abs() < 1e-9, "{got:?} vs {yaw} {pitch} {roll}");
            }
        }
    }
}
