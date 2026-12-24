//! `engine/monster_ai.py`'s monsters and portals: walking through an open
//! pair (`_portal_transit`, `_carry_monster`), an open entrance's mouth as a
//! way through its wall (`_mouth_clear`), a shot's two legs
//! (`_portal_shot_legs`, `_portal_projectile_aim`, `_straight_shot_clear`)
//! and a portal-aware monster's way to its PathNode (`_portal_patrol_aim`,
//! `_portal_patrol_stuck`, `_portal_route_search`, `_portal_goal_point`).
//!
//! With no pair open ([`PortalSight::is_empty`], Python's `None`) none of it
//! runs. Python records a wall test's refusal by a mouth in
//! `_mouth_refused` / `_way_refused`; here the tests hand it back
//! ([`Wall::refused`]).

use fio_geometry::kinds::PASS_MONSTERS;
use fio_math::{det, Vec3};
use fio_physics::portal_holes::HOLE_FRONT;
use fio_physics::SpatialGrid;
use fio_world::Handle;

use crate::ai::{glen, pos32, pos64, props, set_pos_v, v3, Cx, MonsterAi};
use crate::constants::*;
use crate::facing::face_direction;
use crate::gravity::each_box;
use crate::portal_sight::PortalSight;
use crate::props::{get_f64_or, monster_type, radians, truthy};
use crate::roll::Queue;

/// Above a monster's position, the point its way into a portal's mouth is
/// judged at: half its 128-unit wall-test box.
pub const PORTAL_MOUTH_RISE: f64 = 64.0;
/// How near an open entrance's mouth a monster is followed, tick to tick,
/// to see it cross.
pub const PORTAL_NEAR: f64 = 100.0 + 64.0 + 32.0;
/// `PORTAL_GOAL_DEPTH`, `PORTAL_GOAL_APPROACH`, `PORTAL_LEG_OFF`,
/// `PORTAL_GOAL_WALL`.
pub const PORTAL_GOAL_DEPTH: f64 = MONSTER_WALL_MARGIN + 64.0;
pub const PORTAL_GOAL_APPROACH: f64 = MONSTER_WALL_MARGIN + 32.0;
pub const PORTAL_LEG_OFF: f64 = 1.0;
pub const PORTAL_GOAL_WALL: f64 = 0.7;

/// The two physical segments of a shot through a pair: eye -> entrance,
/// exit -> target.
pub type ShotLegs = [(Vec3, Vec3); 2];

/// A wall test's answer: whether the body is blocked, and whether an open
/// entrance's mouth refused it (reaching the opening but not taken at its
/// point, or in the mouth and still meeting a solid there).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Wall {
    pub blocked: bool,
    pub refused: bool,
}

/// `state['_portal_goal']`: the pair a monster walks through for a PathNode,
/// kept by portal (`k` is its index in the table `sight`).
#[derive(Clone, Debug, PartialEq)]
pub struct PortalGoal {
    pub node: String,
    pub entrance: Handle,
    pub exit: Handle,
    pub k: usize,
    pub sight: u64,
}

/// What a route search answered for: the node, where it stood and the sight
/// table (`None`: no pair open).
pub type PortalKey = (String, [f64; 3], Option<u64>);

#[inline]
fn d3(v: Vec3) -> [f64; 3] {
    [v.x as f64, v.y as f64, v.z as f64]
}

#[inline]
fn g3(v: [f64; 3]) -> Vec3 {
    v3(v[0], v[1], v[2])
}

/// `_portal_point(x, y, z)`: the point of a monster that walks through a
/// portal.
#[inline]
pub(crate) fn portal_point(p: [f64; 3]) -> [f64; 3] {
    [p[0], p[1] + PORTAL_MOUTH_RISE, p[2]]
}

