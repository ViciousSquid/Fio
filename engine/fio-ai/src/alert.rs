//! `engine/monster_alert.py`: what a monster perceived, and what it does
//! about it (`MonsterAlerts`).
//!
//! One function decides that a monster perceived something
//! ([`MonsterAi::perceived`]); hearing, the sight transitions, shouts,
//! deaths, hurts, shots and bodies all go through it. The icon over a
//! monster's head (`alert_icon`) is a readout of its behaviour state
//! ([`icon_of`]), republished only when it changes.
//!
//! A monster in Big World's distant tier (still in the live region, past
//! the activation radius) hears no shout and notices no body or shot, as in
//! Python; a noise and a hurt reach it.
//!
//! Not ported: the perception log and the F7 debug lines.

use fio_json::{Map, Value};
use fio_math::det;
use fio_math::Vec3;
use fio_world::fasthash::{FastMap as HashMap, FastSet};
use fio_world::spatial::TIER_DISTANT;
use fio_world::{Handle, World};

use crate::ai::{
    glen, hidden, pos32, pos64, props, record_home, set_pos_v, set_render_flag, v3, Cx, MonsterAi,
};
use crate::constants::*;
use crate::crowd::{Crowd, Here};
use crate::doors;
use crate::nav::Went;
use crate::props::{get_f64_or, radians, truthy};
use crate::roll::Queue;
use crate::state::{Chasing, Investigation, Kind, MonsterState, Phase};

/// The bodies are filed in cells this wide.
const BODY_CELL: f64 = 512.0;

/// The perceptions and investigations of one [`MonsterAi`].
#[derive(Debug, Default)]
pub struct Alerts {
    /// The state dict is new: `tick` rebuilds from it (`_states`).
    pub(crate) rebuild: bool,
    /// Monsters showing a red "!" or in a spell of alertness, in the order
    /// they got there.
    pub active: Vec<Handle>,
    /// The same, to look one up.
    is_active: FastSet<Handle>,
    /// The dead monsters lying about, in the order they died.
    pub bodies: Vec<Handle>,
    /// Where in `bodies` each of them is.
    lies_at: HashMap<Handle, u32>,
    /// Where they lay as this tick began.
    lying: Crowd,
    /// The list of monsters `lying` has the rows of ([`crate::roll`]).
    list: u64,
    /// Whether a sound reached a listener: noise time -> listener -> bool.
    carries: Vec<(f64, Vec<(Handle, bool)>)>,
    pub tick: u64,
    /// Where each player (by id) was a tick ago, and is.
    player_before: Vec<(u32, [f64; 3])>,
    player_now: Vec<(u32, [f64; 3])>,
    /// Line tests made for sound.
    pub sound_line_tests: u64,
    /// `_awake_near`'s result, reused.
    near: Vec<(usize, f64)>,
}

/// `icon_of(state, props)`, of a monster that is hidden or not.
pub fn icon_of(st: &MonsterState, p: &Map, hidden: bool) -> i64 {
    shown_icon(st, hidden || truthy(p, "dead"))
}

fn shown_icon(st: &MonsterState, gone: bool) -> i64 {
    if gone {
        return ALERT_ICON_NONE;
    }
    if st.certain() {
        return if st.seen_icon.unwrap_or(0.0) > 0.0 {
            ALERT_ICON_SEEN
        } else {
            ALERT_ICON_NONE
        };
    }
    match &st.investigation {
        None => ALERT_ICON_NONE,
        Some(inv) => match inv.phase {
            Phase::Alert => ALERT_ICON_HEARD,
            Phase::Investigate | Phase::Look => {
                if inv.kind == Kind::Lost {
                    ALERT_ICON_LOST
                } else {
                    ALERT_ICON_INVESTIGATING
                }
            }
            _ => ALERT_ICON_NONE,
        },
    }
}

/// `awareness_of(state)`.
pub fn awareness_of(st: &MonsterState) -> i64 {
    if st.certain() {
        AWARENESS_CERTAIN
    } else if st.investigation.is_some() || st.alertness.unwrap_or(0.0) > 0.0 {
        AWARENESS_SUSPICIOUS
    } else {
        AWARENESS_CALM
    }
}

/// `hearing_range(props, state)`.
pub fn hearing_range(p: &Map, st: Option<&MonsterState>) -> f64 {
    heard_from(get_f64_or(p, "sight", MONSTER_SIGHT_RANGE), st)
}

/// [`hearing_range`] of one that sees as far as `sight`.
fn heard_from(sight: f64, st: Option<&MonsterState>) -> f64 {
    let mut reach = sight;
    if st.is_some_and(|s| s.alertness.unwrap_or(0.0) > 0.0) {
        reach *= ALERTED_HEARING_MULT;
    }
    reach
}

/// `body_name(monster)`: how a body is remembered.
fn body_name(world: &World, body: Handle) -> String {
    match props(world, body).get("id") {
        Some(Value::Str(s)) if !s.is_empty() => s.clone(),
        Some(v @ (Value::Int(_) | Value::Float(_))) if v.truthy() => {
            crate::props::py_int(v).map_or_else(|| format!("{v:?}"), |i| i.to_string())
        }
        _ => format!("#{}", crate::projectile::owner_key(body)),
    }
}

/// Python's `a // b` for floats (`float_floor_div`).
pub(crate) fn py_floordiv(a: f64, b: f64) -> f64 {
    let mut m = a % b;
    let mut div = (a - m) / b;
    if m != 0.0 && ((b < 0.0) != (m < 0.0)) {
        m += b;
        div -= 1.0;
    }
    let _ = m;
    if div != 0.0 {
        let mut f = div.floor();
        if div - f > 0.5 {
            f += 1.0;
        }
        f
    } else {
        (0.0f64).copysign(a / b)
    }
}

impl MonsterAi {
    // -- the one perception function ------------------------------------------

    /// `_show(monster, st)`: publish what it shows, note how aware it is.
    pub(crate) fn show(&mut self, world: &mut World, monster: Handle) {
        let Some(st) = self.states.get_mut(&monster) else {
            return;
        };
        st.awareness = Some(awareness_of(st));
        let gone = self.fact(world, monster).dead || hidden(world, monster);
        let icon = shown_icon(&self.states[&monster], gone);
        let say = |w: &mut World| set_render_flag(w, monster, "alert_icon", Value::Int(icon));
        self.roll.write(world, monster, say, |f| f.icon = icon != 0);
    }

