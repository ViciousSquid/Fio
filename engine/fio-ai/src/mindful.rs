//! What makes a monster less of a machine (Rust only; the editor's
//! "Behaviours", all of it off unless its properties ask for it):
//!
//! * `fooled_by_dark`: it makes somebody out later the darker it is where
//!   they stand ([`crate::host::MonsterHost::light_at`]);
//! * `remembers`: it sees nobody through walls, keeps in mind where it last
//!   saw or heard its enemy and which way they went, and looks there;
//! * `flees`: weak, it gets out of the fight, to health if it takes that,
//!   else out of sight, and then comes back;
//! * `hunts`: with nobody where it looked, it goes on to where they are likely
//!   to have gone, one place after the other;
//! * `ai_skill`, 0 to 100: how soon it shoots at whom it sees, how often it
//!   meets and how fast it turns. At 100 it is as monsters always were.
//!
//! The sums are those of `fio_mind`, which the bots of the Multiplayer example
//! think with too.
//!
//! Whoever has any of them on is ticked on its own
//! ([`MonsterAi::is_alone`]); for all the others there is one bool to look at.
//! Even so little is worked out: whether it sees somebody a few times a
//! second, each at a time of their own, and places to hide or to search once
//! when they are wanted. Nothing here draws from the session's `random`.

use fio_json::{Map, Value};
use fio_math::Vec3;
use fio_mind::{explore, meets, seen_in, Last, FADES, KEEPS, P3};
use fio_world::{Handle, World};

use crate::ai::{gdot, pos32, Cx, MonsterAi};
use crate::constants::*;
use crate::debug::name_of;
use crate::props::{hostile, Whom};
use crate::roll::{side, Fact, NO_SIDE};
use crate::state::{Investigation, Kind, Phase};
use crate::supplies::{Errand, Want};
use crate::terrain;

/// Ticks between two looks at whom it is after.
const LOOKS: u32 = 12;
/// It looks at so many of its enemies, the nearest.
const FOES: usize = 4;
/// Whoever is as near as this is felt, however dark it is.
const TOUCH: f64 = 96.0;
/// Once made out, somebody is followed with the eyes so much further.
const FOLLOWS: f64 = 1.25;
/// A shot gives away who fires it for so long (seconds), so near its noise.
const FLASH_SECONDS: f64 = 0.5;
const FLASH_NEAR: f64 = 96.0;

/// It flees with this share of the health it began with, or less,
const WEAK: f64 = 1.0 / 3.0;
/// for so many ticks at the most, rests so many, and then stands its ground
/// for so many.
const RUNS: u32 = 8 * 60;
const RESTS: u32 = 3 * 60;
const STANDS: u32 = 20 * 60;
const THERE: f64 = 48.0;
/// Without navigation it looks round so many corners for a place to hide, and
/// so far.
const CORNERS: usize = 12;
const CORNER: f64 = 450.0;
const SLACK: f64 = 3.0;
const STUCK_SECONDS: f64 = 1.0;

/// So many places are searched, for so many ticks in all, so far from where
/// the enemy was and so far apart.
const PLACES: usize = 6;
const SEARCHES: u32 = 30 * 60;
const FROM: f64 = 200.0;
const TO: f64 = 1200.0;
const APART: f64 = 220.0;
/// So many lines of sight are looked along for them.
const RAYS: usize = 80;

/// Ticks a beginner takes to react, and how far it turns in a second.
const REACTS: f64 = 54.0;
const TURNS: (f64, f64) = (90.0, 720.0);
/// The share of a beginner's shots that meet.
const MEETS: f64 = 0.35;
/// It shoots at what is no further than this from where it faces.
const AIMS_WITHIN: f64 = 30.0;

/// Getting out of a fight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flight {
    /// Where to from there, if it goes round a corner.
    pub then: Option<P3>,
    pub to: P3,
    pub best: f64,
    pub stuck: f64,
    pub until: u32,
    /// It is there, and gets its breath back until then.
    pub rests: bool,
}

