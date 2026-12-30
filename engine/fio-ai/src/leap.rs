//! Rocket jumps (Rust only; owner, 2026-12-27): a walker with a rocket
//! launcher gets up to a ledge by a rocket at its own feet, as a player can.
//!
//! Where one can drop from a ledge its navigation has a one-way link; whoever
//! wants to get up there, and has the `rocket_jumps` (a percentage), a rocket
//! to spare and the health, goes that way the other way round. The rocket is
//! a real one: it costs what a rocket costs, and hurts who stands about.
//! How high and how fast is what the same rocket does for a player.

use std::collections::HashMap;

use fio_math::Vec3;
use fio_nav::{LinkKind, Navigation, P3};
use fio_physics::gravity_volumes::AFFECTS_MONSTERS;
use fio_world::{Handle, World};

use crate::ai::{pos64, set_pos, v3, Cx, MonsterAi};

/// The least and the most a ledge is over who jumps, in units, and the
/// farthest off it is.
const LEAST: f64 = 60.0;
pub const HIGHEST: f64 = 335.0;
const FARTHEST: f64 = 430.0;
/// From how far round the foot of the drop one jumps.
const ROUND: f64 = 160.0;
/// How wide it is in the air: a player's width.
const SLIM: f64 = 32.0;
/// How far over the ledge it flies.
const OVER: f64 = 40.0;
/// The seconds from the shot to the blast.
const FUSE: f64 = 0.1;
/// The health it keeps.
const KEEPS: i64 = 30;
/// Ticks until it thinks of it again: having jumped, and having not.
const RESTS: u64 = 480;
const THINKS: u64 = 90;

/// One on its way up.
#[derive(Clone, Debug)]
pub(crate) struct Leap {
    who: Handle,
    mesh: usize,
    from: P3,
    to: P3,
    /// Up at first, units a second; and what pulls it down.
    up: f64,
    pull: f64,
    /// Seconds since the blast (before it: under 0), and until it lands.
    t: f64,
    takes: f64,
    /// When it begins to go over as well.
    over: f64,
}

impl Leap {
    fn new(who: Handle, mesh: usize, from: P3, to: P3, pull: f64, late: f64) -> Leap {
        let up = (2.0 * pull * (to[1] - from[1] + OVER)).sqrt();
        let takes = up / pull + (2.0 * OVER / pull).sqrt();
        let t = -FUSE;
        // As it comes level with the ledge, or that share of the way there.
        let over = (takes - 2.0 * (2.0 * OVER / pull).sqrt()).max(0.0) * late;
        Leap {
            who,
            mesh,
            from,
            to,
            up,
            pull,
            t,
            takes,
            over,
        }
    }

    fn at(&self, t: f64) -> P3 {
        if t >= self.takes {
            return self.to;
        }
        let t = t.max(0.0);
        let k = ((t - self.over) / (self.takes - self.over)).max(0.0);
        let along = |i: usize| self.from[i] + (self.to[i] - self.from[i]) * k;
        let y = self.from[1] + self.up * t - 0.5 * self.pull * t * t;
        [along(0), y, along(2)]
    }
}

/// Per mesh: the foot and the edge of the drops one could jump up.
pub(crate) fn ledges(doc: &Navigation) -> Vec<Vec<(P3, P3)>> {
    let of = |m: &fio_nav::Mesh| {
        let at: HashMap<&str, P3> = (m.nodes.iter())
            .filter(|n| n.on && n.up == 0)
            .map(|n| (&n.id[..], n.pos))
            .collect();
        let drops = (m.links.iter()).filter(|l| l.on && l.one_way && l.kind == LinkKind::Drop);
        drops
            .filter_map(|l| Some((*at.get(&l.b[..])?, *at.get(&l.a[..])?)))
            .filter(|(foot, edge)| (LEAST..=HIGHEST).contains(&(edge[1] - foot[1])))
            .collect()
    };
    doc.meshes.iter().map(of).collect()
}

fn flat(a: P3, b: P3) -> f64 {
    fio_math::det::hypot(a[0] - b[0], a[2] - b[2])
}

impl MonsterAi {
    /// It is in the air of its own rocket.
    pub fn leaps(&self, monster: Handle) -> bool {
        self.leaps.iter().any(|l| l.who == monster)
    }

    /// Those on their way up, a tick on.
    pub(crate) fn leap_tick(&mut self, cx: &mut Cx, delta: f64) {
        let mut all = std::mem::take(&mut self.leaps);
        all.retain_mut(|l| {
            if cx.world.things.row(l.who).is_none() || self.fact(cx.world, l.who).dead {
                return false;
            }
            // (It was put somewhere else.)
            if flat(pos64(cx.world, l.who), l.at(l.t)) > 100.0 {
                return false;
            }
            l.t += delta;
            let [x, y, z] = l.at(l.t);
            let half = self.half_height(cx.world, l.who);
            let fits = || self.has_room(cx, l.mesh, half, v3(x, y + half + 2.0, z), SLIM - 4.0);
            if l.t > 0.0 && l.t < l.takes && !fits() {
                return false; // something has moved into its way: it falls
            }
            set_pos(cx.world, l.who, [x, y + half, z]);
            if let Some(st) = self.states.get_mut(&l.who) {
                st.vel_y = 0.0;
            }
            l.t < l.takes
        });
        self.leaps = all;
    }