    /// `_eye(monster)`.
    fn eye_of(&self, world: &World, monster: Handle) -> Vec3 {
        let p = pos64(world, monster);
        v3(p[0], p[1] + self.fact(world, monster).eye_rise, p[2])
    }

    /// `perceived(monster, kind, pos, event, state, shouter, body)`: the only
    /// place an investigation starts. True when the monster reacted.
    pub(crate) fn perceived(
        &mut self,
        cx: &mut Cx,
        monster: Handle,
        kind: Kind,
        pos: Option<[f64; 3]>,
        event_time: Option<f64>,
        body: Option<Handle>,
    ) -> bool {
        let f = self.fact(cx.world, monster);
        if hidden(cx.world, monster) || f.dead {
            return false;
        }
        let awake = f.awake;
        self.state_for(cx.world, monster);
        let mut pos = pos;
        if kind.noticed() {
            let seen_name = body.map(|b| body_name(cx.world, b));
            let st = self.states.get_mut(&monster).expect("state");
            if kind == Kind::Heard {
                st.heard_noise = Some(event_time.unwrap_or(0.0));
            }
            if let Some(name) = seen_name {
                if !st.bodies_seen.contains(&name) {
                    st.bodies_seen.push(name);
                }
            }
            if st.certain() {
                return false; // acting on certainty: this changes nothing
            }
            if kind.awake_only() && !awake {
                return false;
            }
            if kind == Kind::Hurt {
                self.wakes(cx.world, monster);
            }
            let Some(at) = pos else { return false };
            self.start_investigation(cx, monster, kind, at, Phase::Alert);
            if f.remembers && !kind.about_body() {
                self.keeps_in_mind(cx.world, monster, at);
            }
        } else if kind == Kind::Seen {
            let st = self.states.get_mut(&monster).expect("state");
            let inv = st.investigation.take();
            if inv.is_some_and(|i| i.phase == Phase::Hunt) && st.in_sight {
                // The sight range took over from the glance that spotted it.
                self.show(cx.world, monster);
                return false;
            }
            st.seen_icon = Some(SEEN_ICON_SECONDS);
            self.alerts.activate(monster);
        } else {
            let st = self.states.get_mut(&monster).expect("state");
            st.seen_icon = None;
            if pos.is_none() && f.thinks {
                pos = self.where_they_went(cx, monster);
            }
            if pos.is_none() {
                let a = &self.alerts;
                let of = |list: &[(u32, [f64; 3])]| {
                    list.iter().find(|p| p.0 == cx.player.id).map(|p| p.1)
                };
                pos = of(&a.player_before).or_else(|| of(&a.player_now));
            }
            let Some(at) = pos else { return false };
            self.start_investigation(cx, monster, Kind::Lost, at, Phase::Investigate);
        }
        self.show(cx.world, monster);
        if self.watch.is_some() {
            let heard = |time: f64| {
                let events = cx.host.noise_events(NOISE_HEARD_SECONDS);
                let source = events.iter().find(|e| e.time == time);
                match source.map(|e| e.source.as_str()) {
                    Some("gunfire" | "player") => "gunfire",
                    Some("water_enter" | "water_exit") => "a splash",
                    Some("portal") => "a portal",
                    Some("explosion") => "an explosion",
                    Some("pickup") => "somebody take something",
                    _ => "a noise",
                }
            };
            let at = crate::debug::at(pos.unwrap_or_default());
            let does = match kind {
                Kind::Heard => format!("heard {} at {at}", heard(event_time.unwrap_or(0.0))),
                Kind::Shout => format!("heard a shout at {at}"),
                Kind::Body => format!("found a body at {at}"),
                Kind::Death => format!("saw a monster die at {at}"),
                Kind::Hurt => {
                    format!("was hurt by an attacker it cannot see; looking toward {at}")
                }
                Kind::Shot => format!("noticed a shot land nearby; looking toward {at}"),
                Kind::Seen => "spotted the player".into(),
                Kind::Lost => format!("lost sight of the player; searching at {at}"),
            };
            let name = crate::debug::name_of(cx.world, monster);
            self.note(|| format!("{name} {does}"));
        }
        if kind == Kind::Seen {
            self.shout(cx, monster);
        }
        true
    }

    /// `_start(monster, st, kind, pos, phase)`.
    fn start_investigation(
        &mut self,
        cx: &mut Cx,
        monster: Handle,
        kind: Kind,
        pos: [f64; 3],
        phase: Phase,
    ) {
        let posted = self.fact(cx.world, monster).is_posted();
        let st = self.states.get_mut(&monster).expect("state");
        let patrol = match &st.investigation {
            Some(inv) if !matches!(inv.phase, Phase::Return | Phase::Hunt) => inv.patrol,
            _ => posted,
        };
        if st.home.is_none() {
            record_home(cx.world, monster, st);
        }
        let left = if phase != Phase::Alert {
            0.0
        } else if kind == Kind::Death {
            DEATH_ALERT_SECONDS
        } else if st.alertness.unwrap_or(0.0) > 0.0 {
            ALERTED_ALERT_SECONDS
        } else {
            ALERT_SECONDS
        };
        let mut inv = Investigation::bare(kind, phase, patrol);
        inv.target = pos;
        inv.left = left;
        inv.tick = Some(self.alerts.tick);
        st.investigation = Some(inv);
        let here = pos64(cx.world, monster);
        self.faces(cx.world, monster, pos[0] - here[0], pos[2] - here[2]);
        self.drop_portal_goal_if_any(monster, false);
    }

    /// `sight_changed(monster, gained, aggro_monster)`.
    pub(crate) fn sight_changed_alert(
        &mut self,
        cx: &mut Cx,
        monster: Handle,
        gained: bool,
        aggro: Option<Handle>,
    ) {
        let st = self.state_for(cx.world, monster);
        st.in_sight = gained;
        if gained {
            st.chasing = Some(if aggro.is_none() {
                Chasing::Player
            } else {
                Chasing::Monster
            });
            if aggro.is_none() {
                self.perceived(cx, monster, Kind::Seen, None, None, None);
            } else {
                st.investigation = None;
                st.seen_icon = Some(SEEN_ICON_SECONDS);
                self.show(cx.world, monster);
                self.alerts.activate(monster);
            }
            return;
        }
        st.seen_icon = None;
        let chased = st.chasing.take();
        if aggro.is_none() && chased == Some(Chasing::Player) {
            self.perceived(cx, monster, Kind::Lost, None, None, None);
        } else {
            self.show(cx.world, monster);
        }
    }