/// What a monster has in mind. Ticks are [`MonsterAi::clock`]'s.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mindful {
    /// It makes out whom it is after; when it looks again.
    pub sees: bool,
    /// Since it last saw them it has looked in vain: it knows only where they
    /// were.
    pub unseen: bool,
    pub looks_at: u32,
    /// The monster it is after, of those it sees, and when it looks round for
    /// one again. (Whom, a save keeps with its errand, by their id.)
    pub foe: Option<Handle>,
    pub foe_at: u32,
    /// Where it last saw or heard its enemy, how fast they went, and whether
    /// it has been there since.
    pub last: Option<Last>,
    pub going: P3,
    pub looked: bool,
    /// Where else to look, when it was there, and which it is off to.
    pub spots: Vec<P3>,
    pub been: Vec<u32>,
    pub goes: Option<(usize, u32)>,
    pub search_ends: u32,
    pub flight: Option<Flight>,
    /// It does not flee before this.
    pub stands_until: u32,
    /// Since when it has had a clear shot, and where it aims, in degrees.
    pub clear_since: Option<u32>,
    pub aims: Option<f64>,
}

/// 0 up to 1, by who and when: luck that is the same in every replay.
pub(crate) fn luck(who: Handle, tick: u64) -> f64 {
    let mixed = (tick ^ (u64::from(who.slot) << 32)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    (mixed >> 33) as f64 / (1u64 << 31) as f64
}

fn wide(v: Vec3) -> P3 {
    [f64::from(v.x), f64::from(v.y), f64::from(v.z)]
}

fn narrow(p: P3) -> Vec3 {
    Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32)
}

fn apart(a: P3, b: P3) -> f64 {
    let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
}

/// Whether a walker's body gets from `a` to `b` in a straight line.
fn passes(cx: &Cx, a: P3, b: P3) -> bool {
    let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
    let far = (dx * dx + dz * dz).sqrt().max(1.0);
    let half = (MONSTER_WALL_MARGIN + SLACK) * (dx.abs() + dz.abs()) / far;
    let side = [-dz / far * half, dx / far * half];
    [-1.0, 1.0].into_iter().all(|s| {
        let by = |p: P3| narrow([p[0] + side[0] * s, p[1], p[2] + side[1] * s]);
        cx.grid.has_line_of_sight(by(a), by(b), true)
    })
}

/// How far it is from heading `a` to `b`, -180 to 180.
fn turn_between(a: f64, b: f64) -> f64 {
    let d = (b - a) % 360.0;
    match d {
        d if d > 180.0 => d - 360.0,
        d if d < -180.0 => d + 360.0,
        d => d,
    }
}

impl Fact {
    /// It loses sight of whom a wall hides.
    fn needs_a_clear_view(&self) -> bool {
        self.remembers || self.hunts
    }
}

impl MonsterAi {
    /// The time a mind goes by: ticks, 60 a second.
    pub(crate) fn clock(&self) -> u32 {
        (self.alerts.tick * 2) as u32
    }

    fn mind(&mut self, world: &World, thing: Handle) -> &mut Mindful {
        self.state_for(world, thing).mind.get_or_insert_default()
    }

    /// Whether a sleeping one with a player in reach goes on looking: it has
    /// not made them out yet.
    pub(crate) fn peers(&self, cx: &Cx, thing: Handle) -> bool {
        self.fact(cx.world, thing).thinks
            && cx.player_within(wide(pos32(cx.world, thing)), MONSTER_SIGHT_RANGE + 1.0)
    }

    /// Whether `thing` makes out the player it is after.
    pub(crate) fn makes_out_player(&mut self, cx: &mut Cx, thing: Handle) -> bool {
        let (here, at) = (pos32(cx.world, thing), cx.player.pos);
        let (eye, head) = self.eye_line(cx, thing, here, at, None);
        self.makes_out(cx, thing, here, at, (eye, head))
    }

    /// Whether `thing`, at `here`, makes out whoever is `at`; `eyes`: the line
    /// between its eyes and theirs. What it sees it keeps in mind.
    pub(crate) fn makes_out(
        &mut self,
        cx: &mut Cx,
        thing: Handle,
        here: Vec3,
        at: Vec3,
        eyes: (Vec3, Vec3),
    ) -> bool {
        let (f, now) = (self.fact(cx.world, thing), self.clock());
        let m = self.mind(cx.world, thing);
        let (saw, first) = (m.sees, m.looks_at == 0);
        if now < m.looks_at {
            // (Whoever goes behind a wall is gone from view at once.)
            if saw && !m.unseen && f.needs_a_clear_view() {
                match cx.grid.has_line_of_sight(eyes.0, eyes.1, true) {
                    true => self.saw_them(cx.world, thing, wide(at)),
                    false => self.mind(cx.world, thing).unseen = true,
                }
            }
            return saw;
        }
        let sees = self.can_see(cx, &f, here, at, eyes, saw);
        self.looked_at(
            cx.world,
            thing,
            sees.then_some(at),
            LOOKS + if first { thing.slot % LOOKS } else { 0 },
        )
    }

