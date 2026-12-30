//! Bodies as another machine tells of them (Rust only; `fio_sim::together`):
//! all of a body that a step goes on from, read and put in its place.

use super::api::{MAX_SPEED, MAX_SPIN};
use super::control::capped;
use super::query::{gemv3, norm_ddot};
use super::{Soma, SyncWrite};
use crate::rigid::{self, Quat};

/// How a body is between two steps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BodyState {
    pub position: [f64; 3],
    pub orientation: Quat,
    pub velocity: [f64; 3],
    pub spin: [f64; 3],
    /// Seconds it has been slow enough to rest.
    pub still: f64,
    pub awake: bool,
    pub grounded: bool,
    /// Its next rest is told to nobody.
    pub quiet: bool,
    /// The row it stands on.
    pub support: Option<usize>,
}

impl Soma {
    /// The bodies that go somewhere of themselves.
    pub fn going(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.len()).filter(|&i| self.rows.awake[i] && !self.kinematic[i])
    }

    /// How the body of `row` is, no faster than one gets.
    pub fn body_state(&self, row: usize) -> BodyState {
        BodyState {
            position: self.rows.position[row],
            orientation: self.rows.orientation[row],
            velocity: capped(self.rows.velocity[row], MAX_SPEED),
            spin: capped(self.rows.spin[row], MAX_SPIN),
            still: self.rows.still[row],
            awake: self.rows.awake[row],
            grounded: self.grounded[row],
            quiet: self.quiet[row],
            support: usize::try_from(self.support[row]).ok(),
        }
    }

    /// The body of `row` is as `to` says, whatever it was: its entity is
    /// written, and what is made of where bodies are is made again. False:
    /// something carries it, or `to` is no place or turn.
    pub fn take_state(
        &mut self,
        row: usize,
        to: &BodyState,
        intact: impl FnMut(usize) -> (bool, bool),
        writes: &mut Vec<SyncWrite>,
    ) -> bool {
        let numbers = to.position.iter().chain(&to.orientation);
        let mut numbers = numbers.chain(&to.velocity).chain(&to.spin);
        let length = norm_ddot(&to.orientation);
        if row >= self.len() || self.kinematic[row] {
            return false;
        }
        if !(numbers.all(|v| v.is_finite()) && to.still.is_finite() && length > 1e-3) {
            return false;
        }
        let q = to.orientation.map(|v| v / length);
        self.rows.position[row] = to.position;
        self.rows.orientation[row] = q;
        self.rows.velocity[row] = capped(to.velocity, MAX_SPEED);
        self.rows.spin[row] = capped(to.spin, MAX_SPIN);
        self.rows.still[row] = to.still;
        self.rows.awake[row] = to.awake;
        self.grounded[row] = to.grounded;
        self.quiet[row] = to.quiet;
        let on = to.support.filter(|&s| s < self.len() && s != row);
        self.support[row] = on.map_or(-1, |s| s as i64);
        let (p, t) = (to.position, gemv3(&rigid::qmat(q), self.offset[row]));
        self.set_origin(row, [p[0] - t[0], p[1] - t[1], p[2] - t[2]]);
        self.forget_boxes();
        self.sync(&[row], intact, writes);
        self.publish(&[row]);
        true
    }
}