/// `_mouth_clear(sight, x, y, z, margin)`: for a monster box in an open
/// entrance's mouth, whether it meets nothing but the wall the portal opens
/// (`Ok(true)`: clear); `Err(refused)` when it is in no mouth.
pub(crate) fn mouth_clear(
    sight: &PortalSight,
    grid: &SpatialGrid,
    [mx, my, mz]: [f64; 3],
    margin: f64,
) -> Result<bool, bool> {
    let m = sight.mouths([mx, my + PORTAL_MOUTH_RISE, mz], margin + PORTAL_MOUTH_RISE);
    if m.pairs.is_empty() {
        return Err(m.refused);
    }
    let lo = [mx - margin, my, mz - margin];
    let hi = [mx + margin, my + 128.0, mz + margin];
    Ok(!each_box(grid, &lo, &hi, |b, _| {
        hi[0] > b[0]
            && lo[0] < b[3]
            && hi[1] > b[1]
            && lo[1] < b[4]
            && hi[2] > b[2]
            && lo[2] < b[5]
            && m.pairs
                .iter()
                .all(|&k| sight.front(k as usize, b) > HOLE_FRONT)
    }))
}

impl MonsterAi {
    /// `_monster_overlaps_wall(x, y, z, MONSTER_WALL_MARGIN)`: an open
    /// portal's mouth is a way through its wall.
    pub(crate) fn wall_test(&self, cx: &Cx, x: f64, y: f64, z: f64) -> Wall {
        let mut refused = false;
        if !self.portal_sight.is_empty() {
            match mouth_clear(&self.portal_sight, cx.grid, [x, y, z], MONSTER_WALL_MARGIN) {
                Ok(clear) => {
                    return Wall {
                        blocked: !clear,
                        refused: !clear,
                    }
                }
                Err(r) => refused = r,
            }
        }
        Wall {
            blocked: cx
                .grid
                .overlaps_wall(x, y, z, MONSTER_WALL_MARGIN, PASS_MONSTERS),
            refused,
        }
    }

    // -- walking through --------------------------------------------------------

    /// `_portal_transit(monsters)`: each monster whose middle crossed an
    /// open entrance's aperture front to back since last tick is taken
    /// through it. Followed only near an open entrance.
    pub(crate) fn portal_transit(&mut self, cx: &mut Cx) {
        if self.portal_sight.is_empty() || self.roll.monsters().is_empty() {
            self.portal_sides.clear();
            return;
        }
        // The table's positions (as this tick left them): the broad phase.
        let tabled = self.table.rows_read != 0;
        self.sync(cx.world);
        // Who stands about an entrance, and who is not where the table has it.
        let mut about = self.roll.waiting(Queue::Displaced).to_vec();
        for (k, pair) in self.portal_sight.pairs.iter().enumerate() {
            let [w, h] = [pair.w2, pair.h2].map(|v| v + PORTAL_NEAR);
            let reach = (w * w + h * h + PORTAL_NEAR * PORTAL_NEAR).sqrt();
            let at = self.portal_sight.entrance_point(k, [0.0; 3]);
            self.roll.living.near(at, reach, |h| about.push(h.row));
        }
        about.sort_unstable();
        about.dedup();
        about.retain(|&row| self.roll.living.holds(row as usize));
        let mut sides = std::mem::take(&mut self.portal_sides_next);
        sides.clear();
        let mut carried: Vec<Handle> = Vec::new();
        for i in about.into_iter().map(|row| row as usize) {
            let monster = self.roll.monsters()[i];
            let wide = portal_point(if tabled {
                self.table.pos[i]
            } else {
                pos64(cx.world, monster)
            });
            for k in 0..self.portal_sight.pairs.len() {
                if !self.portal_sight.near(k, wide, PORTAL_NEAR) {
                    continue;
                }
                let centre = portal_point(pos64(cx.world, monster));
                let [x, y, z] = self.portal_sight.local(k, centre);
                let pair = &self.portal_sight.pairs[k];
                // By entrance, not by k: the table is made again as pairs
                // open and close.
                let key = (monster, pair.entrance);
                let was = self.portal_sides.get(&key).copied();
                if was.is_some_and(|w| w >= 0.0)
                    && 0.0 > z
                    && x.abs() <= pair.w2
                    && y.abs() <= pair.h2
                {
                    self.carry_monster(cx, monster, k, centre);
                    carried.push(monster);
                    break; // once a pass: it stands elsewhere now
                }
                sides.insert(key, z);
            }
        }
        if !carried.is_empty() {
            // Sides seen before a monster was carried are not where it is:
            // each entrance near where it stands now sees it afresh.
            sides.retain(|key, _| !carried.contains(&key.0));
            for &monster in &carried {
                let at = portal_point(pos64(cx.world, monster));
                for (k, pair) in self.portal_sight.pairs.iter().enumerate() {
                    if self.portal_sight.near(k, at, PORTAL_NEAR) {
                        sides.insert((monster, pair.entrance), self.portal_sight.local(k, at)[2]);
                    }
                }
            }
        }
        std::mem::swap(&mut self.portal_sides, &mut sides);
        self.portal_sides_next = sides;
    }