    /// Whether one like `f` at `here` can make out somebody `at`; `saw`: it
    /// did a moment ago.
    fn can_see(
        &self,
        cx: &Cx,
        f: &Fact,
        here: Vec3,
        at: Vec3,
        eyes: (Vec3, Vec3),
        saw: bool,
    ) -> bool {
        let d = at - here;
        let far = f64::from(gdot(d, d)).sqrt();
        far <= MONSTER_SIGHT_RANGE
            && (!f.needs_a_clear_view() || cx.grid.has_line_of_sight(eyes.0, eyes.1, true))
            && (!f.fooled_by_dark || far <= TOUCH || {
                let more = if saw { FOLLOWS } else { 1.0 };
                far <= MONSTER_SIGHT_RANGE * more * self.shows(cx, wide(at))
            })
    }

    /// It had a look: its enemy is `at`, or not to be seen. It looks again
    /// after so many ticks. Whether it still knows where they are.
    fn looked_at(&mut self, world: &World, thing: Handle, at: Option<Vec3>, again: u32) -> bool {
        let now = self.clock();
        let m = self.mind(world, thing);
        let saw = m.sees;
        // (Each at a time of its own.)
        m.looks_at = now + again;
        m.unseen = at.is_none();
        if let Some(at) = at {
            self.saw_them(world, thing, wide(at));
        }
        let m = self.mind(world, thing);
        let kept = |l: Last| l.within(now, KEEPS / 2);
        m.sees = at.is_some() || (saw && m.last.is_some_and(kept));
        if !m.sees {
            (m.clear_since, m.aims) = (None, None);
        }
        m.sees
    }

    /// It sees its enemy `at`: where they are, and which way they go.
    fn saw_them(&mut self, world: &World, thing: Handle, at: P3) {
        let now = self.clock();
        let m = self.mind(world, thing);
        let since = m.last.map_or(0, |l| now.saturating_sub(l.tick));
        if let Some(l) = m.last.filter(|_| (1..=2 * LOOKS).contains(&since)) {
            let k = 60.0 / f64::from(since);
            m.going = [0, 1, 2].map(|i| (at[i] - l.at[i]) * k);
        } else if since != 0 || m.last.is_none() {
            m.going = [0.0; 3];
        }
        m.last = Some(Last { at, tick: now });
        m.looked = false;
        m.spots.clear();
        m.goes = None;
    }

    /// Where whom it still goes for was, if it does not see them just now.
    pub(crate) fn only_knows(&self, thing: Handle) -> Option<Vec3> {
        let m = self.states.get(&thing)?.mind.as_ref()?;
        m.last.filter(|_| m.unseen).map(|l| narrow(l.at))
    }

    /// The monster `thing` goes for: the nearest of its enemies, or of those
    /// it sees.
    pub(crate) fn nearest_foe(&mut self, cx: &mut Cx, thing: Handle) -> Option<Handle> {
        let f = self.fact(cx.world, thing);
        match f.fooled_by_dark || f.needs_a_clear_view() {
            true => self.foe_in_view(cx, thing),
            false => self.find_closest_enemy(cx, thing, MONSTER_SIGHT_RANGE),
        }
    }

    /// The nearest monster it fights that it makes out: a nearer one that it
    /// does not see is left out.
    pub(crate) fn foe_in_view(&mut self, cx: &mut Cx, thing: Handle) -> Option<Handle> {
        let (f, now) = (self.fact(cx.world, thing), self.clock());
        if f.side == NO_SIDE {
            return None;
        }
        self.sync(cx.world);
        let m = self.mind(cx.world, thing);
        let (had, saw, due) = (m.foe, m.sees, now >= m.foe_at);
        let stands = |ai: &Self, cx: &Cx, h: Handle| {
            cx.world
                .things
                .row(h)
                .is_some_and(|r| !cx.world.things.is_off(r))
                && !ai.fact(cx.world, h).dead
        };
        let had = had.filter(|&h| stands(self, cx, h));
        if !due {
            return had;
        }
        let here = pos32(cx.world, thing);
        let (own, at) = (self.roll.row(thing), wide(here));
        let mut near: Vec<(f64, usize)> = Vec::new();
        self.roll.living.near(at, MONSTER_SIGHT_RANGE, |h| {
            let whom = Whom::Monster {
                side: side(h.side),
                non_hostile: h.non_hostile,
            };
            let row = h.row as usize;
            if Some(row) != own && !h.hidden && hostile(side(f.side), whom) {
                near.push((apart(h.pos, at), row));
            }
        });
        near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let mut found = None;
        for &(_, row) in near.iter().take(FOES) {
            let h = self.roll.monsters()[row];
            let at = pos32(cx.world, h);
            let eyes = self.eye_line(cx, thing, here, at, Some(h));
            if self.can_see(cx, &f, here, at, eyes, saw && had == Some(h)) {
                found = Some((h, at));
                break;
            }
        }
        let kept = match found {
            Some((h, at)) => {
                self.looked_at(cx.world, thing, Some(at), LOOKS);
                Some(h)
            }
            // (Gone from view a moment ago: it still has them in mind.)
            None => {
                let m = self.mind(cx.world, thing);
                had.filter(|_| m.last.is_some_and(|l| l.within(now, KEEPS / 2)))
            }
        };
        let m = self.mind(cx.world, thing);
        (m.foe, m.foe_at) = (kept, now + LOOKS);
        kept
    }

