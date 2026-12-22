//! `engine/monster_doors.py`: the doors in a walking monster's way.
//!
//! A human type monster asks the doors ahead of it to open, waits for the
//! one it must go through, and (while investigating) remembers the doors it
//! went through so it can walk back through them. The door table itself
//! belongs to the movers; the AI reads one door at a time through
//! [`MonsterHost::door`] and asks through
//! [`MonsterHost::request_monster_open`]. A host without a door table
//! answers `None` and a door is then a wall, as it is in Python while the
//! table does not hold the door yet.

use fio_math::Vec3;
use fio_world::Handle;

use crate::ai::{props, Cx};
use crate::constants::{
    monster_opens_doors, DOOR_HOLD_SECONDS, DOOR_REACH, DOOR_TRAIL_ARRIVE, DOOR_TRAIL_CLEAR,
    DOOR_TRAIL_MAX, DOOR_WAIT_SECONDS, MONSTER_WALL_MARGIN,
};
use crate::host::{DoorView, DOOR_CLOSED, DOOR_CLOSING, DOOR_OPEN};
use crate::state::{DoorRecord, DoorWait, MonsterState, Phase};

/// The height of the box a monster walks with, from its pos up.
pub const BOX_HEIGHT: f64 = 128.0;
/// A doorway is narrowed by this on each side.
pub const TOUCH: f64 = 1.0;

/// `Doorway`: a door as a walking monster sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct Doorway {
    pub centre: [f64; 3],
    pub half: [f64; 3],
    pub thin: usize,
    pub long: usize,
    pub walkable: bool,
}

impl Doorway {
    pub fn new(centre: [f64; 3], half: [f64; 3]) -> Self {
        let (thin, long) = if half[0] >= half[2] { (2, 0) } else { (0, 2) };
        Doorway {
            centre,
            half,
            thin,
            long,
            walkable: half[1] > half[thin],
        }
    }

    pub fn overlaps_y(&self, y: f64) -> bool {
        let (cy, hy) = (self.centre[1], self.half[1]);
        y < cy + hy && y + BOX_HEIGHT > cy - hy
    }

    /// `(t_in, t_out)` along the walk over which the box is in the doorway.
    pub fn span(&self, x: f64, z: f64, dx: f64, dz: f64, margin: f64) -> Option<(f64, f64)> {
        let (mut t0, mut t1) = (f64::NEG_INFINITY, f64::INFINITY);
        for (p, d, c, h) in [
            (x, dx, self.centre[0], self.half[0]),
            (z, dz, self.centre[2], self.half[2]),
        ] {
            let (lo, hi) = (c - h - margin + TOUCH, c + h + margin - TOUCH);
            if -1e-9 < d && d < 1e-9 {
                if p <= lo || p >= hi {
                    return None;
                }
                continue;
            }
            let (mut a, mut b) = ((lo - p) / d, (hi - p) / d);
            if a > b {
                std::mem::swap(&mut a, &mut b);
            }
            if a > t0 {
                t0 = a;
            }
            if b < t1 {
                t1 = b;
            }
            if t0 >= t1 {
                return None;
            }
        }
        Some((t0, t1))
    }

    pub fn side(&self, point: [f64; 3]) -> i32 {
        if point[self.thin] - self.centre[self.thin] >= 0.0 {
            1
        } else {
            -1
        }
    }

    pub fn crosses(&self, x: f64, z: f64, dx: f64, dz: f64, length: f64) -> bool {
        let c = self.centre[self.thin];
        let (p, d) = if self.thin == 0 { (x, dx) } else { (z, dz) };
        (p - c >= 0.0) != (p + d * length - c >= 0.0)
    }

    pub fn within(&self, point: [f64; 3]) -> bool {
        (point[self.long] - self.centre[self.long]).abs() <= self.half[self.long]
            && self.overlaps_y(point[1])
    }

    pub fn beside(&self, side: i32, along: f64, y: f64) -> [f64; 3] {
        let mut point = [0.0, y, 0.0];
        let (lc, lh) = (self.centre[self.long], self.half[self.long]);
        point[self.long] = along.max(lc - lh).min(lc + lh);
        point[self.thin] = self.centre[self.thin]
            + side as f64 * (self.half[self.thin] + MONSTER_WALL_MARGIN + DOOR_TRAIL_CLEAR);
        point
    }
}