    /// Whether `monster`, its middle at `here` and on its way to `goal`, goes
    /// up to a ledge by a rocket now.
    pub(crate) fn leap_up(
        &mut self,
        cx: &mut Cx,
        monster: Handle,
        mesh: usize,
        here: Vec3,
        goal: Vec3,
    ) -> bool {
        let f = self.fact(cx.world, monster);
        if f.rocket_jumps == 0 || f.flying || cx.gravity > -100.0 || self.gravity.current.is_some()
        {
            return false;
        }
        let Some(nav) = self.nav.as_ref() else {
            return false;
        };
        let tick = nav.tick;
        if self.leap_rest.get(&monster).is_some_and(|t| *t > tick) {
            return false;
        }
        let half = f.sprite_height / 2.0;
        let feet = [here.x as f64, here.y as f64 - half, here.z as f64];
        let goal = [goal.x as f64, goal.y as f64 - half, goal.z as f64];
        if goal[1] < feet[1] + LEAST {
            return false;
        }
        let fits = |&&(foot, edge): &&(P3, P3)| {
            let high = edge[1] - feet[1];
            (foot[1] - feet[1]).abs() < 24.0
                && flat(foot, feet) < ROUND
                && (LEAST..=HIGHEST).contains(&high)
                && flat(edge, feet) < FARTHEST
                // It is up where it wants to be.
                && (goal[1] - edge[1]).abs() < 100.0
        };
        let ways = nav.ledges[mesh].iter().filter(fits);
        let near = ways.min_by(|a, b| flat(a.1, goal).total_cmp(&flat(b.1, goal)));
        let Some(&(_, edge)) = near else {
            return false;
        };
        // Here it may: it makes up its mind once, the same in every replay.
        self.leap_rest.insert(monster, tick + THINKS);
        let mixed = (tick ^ (u64::from(monster.slot) << 32)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        if (mixed >> 33) % 100 >= u64::from(f.rocket_jumps) {
            return false;
        }
        let stock = self.stock(cx.world, monster);
        let Some(shot) = cx.host.launcher(&stock) else {
            return false;
        };
        let Some(flight) = shot.flight else {
            return false;
        };
        let costs = shot.damage / 2 + 1;
        if stock.health() < costs + KEEPS {
            return false;
        }
        // A gravity volume on the way up that holds a player down holds it, too.
        let volumes = cx.host.gravity_volumes().filter(|v| v.active);
        let pulled = |x: f64, y: f64, z: f64| {
            volumes.is_some_and(|v| v.gravity_at(cx.grid, x, y, z, AFFECTS_MONSTERS).volume.is_some())
        };
        let free = |leap: &Leap| {
            (1..=20).all(|i| {
                let [x, y, z] = leap.at(leap.takes * f64::from(i) / 20.0);
                !pulled(x, y + half, z) && self.has_room(cx, mesh, half, v3(x, y + half + 2.0, z), SLIM)
            })
        };
        let leaps =
            [0.0, 0.5, 1.0].map(|late| Leap::new(monster, mesh, feet, edge, -cx.gravity, late));
        let Some(leap) = leaps.into_iter().find(free) else {
            return false;
        };
        // The rocket: at its own feet, a little behind.
        let far = flat(edge, feet).max(1.0);
        let back = |i: usize| feet[i] - (edge[i] - feet[i]) / far * 12.0;
        let floor = v3(back(0), feet[1] - 8.0, back(2));
        self.spawn_monster_projectile(cx, monster, floor, shot.damage, None, Some(flight), shot.id);
        self.spend_rockets(cx, monster, shot.ammo);
        cx.host.queue_sound(&shot.sound, 0.6, monster);
        self.state_for(cx.world, monster).shoot_timer = shot.interval;
        self.leap_rest.insert(monster, tick + RESTS);
        self.leaps.push(leap);
        true
    }

    /// Thrown up at `speed` by what went off under it.
    pub fn throw_up(&mut self, world: &World, monster: Handle, speed: f64, most: f64) {
        if !(speed > 0.0) || self.fact(world, monster).flying || self.leaps(monster) {
            return;
        }
        let st = self.state_for(world, monster);
        st.vel_y = (st.vel_y.max(0.0) + speed).min(most);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_leap_comes_down_on_its_ledge_from_above() {
        let who = Handle { slot: 1, gen: 1 };
        let (from, to) = ([0.0, 10.0, 0.0], [300.0, 330.0, 40.0]);
        let l = Leap::new(who, 0, from, to, 800.0, 1.0);
        assert_eq!((l.at(-0.05), l.at(l.takes)), (from, to));
        let near = l.at(l.takes - 1e-6);
        assert!((0..3).all(|k| (near[k] - to[k]).abs() < 0.01), "{near:?}");
        let top = (0..100)
            .map(|i| l.at(l.takes * f64::from(i) / 100.0)[1])
            .fold(0.0, f64::max);
        assert!((top - 370.0).abs() < 1.0, "{top}");
        // (Up beside the ledge first.)
        let level = (0..1000)
            .map(|i| l.at(l.takes * f64::from(i) / 1000.0))
            .find(|p| p[1] >= 330.0);
        assert!(level.unwrap()[0] < 1.0, "{level:?}");
        // No faster than the same rocket makes a player who jumps with it.
        let most = Leap::new(who, 0, [0.0; 3], [0.0, HIGHEST, 0.0], 800.0, 0.0);
        assert!(most.up < 790.0, "{}", most.up);
    }
}