    /// The share of the usual distance somebody `at` can be seen from: less
    /// the darker it is there, and all of it if they have just fired.
    pub(crate) fn shows(&self, cx: &Cx, at: P3) -> f64 {
        if cx.host.has_noise(FLASH_SECONDS) {
            let events = cx.host.noise_events(FLASH_SECONDS);
            let gun = |s: &str| matches!(s, "gunfire" | "player");
            if (events.iter()).any(|e| gun(&e.source) && apart(e.pos, at) < FLASH_NEAR) {
                return 1.0;
            }
        }
        seen_in(cx.host.light_at(cx.world, cx.grid, at))
    }

    /// It heard or felt somebody `at`, whom it does not see.
    pub(crate) fn keeps_in_mind(&mut self, world: &World, thing: Handle, at: P3) {
        let now = self.clock();
        let m = self.mind(world, thing);
        m.last = Some(Last { at, tick: now });
        (m.going, m.looked) = ([0.0; 3], true);
        m.spots.clear();
        m.goes = None;
    }

    /// Where it goes to look for whom it has just lost: where they were, or a
    /// little further on their way if that can be seen from there.
    pub(crate) fn where_they_went(&mut self, cx: &Cx, thing: Handle) -> Option<P3> {
        let f = self.fact(cx.world, thing);
        if !(f.thinks && (f.needs_a_clear_view() || f.fooled_by_dark)) {
            return None;
        }
        let m = self.states.get_mut(&thing)?.mind.as_mut()?;
        let last = m.last?;
        m.looked = true;
        let on = [0, 1, 2].map(|k| last.at[k] + if k == 1 { 0.0 } else { m.going[k] * 0.75 });
        let clear = cx.grid.has_line_of_sight(narrow(last.at), narrow(on), true);
        Some(if clear { on } else { last.at })
    }

    /// Out of sight with nothing better to do, it goes where it last knew its
    /// enemy to be, if that still means something.
    pub(crate) fn recalls(&mut self, cx: &mut Cx, thing: Handle) {
        let now = self.clock();
        let busy = |i: &Investigation| i.phase != Phase::Return;
        let Some(st) = self.states.get(&thing) else {
            return;
        };
        let fresh = |m: &&Box<Mindful>| {
            !m.looked && !m.sees && m.last.is_some_and(|l| l.within(now, FADES))
        };
        if st.investigation.as_ref().is_some_and(busy) || st.mind.as_ref().filter(fresh).is_none() {
            return;
        }
        if let Some(at) = self.where_they_went(cx, thing) {
            self.perceived(cx, thing, Kind::Lost, Some(at), None, None);
        }
    }

    // -- hunting -------------------------------------------------------------