/// `MonsterDoors`: the doors of one AI's monsters.
#[derive(Debug, Default)]
pub struct Doors {
    /// The doors the last walk probe found, and whose walk it was.
    near: Vec<Handle>,
    near_for: Option<Handle>,
    pub queries: u64,
    pub candidates: u64,
    pub requests: u64,
}

impl Doors {
    /// `wanted(monster)`: a map with doors, a monster that opens them, not
    /// under a gravity volume's gravity (`in_gravity`: `gravity.current` is
    /// a row).
    pub fn wanted(&self, cx: &Cx, monster: Handle, in_gravity: bool) -> bool {
        cx.grid.has_doors() && !in_gravity && monster_opens_doors(props(cx.world, monster))
    }

    /// `before_step(...)`: true when the monster waits at a door this tick.
    #[allow(clippy::too_many_arguments)]
    pub fn before_step(
        &mut self,
        cx: &mut Cx,
        monster: Handle,
        st: &mut MonsterState,
        here: Vec3,
        direction: Vec3,
        limit: f64,
        delta: f64,
    ) -> bool {
        let margin = MONSTER_WALL_MARGIN;
        let reach = DOOR_REACH.min(limit);
        let (x, z, dx, dz) = (
            here.x as f64,
            here.z as f64,
            direction.x as f64,
            direction.z as f64,
        );
        let (ax, az) = (x + dx * reach, z + dz * reach);
        self.queries += 1;
        self.near = cx.grid.doors_near(
            x.min(ax) - margin,
            z.min(az) - margin,
            x.max(ax) + margin,
            z.max(az) + margin,
        );
        self.candidates += self.near.len() as u64;
        self.near_for = Some(monster);
        let from = [here.x as f64, here.y as f64, here.z as f64];
        let mut blocking: Option<(f64, String)> = None;
        for &brush in &self.near {
            let Some(view) = cx.host.door(cx.world, brush) else {
                continue;
            };
            let way = Doorway::new(view.original, view.half);
            // (Rust only: a key door is a door to a monster with its key.)
            let shut_out = view.needs_key && !crate::inventory::has_key(cx.world, monster, &view.key_name);
            if !way.walkable || view.locked || shut_out {
                continue; // a wall to it
            }
            let Some(span) = way.span(x, z, dx, dz, margin) else {
                continue;
            };
            if span.0 > reach || span.1 < 0.0 {
                continue;
            }
            if !way.overlaps_y(here.y as f64) {
                continue;
            }
            let through = way.crosses(x, z, dx, dz, limit);
            if span.0 > 0.0 && !through {
                continue; // it skirts the doorway, or stops short
            }
            if view.code == DOOR_OPEN {
                if view.open_timer < 0.5 * DOOR_HOLD_SECONDS {
                    self.requests += 1;
                    cx.host
                        .request_monster_open(brush, view.index, from, DOOR_HOLD_SECONDS);
                }
                continue;
            }
            if view.code == DOOR_CLOSED || view.code == DOOR_CLOSING {
                self.requests += 1;
                cx.host.request_monster_open(brush, view.index, from, 0.0);
            }
            if through && blocking.as_ref().is_none_or(|b| span.0 < b.0) {
                blocking = Some((span.0, view.key));
            }
        }
        let Some((_, key)) = blocking else {
            st.door_wait = None;
            return false;
        };
        if st.door_wait.as_ref().is_none_or(|w| w.door != key) {
            st.door_wait = Some(DoorWait {
                door: key,
                waited: 0.0,
                refused: false,
            });
        }
        let wait = st.door_wait.as_mut().expect("door wait");
        if wait.refused {
            return false; // waited long enough: a wall to it
        }
        wait.waited += delta;
        if wait.waited >= DOOR_WAIT_SECONDS {
            wait.refused = true;
            return false;
        }
        true
    }

    /// `after_step(monster, st, before, after)`.
    pub fn after_step(
        &mut self,
        cx: &mut Cx,
        monster: Handle,
        st: &mut MonsterState,
        before: Vec3,
        after: Vec3,
    ) {
        let mine = self.near_for == Some(monster);
        self.near_for = None;
        if !mine || self.near.is_empty() {
            self.near.clear();
            return;
        }
        let near = std::mem::take(&mut self.near);
        if st.investigation.is_none() && st.door_trail.is_empty() {
            return;
        }
        let b = [before.x as f64, before.y as f64, before.z as f64];
        let a = [after.x as f64, after.y as f64, after.z as f64];
        for &brush in &near {
            let Some(view) = cx.host.door(cx.world, brush) else {
                continue;
            };
            let way = Doorway::new(view.original, view.half);
            let came_from = way.side(b);
            if way.walkable && came_from != way.side(a) && way.within(a) {
                crossed(st, &way, &view, came_from, a);
                return;
            }
        }
    }
}

