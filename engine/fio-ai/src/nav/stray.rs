//! Straying (Rust only; owner, 2026-12-26; PARITY.md, "Navigation"): a
//! monster with `strays` over 0 takes its route as something to stay near,
//! not as a rail. Now and then it goes a stretch of its own, over floor its
//! body can walk, and then looks for its way again from there: straight on
//! if it can, else by the nearest nodes. So whoever is lost or stuck is
//! brought back by the navigation, and only they need it.
//!
//! What it does is drawn from its UUID and the tick: nothing to save but the
//! stretch it is on, and the same with any number of threads.

use super::*;
use fio_dice::Random;

/// A stretch: where to, if it is on one, and until which tick it is, or
/// keeps to its route.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Stretch {
    pub to: Option<P3>,
    pub until: u64,
}

/// How long a stretch is, in units,
const SHORT: f64 = 160.0;
const LONG: f64 = 420.0;
/// and in ticks at most.
const LASTS: u64 = 90;
/// Held up for so long, it gives one up.
const HELD_SECONDS: f64 = 0.4;
/// This near where it goes it goes there.
const THERE: f64 = 224.0;
/// How much farther from its route's next place one may lead.
const ASTRAY: f64 = 96.0;
/// A ledge lower than this it might not get up again.
const DROP: f64 = 24.0;
const TRIES: usize = 3;

impl MonsterAi {
    /// Where the monster goes in this tick instead of on its way.
    pub(super) fn nav_stray(
        &self,
        cx: &Cx,
        nav: &mut Nav,
        f: &mut Follow,
        who: Who<'_>,
        feet: P3,
        strays: u8,
    ) -> Option<P3> {
        let next = match &f.going {
            Going::AsEver | Going::Route { leg: Some(_), .. } => {
                f.stray.to = None;
                return None;
            }
            Going::Straight => None,
            // The one after the next, when that is all but reached.
            Going::Route { to, hops, at, .. } => {
                let then = hops.get(*at as usize).map(|h| h.to);
                Some((*to, then)).filter(|n| n.0 != NONE)
            }
        };
        let (tick, up) = (nav.tick, who.up);
        if let Some(to) = f.stray.to {
            if tick < f.stray.until && flat(up, to, feet) > ARRIVE && f.held < HELD_SECONDS {
                return Some(to);
            }
            // From here to the route again, for a while.
            let keeps = 8 + 60 * u64::from(100 - strays.min(100)) / 100;
            f.stray = Stretch {
                to: None,
                until: tick + keeps,
            };
            f.look = tick;
            return None;
        }
        if tick < f.stray.until || flat(up, feet, f.goal) < THERE {
            return None;
        }
        let id = cx
            .world
            .things
            .row(who.monster)
            .map(|r| cx.world.things.ids[r].to_string());
        let mut dice = Random::stream(tick, id.as_deref().unwrap_or_default());
        f.stray.until = tick + 30;
        if !dice.chance(f64::from(strays) / 100.0) {
            return None;
        }
        let ahead = match next {
            None => f.goal,
            Some((to, then)) => {
                let places = &nav.ready(f.mesh, who.opens).graph.places;
                let near = places[to as usize];
                then.filter(|_| flat(up, near, feet) < SHORT)
                    .map_or(near, |n| places[n as usize])
            }
        };
        let (own, there) = (turn::local(up, feet), turn::local(up, ahead));
        let (dx, dz) = (there[0] - own[0], there[2] - own[2]);
        let far = (dx * dx + dz * dz).sqrt();
        if far < 1.0 {
            return None;
        }
        let live = live_of(cx);
        let body = &nav.bodies[f.mesh][usize::from(who.flying)];
        for _ in 0..TRIES {
            let side = if dice.chance(0.5) { 1.0 } else { -1.0 };
            let turn = side * dice.between(0.35, 1.45);
            let long = dice.between(SHORT, LONG);
            let (s, c) = (det::sin(turn), det::cos(turn));
            let higher = if who.flying {
                dice.between(-96.0, 96.0)
            } else {
                0.0
            };
            let to = [
                own[0] + (dx * c - dz * s) / far * long,
                own[1] + higher,
                own[2] + (dx * s + dz * c) / far * long,
            ];
            let to = turn::world(up, to);
            if flat(up, to, ahead) > far + ASTRAY {
                continue;
            }
            let foot = |at| Foot { at, up };
            let way = body::way(&live, body, foot(feet), foot(to), false);
            if way.clear && way.doors.is_empty() && way.drop <= DROP {
                f.stray = Stretch {
                    to: Some(to),
                    until: tick + LASTS,
                };
                return f.stray.to;
            }
        }
        None
    }
}
