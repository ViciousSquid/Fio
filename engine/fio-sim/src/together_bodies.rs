//! The loose things of a match on several machines (`crate::together`): what
//! moves is told by the host, in the frames.
//!
//! Every machine moves the bodies itself, and they go the same way on all of
//! them. Should one not, it would stay so, as each step goes on from the one
//! before; so the host says how its moving bodies are, in turn, and all
//! machines, the host too, go on from exactly those numbers, at the same
//! tick. One that has come to rest is told of once more, and then no more
//! until it moves.

use std::collections::{BTreeMap, HashMap};

use fio_physics::soma::told::BodyState;
use fio_world::reach::in_world;
use fio_world::World;

use crate::props::{PropPhysics, NO_THING};
use crate::session::PlaySession;
use crate::together::{In, Out};

/// So many bodies are told of in one frame, at most.
pub const MOST_BODIES: usize = 6;
/// One and the same only every so many ticks.
const AGAIN: u64 = 4;
/// What a number of a body's may be: the edge of the world, a component of
/// its turn, its speed and spin (rounded), and the seconds it has been slow.
const MOST_PLACE: f32 = 1.0e7;
const MOST_TURN: f32 = 1.01;
const MOST_SPEED: f32 = 6001.0;
const MOST_SPIN: f32 = 60.1;
const MOST_STILL: f32 = 60.0;

const AWAKE: u8 = 1;
const GROUNDED: u8 = 1 << 1;
const QUIET: u8 = 1 << 2;
const STANDS: u8 = 1 << 3;

/// One of the host's bodies, in the numbers that are sent.
#[derive(Clone, Debug, PartialEq)]
pub struct Told {
    /// Whose it is: a number made of the UUID, the same on every machine.
    name: u32,
    /// Its place, turn, speed, spin, and for how long it has been slow.
    numbers: [f32; 14],
    flags: u8,
    /// The body it stands on.
    on: u32,
}

/// The number of an object with this UUID.
fn name_of(id: &str) -> u32 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in id.bytes() {
        h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    }
    (h ^ h >> 32) as u32
}

impl Told {
    fn of(name: u32, is: &BodyState, on: Option<u32>) -> Option<Told> {
        let mut numbers = [0.0; 14];
        let all = is.position.iter().chain(&is.orientation);
        let all = all.chain(&is.velocity).chain(&is.spin);
        for (to, v) in numbers.iter_mut().zip(all) {
            *to = *v as f32;
        }
        numbers[13] = is.still.min(f64::from(MOST_STILL)) as f32;
        let mut flags = 0;
        for (flag, is) in [
            (AWAKE, is.awake),
            (GROUNDED, is.grounded),
            (QUIET, is.quiet),
            (STANDS, on.is_some()),
        ] {
            flags |= if is { flag } else { 0 };
        }
        let told = Told {
            name,
            numbers,
            flags,
            on: on.unwrap_or(0),
        };
        // (What the others would refuse is not sent.)
        let mut out = Out::default();
        told.write(&mut out);
        Told::read(&mut In(&out.0)).filter(|_| in_world(is.position))
    }

    pub(crate) fn write(&self, out: &mut Out) {
        out.u32(self.name);
        out.byte(self.flags);
        for v in self.numbers {
            out.f32(v.into());
        }
        if self.flags & STANDS != 0 {
            out.u32(self.on);
        }
    }

    pub(crate) fn read(from: &mut In) -> Option<Told> {
        let (name, flags) = (from.u32()?, from.byte()?);
        if flags >= STANDS << 1 {
            return None;
        }
        let mut numbers = [0.0; 14];
        for (i, v) in numbers.iter_mut().enumerate() {
            let most = match i {
                0..=2 => MOST_PLACE,
                3..=6 => MOST_TURN,
                7..=9 => MOST_SPEED,
                10..=12 => MOST_SPIN,
                _ => MOST_STILL,
            };
            *v = from.f32(most)? as f32;
        }
        let on = match flags & STANDS {
            0 => 0,
            _ => from.u32()?,
        };
        Some(Told {
            name,
            numbers,
            flags,
            on,
        })
    }

    fn state(&self, row: impl Fn(u32) -> Option<usize>) -> BodyState {
        let n = self.numbers.map(f64::from);
        let has = |flag| self.flags & flag != 0;
        BodyState {
            position: [n[0], n[1], n[2]],
            orientation: [n[3], n[4], n[5], n[6]],
            velocity: [n[7], n[8], n[9]],
            spin: [n[10], n[11], n[12]],
            still: n[13],
            awake: has(AWAKE),
            grounded: has(GROUNDED),
            quiet: has(QUIET),
            support: Some(self.on).filter(|_| has(STANDS)).and_then(row),
        }
    }
}