    // -- hearing ----------------------------------------------------------------

    /// `hear(monster, state)`: the time stamp of the newest-unheard player
    /// noise the monster hears now (already perceived), or `None`.
    pub(crate) fn hear(&mut self, cx: &mut Cx, monster: Handle) -> Option<f64> {
        let f = self.fact(cx.world, monster);
        if !f.can_hear {
            return None;
        }
        if !cx.host.has_noise(NOISE_HEARD_SECONDS) {
            return None;
        }
        let ally = !f.hunts_player();
        let events = cx.host.noise_events(NOISE_HEARD_SECONDS);
        let st = self.states.get(&monster);
        let heard = st.and_then(|s| s.heard_noise);
        let reach = heard_from(f.sight, st);
        let [mx, my, mz] = pos64(cx.world, monster);
        let mut within: Vec<(f64, usize)> = Vec::new();
        for (i, event) in events.iter().enumerate() {
            if heard.is_some_and(|h| event.time <= h) {
                continue;
            }
            if ally && event.of_the_player() {
                continue; // it knows who that is
            }
            let [ex, ey, ez] = event.pos;
            let dist_sq = (mx - ex) * (mx - ex) + (my - ey) * (my - ey) + (mz - ez) * (mz - ez);
            let r = reach * event.loudness;
            if dist_sq <= r * r {
                within.push((dist_sq, i));
            }
        }
        within.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        for (_, i) in within {
            let event = &events[i];
            if self.reaches(cx, event.time, event.pos, monster) {
                self.perceived(
                    cx,
                    monster,
                    Kind::Heard,
                    Some(event.pos),
                    Some(event.time),
                    None,
                );
                return Some(event.time);
            }
        }
        None
    }

    /// `_reaches(event, listener)`: tested once per noise and listener.
    fn reaches(&mut self, cx: &Cx, time: f64, source: [f64; 3], listener: Handle) -> bool {
        let slot = match self.alerts.carries.iter().position(|c| c.0 == time) {
            Some(i) => i,
            None => {
                self.alerts.carries.push((time, Vec::new()));
                self.alerts.carries.len() - 1
            }
        };
        if let Some(e) = self.alerts.carries[slot].1.iter().find(|e| e.0 == listener) {
            return e.1;
        }
        let carried = self.line_of_sound(cx, source, listener);
        self.alerts.carries[slot].1.push((listener, carried));
        carried
    }

    /// `_line_of_sound(source, listener)` (`sound_reaches`).
    fn line_of_sound(&mut self, cx: &Cx, source: [f64; 3], listener: Handle) -> bool {
        self.alerts.sound_line_tests += 1;
        let at = pos64(cx.world, listener);
        cx.grid.has_line_of_sound(
            v3(source[0], source[1] + SOUND_RISE, source[2]),
            v3(at[0], at[1], at[2]),
        )
    }

    // -- who is about -----------------------------------------------------------

    /// `_awake_near(centre, radius, exclude)` into `alerts.near`, without
    /// (`calm`) those certain of an enemy already. Where they are is the table's to
    /// say, while it is a tick's.
    fn awake_near(
        &mut self,
        cx: &mut Cx,
        centre: [f64; 3],
        radius: f64,
        exclude: Option<Handle>,
        calm: bool,
    ) {
        self.sync(cx.world);
        let mut near = std::mem::take(&mut self.alerts.near);
        near.clear();
        let (t, roll) = (&self.table, &self.roll);
        let r_sq = radius * radius;
        let tabled = t.rows_read != 0;
        // (In a battle that is nearly everyone: this pass's know it of
        // themselves, before their states are opened.)
        let (sees, pass) = (&self.sees, self.pass);
        let certain = |row: usize| calm && sees.get(row) == Some(&pass);
        let mut offer = |row: usize, pos: [f64; 3]| {
            if certain(row) {
                debug_assert!(self.states[&roll.monsters()[row]].certain());
                return;
            }
            let (dx, dy, dz) = (pos[0] - centre[0], pos[1] - centre[1], pos[2] - centre[2]);
            let dist_sq = (dx * dx + dy * dy) + dz * dz;
            if dist_sq <= r_sq && (!tabled || t.awake[row] && t.is_live(row)) {
                near.push((row, dist_sq));
            }
        };
        roll.living.near(centre, radius, |h| {
            let row = h.row as usize;
            if !tabled {
                offer(row, h.pos);
            } else if !roll.is_queued(Queue::Displaced, row) {
                offer(row, t.pos[row]);
            }
        });
        if tabled {
            // (Those that are not where the table has them.)
            for &row in roll.waiting(Queue::Displaced) {
                offer(row as usize, t.pos[row as usize]);
            }
        }
        near.retain(|&(row, _)| {
            let m = roll.monsters()[row];
            Some(m) != exclude
                && !(calm && self.states.get(&m).is_some_and(|s| s.certain()))
                && self.awake_and_about(cx.world, m)
        });
        near.sort_unstable_by_key(|n| n.0);
        self.alerts.near = near;
    }

    #[cfg(test)]
    pub(crate) fn who_is_near(&mut self, cx: &mut Cx, at: [f64; 3], radius: f64) -> Vec<usize> {
        self.awake_near(cx, at, radius, None, false);
        self.alerts.near.iter().map(|n| n.0).collect()
    }

    /// `props.get('awake', False)`, none of `dead`, `hidden`, `disabled`
    /// truthy and not [`distant`].
    fn awake_and_about(&self, world: &World, h: Handle) -> bool {
        let on = |r: usize| !world.things.is_off(r);
        world.things.row(h).is_some_and(on) && !distant(world, h) && {
            let f = self.fact(world, h);
            f.awake && !f.dead
        }
    }