    /// Nobody was where it looked: off to the next likely place. False: there
    /// is none left, and it gives up.
    pub(crate) fn hunts_on(&mut self, cx: &mut Cx, thing: Handle) -> bool {
        let now = self.clock();
        let Some(st) = self.states.get(&thing) else {
            return false;
        };
        let was = st.investigation.as_ref();
        let (about_body, patrol) = was.map_or((false, false), |i| (i.kind.about_body(), i.patrol));
        let Some(last) = st.mind.as_ref().and_then(|m| m.last) else {
            return false;
        };
        let begins = st.mind.as_ref().is_some_and(|m| m.spots.is_empty());
        if about_body || (begins && !last.within(now, 4 * FADES)) {
            return false;
        }
        if begins {
            let spots = self.likely_places(cx, thing, last.at);
            let m = self.mind(cx.world, thing);
            m.been = vec![0; spots.len()];
            (m.spots, m.goes, m.search_ends) = (spots, None, now + SEARCHES);
            self.note(|| format!("{} hunts for its enemy", name_of(cx.world, thing)));
        }
        let m = self.mind(cx.world, thing);
        if let Some((spot, _)) = m.goes.take() {
            m.been[spot] = now.max(1);
        }
        let left = m.been.contains(&0) && now < m.search_ends;
        let next = left.then(|| explore(&mut m.been, &mut m.goes, now, |_| false, 0.0));
        let Some(spot) = next.flatten() else {
            m.spots.clear();
            m.been.clear();
            m.last = None;
            return false;
        };
        let mut on = Investigation::bare(Kind::Lost, Phase::Investigate, patrol);
        on.target = m.spots[spot];
        on.tick = Some(self.alerts.tick);
        self.states.get_mut(&thing).expect("state").investigation = Some(on);
        self.show(cx.world, thing);
        true
    }

    /// Whether it is at one of the places it hunts through.
    pub(crate) fn is_hunting(&self, thing: Handle) -> bool {
        let m = self.states.get(&thing).and_then(|s| s.mind.as_ref());
        m.is_some_and(|m| m.goes.is_some())
    }

    /// Where whoever was `from` may be now, the likeliest first.
    fn likely_places(&mut self, cx: &mut Cx, thing: Handle, from: P3) -> Vec<P3> {
        let going = self.mind(cx.world, thing).going;
        let fast = (going[0] * going[0] + going[2] * going[2]).sqrt();
        let by_nav = self.nav_has(cx.world, thing);
        let mut all = self.places(cx, thing, narrow(from), TO);
        all.retain(|p| apart(*p, from) >= FROM);
        let worth = |p: &P3| {
            let (d, far) = ([p[0] - from[0], p[2] - from[2]], apart(*p, from));
            let ahead = (d[0] * going[0] + d[1] * going[2]) / (far * fast).max(1.0);
            far - if fast > 20.0 { 500.0 * ahead } else { 0.0 }
        };
        all.sort_by(|a, b| worth(a).total_cmp(&worth(b)));
        let clear = |a: P3, b: P3| cx.grid.has_line_of_sight(narrow(a), narrow(b), true);
        let (mut found, mut rays): (Vec<P3>, usize) = (Vec::new(), 0);
        for p in all {
            if found.len() == PLACES || rays >= RAYS {
                break;
            }
            if found.iter().any(|q| apart(*q, p) < APART) {
                continue;
            }
            // By the navigation it gets to what cannot be seen from there;
            // without, to where such a place comes into view: a way out.
            let hidden = if by_nav {
                rays += 1;
                !clear(from, p)
            } else {
                let far = apart(p, from).max(1.0);
                let side = [
                    (p[2] - from[2]) / far * 260.0,
                    (from[0] - p[0]) / far * 260.0,
                ];
                [1.0, -1.0].into_iter().any(|s| {
                    rays += 2;
                    let q = [p[0] + side[0] * s, p[1], p[2] + side[1] * s];
                    clear(p, q) && !clear(from, q)
                })
            };
            if hidden {
                found.push(p);
            }
        }
        found
    }

    /// Places within `most` of `middle` where the body of `thing` has room:
    /// the nodes it goes by, or without navigation what lies in a clear line
    /// all around.
    fn places(&mut self, cx: &mut Cx, thing: Handle, middle: Vec3, most: f64) -> Vec<P3> {
        let f = self.fact(cx.world, thing);
        let (half, at) = (f.sprite_height / 2.0, wide(middle));
        if let Some(nodes) = self.nodes_within(cx.world, thing, at, most, half) {
            return nodes;
        }
        if self.gravity.current.is_some() {
            return Vec::new(); // (which way is down?)
        }
        let mut found = Vec::new();
        for ring in 1..=3 {
            let far = most.min(900.0) * f64::from(ring) / 3.0;
            for k in 0..12 {
                let (s, c) = fio_math::det::sin_cos(f64::from(k) * std::f64::consts::TAU / 12.0);
                let p = [at[0] + s * far, at[1], at[2] + c * far];
                if !cx.grid.has_line_of_sight(middle, narrow(p), true) {
                    continue;
                }
                let feet = p[1] - half;
                let ground = || terrain::ground_under(cx.grid, p[0], p[2], p[1]).0;
                let stands = f.flying || ground().is_some_and(|g| (g - feet).abs() < 72.0);
                if stands && !self.has_no_room(cx, narrow(p)) {
                    found.push(p);
                }
            }
        }
        found
    }