/// Whose turn it is: the bodies that are to be told of, and in which frame
/// each was last.
#[derive(Debug, Default)]
pub(crate) struct Turns {
    last: BTreeMap<u32, u64>,
    /// Those that rest are to be told of too, once.
    all: bool,
}

/// The rows by name. Of two with one name the first counts, on every machine.
fn rows_by_name(props: &PropPhysics, world: &World) -> HashMap<u32, usize> {
    let mut rows = HashMap::with_capacity(props.soma.len());
    for row in 0..props.soma.len() {
        if let Some(name) = name_at(props, world, row) {
            rows.entry(name).or_insert(row);
        }
    }
    rows
}

fn name_at(props: &PropPhysics, world: &World, row: usize) -> Option<u32> {
    let (h, brush) = props.whose(row);
    let id = match brush {
        Some(b) => &world.brushes.ids[world.brushes.row(b)?],
        None if h == NO_THING => return None,
        None => &world.things.ids[world.things.row(h)?],
    };
    Some(name_of(id))
}

impl PlaySession {
    /// Every body is to be told of, moving or not: another machine's are not
    /// where they are here.
    pub fn tell_all_bodies(&mut self) {
        if let Some(t) = self.together.as_mut() {
            t.turns.all = true;
        }
    }

    /// The host: the bodies for the frame of the very next tick, for which no
    /// other frame waits.
    pub fn bodies_to_tell(&mut self, world: &World) -> Vec<Told> {
        let props = &self.props;
        let Some(t) = self.together.as_mut() else {
            return Vec::new();
        };
        let (now, turns) = (t.ran + 1, &mut t.turns);
        for row in props.soma.going() {
            if let Some(name) = name_at(props, world, row) {
                turns.last.entry(name).or_insert(0);
            }
        }
        if turns.last.is_empty() && !turns.all {
            return Vec::new();
        }
        let rows = rows_by_name(props, world);
        if std::mem::take(&mut turns.all) {
            for name in rows.keys() {
                turns.last.entry(*name).or_insert(0);
            }
        }
        turns.last.retain(|name, _| rows.contains_key(name));
        let due = turns
            .last
            .iter()
            .filter(|b| *b.1 == 0 || *b.1 + AGAIN <= now);
        let mut due: Vec<(u64, u32)> = due.map(|(name, last)| (*last, *name)).collect();
        due.sort_unstable();
        due.truncate(MOST_BODIES);
        let mut told = Vec::with_capacity(due.len());
        for (_, name) in due {
            let is = props.soma.body_state(rows[&name]);
            let on = is.support.filter(|&on| on < props.soma.len());
            told.extend(Told::of(
                name,
                &is,
                on.and_then(|on| name_at(props, world, on)),
            ));
            match is.awake {
                true => turns.last.insert(name, now),
                false => turns.last.remove(&name),
            };
        }
        told
    }

    /// Those of the host's bodies that are here are as it says.
    pub(crate) fn take_bodies(&mut self, world: &mut World, told: &[Told]) {
        if told.is_empty() {
            return;
        }
        let rows = rows_by_name(&self.props, world);
        for body in told {
            // (One that is parked here stays as it is.)
            if let Some(&row) = rows.get(&body.name) {
                let to = body.state(|name| rows.get(&name).copied());
                self.props.take_state(world, &mut self.write_log, row, &to);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn some() -> Told {
        let is = BodyState {
            position: [1.0 / 3.0, -200.5, 9.0e6],
            orientation: [0.5, -0.5, 0.5, -0.5],
            velocity: [6000.0, 0.1, -0.1],
            spin: [-60.0, 0.0, 1.0],
            still: 0.25,
            awake: true,
            grounded: true,
            quiet: false,
            support: Some(3),
        };
        Told::of(77, &is, Some(5)).unwrap()
    }

    #[test]
    fn a_body_is_read_as_it_was_written_and_nonsense_is_refused() {
        let told = some();
        let mut out = Out::default();
        told.write(&mut out);
        assert_eq!(out.0.len(), 65);
        assert_eq!(Told::read(&mut In(&out.0)), Some(told.clone()));
        let state = told.state(|name| (name == 5).then_some(3));
        assert_eq!(state.support, Some(3));
        assert_eq!(state.position[0], f64::from(1.0f32 / 3.0));
        for n in 0..out.0.len() {
            assert_eq!(Told::read(&mut In(&out.0[..n])), None, "{n}");
        }
        for i in 0..14 {
            for bad in [f32::NAN, f32::INFINITY, -1.0e9] {
                let mut b = out.0.clone();
                b[5 + i * 4..9 + i * 4].copy_from_slice(&bad.to_le_bytes());
                assert_eq!(Told::read(&mut In(&b)), None, "{i} {bad}");
            }
        }
        let mut b = out.0.clone();
        b[4] = 0x1f;
        assert_eq!(Told::read(&mut In(&b)), None);
    }
}