    /// `_shout(shouter)`.
    fn shout(&mut self, cx: &mut Cx, shouter: Handle) {
        let at = pos64(cx.world, shouter);
        self.sync(cx.world);
        // (As far as any of them hears.)
        let widest = ALERTED_HEARING_MULT * self.roll.widest_sight;
        self.awake_near(cx, at, widest, Some(shouter), false);
        let near = std::mem::take(&mut self.alerts.near);
        for &(row, dist_sq) in &near {
            let listener = self.roll.monsters()[row];
            let f = self.fact(cx.world, listener);
            if !f.can_hear {
                continue;
            }
            let st = self.states.get(&listener);
            if st.is_some_and(|s| s.certain()) {
                continue; // it sees the player itself
            }
            if cx.player_within(pos64(cx.world, listener), MONSTER_SIGHT_RANGE) {
                continue;
            }
            let reach = heard_from(f.sight, st);
            if dist_sq > reach * reach {
                continue;
            }
            if !self.line_of_sound(cx, at, listener) {
                continue; // the shout does not go through walls
            }
            self.perceived(cx, listener, Kind::Shout, Some(at), None, None);
        }
        self.alerts.near = near;
    }

    // -- reactions hooked into what already happens ------------------------------

    /// `died(monster)`: it lies as a body; witnesses go to the spot.
    pub fn died(&mut self, cx: &mut Cx, monster: Handle) {
        self.alerts_clear(cx, monster);
        self.alerts.lay(monster);
        let spot = pos64(cx.world, monster);
        let target = v3(spot[0], spot[1], spot[2]);
        self.awake_near(cx, spot, MONSTER_SIGHT_RANGE, Some(monster), true);
        let near = std::mem::take(&mut self.alerts.near);
        for &(row, _) in &near {
            let witness = self.roll.monsters()[row];
            if self.states.get(&witness).is_some_and(|s| s.certain()) {
                continue;
            }
            if cx
                .grid
                .has_line_of_sight(self.eye_of(cx.world, witness), target, true)
            {
                self.perceived(cx, witness, Kind::Death, Some(spot), None, Some(monster));
            }
        }
        self.alerts.near = near;
    }

    /// `hurt(monster, source)`.
    pub fn hurt(&mut self, cx: &mut Cx, monster: Handle, source: Option<[f64; 3]>) -> bool {
        let Some(source) = source else { return false };
        self.perceived(cx, monster, Kind::Hurt, Some(source), None, None)
    }

    /// `shot_landed(origin, points)`: a player's shot struck at `points`.
    pub fn shot_landed(&mut self, cx: &mut Cx, origin: [f64; 3], points: &[[f64; 3]]) {
        let mut noticed: Vec<Handle> = Vec::new();
        for &point in points {
            self.awake_near(cx, point, SHOT_NOTICE_RADIUS, None, false);
            let near = std::mem::take(&mut self.alerts.near);
            for &(row, _) in &near {
                let m = self.roll.monsters()[row];
                if !noticed.contains(&m) {
                    noticed.push(m);
                    self.shot_near(cx, m, origin);
                }
            }
            self.alerts.near = near;
        }
    }

    /// `_shot_near(monster, origin)`.
    fn shot_near(&mut self, cx: &mut Cx, monster: Handle, origin: [f64; 3]) -> bool {
        if !self.fact(cx.world, monster).hunts_player() {
            return false; // its own side's shots
        }
        let tick = self.alerts.tick;
        let st = self.state_for(cx.world, monster);
        if st.investigation.as_ref().is_some_and(|i| {
            i.phase == Phase::Alert && (i.kind == Kind::Shot || i.tick == Some(tick))
        }) {
            return false; // facing the last shot, or this one's hurt
        }
        self.perceived(cx, monster, Kind::Shot, Some(origin), None, None)
    }

    /// `_projectiles_passing()`.
    fn projectiles_passing(&mut self, cx: &mut Cx) {
        let flying = cx.host.player_projectiles();
        for shot in &flying {
            let pos = [shot.pos[0] as f64, shot.pos[1] as f64, shot.pos[2] as f64];
            self.awake_near(cx, pos, SHOT_NOTICE_RADIUS, None, false);
            if self.alerts.near.is_empty() {
                continue;
            }
            let vel = [shot.vel[0] as f64, shot.vel[1] as f64, shot.vel[2] as f64];
            let speed = (vel[0] * vel[0] + vel[1] * vel[1] + vel[2] * vel[2]).sqrt();
            let start = if speed > 1e-6 {
                let d = shot.distance as f64;
                [
                    pos[0] - vel[0] / speed * d,
                    pos[1] - vel[1] / speed * d,
                    pos[2] - vel[2] / speed * d,
                ]
            } else {
                pos
            };
            let near = std::mem::take(&mut self.alerts.near);
            for &(row, _) in &near {
                self.shot_near(cx, self.roll.monsters()[row], start);
            }
            self.alerts.near = near;
        }
    }

    // -- the spell of alertness, and what is looked for every tick ---------------

    /// `tick(delta)`.
    pub(crate) fn alerts_tick(&mut self, cx: &mut Cx, delta: f64) {
        self.alerts.tick += 1;
        let a = &mut self.alerts;
        std::mem::swap(&mut a.player_before, &mut a.player_now);
        a.player_now.clear();
        match &cx.players[..] {
            [] => a.player_now.push((cx.player.id, cx.player.pos64())),
            all => a.player_now.extend(all.iter().map(|p| (p.id, p.pos64()))),
        }
        if self.alerts.rebuild {
            self.alerts_rebuild(cx);
        }
        if !self.alerts.carries.is_empty() {
            let oldest = cx.host.now() - NOISE_HEARD_SECONDS;
            self.alerts.carries.retain(|c| c.0 >= oldest);
        }
        self.projectiles_passing(cx);
        self.bodies_lie(cx);
        let a = &mut self.alerts;
        if a.active.is_empty() {
            return;
        }
        let mut active = std::mem::take(&mut a.active);
        active.retain(|&monster| {
            let Some(st) = self.states.get_mut(&monster) else {
                self.alerts.is_active.remove(&monster);
                return false;
            };
            let mut changed = false;
            if st.seen_icon_on() {
                let left = st.seen_icon.unwrap_or(0.0) - delta;
                if left <= 1e-9 {
                    st.seen_icon = None; // chasing on, unmarked
                    changed = true;
                } else {
                    st.seen_icon = Some(left);
                }
            }
            if st.alert_on() && st.investigation.is_none() {
                let left = st.alertness.unwrap_or(0.0) - delta;
                if left <= 1e-9 {
                    st.alertness = None;
                    changed = true;
                } else {
                    st.alertness = Some(left);
                }
            }
            let keep = st.seen_icon_on() || st.alert_on();
            if changed {
                self.show(cx.world, monster);
            }
            if !keep {
                self.alerts.is_active.remove(&monster);
            }
            keep
        });
        self.alerts.active = active;
    }