    // -- fleeing -------------------------------------------------------------

    /// Its tick when it is getting out of a fight: true if it is.
    pub(crate) fn flees(&mut self, cx: &mut Cx, thing: Handle, flying: bool, delta: f64) -> bool {
        let now = self.clock();
        let st = self.states.get(&thing).expect("state");
        let Some(m) = st.mind.as_ref() else {
            return false; // (it has not looked at anybody yet)
        };
        let here = pos32(cx.world, thing);
        if let Some(mut run) = m.flight {
            self.shoots(cx.world, thing, false);
            if run.rests {
                let found = now % LOOKS < 2 && {
                    let foe = self.foes_eye(cx, thing);
                    let (eye, _) = self.eye_line(cx, thing, here, here, None);
                    foe.is_some_and(|foe| cx.grid.has_line_of_sight(eye, foe, true))
                };
                if found || now >= run.until {
                    self.mind(cx.world, thing).flight = None;
                    return false;
                }
                return true;
            }
            let to = narrow(run.to);
            let moved = self.walk(cx, thing, to, here, flying, delta);
            let left = to - pos32(cx.world, thing);
            let left = if flying {
                left
            } else {
                Vec3::new(left.x, 0.0, left.z)
            };
            let far = f64::from(gdot(left, left)).sqrt();
            if far < run.best - INVESTIGATE_PROGRESS {
                (run.best, run.stuck) = (far, 0.0);
            } else if moved.is_some() {
                run.stuck += delta;
            }
            // (Round a corner only from where it said: a step early, and it
            // is held up there.)
            let step = MONSTER_MOVE_SPEED * self.fact(cx.world, thing).speed * delta;
            let there = far <= if run.then.is_some() { step } else { THERE };
            if let Some(then) = run.then.filter(|_| there && now < run.until) {
                run = Flight {
                    to: then,
                    then: None,
                    best: f64::INFINITY,
                    stuck: 0.0,
                    ..run
                };
            } else if there || run.stuck >= STUCK_SECONDS || now >= run.until {
                (run.rests, run.until) = (true, now + RESTS);
                self.chase_stuck_pop(thing);
            }
            self.mind(cx.world, thing).flight = Some(run);
            return true;
        }
        let near = m.last.is_some_and(|l| l.within(now, KEEPS));
        if !near || now < m.stands_until || st.errand.is_some() {
            return false;
        }
        let f = self.fact(cx.world, thing);
        let full = cx.host.began_with(thing, (f.health, f.ammo));
        if f.health as f64 > full.0 as f64 * WEAK {
            return false;
        }
        self.mind(cx.world, thing).stands_until = now + STANDS;
        if f.takes_health && f.health < full.0 {
            let by_nav = self.nav_has(cx.world, thing);
            let grid = cx.grid;
            let clear = |at: P3| {
                let at = narrow([at[0], at[1] + 8.0, at[2]]);
                by_nav || grid.has_line_of_sight(here, at, true)
            };
            let want = Want {
                health: true,
                full,
                ..Want::default()
            };
            let range = MONSTER_SIGHT_RANGE * if by_nav { 2.0 } else { 1.0 };
            let found = cx
                .host
                .find_supply(cx.world, here.to_array(), range, want, None, &clear);
            if let Some(pickup) = found {
                self.note(|| format!("{} runs for health", name_of(cx.world, thing)));
                self.states.get_mut(&thing).expect("state").errand = Some(Errand {
                    pickup,
                    best: f64::INFINITY,
                    stuck: 0.0,
                });
                return false; // (the errand goes on from here)
            }
        }
        let Some((to, then)) = self.hideout(cx, thing, here) else {
            return false; // nowhere to go: it fights
        };
        self.note(|| format!("{} runs away", name_of(cx.world, thing)));
        self.chase_stuck_pop(thing);
        self.mind(cx.world, thing).flight = Some(Flight {
            to,
            then,
            best: f64::INFINITY,
            stuck: 0.0,
            until: now + RUNS,
            rests: false,
        });
        true
    }

    /// The eyes of whoever it is after.
    fn foes_eye(&mut self, cx: &mut Cx, thing: Handle) -> Option<Vec3> {
        let foe = self
            .after(cx.world, thing)
            .filter(|&h| cx.world.things.row(h).is_some())
            .or_else(|| self.nearest_foe(cx, thing));
        if foe.is_none() && !self.fact(cx.world, thing).hunts_player() {
            return None;
        }
        let at = foe.map_or(cx.player.pos, |h| pos32(cx.world, h));
        let here = pos32(cx.world, thing);
        Some(self.eye_line(cx, thing, here, at, foe).1)
    }