/// `_crossed(st, inv, way, came_from, at)`.
fn crossed(st: &mut MonsterState, way: &Doorway, view: &DoorView, came_from: i32, at: [f64; 3]) {
    let returning = st.investigation.as_ref().map(|i| i.phase == Phase::Return);
    if let Some(top) = st.door_trail.last_mut() {
        if top.door == view.key && top.side == -came_from {
            if returning == Some(true) {
                top.through = true;
                return;
            }
            st.door_trail.pop();
            return;
        }
    }
    if returning != Some(false) {
        return;
    }
    let along = at[way.long];
    st.door_trail.push(DoorRecord {
        door: view.key.clone(),
        side: came_from,
        back: way.beside(came_from, along, at[1]),
        past: way.beside(-came_from, along, at[1]),
        through: false,
    });
    if st.door_trail.len() > DOOR_TRAIL_MAX {
        let extra = st.door_trail.len() - DOOR_TRAIL_MAX;
        st.door_trail.drain(..extra);
    }
}

/// `waiting(st)`: whether the monster is waiting at a door.
pub fn waiting(st: &MonsterState) -> bool {
    st.door_wait.as_ref().is_some_and(|w| !w.refused)
}

/// `way_back(st, here)`: where to walk next to go back through the doors it
/// came through, and that leg's name; `None` when the trail is done.
pub fn way_back(st: &mut MonsterState, here: Vec3) -> Option<(Vec3, String)> {
    while !st.door_trail.is_empty() {
        let depth = st.door_trail.len();
        let top = st.door_trail.last_mut().expect("trail");
        for stage in ["past", "back"] {
            if stage == "past" && top.through {
                continue;
            }
            let p = if stage == "past" { top.past } else { top.back };
            if fio_physics::num::py_hypot(p[0] - here.x as f64, p[2] - here.z as f64)
                > DOOR_TRAIL_ARRIVE
            {
                return Some((
                    Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32),
                    format!("{} {} {}", top.door, depth, stage),
                ));
            }
            if stage == "past" {
                top.through = true;
            }
        }
        st.door_trail.pop();
    }
    None
}

/// `drop_leg(st)`.
pub fn drop_leg(st: &mut MonsterState) {
    st.door_trail.pop();
}

/// `clear(st)`: forget the trail and any wait.
pub fn clear(st: &mut MonsterState) {
    st.door_trail.clear();
    st.door_wait = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doorway_axes_and_span() {
        // A door thin along Z, 64 wide, at the origin.
        let way = Doorway::new([0.0, 64.0, 0.0], [32.0, 64.0, 4.0]);
        assert_eq!((way.thin, way.long), (2, 0));
        assert!(way.walkable);
        assert_eq!(way.side([0.0, 0.0, -10.0]), -1);
        assert!(way.crosses(0.0, -50.0, 0.0, 1.0, 100.0));
        assert!(!way.crosses(0.0, -50.0, 0.0, 1.0, 10.0));
        // Walking +Z from z = -200 with margin 100: enters at 200 - 4 - 100 + 1.
        let span = way.span(0.0, -200.0, 0.0, 1.0, 100.0).unwrap();
        assert_eq!(span, (97.0, 303.0));
        assert_eq!(way.span(500.0, -200.0, 0.0, 1.0, 100.0), None);
        assert_eq!(way.beside(-1, 500.0, 7.0), [32.0, 7.0, -136.0]);
    }

    #[test]
    fn way_back_walks_past_then_back() {
        let mut st = MonsterState::new();
        st.door_trail.push(DoorRecord {
            door: "d".into(),
            side: -1,
            back: [0.0, 0.0, -136.0],
            past: [0.0, 0.0, 136.0],
            through: false,
        });
        let (goal, leg) = way_back(&mut st, Vec3::new(0.0, 0.0, 400.0)).unwrap();
        assert_eq!((goal.z, leg.as_str()), (136.0, "d 1 past"));
        let (goal, leg) = way_back(&mut st, Vec3::new(0.0, 0.0, 130.0)).unwrap();
        assert_eq!((goal.z, leg.as_str()), (-136.0, "d 1 back"));
        assert!(st.door_trail[0].through);
        assert!(way_back(&mut st, Vec3::new(0.0, 0.0, -130.0)).is_none());
        assert!(st.door_trail.is_empty());
    }
}
