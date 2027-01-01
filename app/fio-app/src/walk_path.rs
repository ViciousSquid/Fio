//! `--path "x,z;x,z,r;..."`: a player that walks by itself from place to
//! place, for films and measurements (`--ticks` too). Letters after a place:
//! `r` run, `b` backwards, `s` sideways, `j` jumping; `w90` waits there for 90
//! ticks. `--path-log FILE`: a line a tick, where the player and the drawn eye
//! are.

use fio_sim::session::Held;
use fio_sim::PlaySession;
use std::io::Write;

/// A place farther than this is on the other side of a portal: the one after
/// it is next.
const ELSEWHERE: f64 = 1200.0;
/// How near a place is reached, and how fast the walker turns (radians a
/// tick, at most and for its share of what is left).
const NEAR: f64 = 24.0;
const TURN: (f64, f64) = (0.045, 0.12);

#[derive(Default)]
pub(crate) struct WalkPath {
    to: std::collections::VecDeque<(f64, f64, String)>,
    waited: u32,
    pub(crate) log: Option<std::fs::File>,
}

impl WalkPath {
    pub(crate) fn read(text: &str) -> WalkPath {
        let place = |s: &str| {
            let mut v = s.split(',');
            let mut n = || v.next()?.parse().ok();
            let (x, z) = (n(), n());
            let keys = v.next().unwrap_or("").to_string();
            (x.zip(z)).map(|(x, z)| (x, z, keys))
        };
        let places = text.split([' ', ';']);
        WalkPath {
            to: places
                .map(|s| place(s).expect("--path: x,z;x,z,r;..."))
                .collect(),
            waited: 0,
            log: None,
        }
    }

    /// Turn the player towards the next place; the keys they hold.
    pub(crate) fn step(&mut self, s: &mut PlaySession) -> Option<Held> {
        let p = &mut s.players.body;
        let (dx, dz, keys) = loop {
            let (x, z, keys) = self.to.front()?;
            let (dx, dz) = (x - f64::from(p.pos.x), z - f64::from(p.pos.z));
            let away = dx.hypot(dz);
            let more = self.to.len() > 1;
            let wait = keys.split_once('w').and_then(|(_, n)| n.parse().ok());
            if away < NEAR && self.waited < wait.unwrap_or(0) {
                self.waited += 1;
                return Some(Held::default());
            }
            if away < NEAR || (away > ELSEWHERE && more) {
                self.to.pop_front();
                self.waited = 0;
                continue;
            }
            break (dx, dz, keys);
        };
        let key = |c| keys.contains(c);
        let (back, side) = (key('b'), key('s'));
        let mut want = dx.atan2(dz);
        want += match (back, side) {
            (true, _) => std::f64::consts::PI,
            (_, true) => std::f64::consts::FRAC_PI_2,
            _ => 0.0,
        };
        let turn = (want - p.angle + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU)
            - std::f64::consts::PI;
        p.angle += (turn * TURN.1).clamp(-TURN.0, TURN.0);
        // (Round the corner first when it is behind.)
        let go = turn.abs() < 1.2;
        Some(Held {
            forward: go && !back && !side,
            back: go && back,
            right: go && side,
            sprint: key('r'),
            attack: false,
            jump: key('j'),
            ..Held::default()
        })
    }

    pub(crate) fn note(&mut self, s: &PlaySession) {
        let Some(f) = &mut self.log else { return };
        let (p, e) = (&s.players.body, s.render_eye());
        let [x, y, z] = e.pos;
        let _ = writeln!(
            f,
            "{} {:.4} {:.4} {:.4} {x:.4} {y:.4} {z:.4} {:.5} {:.3} {:.3} {:.3} {}",
            s.ticks,
            p.pos.x,
            p.pos.y,
            p.pos.z,
            e.angle,
            p.velocity.x,
            p.velocity.y,
            p.velocity.z,
            p.on_ground
        );
    }
}