    /// `_carry_monster(monster, sight, k, centre)`: out of pair `k`'s exit
    /// clear of its wall, facing the way it went in, turned through.
    fn carry_monster(&mut self, cx: &mut Cx, monster: Handle, k: usize, centre: [f64; 3]) {
        let out = self
            .portal_sight
            .carry(k, centre, MONSTER_WALL_MARGIN + 8.0);
        let mut at = v3(out[0], out[1] - PORTAL_MOUTH_RISE, out[2]);
        if monster_type(props(cx.world, monster)) == "flying" {
            at = self.floor_clamp(cx, monster, at); // never into the exit's floor
        }
        set_pos_v(cx.world, monster, at);
        let a = radians(get_f64_or(props(cx.world, monster), "angle", 0.0));
        let d = self
            .portal_sight
            .carry_dir(k, [det::sin(a), 0.0, det::cos(a)]);
        face_direction(cx.world, monster, d[0], d[2]);
        // Through: the way it was going for its PathNode is done.
        self.drop_portal_goal_if_any(monster, true);
        self.nav_through(monster);
        if let Some(i) = self.knockback.iter().position(|e| e.0 == monster) {
            let (_, x, z) = self.knockback[i];
            let v = self.portal_sight.carry_dir(k, [x, 0.0, z]);
            self.knockback[i].1 = v[0];
            self.knockback[i].2 = v[2];
        }
        let pair = &self.portal_sight.pairs[k];
        cx.host
            .monster_through_portal(monster, pair.entrance, pair.exit);
    }

    // -- shooting through ---------------------------------------------------------

    /// `_portal_shot_legs(sight, k, eye, target_eye)`: the two legs of a
    /// clear shot at a target eye seen through pair `k`.
    pub(crate) fn portal_shot_legs(
        &self,
        cx: &Cx,
        k: usize,
        eye: Vec3,
        target_eye: Vec3,
    ) -> Option<ShotLegs> {
        let image = self.portal_sight.image(k, d3(target_eye));
        self.clear_legs(cx, k, eye, image, target_eye)
    }

    /// The legs of the line `eye -> image` through pair `k` and on to
    /// `target`, both clear.
    pub(crate) fn clear_legs(
        &self,
        cx: &Cx,
        k: usize,
        eye: Vec3,
        image: [f64; 3],
        target: Vec3,
    ) -> Option<ShotLegs> {
        let (a, b) = self.portal_sight.through(k, d3(eye), image)?;
        let (at_a, at_b) = (g3(a), g3(b));
        (cx.grid.has_line_of_sight(eye, at_a, true)
            && cx.grid.has_line_of_sight(at_b, target, true))
        .then_some([(eye, at_a), (at_b, target)])
    }

    /// `_portal_projectile_aim(k, eye, centre)`: where a projectile crosses
    /// pair `k`'s entrance on its way to the target's hit sphere.
    pub(crate) fn portal_projectile_aim(
        &self,
        cx: &Cx,
        k: usize,
        eye: Vec3,
        centre: [f64; 3],
    ) -> Option<Vec3> {
        if k >= self.portal_sight.pairs.len() {
            return None;
        }
        let image = self.portal_sight.image(k, centre);
        self.clear_legs(cx, k, eye, image, g3(centre))
            .map(|legs| legs[0].1)
    }

    /// `_straight_shot_clear(pos, target_pos, eye, target_eye)`: in sight
    /// range and in plain sight.
    pub(crate) fn straight_shot_clear(
        &self,
        cx: &Cx,
        pos: Vec3,
        target_pos: Vec3,
        eye: Vec3,
        target_eye: Vec3,
    ) -> bool {
        let (p, t) = (d3(pos), d3(target_pos));
        let d = [p[0] - t[0], p[1] - t[1], p[2] - t[2]];
        d[0] * d[0] + d[1] * d[1] + d[2] * d[2] <= MONSTER_SIGHT_RANGE * MONSTER_SIGHT_RANGE
            && cx.grid.has_line_of_sight(eye, target_eye, true)
    }