    /// The nearest place its enemy does not see, not past them, and past which
    /// corner it gets there (without navigation, which knows that itself). Or,
    /// where there is none, one that is far from them.
    fn hideout(&mut self, cx: &mut Cx, thing: Handle, here: Vec3) -> Option<(P3, Option<P3>)> {
        let foe = self.foes_eye(cx, thing)?;
        let (me, them) = (wide(here), wide(foe));
        let mut all = self.places(cx, thing, here, TO);
        let away = |p: &P3| apart(*p, them) - apart(*p, me);
        all.retain(|p| away(p) > 0.0 && apart(*p, me) > THERE);
        all.sort_by(|a, b| apart(*a, me).total_cmp(&apart(*b, me)));
        let hidden = |p: &&P3| !cx.grid.has_line_of_sight(foe, narrow(**p), true);
        let by_nav = self.nav_has(cx.world, thing);
        let gets_to = |p: &&P3| hidden(p) && (by_nav || passes(cx, me, **p));
        if let Some(p) = all.iter().take(RAYS / 2).find(gets_to) {
            return Some((*p, None));
        }
        if !by_nav {
            let round = all.iter().take(CORNERS).find_map(|&by| {
                let mut on = self.places(cx, thing, narrow(by), CORNER);
                on.retain(|p| away(p) > 0.0);
                let p = on.iter().find(|p| hidden(p) && passes(cx, by, **p))?;
                passes(cx, me, by).then_some((by, Some(*p)))
            });
            if round.is_some() {
                return round;
            }
        }
        let far = |p: &P3| apart(*p, them);
        all.into_iter()
            .max_by(|a, b| far(a).total_cmp(&far(b)))
            .map(|p| (p, None))
    }

    // -- skill ---------------------------------------------------------------

    /// It turns toward its enemy, `x`, `z` from it, as fast as it can.
    pub(crate) fn turns_after(&mut self, cx: &mut Cx, thing: Handle, x: f64, z: f64, delta: f64) {
        let f = self.fact(cx.world, thing);
        let Some(to) = crate::facing::heading(x, z) else {
            return;
        };
        let m = self.mind(cx.world, thing);
        let was = m.aims.unwrap_or(f.angle);
        let most = (TURNS.0 + (TURNS.1 - TURNS.0) * f.skill) * delta;
        let aims = was + turn_between(was, to).clamp(-most, most);
        m.aims = Some(aims.rem_euclid(360.0));
        self.turns_to(cx.world, thing, aims);
    }

    /// Whether it is ready to shoot at whom it has a clear line to (`clear`),
    /// `x`, `z` from it: it has reacted, and faces them.
    pub(crate) fn is_ready(
        &mut self,
        w: &World,
        thing: Handle,
        clear: bool,
        x: f64,
        z: f64,
    ) -> bool {
        let (f, now) = (self.fact(w, thing), self.clock());
        if f.skill >= 1.0 {
            return clear;
        }
        let m = self.mind(w, thing);
        if !clear {
            m.clear_since = None;
            return false;
        }
        let since = now - *m.clear_since.get_or_insert(now);
        let faces = match (crate::facing::heading(x, z), m.aims) {
            (Some(to), Some(aims)) => turn_between(aims, to).abs() <= AIMS_WITHIN,
            _ => true,
        };
        faces && meets(since, ((1.0 - f.skill) * REACTS) as u32, 0.0, 1.0)
    }

    /// Where a shot from `eye` at `at` goes that does not meet; `None`: this
    /// one meets.
    pub(crate) fn misses(&self, w: &World, thing: Handle, eye: Vec3, at: Vec3) -> Option<Vec3> {
        let skill = self.fact(w, thing).skill;
        let tick = self.alerts.tick;
        let luck = |salt: u64| luck(thing, tick ^ salt << 40);
        if meets(0, 0, luck(1) as f32, (MEETS + (1.0 - MEETS) * skill) as f32) {
            return None;
        }
        // Past them on one side, the further off the wider.
        let d = at - eye;
        let flat = f64::from(d.x * d.x + d.z * d.z).sqrt().max(1.0);
        let by = (flat * 0.1).max(56.0) * (1.0 + luck(2)) / flat;
        let by = (if luck(3) < 0.5 { -by } else { by }) as f32;
        Some(Vec3::new(at.x + d.z * by, at.y, at.z - d.x * by))
    }
}