    /// Where the bodies lie as this tick begins: those moved or written to
    /// since the last one, and those that died, are looked at.
    fn bodies_lie(&mut self, cx: &mut Cx) {
        self.sync(cx.world);
        let list = self.roll.generation;
        if self.alerts.bodies.is_empty() {
            while self.roll.pop(Queue::Bodies).is_some() {}
            if !self.alerts.lying.is_empty() {
                self.alerts.list = 0; // (made afresh for the next to die)
                self.alerts.lying.clear(0);
            }
            return;
        }
        if self.alerts.list != list {
            // Another list of monsters: all of them again.
            self.alerts.list = list;
            self.alerts.lying = Crowd::new(BODY_CELL);
            self.alerts.lying.clear(self.roll.monsters().len());
            for i in 0..self.alerts.bodies.len() {
                if let Some(row) = self.roll.row(self.alerts.bodies[i]) {
                    self.roll.tell(Queue::Bodies, row);
                }
            }
        }
        let mut gone = false;
        while let Some(row) = self.roll.pop(Queue::Bodies) {
            let body = self.roll.monsters()[row];
            if !self.alerts.lies_at.contains_key(&body) {
                continue;
            }
            let r = cx.world.things.row(body);
            let lies = r.filter(|&r| !cx.world.things.hidden(r) && self.roll.fact(row).dead);
            match lies {
                Some(r) => self.alerts.lying.put(Here {
                    pos: cx.world.things.pos[r].to_array(),
                    row: row as u32,
                    side: 0,
                    non_hostile: false,
                    hidden: false,
                }),
                None => {
                    self.alerts.lying.take(row);
                    gone = true; // (or up again)
                }
            }
        }
        if gone || self.alerts.bodies.len() != self.alerts.lying.len() {
            let a = &mut self.alerts;
            let (roll, lying) = (&self.roll, &a.lying);
            a.bodies
                .retain(|&body| roll.row(body).is_some_and(|row| lying.holds(row)));
            a.lies_at.clear();
            let places = a.bodies.iter().enumerate().map(|(i, &h)| (h, i as u32));
            a.lies_at.extend(places);
        }
    }

    /// `_rebuild(states)`: a new state dict (the first tick).
    fn alerts_rebuild(&mut self, cx: &mut Cx) {
        self.alerts.rebuild = false;
        self.alerts.active.clear();
        self.alerts.is_active.clear();
        self.alerts.bodies.clear();
        self.alerts.lies_at.clear();
        self.alerts.list = 0;
        for row in 0..self.roll.monsters().len() {
            if self.roll.fact(row).dead {
                self.alerts.lay(self.roll.monsters()[row]);
            }
        }
        for row in 0..self.roll.monsters().len() {
            let m = self.roll.monsters()[row];
            let Some(st) = self.states.get_mut(&m) else {
                continue;
            };
            if !(st.investigation.is_some() || st.alert_on() || st.in_sight) {
                continue;
            }
            if st.alert_on() || st.seen_icon_on() {
                self.alerts.activate(m);
            }
            self.show(cx.world, m);
        }
    }

    /// `clear(monster)`: it died or was hidden.
    pub(crate) fn alerts_clear(&mut self, cx: &mut Cx, monster: Handle) {
        if let Some(st) = self.states.get_mut(&monster) {
            st.investigation = None;
            st.alertness = None;
            st.chasing = None;
            st.seen_icon = None;
            st.mind = None;
            doors::clear(st);
            st.awareness = Some(AWARENESS_CALM);
        }
        if self.alerts.is_active.remove(&monster) {
            self.alerts.active.retain(|&m| m != monster);
        }
        if self.fact(cx.world, monster).icon {
            let key = Value::Int(ALERT_ICON_NONE);
            self.set_key(cx.world, monster, "alert_icon", key, |f| f.icon = false);
        }
    }

    /// `end_investigation(monster)`.
    pub(crate) fn end_investigation(&mut self, cx: &mut Cx, monster: Handle) {
        if let Some(st) = self.states.get_mut(&monster) {
            if st.investigation.take().is_some() {
                self.show(cx.world, monster);
            }
        }
    }

    /// An ally with nobody left to fight goes back to its post, unless it
    /// has a patrol to take up again (Rust only).
    pub(crate) fn back_to_post(&mut self, cx: &mut Cx, monster: Handle) {
        if self.fact(cx.world, monster).is_posted() {
            return;
        }
        let st = self.state_for(cx.world, monster);
        if st.home.is_some() && st.investigation.is_none() {
            st.investigation = Some(Investigation::bare(Kind::Lost, Phase::Return, false));
            self.show(cx.world, monster);
        }
    }

    // -- investigation --------------------------------------------------------------