    // -- through a pair to a PathNode (Monster `portal_aware`) ----------------------

    /// This table's generation, `None` with no pair open.
    fn sight_generation(&self) -> Option<u64> {
        (!self.portal_sight.is_empty()).then_some(self.portal_sight.generation)
    }

    /// `if ai._portal_goals and id(monster) in ai._portal_goals:
    /// _drop_portal_goal(...)`. `transited`: it went through.
    pub(crate) fn drop_portal_goal_if_any(&mut self, monster: Handle, transited: bool) {
        if !self.portal_goals.is_empty() && self.portal_goals.contains(&monster) {
            self.drop_portal_goal(monster, transited);
        }
    }

    /// `_drop_portal_goal(monster, state, why)`.
    fn drop_portal_goal(&mut self, monster: Handle, transited: bool) {
        self.portal_goals.remove(&monster);
        if let Some(st) = self.states.get_mut(&monster) {
            st.portal_goal = None;
            if transited {
                // Seen afresh from the exit.
                st.portal_checked = None;
            }
        }
    }

    /// Whether the patrol does any portal work for `monster` this tick.
    pub(crate) fn portal_work(&self, cx: &Cx, monster: Handle) -> bool {
        (!self.portal_sight.is_empty() && truthy(props(cx.world, monster), "portal_aware"))
            || (!self.portal_goals.is_empty() && self.portal_goals.contains(&monster))
    }

    /// `_portal_patrol_aim(...)`: where a portal-aware monster walks for the
    /// PathNode `node` instead of straight at it; `None`: no pair to go
    /// through, or the node is in plain sight.
    pub(crate) fn portal_patrol_aim(
        &mut self,
        cx: &Cx,
        monster: Handle,
        node: Handle,
        name: &str,
        m_pos: Vec3,
        flying: bool,
    ) -> Option<Vec3> {
        let aware = truthy(props(cx.world, monster), "portal_aware");
        let mut goal = self
            .states
            .get_mut(&monster)
            .and_then(|s| s.portal_goal.take());
        if let Some(g) = &mut goal {
            let keep = match self.sight_generation() {
                None => false,
                Some(_) if g.node != name || !aware => false,
                Some(now) if g.sight != now => {
                    match self.portal_sight.index_of(g.entrance, g.exit) {
                        Some(k) => {
                            g.sight = now;
                            g.k = k;
                            true
                        }
                        None => false,
                    }
                }
                Some(_) => true,
            };
            if !keep {
                goal = None;
            }
        }
        if goal.is_none() {
            self.portal_goals.remove(&monster);
            let generation = self.sight_generation()?;
            if !aware {
                return None;
            }
            let key = (name.to_string(), pos64(cx.world, node), Some(generation));
            let st = self.states.get_mut(&monster)?;
            if st.portal_checked.as_ref() == Some(&key) {
                return None; // nothing changed since the last search
            }
            st.portal_checked = Some(key);
            goal = self.portal_route_search(cx, monster, node, name, m_pos, flying);
        }
        let goal = goal?;
        let at = self.portal_goal_point(cx, monster, goal.k, m_pos, flying);
        self.states.get_mut(&monster)?.portal_goal = Some(goal);
        Some(at)
    }

    /// `_portal_patrol_stuck(...)`: a route being walked is given up;
    /// otherwise one is searched for, once for this node and table. True:
    /// it has one now.
    pub(crate) fn portal_patrol_stuck(
        &mut self,
        cx: &Cx,
        monster: Handle,
        node: Handle,
        name: &str,
        m_pos: Vec3,
        flying: bool,
    ) -> bool {
        let generation = self.sight_generation();
        let key = (name.to_string(), pos64(cx.world, node), generation);
        let had = self
            .states
            .get(&monster)
            .is_some_and(|s| s.portal_goal.is_some());
        if had {
            self.drop_portal_goal(monster, false);
        }
        let Some(st) = self.states.get_mut(&monster) else {
            return false;
        };
        if !had {
            let aware = truthy(props(cx.world, monster), "portal_aware");
            if generation.is_none() || !aware || st.portal_stuck.as_ref() == Some(&key) {
                return false;
            }
        }
        st.portal_checked = Some(key.clone());
        st.portal_stuck = Some(key);
        if had {
            return false;
        }
        let goal = self.portal_route_search(cx, monster, node, name, m_pos, flying);
        let found = goal.is_some();
        if let Some(st) = self.states.get_mut(&monster) {
            st.portal_goal = goal;
        }
        found
    }