// In a saved game.

fn floats(v: P3) -> Value {
    Value::Array(v.map(Value::Float).to_vec())
}

fn number(m: &Map, key: &str) -> Option<f64> {
    m.get(key)?.as_f64().filter(|v| v.is_finite())
}

fn tick(m: &Map, key: &str) -> Option<u32> {
    number(m, key).map(|v| v as u32)
}

fn point(v: &Value) -> Option<P3> {
    v.as_vec3().filter(|v| v.iter().all(|c| c.is_finite()))
}

impl Mindful {
    pub(crate) fn to_map(&self) -> Map {
        let mut m = Map::new();
        let mut put = |key: &str, v: Option<Value>| {
            if let Some(v) = v {
                m.insert(key, v);
            }
        };
        let whole = |n: u32| Value::Int(i64::from(n));
        put("sees", self.sees.then_some(Value::Bool(true)));
        put("unseen", self.unseen.then_some(Value::Bool(true)));
        put("looks_at", Some(whole(self.looks_at)));
        put("foe_at", (self.foe_at > 0).then(|| whole(self.foe_at)));
        put("last", self.last.map(|l| floats(l.at)));
        put("last_tick", self.last.map(|l| whole(l.tick)));
        put("going", self.last.map(|_| floats(self.going)));
        put("looked", self.looked.then_some(Value::Bool(true)));
        if !self.spots.is_empty() {
            let spots = self.spots.iter().map(|p| floats(*p)).collect();
            put("spots", Some(Value::Array(spots)));
            let been = self.been.iter().map(|n| whole(*n)).collect();
            put("been", Some(Value::Array(been)));
            put("goes", self.goes.map(|g| Value::Int(g.0 as i64)));
            put("goes_since", self.goes.map(|g| whole(g.1)));
            put("search_ends", Some(whole(self.search_ends)));
        }
        if let Some(run) = self.flight {
            let mut f = Map::new();
            f.insert("to", floats(run.to));
            if let Some(then) = run.then {
                f.insert("then", floats(then));
            }
            f.insert("stuck", Value::Float(run.stuck));
            f.insert("until", whole(run.until));
            f.insert("rests", Value::Bool(run.rests));
            if run.best.is_finite() {
                f.insert("best", Value::Float(run.best));
            }
            put("flight", Some(Value::Object(f)));
        }
        put("stands_until", Some(whole(self.stands_until)));
        put("clear_since", self.clear_since.map(whole));
        put("aims", self.aims.map(Value::Float));
        m
    }

    /// (What makes no sense is left out.)
    pub(crate) fn from_map(m: &Map) -> Mindful {
        let flag = |key: &str| m.get(key).is_some_and(Value::truthy);
        let list = |key: &str| m.get(key).and_then(Value::as_array).cloned();
        let at = |key: &str| m.get(key).and_then(point);
        let spots: Vec<P3> = list("spots")
            .unwrap_or_default()
            .iter()
            .filter_map(point)
            .collect();
        let been = list("been").unwrap_or_default();
        let been = been.iter().filter_map(Value::as_f64).map(|v| v as u32);
        let mut been: Vec<u32> = been.collect();
        been.resize(spots.len(), 0);
        let goes = tick(m, "goes")
            .map(|g| g as usize)
            .filter(|g| *g < spots.len());
        let run = |f: &Map| {
            Some(Flight {
                to: point(f.get("to")?)?,
                then: f.get("then").and_then(point),
                best: number(f, "best").unwrap_or(f64::INFINITY),
                stuck: number(f, "stuck")?,
                until: tick(f, "until")?,
                rests: f.get("rests").is_some_and(Value::truthy),
            })
        };
        Mindful {
            sees: flag("sees"),
            unseen: flag("unseen"),
            looks_at: tick(m, "looks_at").unwrap_or(0),
            foe: None,
            foe_at: tick(m, "foe_at").unwrap_or(0),
            last: at("last")
                .zip(tick(m, "last_tick"))
                .map(|(at, tick)| Last { at, tick }),
            going: at("going").unwrap_or_default(),
            looked: flag("looked"),
            goes: goes.zip(tick(m, "goes_since")),
            spots,
            been,
            search_ends: tick(m, "search_ends").unwrap_or(0),
            flight: m.get("flight").and_then(Value::as_object).and_then(run),
            stands_until: tick(m, "stands_until").unwrap_or(0),
            clear_since: tick(m, "clear_since"),
            aims: number(m, "aims"),
        }
    }
}