    /// `search(monster, st, mtype, delta, player_pos, can_walk)`: the
    /// out-of-sight tick. True when the investigation took the tick.
    pub(crate) fn alerts_search(
        &mut self,
        cx: &mut Cx,
        monster: Handle,
        flying: bool,
        delta: f64,
        can_walk: bool,
    ) -> bool {
        let st = self.state_for(cx.world, monster);
        if st
            .investigation
            .as_ref()
            .is_none_or(|i| i.phase != Phase::Hunt)
        {
            self.hear(cx, monster);
        }
        if !self.alerts.bodies.is_empty() {
            let st = self.states.get_mut(&monster).expect("state");
            if st
                .investigation
                .as_ref()
                .is_none_or(|i| matches!(i.phase, Phase::Investigate | Phase::Look | Phase::Return))
            {
                st.body_t += delta;
                if st.body_t >= BODY_CHECK_SECONDS {
                    st.body_t = 0.0;
                    self.look_for_bodies(cx, monster);
                }
            }
        }
        let tick = self.alerts.tick;
        let st = self.states.get_mut(&monster).expect("state");
        let Some(inv) = st.investigation.as_mut() else {
            return false;
        };
        let mut phase = inv.phase;
        if phase == Phase::Return {
            return self.return_home(cx, monster, flying, delta, can_walk);
        }
        if phase == Phase::Hunt {
            return self.hunt(cx, monster, flying, delta, can_walk);
        }
        let body = inv.kind.about_body();
        inv.elapsed += delta;
        let cap = INVESTIGATE_MAX_SECONDS + if body { BODY_CAP_EXTRA_SECONDS } else { 0.0 };
        if inv.elapsed >= cap {
            return self.give_up(cx, monster);
        }
        if phase == Phase::Alert {
            // Standing, facing what it noticed: the phase's one timer, from
            // the tick after the one it noticed on.
            if inv.tick != Some(tick) {
                inv.left -= delta;
            }
            if inv.left <= 1e-9 {
                phase = Phase::Investigate;
                inv.phase = phase;
                self.show(cx.world, monster);
            }
        }
        if phase == Phase::Investigate {
            let t = self.states[&monster]
                .investigation
                .as_ref()
                .expect("investigation")
                .target;
            let target = v3(t[0], t[1], t[2]);
            let here = pos32(cx.world, monster);
            let mut dist = self.distance(target, here, flying);
            if dist as f64 <= INVESTIGATE_ARRIVE_DISTANCE {
                self.start_look(cx, monster);
            } else {
                let moved = if can_walk {
                    self.walk_or_hold(cx, monster, target, here, flying, delta)
                } else {
                    Some(false)
                };
                if moved == Some(true) {
                    dist = self.distance(target, pos32(cx.world, monster), flying);
                }
                let inv = self
                    .states
                    .get_mut(&monster)
                    .expect("state")
                    .investigation
                    .as_mut()
                    .expect("investigation");
                if inv
                    .best
                    .is_none_or(|best| (dist as f64) < best - INVESTIGATE_PROGRESS)
                {
                    inv.best = Some(dist as f64);
                    inv.stuck = 0.0;
                } else if moved.is_some() {
                    // None: waiting at a door
                    inv.stuck += delta;
                    if inv.stuck >= INVESTIGATE_STUCK_SECONDS {
                        self.start_look(cx, monster);
                    }
                }
            }
        } else if phase == Phase::Look {
            let hunting = self.is_hunting(monster);
            let inv = self
                .states
                .get_mut(&monster)
                .expect("state")
                .investigation
                .as_mut()
                .expect("investigation");
            inv.look += delta;
            let (look, look_from) = (inv.look, inv.look_from);
            let per = LOOK_AROUND_TURN_SECONDS + LOOK_AROUND_PAUSE_SECONDS;
            let turns = match body {
                true => LOOK_AROUND_TURNS + BODY_LOOK_EXTRA_TURNS,
                false if hunting => LOOK_AROUND_TURNS / 2,
                false => LOOK_AROUND_TURNS,
            };
            if look >= turns as f64 * per {
                self.turns_to(cx.world, monster, look_from);
                return self.give_up(cx, monster);
            }
            let turn = py_floordiv(look, per).trunc();
            let part = 1.0f64.min((look - turn * per) / LOOK_AROUND_TURN_SECONDS);
            self.turns_to(
                cx.world,
                monster,
                look_from + (360.0 / LOOK_AROUND_TURNS as f64) * (turn + part),
            );
        }
        // Glancing along its facing as it goes: the player in view is spotted.
        if self.sees_player(cx, monster, true) {
            let patrol = self.states[&monster]
                .investigation
                .as_ref()
                .is_some_and(|i| i.patrol);
            self.perceived(cx, monster, Kind::Seen, None, None, None);
            let mut hunt = Investigation::bare(Kind::Seen, Phase::Hunt, patrol);
            hunt.seen_at = Some(cx.player.pos64());
            let st = self.states.get_mut(&monster).expect("state");
            st.investigation = Some(hunt);
            self.show(cx.world, monster);
        }
        true
    }

    /// `_start_look(monster, st, inv)`.
    fn start_look(&mut self, cx: &mut Cx, monster: Handle) {
        let angle = self.fact(cx.world, monster).angle;
        let st = self.states.get_mut(&monster).expect("state");
        if let Some(inv) = st.investigation.as_mut() {
            inv.phase = Phase::Look;
            inv.look = 0.0;
            inv.look_from = angle;
        }
        self.show(cx.world, monster);
    }

    /// `_give_up(monster, st, inv)`: back to the route, or home.
    fn give_up(&mut self, cx: &mut Cx, monster: Handle) -> bool {
        if self.fact(cx.world, monster).hunts && self.hunts_on(cx, monster) {
            return true;
        }
        let st = self.states.get_mut(&monster).expect("state");
        st.alertness = Some(ALERTED_SECONDS);
        self.alerts.activate(monster);
        let (kind, patrol) = st
            .investigation
            .as_ref()
            .map_or((Kind::Heard, false), |i| (i.kind, i.patrol));
        if st.home.is_none() || (patrol && st.door_trail.is_empty()) {
            st.investigation = None;
            self.show(cx.world, monster);
            return false; // the patrol carries on this very tick
        }
        st.investigation = Some(Investigation::bare(kind, Phase::Return, patrol));
        self.show(cx.world, monster);
        true
    }

