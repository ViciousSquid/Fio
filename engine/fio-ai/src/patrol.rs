//! `engine/monster_ai.py`: the patrol along a chain of PathNodes
//! (`_update_monster_patrol`, `_advance_patrol_index`,
//! `_build_patrol_chain`, the detour search) and the PathNode accessors of
//! `editor/things.py::PathNode` it reads.
//!
//! A portal-aware monster's way through a pair is in [`crate::portals`]. Not
//! ported: the `debug_log("Pathfinding")` lines, which nothing in the
//! simulation reads.

use fio_json::Map;
use fio_math::Vec3;
use fio_world::{Handle, Kind};

use crate::ai::{disabled, glen, pop_prop, pos32, record_home, set_pos_v, Cx, MonsterAi};
use crate::constants::{MONSTER_DETOUR_RANGE, MONSTER_MOVE_SPEED, MONSTER_STUCK_THRESHOLD};
use crate::nav::Went;
use crate::props::{floor_i, get_f64_or};

/// `DETOUR_RETRY_TICKS`, `DETOUR_MEMO_CELL`.
pub const DETOUR_RETRY_TICKS: i64 = 30;
pub const DETOUR_MEMO_CELL: f64 = 32.0;

/// Where a monster has been told to walk (the console's `walkto`; Rust
/// only): an object's UUID, `!player`, or `x y z`. It goes when it has nobody
/// to fight and nothing to look into, and is taken away when it gets there.
pub const WALK_TO: &str = "walk_to";
/// How near is there: to a spot, and to something that has a body.
const WALKED_THERE: f64 = 24.0;
const WALKED_UP_TO: f64 = 96.0;

/// `x y z`, as [`WALK_TO`] and the console write a spot. Not one out of the
/// world.
pub fn place_of(text: &str) -> Option<[f64; 3]> {
    let mut n = text
        .split_whitespace()
        .map(|w| w.parse::<f64>().ok().filter(|v| v.is_finite()));
    let at = [n.next()??, n.next()??, n.next()??];
    (n.next().is_none() && fio_world::reach::in_world(at)).then_some(at)
}

/// `PathNode.get_radius()`.
pub fn node_radius(p: &Map) -> f64 {
    get_f64_or(p, "radius", 256.0)
}

/// `PathNode.get_wait_time()`.
pub fn node_wait_time(p: &Map) -> f64 {
    let v = get_f64_or(p, "wait_time", 0.0);
    if v > 0.0 {
        v
    } else {
        0.0
    }
}

/// `PathNode.get_speed()`.
pub fn node_speed(p: &Map) -> f64 {
    let v = match p.get("speed") {
        None => 1.0,
        Some(v) => match crate::props::py_float(v) {
            Some(f) => f,
            None => return 1.0,
        },
    };
    if v > 0.01 {
        v
    } else {
        0.01
    }
}

