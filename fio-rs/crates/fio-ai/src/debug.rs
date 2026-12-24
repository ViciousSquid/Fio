//! What the Monster Debug window watches (`monster_debug_active`): each
//! awake monster's line of sight to its target, and its decisions as lines
//! for the Debug Console.
//!
//! Python's debug view sends every monster down the per-monster path and
//! notes the lines there. Here the lines are worked out after the tick, from
//! the state it left: the tick is the same one, watched or not, and costs
//! nothing while nobody watches.

use fio_json::Value;
use fio_math::Vec3;
use fio_world::{Handle, World};

use crate::ai::{pos32, props, v3, Cx, MonsterAi};
use crate::constants::{monster_eye_rise, MONSTER_SIGHT_RANGE};
use crate::projectile::owner_handle;
use crate::props::{hunts_player, py_int, truthy};
use crate::table::{MODE_CHASE, TARGET_NONE};

/// What a sight line shows, by its colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sight {
    /// Green: nothing in the way.
    Clear,
    /// Red: something is.
    Blocked,
    /// Orange: clear, through a portal pair (its two legs).
    Portal,
    /// Orange: to the noise or place it goes to look at.
    Noise,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SightLine {
    pub from: Vec3,
    pub to: Vec3,
    pub sight: Sight,
}

/// Kept while the window shows sight lines.
#[derive(Debug, Default)]
pub struct Watch {
    /// The last tick's lines (`_debug_rays`).
    pub lines: Vec<SightLine>,
    /// What the monsters did since the lines were last taken
    /// (`debug_log("MonsterAI", ...)`).
    pub log: Vec<String>,
}

/// `properties.get('name', '?')`.
pub fn name_of(world: &World, h: Handle) -> String {
    props(world, h)
        .get("name")
        .map_or_else(|| "?".into(), fio_geometry::py::py_str)
}

/// `(%.0f, %.0f, %.0f)`.
pub(crate) fn at(p: [f64; 3]) -> String {
    format!("({:.0}, {:.0}, {:.0})", p[0], p[1], p[2])
}

impl MonsterAi {
    /// `monster_debug_active`: watch, or stop watching.
    pub fn set_watched(&mut self, on: bool) {
        if on != self.watch.is_some() {
            self.watch = on.then(Default::default);
        }
    }

    /// `if self.monster_debug_active: debug_log("MonsterAI", ...)`.
    pub(crate) fn note(&mut self, line: impl FnOnce() -> String) {
        if let Some(w) = &mut self.watch {
            // Nobody reads the console while the program is elsewhere.
            if w.log.len() < 1000 {
                w.log.push(line());
            }
        }
    }

    /// The monster this one goes for of its own accord: its row's target in
    /// the last tick, else (its tick was not a row's) searched for now.
    pub fn enemy_of(&self, world: &World, monster: Handle) -> Option<Handle> {
        let t = &self.table;
        match t.row_of.get(&monster) {
            Some(&r) if r < t.count && t.mode[r] == MODE_CHASE && t.target[r] > TARGET_NONE => {
                let row = usize::try_from(t.target[r]).ok()?; // else the player
                t.monsters.get(row).copied()
            }
            _ => {
                let foe = self.nearest_now(world, self.roll.row(monster)?, MONSTER_SIGHT_RANGE);
                foe.map(|row| self.roll.monsters()[row])
            }
        }
    }

    /// The sight lines as the tick left the monsters.
    pub(crate) fn watch_sight(&mut self, cx: &mut Cx) {
        let Some(mut watch) = self.watch.take() else {
            return;
        };
        watch.lines.clear();
        for row in 0..self.roll.monsters().len() {
            if self.roll.parked[row] {
                continue;
            }
            let h = self.roll.monsters()[row];
            self.hunt_for(cx, h);
            self.sight_of(cx, h, &mut watch.lines);
        }
        self.watch = Some(watch);
    }

    fn sight_of(&self, cx: &Cx, h: Handle, out: &mut Vec<SightLine>) {
        let p = props(cx.world, h);
        if !crate::supplies::about(cx.world, h) {
            return;
        }
        let me = pos32(cx.world, h);
        let noise = self.states.get(&h).and_then(|s| s.investigation.as_ref());
        if let Some(inv) = noise {
            let eye = v3(
                f64::from(me.x),
                f64::from(me.y) + monster_eye_rise(p),
                f64::from(me.z),
            );
            let [x, y, z] = inv.target;
            out.push(SightLine {
                from: eye,
                to: v3(x, y, z),
                sight: Sight::Noise,
            });
        }
        if cx.player.notarget || truthy(p, "non_hostile") {
            return;
        }
        // Its target, as `_update_monster` picks it.
        let named = match p.get("target_name") {
            Some(Value::Str(name)) if !name.is_empty() => cx.host.find_entity(cx.world, name),
            _ => None,
        };
        let turned_on = p.get("_aggro_target").and_then(py_int);
        let turned_on = turned_on
            .and_then(owner_handle)
            .filter(|&a| cx.world.things.row(a).is_some() && !truthy(props(cx.world, a), "dead"));
        let foe = || {
            let foe = self.nearest_now(cx.world, self.roll.row(h)?, MONSTER_SIGHT_RANGE);
            foe.map(|row| self.roll.monsters()[row])
        };
        let monster = match named {
            Some(_) => None,
            None => turned_on.or_else(foe),
        };
        if !hunts_player(p) && monster.is_none() {
            // An ally with nobody to fight, or sent somewhere: to there.
            if let Some(t) = named {
                let (eye, _) = self.eye_line(cx, h, me, me, None);
                let to = pos32(cx.world, t);
                let clear = cx.grid.has_line_of_sight(eye, to, true);
                let sight = if clear { Sight::Clear } else { Sight::Blocked };
                out.push(SightLine {
                    from: eye,
                    to,
                    sight,
                });
            }
            return;
        }
        let target = match (named, monster) {
            (Some(t), _) | (None, Some(t)) => pos32(cx.world, t),
            _ => cx.player.pos,
        };
        let (eye, target_eye) = match self.gravity_row_of(h) {
            Some(row) => self.gravity_eyes(cx, row, h, target, monster),
            None => self.eye_line(cx, h, me, target, monster),
        };
        let clear = |a: Vec3, b: Vec3| cx.grid.has_line_of_sight(a, b, true);
        let mut line = |from, to, sight| out.push(SightLine { from, to, sight });
        let seen = |ok: bool, how| if ok { how } else { Sight::Blocked };
        let d = |v: Vec3| [f64::from(v.x), f64::from(v.y), f64::from(v.z)];
        let Some((k, _)) = self.portal_sight.aim(d(me), d(target)) else {
            line(eye, target_eye, seen(clear(eye, target_eye), Sight::Clear));
            return;
        };
        // Through a portal pair: the two legs; straight, where they are
        // blocked and it is in plain sight.
        let image = self.portal_sight.image(k, d(target_eye));
        let legs = self.clear_legs(cx, k, eye, image, target_eye);
        if legs.is_none() && self.straight_shot_clear(cx, me, target, eye, target_eye) {
            line(eye, target_eye, Sight::Clear);
            return;
        }
        match self.portal_sight.through(k, d(eye), image) {
            Some((a, b)) => {
                let sight = seen(legs.is_some(), Sight::Portal);
                line(eye, v3(a[0], a[1], a[2]), sight);
                line(v3(b[0], b[1], b[2]), target_eye, sight);
            }
            // The eye line misses the aperture: red, at the image.
            None => line(eye, v3(image[0], image[1], image[2]), Sight::Blocked),
        }
    }
}