    /// `_return_home(monster, st, inv, mtype, delta, can_walk)`.
    fn return_home(
        &mut self,
        cx: &mut Cx,
        monster: Handle,
        flying: bool,
        delta: f64,
        can_walk: bool,
    ) -> bool {
        let here = pos32(cx.world, monster);
        let st = self.states.get_mut(&monster).expect("state");
        let back = if st.door_trail.is_empty() {
            None
        } else {
            doors::way_back(st, here)
        };
        let via_door = back.is_some();
        let patrol = st.investigation.as_ref().is_some_and(|i| i.patrol);
        let (goal, leg) = match back {
            Some(b) => b,
            None => {
                if patrol {
                    st.investigation = None;
                    self.show(cx.world, monster);
                    return false; // the patrol carries on this very tick
                }
                let h = st.home.unwrap_or([0.0; 3]);
                (v3(h[0], h[1], h[2]), String::from("home"))
            }
        };
        let inv = st.investigation.as_mut().expect("investigation");
        if inv.leg.as_deref() != Some(leg.as_str()) {
            inv.leg = Some(leg); // a new stretch: its own progress
            inv.best = None;
            inv.stuck = 0.0;
        }
        let mut dist = self.distance(goal, here, flying);
        let st = self.states.get_mut(&monster).expect("state");
        if !via_door && dist as f64 <= HOME_ARRIVE_DISTANCE {
            let angle = st.home_angle;
            st.investigation = None;
            self.turns_to(cx.world, monster, angle);
            self.show(cx.world, monster);
            return true;
        }
        let moved = if can_walk {
            self.walk_or_hold(cx, monster, goal, here, flying, delta)
        } else {
            Some(false)
        };
        if moved == Some(true) {
            dist = self.distance(goal, pos32(cx.world, monster), flying);
        }
        let st = self.states.get_mut(&monster).expect("state");
        let inv = st.investigation.as_mut().expect("investigation");
        if inv
            .best
            .is_none_or(|best| (dist as f64) < best - INVESTIGATE_PROGRESS)
        {
            inv.best = Some(dist as f64);
            inv.stuck = 0.0;
        } else if moved.is_some() {
            inv.stuck += delta;
            if inv.stuck >= RETURN_STUCK_SECONDS {
                if via_door {
                    inv.leg = None;
                    doors::drop_leg(st); // that way back is lost
                    return true;
                }
                st.investigation = None; // cannot get home: stays
                doors::clear(st);
                self.show(cx.world, monster);
            }
        }
        true
    }

    /// `_hunt(monster, st, inv, mtype, delta, player_pos, can_walk)`.
    fn hunt(
        &mut self,
        cx: &mut Cx,
        monster: Handle,
        flying: bool,
        delta: f64,
        can_walk: bool,
    ) -> bool {
        let player = cx.player.pos64();
        if !self.sees_player(cx, monster, false) {
            let (seen_at, patrol) = {
                let inv = self.states[&monster]
                    .investigation
                    .as_ref()
                    .expect("investigation");
                (inv.seen_at.unwrap_or(player), inv.patrol)
            };
            self.perceived(cx, monster, Kind::Lost, Some(seen_at), None, None);
            if let Some(inv) = self
                .states
                .get_mut(&monster)
                .and_then(|s| s.investigation.as_mut())
            {
                inv.patrol = patrol;
            }
            return true;
        }
        if let Some(inv) = self
            .states
            .get_mut(&monster)
            .and_then(|s| s.investigation.as_mut())
        {
            inv.seen_at = Some(player);
        }
        let here = pos32(cx.world, monster);
        if can_walk {
            self.walk_or_hold(cx, monster, cx.player.pos, here, flying, delta);
        }
        true
    }

    // -- bodies ------------------------------------------------------------------------

    /// `_look_for_bodies(monster, st)`.
    fn look_for_bodies(&mut self, cx: &mut Cx, monster: Handle) {
        if distant(cx.world, monster) {
            return;
        }
        let here = pos64(cx.world, monster);
        let mut near: Vec<(u32, Handle, [f64; 3])> = Vec::new();
        self.alerts.lying.near(here, MONSTER_SIGHT_RANGE, |b| {
            let (dx, dy, dz) = (b.pos[0] - here[0], b.pos[1] - here[1], b.pos[2] - here[2]);
            let body = self.roll.monsters()[b.row as usize];
            let far = dx * dx + dy * dy + dz * dz > MONSTER_SIGHT_RANGE * MONSTER_SIGHT_RANGE;
            if !far && body != monster {
                near.push((self.alerts.lies_at[&body], body, b.pos));
            }
        });
        // The first to have died of those it sees, and has not seen.
        near.sort_unstable_by_key(|n| n.0);
        let seen = &self.states[&monster].bodies_seen;
        let eye = self.eye_of(cx.world, monster);
        let found = near.into_iter().find_map(|(_, body, p)| {
            if !seen.is_empty() && seen.contains(&body_name(cx.world, body)) {
                return None;
            }
            let spot = v3(p[0], p[1], p[2]);
            let sees = cx.grid.has_line_of_sight(eye, spot, true);
            sees.then_some((body, [spot.x as f64, here[1], spot.z as f64]))
        });
        if let Some((body, at)) = found {
            self.perceived(cx, monster, Kind::Body, Some(at), None, Some(body));
        }
    }

    // -- helpers ----------------------------------------------------------------------

    /// [`Self::walk`], but where it cannot get to `target` it stays, unless
    /// the map's navigation has a way there.
    fn walk_or_hold(
        &mut self,
        cx: &mut Cx,
        monster: Handle,
        target: Vec3,
        here: Vec3,
        flying: bool,
        delta: f64,
    ) -> Option<bool> {
        if self.reachable(cx, monster, here, target) {
            return self.walk(cx, monster, target, here, flying, delta);
        }
        let speed = MONSTER_MOVE_SPEED * self.fact(cx.world, monster).speed;
        match self.nav_walk(cx, monster, flying, here, target, speed, delta) {
            None | Some(Went::Held) => Some(false),
            Some(Went::Straight) => Some(true),
            Some(Went::Round | Went::Waiting) => None,
        }
    }

    /// `_walk(monster, target, here, mtype, delta, st)`: `Some(true)` if it
    /// moved, `Some(false)` if not, `None` if it waits at a door.
    pub(crate) fn walk(
        &mut self,
        cx: &mut Cx,
        monster: Handle,
        target: Vec3,
        here: Vec3,
        flying: bool,
        delta: f64,
    ) -> Option<bool> {
        let mut direction = target - here;
        let length = glen(direction);
        if length as f64 <= 0.001 {
            return Some(false);
        }
        if self.nav.is_some() {
            let pace = self.fact(cx.world, monster).speed;
            match self.nav_walk(
                cx,
                monster,
                flying,
                here,
                target,
                MONSTER_MOVE_SPEED * pace,
                delta,
            ) {
                None => {}
                Some(Went::Straight) => return Some(true),
                Some(Went::Held) => return Some(false),
                // (The way round may lead away from it for a while.)
                Some(Went::Round | Went::Waiting) => return None,
            }
        }
        direction = direction / length;
        if !flying {
            direction = match self.flatten(direction) {
                Some(d) => d,
                None => return Some(false),
            };
        }
        self.faces(cx.world, monster, direction.x as f64, direction.z as f64);
        let door_work = self.door_work(cx, monster);
        if door_work {
            let stock = self.stock(cx.world, monster);
            let st = self.states.get_mut(&monster).expect("state");
            if self.doors.before_step(
                cx,
                monster,
                &stock,
                st,
                here,
                direction,
                length as f64,
                delta,
            ) {
                return None; // waiting, facing the door
            }
        }
        // Blocked is `False` (the investigation counts it as stuck); only a
        // wait at a door is `None`.
        let pace = self.fact(cx.world, monster).speed;
        let moved = match self.fact(cx.world, monster).thinks {
            false => {
                let step = direction * ((MONSTER_MOVE_SPEED * pace) as f32) * (delta as f32);
                self.try_step(cx, monster, here, step)
            }
            true => {
                let factors = [MONSTER_MOVE_SPEED * pace, delta];
                self.steps_round(cx, monster, here, direction, factors, flying, length as f64)
            }
        };
        let Some(moved) = moved else {
            return Some(false);
        };
        let moved = self.landed(cx, monster, flying, here, moved); // never into the floor
        set_pos_v(cx.world, monster, moved);
        if door_work {
            let st = self.states.get_mut(&monster).expect("state");
            self.doors.after_step(cx, monster, st, here, moved);
        }
        Some(true)
    }