/// `PathNode.accepts_monster_type(mtype)`.
pub fn node_accepts(p: &Map, flying: bool) -> bool {
    let affects = match p.get("affects_type") {
        Some(fio_json::Value::Str(s)) => s.trim(),
        _ => "both",
    };
    if affects.eq_ignore_ascii_case("human") {
        !flying
    } else if affects.eq_ignore_ascii_case("flying") {
        flying
    } else {
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PatrolMode {
    Loop,
    PingPong,
    Once,
}

pub(crate) fn patrol_mode(s: &str) -> PatrolMode {
    if s.eq_ignore_ascii_case("ping_pong") {
        PatrolMode::PingPong
    } else if s.eq_ignore_ascii_case("once") {
        PatrolMode::Once
    } else {
        PatrolMode::Loop
    }
}

fn detour_cell(m_pos: Vec3) -> (i64, i64, i64) {
    (
        floor_i(m_pos.x as f64 / DETOUR_MEMO_CELL),
        floor_i(m_pos.y as f64 / DETOUR_MEMO_CELL),
        floor_i(m_pos.z as f64 / DETOUR_MEMO_CELL),
    )
}

impl MonsterAi {
    /// The chain's node at `idx`, resolved by name as Python does each tick.
    fn chain_node(&self, cx: &Cx, monster: Handle, idx: usize) -> Option<Handle> {
        let name = self.states.get(&monster)?.patrol_chain.get(idx)?;
        cx.host.find_path_node(cx.world, name)
    }

    /// `to_node, dist_to_node` from `m_pos` to `node`.
    fn toward(&self, cx: &Cx, node: Handle, m_pos: Vec3, flying: bool) -> (Vec3, f32) {
        let n_pos = pos32(cx.world, node);
        let to_node = if flying {
            n_pos - m_pos
        } else {
            self.ground_vec(n_pos, m_pos)
        };
        (to_node, glen(to_node))
    }

    /// `_update_monster_patrol(monster, state, mtype, delta)`.
    pub(crate) fn update_monster_patrol(
        &mut self,
        cx: &mut Cx,
        monster: Handle,
        flying: bool,
        delta: f64,
    ) {
        self.state_for(cx.world, monster);
        if self.walk_as_told(cx, monster, flying, delta) {
            return;
        }
        let f = self.fact(cx.world, monster);
        if !f.patrol {
            let st = self.states.get_mut(&monster).expect("state");
            if st.patrol_at_target {
                st.patrol_at_target = false;
                st.patrol_chain.clear();
            }
            st.detour_node.clear();
            self.drop_portal_goal_if_any(monster, false);
            return;
        }
        let kit = self.kit(cx.world, monster);
        let target_name = kit.patrol_target.as_str();
        if target_name.is_empty() {
            return;
        }
        let mode = f.patrol_mode;

        // ---- Build / rebuild chain when target changes ----
        let rebuild = {
            let st = &self.states[&monster];
            st.patrol_chain_built_from != target_name || st.patrol_chain.is_empty()
        };
        if rebuild {
            let chain = self.build_patrol_chain(cx, target_name, flying);
            let st = self.states.get_mut(&monster).expect("state");
            if chain.is_empty() {
                if st.patrol_warn_missing != target_name {
                    st.patrol_warn_missing = target_name.to_string();
                }
                return;
            }
            st.patrol_chain = chain;
            st.patrol_chain_built_from = target_name.to_string();
            st.patrol_chain_idx = 0;
            st.patrol_chain_dir = 1;
            st.patrol_at_target = false;
            st.patrol_waiting = false;
            st.patrol_wait_remaining = 0.0;
            st.patrol_finished = false;
            st.patrol_warn_missing.clear();
            st.patrol_walking_to.clear();
            st.detour_node.clear();
        }

        let mut idx = {
            let st = self.states.get_mut(&monster).expect("state");
            if st.patrol_chain.is_empty() || st.patrol_finished {
                return;
            }
            if st.patrol_chain_idx < 0 || st.patrol_chain_idx as usize >= st.patrol_chain.len() {
                st.patrol_chain_idx = 0;
            }
            st.patrol_chain_idx as usize
        };
        let Some(mut node) = self.chain_node(cx, monster, idx) else {
            self.states
                .get_mut(&monster)
                .expect("state")
                .patrol_chain
                .clear();
            return;
        };

        // ---- Waiting at node? ----
        if self.states[&monster].patrol_waiting {
            let st = self.states.get_mut(&monster).expect("state");
            let remaining = st.patrol_wait_remaining - delta;
            if remaining > 0.0 {
                st.patrol_wait_remaining = remaining;
                return;
            }
            st.patrol_waiting = false;
            st.patrol_wait_remaining = 0.0;
            cx.host.fire_output(cx.world, node, "OnWaitEnd");
            self.advance_patrol_index(cx, monster, mode);
            match self.after_advance(cx, monster) {
                Some((i, n)) => {
                    idx = i;
                    node = n;
                }
                None => return,
            }
        }

        // ---- Distance to target node ----
        let m_pos = pos32(cx.world, monster);
        let (mut to_node, mut dist_to_node) = self.toward(cx, node, m_pos, flying);
        let radius = self.nodes.get(cx.world, node).radius;

        // ---- Arrived at current node? ----
        if dist_to_node as f64 <= radius {
            let st = self.states.get_mut(&monster).expect("state");
            st.sidestep = None; // there: whatever it was stuck on is behind it
            if !st.patrol_at_target {
                st.patrol_at_target = true;
                cx.host.fire_output(cx.world, node, "OnMonsterArrived");
            }
            let wait = self.nodes.get(cx.world, node).wait;
            let st = self.states.get_mut(&monster).expect("state");
            if wait > 0.0 && !st.patrol_waiting {
                st.patrol_waiting = true;
                st.patrol_wait_remaining = wait;
                cx.host.fire_output(cx.world, node, "OnWaitStart");
                return;
            }
            self.advance_patrol_index(cx, monster, mode);
            match self.after_advance(cx, monster) {
                Some((i, n)) => {
                    idx = i;
                    node = n;
                }
                None => return,
            }
            (to_node, dist_to_node) = self.toward(cx, node, m_pos, flying);
            if dist_to_node as f64 <= self.nodes.get(cx.world, node).radius {
                return;
            }
        }

        // ---- Left a node? ----
        if self.states[&monster].patrol_at_target {
            let prev =
                self.chain_node(cx, monster, self.states[&monster].patrol_chain_idx as usize);
            if let Some(prev) = prev {
                cx.host.fire_output(cx.world, prev, "OnMonsterLeft");
            }
            self.states
                .get_mut(&monster)
                .expect("state")
                .patrol_at_target = false;
        }
        {
            let st = self.states.get_mut(&monster).expect("state");
            if st.patrol_walking_to != st.patrol_chain[idx] {
                st.patrol_walking_to.clone_from(&st.patrol_chain[idx]);
            }
        }

        // ---- Detour handling ----
        let mut goal = pos32(cx.world, node);
        let mut speed_mult = None;
        if !self.states[&monster].detour_node.is_empty() {
            let detour = cx
                .host
                .find_path_node(cx.world, &self.states[&monster].detour_node);
            match detour.filter(|d| !disabled(cx.world, *d)) {
                None => self
                    .states
                    .get_mut(&monster)
                    .expect("state")
                    .detour_node
                    .clear(),
                Some(d) => {
                    let (d_vec, d_dist) = self.toward(cx, d, m_pos, flying);
                    let dn = self.nodes.get(cx.world, d);
                    if d_dist as f64 <= dn.radius {
                        let st = self.states.get_mut(&monster).expect("state");
                        st.detour_node.clear();
                        st.patrol_blocked_count = 0;
                        st.sidestep = None;
                        return;
                    }
                    to_node = d_vec;
                    goal = pos32(cx.world, d);
                    dist_to_node = d_dist;
                    speed_mult = Some(dn.speed);
                }
            }
        }
        // (A detour node that is gone leaves `speed_mult` unbound in Python
        // only on a path that never reads it: the node's own speed is read
        // when no detour was named at all. With the name just cleared the
        // Python raises; the node's speed is the one sensible reading.)
        let speed_mult = speed_mult.unwrap_or_else(|| self.nodes.get(cx.world, node).speed);

        // ---- Through a portal pair (portal-aware monsters) ----
        let portal_want = self.portal_work(cx, monster).then(|| {
            let st = &self.states[&monster];
            let name = if st.detour_node.is_empty() {
                &st.patrol_chain[idx]
            } else {
                &st.detour_node
            };
            (
                name.clone(),
                cx.host.find_path_node(cx.world, name).unwrap_or(node),
            )
        });
        if let Some((name, want)) = &portal_want {
            if let Some(aim) = self.portal_patrol_aim(cx, monster, *want, name, m_pos, flying) {
                goal = aim;
                to_node = if flying {
                    aim - m_pos
                } else {
                    self.ground_vec(aim, m_pos)
                };
            }
        }

        // ---- Movement toward node ----
        let dir_len = glen(to_node);
        if dir_len as f64 <= 0.001 {
            return;
        }
        let mut direction = to_node / dir_len;
        if !flying {
            match self.flatten(direction) {
                Some(d) => direction = d,
                None => return, // the node is directly overhead
            }
        }
        let factors = [
            MONSTER_MOVE_SPEED * self.fact(cx.world, monster).speed,
            speed_mult,
            delta,
        ];
        if self.step_towards(
            cx,
            monster,
            flying,
            m_pos,
            goal,
            direction,
            dist_to_node as f64,
            &factors,
            delta,
        ) {
            self.states
                .get_mut(&monster)
                .expect("state")
                .patrol_blocked_count = 0;
            return;
        }
        let turns = self.pace.steps(delta);
        let blocked_count = {
            let st = self.states.get_mut(&monster).expect("state");
            st.patrol_blocked_count += turns;
            st.patrol_blocked_count
        };
        if let Some((name, want)) = &portal_want {
            if blocked_count >= MONSTER_STUCK_THRESHOLD
                && self.portal_patrol_stuck(cx, monster, *want, name, m_pos, flying)
            {
                self.states
                    .get_mut(&monster)
                    .expect("state")
                    .patrol_blocked_count = 0;
                return; // on its way through a pair instead
            }
        }
        if blocked_count >= MONSTER_STUCK_THRESHOLD
            && self.states[&monster].detour_node.is_empty()
            && self.detour_search_due(monster, m_pos, idx, blocked_count)
        {
            let detour = self.find_nearby_detour_node(cx, monster, m_pos, idx, flying);
            let name = detour.map(|d| self.nodes.get(cx.world, d).name.clone());
            let st = self.states.get_mut(&monster).expect("state");
            match name {
                Some(name) => {
                    st.detour_miss = None;
                    st.detour_node = name;
                    st.patrol_blocked_count = 0;
                    st.sidestep = None; // a new goal: a new spell
                }
                None => {
                    // Nothing found from here: don't ask again every tick.
                    st.detour_miss = Some((
                        st.patrol_chain[idx].clone(),
                        detour_cell(m_pos),
                        blocked_count,
                    ));
                }
            }
        }
    }

    /// A step in `direction` (`goal` lies there), round what it is stuck on and through doors:
    /// false when it is held up.
    #[allow(clippy::too_many_arguments)]
    fn step_towards(
        &mut self,
        cx: &mut Cx,
        monster: Handle,
        flying: bool,
        m_pos: Vec3,
        goal: Vec3,
        direction: Vec3,
        dist: f64,
        factors: &[f64],
        delta: f64,
    ) -> bool {
        if self.nav.is_some() {
            // (The last factor is the tick's time.)
            let speed = factors[..factors.len() - 1].iter().product();
            if let Some(went) = self.nav_walk(cx, monster, flying, m_pos, goal, speed, delta) {
                self.states.get_mut(&monster).expect("state").sidestep = None;
                return went != Went::Held;
            }
        }
        self.faces(cx.world, monster, direction.x as f64, direction.z as f64);
        let door_work = self.door_work(cx, monster);
        if door_work {
            let stock = self.stock(cx.world, monster);
            let st = self.states.get_mut(&monster).expect("state");
            if self
                .doors
                .before_step(cx, monster, &stock, st, m_pos, direction, dist, delta)
            {
                return true; // waiting for it to open
            }
        }
        let rec = self.states[&monster].sidestep;
        let stepped = self.stuck_step(
            cx,
            monster,
            rec,
            m_pos,
            direction,
            factors,
            flying,
            dist,
            self.pace.steps(delta),
        );
        self.states.get_mut(&monster).expect("state").sidestep = stepped.rec;
        if let Some(moved) = stepped.moved {
            let moved = self.landed(cx, monster, flying, m_pos, moved);
            set_pos_v(cx.world, monster, moved);
            if door_work {
                let st = self.states.get_mut(&monster).expect("state");
                self.doors.after_step(cx, monster, st, m_pos, moved);
            }
        }
        stepped.free
    }

    /// Where [`WALK_TO`] says, and the PathNode it is.
    fn walk_place(cx: &Cx, to: &str) -> Option<(Vec3, Option<Handle>)> {
        if to == "!player" {
            return Some((cx.player.pos, None));
        }
        if let Some(at) = place_of(to) {
            return Some((Vec3::new(at[0] as f32, at[1] as f32, at[2] as f32), None));
        }
        let fio_world::ObjectRef::Thing(h) = cx.world.lookup_id(to)? else {
            return None;
        };
        let row = cx.world.things.row(h)?;
        let node = cx.world.things.kinds[row] == Kind::PathNode;
        Some((pos32(cx.world, h), node.then_some(h)))
    }

    /// The tick of a monster told where to walk, instead of its patrol: true
    /// if it is. There, the order is done with, and that is its post.
    fn walk_as_told(&mut self, cx: &mut Cx, monster: Handle, flying: bool, delta: f64) -> bool {
        let f = self.fact(cx.world, monster);
        if !f.has_errand {
            return false;
        }
        let kit = self.kit(cx.world, monster);
        let to = kit.walk_to.as_str();
        if to.is_empty() {
            return false;
        }
        let spot = place_of(to).is_some();
        let Some((target, node)) = Self::walk_place(cx, to) else {
            pop_prop(cx.world, monster, WALK_TO); // gone, or never a place
            return false;
        };
        let here = pos32(cx.world, monster);
        let way = if flying {
            target - here
        } else {
            self.ground_vec(target, here)
        };
        let dist = glen(way);
        let near = match node {
            Some(n) => {
                let radius = self.nodes.get(cx.world, n).radius;
                radius.clamp(1.0, WALKED_THERE)
            }
            None if spot => WALKED_THERE,
            None => WALKED_UP_TO,
        };
        let direction = match dist as f64 > near {
            true if flying => Some(way / dist),
            true => self.flatten(way / dist),
            false => None,
        };
        // (Over or under it, on another floor: it is there once the mesh knows
        // no way.)
        let half = f.sprite_height / 2.0;
        let floors = f64::from(target.y - here.y).abs() > half + 48.0;
        if direction.is_none() && floors && !flying && self.nav.is_some() {
            let speed = MONSTER_MOVE_SPEED * f.speed;
            if self.nav_walk(cx, monster, flying, here, target, speed, delta).is_some() {
                self.states.get_mut(&monster).expect("state").sidestep = None;
                return true;
            }
        }
        let Some(direction) = direction else {
            pop_prop(cx.world, monster, WALK_TO);
            let st = self.states.get_mut(&monster).expect("state");
            st.sidestep = None;
            record_home(cx.world, monster, st);
            if let Some(n) = node {
                cx.host.fire_output(cx.world, n, "OnMonsterArrived");
            }
            return true;
        };
        let speed = MONSTER_MOVE_SPEED * f.speed;
        self.step_towards(
            cx,
            monster,
            flying,
            here,
            target,
            direction,
            dist as f64,
            &[speed, delta],
            delta,
        );
        true
    }

    /// The index and node the patrol is on after `_advance_patrol_index`,
    /// `None` where the Python returns (finished, off the chain, node gone).
    fn after_advance(&mut self, cx: &Cx, monster: Handle) -> Option<(usize, Handle)> {
        let st = &self.states[&monster];
        if st.patrol_finished {
            return None;
        }
        let idx = st.patrol_chain_idx;
        if idx < 0 || idx as usize >= st.patrol_chain.len() {
            return None;
        }
        match self.chain_node(cx, monster, idx as usize) {
            Some(n) => Some((idx as usize, n)),
            None => {
                self.states
                    .get_mut(&monster)
                    .expect("state")
                    .patrol_chain
                    .clear();
                None
            }
        }
    }

    /// `_advance_patrol_index(monster, state, chain, patrol_mode, mname)`.
    fn advance_patrol_index(&mut self, cx: &mut Cx, monster: Handle, mode: PatrolMode) {
        let st = self.states.get_mut(&monster).expect("state");
        let len = st.patrol_chain.len() as i64;
        if len == 0 {
            return;
        }
        let old_idx = st.patrol_chain_idx;
        let mut direction = st.patrol_chain_dir;
        let mut new_idx = old_idx + direction;
        match mode {
            PatrolMode::Loop => {
                if new_idx >= len {
                    new_idx = 0;
                } else if new_idx < 0 {
                    new_idx = len - 1;
                }
            }
            PatrolMode::PingPong => {
                if new_idx >= len {
                    direction = -1;
                    new_idx = 0.max(old_idx - 1);
                    if len == 1 {
                        new_idx = 0;
                    }
                } else if new_idx < 0 {
                    direction = 1;
                    new_idx = (len - 1).min(old_idx + 1);
                    if len == 1 {
                        new_idx = 0;
                    }
                }
                st.patrol_chain_dir = direction;
            }
            PatrolMode::Once => {
                if new_idx >= len || new_idx < 0 {
                    st.patrol_finished = true;
                    return;
                }
            }
        }
        if new_idx == old_idx {
            return; // nowhere to advance to; the monster has not left
        }
        if old_idx < len {
            let old_node = self.chain_node(cx, monster, old_idx as usize);
            if let Some(old_node) = old_node {
                cx.host.fire_output(cx.world, old_node, "OnMonsterLeft");
            }
        }
        let st = self.states.get_mut(&monster).expect("state");
        st.patrol_at_target = false;
        st.patrol_walking_to.clear();
        st.patrol_chain_idx = new_idx;
    }

    /// `_build_patrol_chain(start_name, mtype)`.
    fn build_patrol_chain(&mut self, cx: &Cx, start_name: &str, flying: bool) -> Vec<String> {
        let mut chain: Vec<String> = Vec::new();
        let mut current = start_name.to_string();
        while !current.is_empty() && !chain.contains(&current) {
            let Some(node) = cx.host.find_path_node(cx.world, &current) else {
                break;
            };
            let node = self.nodes.get(cx.world, node);
            if !node.accepts(flying) {
                break;
            }
            let next = node.next.clone();
            chain.push(current);
            current = next;
        }
        chain
    }

    /// `_detour_search_due(state, m_pos, node_name, blocked_count)`.
    fn detour_search_due(
        &self,
        monster: Handle,
        m_pos: Vec3,
        idx: usize,
        blocked_count: i64,
    ) -> bool {
        let st = &self.states[&monster];
        let Some((miss_node, miss_cell, miss_count)) = &st.detour_miss else {
            return true;
        };
        if *miss_node != st.patrol_chain[idx] || blocked_count < *miss_count {
            return true; // another node, or a new spell
        }
        if *miss_cell != detour_cell(m_pos) {
            return true;
        }
        blocked_count - miss_count >= DETOUR_RETRY_TICKS
    }

    /// `_find_nearby_detour_node(m_pos, blocked_node_name, mtype)`.
    fn find_nearby_detour_node(
        &mut self,
        cx: &Cx,
        monster: Handle,
        m_pos: Vec3,
        idx: usize,
        flying: bool,
    ) -> Option<Handle> {
        // `_path_nodes()`: cached per thing count.
        let count = cx.world.things.len();
        if self.path_nodes.as_ref().is_none_or(|c| c.0 != count) {
            self.path_node_scans += 1;
            let t = &cx.world.things;
            self.path_nodes = Some((
                count,
                t.of_kind(Kind::PathNode).map(|r| t.handle(r)).collect(),
            ));
        }
        let blocked = &self.states[&monster].patrol_chain[idx];
        let mut best = None;
        let mut best_dist = MONSTER_DETOUR_RANGE + 1.0;
        for &h in &self.path_nodes.as_ref().expect("cache").1 {
            let Some(r) = cx.world.things.row(h) else {
                continue;
            };
            let n_pos = pos32(cx.world, h);
            let diff = if flying {
                n_pos - m_pos
            } else {
                self.ground_vec(n_pos, m_pos)
            };
            let dist = glen(diff);
            if dist as f64 > MONSTER_DETOUR_RANGE || (dist as f64) < 1.0 {
                continue;
            }
            if dist as f64 >= best_dist {
                continue;
            }
            let node = self.nodes.get(cx.world, h);
            let other = !node.name.is_empty() && node.name != *blocked;
            if !other || cx.world.things.disabled(r) || !node.accepts(flying) {
                continue;
            }
            let direction = diff / dist;
            let test_pos = m_pos + direction * (MONSTER_MOVE_SPEED as f32) * 0.016f32;
            if self.way_blocked(cx, monster, m_pos, test_pos) {
                continue;
            }
            best_dist = dist as f64;
            best = Some(h);
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fio_json::Value;

    #[test]
    fn node_accessors_follow_pathnode() {
        let mut p = Map::new();
        assert_eq!(node_radius(&p), 256.0);
        assert_eq!(node_wait_time(&p), 0.0);
        assert_eq!(node_speed(&p), 1.0);
        assert!(node_accepts(&p, true) && node_accepts(&p, false));
        p.insert("wait_time", Value::Float(-2.0));
        p.insert("speed", Value::Float(0.0));
        p.insert("affects_type", Value::Str(" Flying ".into()));
        assert_eq!(node_wait_time(&p), 0.0);
        assert_eq!(node_speed(&p), 0.01);
        assert!(node_accepts(&p, true) && !node_accepts(&p, false));
    }

    #[test]
    fn detour_cells_floor() {
        assert_eq!(detour_cell(Vec3::new(-1.0, 31.9, 32.0)), (-1, 0, 1));
    }
}