    /// `_portal_route_search(...)`: the pair `monster` sees `node` through
    /// when it does not see it straight (the caller stores it).
    fn portal_route_search(
        &mut self,
        cx: &Cx,
        monster: Handle,
        node: Handle,
        name: &str,
        m_pos: Vec3,
        flying: bool,
    ) -> Option<PortalGoal> {
        self.portal_route_checks += 1;
        let up = match self.gravity.current {
            None => Vec3::new(0.0, 1.0, 0.0),
            Some(g) => g3(self.g_up(g)),
        };
        let rise = monster_eye_rise(props(cx.world, monster)) as f32;
        let eye = m_pos + up * rise;
        let node_eye = pos32(cx.world, node) + up * rise;
        if cx.grid.has_line_of_sight(eye, node_eye, true) {
            return None; // in plain sight: the ordinary way
        }
        let mut best: Option<(f64, usize)> = None;
        for (k, pair) in self.portal_sight.pairs.iter().enumerate() {
            let (na, nb) = (pair.a_basis[2], pair.b_basis[2]);
            if !flying {
                let u = d3(up);
                if (na[0] * u[0] + na[1] * u[1] + na[2] * u[2]).abs() >= PORTAL_GOAL_WALL {
                    continue; // in a floor or ceiling: not walked into
                }
            }
            let image = self.portal_sight.image(k, d3(node_eye));
            let Some((a, b)) = self.portal_sight.through(k, d3(eye), image) else {
                continue; // the line to the node's image misses it
            };
            // Each leg from just off the portal's face: the wall it stands
            // in is not in the way of a leg that starts on it.
            let at_a = g3(a) + g3(na) * PORTAL_LEG_OFF as f32;
            let at_b = g3(b) + g3(nb) * PORTAL_LEG_OFF as f32;
            if !(cx.grid.has_line_of_sight(eye, at_a, true)
                && cx.grid.has_line_of_sight(at_b, node_eye, true))
            {
                continue;
            }
            // (`glm.length` floats, added as Python's doubles.)
            let d = glen(at_a - eye) as f64 + glen(node_eye - at_b) as f64;
            if best.is_none_or(|(least, _)| d < least) {
                best = Some((d, k));
            }
        }
        let (_, k) = best?;
        self.portal_goals.insert(monster);
        let pair = &self.portal_sight.pairs[k];
        Some(PortalGoal {
            node: name.to_string(),
            entrance: pair.entrance,
            exit: pair.exit,
            k,
            sight: self.portal_sight.generation,
        })
    }

    /// `_portal_goal_point(monster, goal, m_pos, mtype)`: just behind the
    /// aperture, across from where the monster stands; first in front of it
    /// when it stands beside it.
    fn portal_goal_point(
        &self,
        cx: &Cx,
        monster: Handle,
        k: usize,
        m_pos: Vec3,
        flying: bool,
    ) -> Vec3 {
        let pair = &self.portal_sight.pairs[k];
        let [x, y, z] = self.portal_sight.local(k, portal_point(d3(m_pos)));
        let width = match props(cx.world, monster).get("sprite_width") {
            Some(v) if v.truthy() => crate::props::py_float(v).unwrap_or(64.0),
            _ => 64.0,
        };
        let half = (width * 0.5).min(pair.w2);
        let allowed = (pair.w2 - half).max(0.0);
        let clamp = |v: f64, r: f64| (-r).max(r.min(v));
        let across = clamp(x, allowed);
        let mut up = y;
        if flying {
            up = clamp(y, (pair.h2 - PORTAL_MOUTH_RISE).max(0.0));
        }
        let out = if (x - across).abs() > 8.0 && z > 0.0 {
            PORTAL_GOAL_APPROACH
        } else {
            -PORTAL_GOAL_DEPTH
        };
        let p = self.portal_sight.entrance_point(k, [across, up, out]);
        v3(p[0], p[1] - PORTAL_MOUTH_RISE, p[2])
    }
}