    /// `_sees_player(monster, player_pos, cone)`.
    fn sees_player(&self, cx: &Cx, monster: Handle, cone: bool) -> bool {
        let f = self.fact(cx.world, monster);
        if cx.player.notarget || !f.hunts_player() {
            return false;
        }
        let pos = pos64(cx.world, monster);
        let pp = cx.player.pos64();
        let (dx, dy, dz) = (pp[0] - pos[0], pp[1] - pos[1], pp[2] - pos[2]);
        if dx * dx + dy * dy + dz * dz > INVESTIGATE_LOOK_RANGE * INVESTIGATE_LOOK_RANGE {
            return false;
        }
        if cone {
            let flat = fio_physics::num::py_hypot(dx, dz);
            if flat > 1e-6 {
                let a = radians(f.angle);
                if (det::sin(a) * dx + det::cos(a) * dz) / flat
                    < det::cos(radians(INVESTIGATE_LOOK_HALF_ANGLE))
                {
                    return false;
                }
            }
        }
        let eye = v3(pos[0], pos[1] + f.eye_rise, pos[2]);
        let target = v3(pp[0], pp[1] + cx.player.camera_height, pp[2]);
        let near = |share: f64| {
            let reach = INVESTIGATE_LOOK_RANGE * share;
            dx * dx + dy * dy + dz * dz <= reach * reach
        };
        cx.grid.has_line_of_sight(eye, target, true)
            && (!f.fooled_by_dark || near(self.shows(cx, pp)))
    }
}

impl Alerts {
    /// `monster` lies among the bodies, if it did not.
    fn lay(&mut self, monster: Handle) {
        let at = self.bodies.len() as u32;
        if let std::collections::hash_map::Entry::Vacant(e) = self.lies_at.entry(monster) {
            e.insert(at);
            self.bodies.push(monster);
        }
    }

    /// `self.active[id(monster)] = monster`.
    fn activate(&mut self, monster: Handle) {
        if self.is_active.insert(monster) {
            self.active.push(monster);
        }
    }
}

impl MonsterAi {
    /// `_distance(target, here, mtype)`.
    fn distance(&self, target: Vec3, here: Vec3, flying: bool) -> f32 {
        if flying {
            glen(target - here)
        } else {
            glen(self.ground_vec(target, here))
        }
    }

    /// `_reachable(monster, here, target, inv)`: always, but under a
    /// gravity volume a walker does not walk at what stands under other
    /// gravity (the player it hunts or searches for) or well above its
    /// floor (`gravity_unreachable`, as the chase holds off).
    fn reachable(&self, cx: &Cx, monster: Handle, here: Vec3, target: Vec3) -> bool {
        let Some(g) = self.gravity.current else {
            return true;
        };
        let player = self
            .states
            .get(&monster)
            .and_then(|s| s.investigation.as_ref())
            .is_some_and(|inv| {
                matches!(inv.kind, Kind::Lost | Kind::Seen) && inv.phase != Phase::Return
            });
        !self.gravity_unreachable(
            cx,
            g,
            here,
            target,
            None,
            if player { None } else { Some(monster) },
        )
    }
}

/// Whether its tier is one not simulated (`tier_of(m) >= TIER_DISTANT`).
fn distant(world: &World, h: Handle) -> bool {
    let row = world.things.row(h);
    row.is_some_and(|r| world.things.tier_of(r) >= TIER_DISTANT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floordiv_matches_python() {
        assert_eq!(py_floordiv(2.5, 1.0), 2.0);
        assert_eq!(py_floordiv(-0.5, 1.0), -1.0);
        assert_eq!(py_floordiv(0.3, 0.1), 2.0); // 0.3 // 0.1 == 2.0 in Python
        assert_eq!(py_floordiv(1.0, 0.1), 9.0); // 1.0 // 0.1 == 9.0 in Python
    }

    #[test]
    fn icon_reads_out_the_state() {
        let p = Map::new();
        let mut st = MonsterState::new();
        assert_eq!(
            (icon_of(&st, &p, false), awareness_of(&st)),
            (ALERT_ICON_NONE, AWARENESS_CALM)
        );
        st.investigation = Some(Investigation::bare(Kind::Heard, Phase::Alert, false));
        assert_eq!(
            (icon_of(&st, &p, false), awareness_of(&st)),
            (ALERT_ICON_HEARD, AWARENESS_SUSPICIOUS)
        );
        st.investigation = Some(Investigation::bare(Kind::Lost, Phase::Look, false));
        assert_eq!(icon_of(&st, &p, false), ALERT_ICON_LOST);
        st.investigation = Some(Investigation::bare(Kind::Body, Phase::Investigate, false));
        assert_eq!(icon_of(&st, &p, false), ALERT_ICON_INVESTIGATING);
        st.in_sight = true;
        st.seen_icon = Some(1.0);
        assert_eq!(
            (icon_of(&st, &p, false), awareness_of(&st)),
            (ALERT_ICON_SEEN, AWARENESS_CERTAIN)
        );
        st.seen_icon = None;
        assert_eq!(icon_of(&st, &p, false), ALERT_ICON_NONE);
    }
}
