//! The players of a session: an ordered list of equals.
//!
//! Everything that belongs to one player is in its [`PlayerSlot`]: the body,
//! its input, health, weapons, keys, what the hands hold, the screen it uses,
//! its HUD, its camera. Python has one player and, for split screen, a
//! second body beside it (`LogicPlayer.player2`); here a session has as many
//! as [`Players::list`] holds, and no system knows one from another.
//!
//! Every phase of the tick runs once for each player, in the list's order,
//! so what happens depends on that order and on nothing else. The systems'
//! code is written for "the player": that is the one who acts now
//! ([`Players::acting`]), and [`Players`] stands for it (`Deref`). Between
//! ticks the first acts, so whoever has one player only can read
//! `players.body`.

use std::collections::BTreeSet;
use std::ops::{Deref, DerefMut, Index, IndexMut};

use fio_ai::blow::{Blow, By};
use fio_ai::rng::{pain_sound_index, PyRandom};
use fio_physics::{Ground, Player};
use fio_world::Handle;

use crate::combat::Arms;
use crate::gui_runtime::GuiHand;
use crate::input::{InputState, PlayerInput};
use crate::interact::Interaction;
use crate::pickups::Hands;

/// As many as a session takes.
pub const MAX_PLAYERS: usize = 8;
/// How far apart players start round one PlayerStart (`_toggle_splitscreen`).
pub const BESIDE: f64 = 32.0;
/// `player_max_health`.
pub const MAX_HEALTH: f64 = 100.0;
/// Sml health may take anybody to this many times their maximum (Rust only).
pub const OVER_MAX: f64 = 1.2;
/// Over the maximum one point goes in this many seconds, the first so long
/// after the last Sml health.
pub const RUNS_DOWN: f64 = 1.0;

/// `left` seconds until the next point of `health` over `max` goes, `delta`
/// later: how many have gone. (To a part of a tick, not of a sum of them.)
pub(crate) fn runs_down(left: &mut f64, delta: f64) -> i64 {
    *left -= delta;
    let mut gone = 0;
    while *left <= 1e-9 {
        *left += RUNS_DOWN;
        gone += 1;
    }
    gone
}

/// `LogicTriggers.DAMAGE_MARKS_KEPT`.
pub const DAMAGE_MARKS_KEPT: usize = 8;

/// A player's health (`LogicPlayer`'s fields).
#[derive(Clone, Debug)]
pub struct Vitals {
    /// `player_health` (100 at Play start).
    pub health: f64,
    pub max_health: f64,
    /// Over the maximum: seconds until the next point goes ([`RUNS_DOWN`]).
    pub over_left: f64,
    pub armor: f64,
    pub god_mode: bool,
    pub buddha_mode: bool,
    /// `player_runtime.notarget` (console `notarget`): monsters ignore the
    /// player.
    pub notarget: bool,
    /// `player_dead`: set when a monster tick ends with no health left.
    pub dead: bool,
    /// Dead, and blown to pieces: there is no body to be seen.
    pub gibbed: bool,
    /// The last pain cry (index into `PAIN_SOUNDS`).
    pub last_pain: Option<usize>,
    /// `player_runtime.damage_marks`: where the last hits that hurt the
    /// player came from (at most [`DAMAGE_MARKS_KEPT`]), oldest first, each
    /// with its hit number ([`Vitals::hits`] when it landed). The HUD dates
    /// a mark by the frame that first sees its number (Python stamps it
    /// with `perf_counter`) and fades it over `DAMAGE_MARK_TIME`.
    pub damage_marks: std::collections::VecDeque<([f64; 3], u64)>,
    /// Hits with a source that hurt the player, this session.
    pub hits: u64,
}

impl Default for Vitals {
    fn default() -> Self {
        Vitals {
            health: MAX_HEALTH,
            max_health: MAX_HEALTH,
            over_left: RUNS_DOWN,
            armor: 0.0,
            god_mode: false,
            buddha_mode: false,
            notarget: false,
            dead: false,
            gibbed: false,
            last_pain: None,
            damage_marks: std::collections::VecDeque::new(),
            hits: 0,
        }
    }
}

impl Vitals {
    /// `amount` of Sml health, up to [`OVER_MAX`]: false, and nothing, when
    /// there is no room for any (or no life).
    pub(crate) fn sml_health(&mut self, amount: f64) -> bool {
        let top = self.max_health * OVER_MAX;
        if self.health <= 0.0 || self.health >= top {
            return false;
        }
        self.health = top.min(self.health + amount.max(0.0));
        self.over_left = RUNS_DOWN;
        true
    }

    /// Over the maximum it goes down to it.
    pub(crate) fn run_down(&mut self, delta: f64) {
        if self.health > self.max_health {
            let gone = runs_down(&mut self.over_left, delta);
            self.health = self.max_health.max(self.health - gone as f64);
        }
    }

    /// `_apply_player_damage(damage)`, with `damage_source` where the blow
    /// came from: a blow that hurts leaves a damage mark there. Returns the
    /// cry it plays, if any (the death cry for the blow that kills, else a
    /// pain cry drawn).
    pub fn apply_damage(
        &mut self,
        damage: f64,
        source: Option<[f64; 3]>,
        rng: &mut PyRandom,
    ) -> Option<&'static str> {
        if self.god_mode {
            return None;
        }
        let was_alive = self.health > 0.0;
        let absorbed = self.armor.min(if damage > 0.0 { damage } else { 0.0 });
        self.armor -= absorbed;
        let left = self.health - (damage - absorbed);
        self.health = if left > 0.0 { left } else { 0.0 };
        if self.buddha_mode && self.health < 2.0 {
            self.health = 2.0;
        }
        let became_dead = was_alive && self.health <= 0.0;
        if let (true, Some(at)) = (was_alive && damage > 0.0, source) {
            self.hits += 1;
            self.damage_marks.push_back((at, self.hits));
            while self.damage_marks.len() > DAMAGE_MARKS_KEPT {
                self.damage_marks.pop_front();
            }
        }
        if was_alive && damage > 0.0 && !became_dead {
            // `random.choice(PAIN_SOUNDS)`; the death cry draws nothing.
            let i = pain_sound_index(rng);
            self.last_pain = Some(i);
            return Some(crate::sounds::PAIN_SOUNDS[i]);
        }
        (became_dead && damage > 0.0).then_some(crate::sounds::DEATH_SOUND)
    }
}

/// One player.
#[derive(Debug)]
pub struct PlayerSlot {
    /// Who this is, for as long as the session goes on: the list's places
    /// close up when a player leaves, an id is never given twice.
    pub id: u32,
    pub body: Player,
    /// What they are called, where each is at a machine of their own (else
    /// empty): the same on all of them. It comes from another computer: text
    /// to be shown, and nothing else.
    pub name: String,
    /// Dead, they watch their killer, and a click is the game's `Mouse1`,
    /// whether the map lists it or not (`deathcam`; Rust only).
    pub deathcam: bool,
    /// Where this player begins, and comes back to.
    pub start: [f64; 3],
    /// What the app (or a bot, or the network) wants of this player.
    pub input: InputState,
    pub vitals: Vitals,
    pub arms: Arms,
    /// It leaves a flyer's trail, and the picture above its head (none:
    /// empty): the console's `trail` and `above`.
    pub trail: bool,
    /// Seconds the attack button is down, with what is smoked in hand.
    pub smoked: f64,
    pub above: String,
    /// The colour they give off light in, 0 to 1 (the console's `glow`).
    pub glow: Option<[f32; 3]>,
    /// Of what writhes round the edges of their screen (the console's
    /// `overlay`).
    pub overlay: Option<[f32; 3]>,
    /// `player_runtime.collected_keys`.
    pub keys: BTreeSet<String>,
    /// What the hands carry.
    pub hands: Hands,
    /// The GUI screen aimed at or held by.
    pub gui: GuiHand,
    /// The HUD line and its one-time hints.
    pub hud: Interaction,
    /// First Person, Third Person or Overhead (`logic.camera`).
    pub camera: crate::play_camera::PlayCamera,
    /// The dolly zoom triggers' view (`trigger_runtime.dolly`).
    pub dolly: crate::dolly_zoom::DollyZoom,
    /// Where it last was in the world ([`PlayerSlot::keep_in_world`]).
    kept: fio_math::Vec3,
    /// Eye before the latest tick, for render interpolation.
    pub(crate) prev_eye_pos: [f64; 3],
    /// The portals gone through since then.
    pub(crate) passage: Option<crate::portals::Passage>,
    /// The latest tick's input, as consumed (nothing, once dead).
    pub last: PlayerInput,
    /// The keys the game was told are down.
    pub(crate) keys_down: Vec<&'static str>,
    /// The use key went down in it, and no GUI screen took it.
    pub(crate) use_key: bool,
    /// Damage triggers dealt this tick (`_apply_player_damage`),
    /// and the console's, each with what struck.
    pub(crate) pending_damage: Vec<(i64, Blow)>,
    /// Moved by a teleport this tick
    /// (`portal_runtime.note_player_teleported`).
    pub(crate) teleported: bool,
    /// A heavy body crushed it in this step (`soma.player_crushed`),
    /// and whose doing it was.
    pub(crate) crushed: Option<By>,
    /// Who did the blow that killed it, as wires name them, until told
    /// (`OnPlayerDeath`).
    pub(crate) killed_by: String,
    /// The body it holds, as it was when the tick began
    /// ([`crate::portals::Portals::hold_player_back`]).
    pub(crate) held_body: Option<crate::portals::BodyState>,
    /// The portal holes handed to its last tick's physics
    /// (`LogicPortals._last_holes`), and each one's plane.
    pub(crate) seen_holes: Vec<(fio_physics::PortalHole, ([f64; 3], [f64; 3]))>,
    /// Where the portals last saw it (`LogicPortals._prev_player_pos`).
    pub(crate) portal_pos: Option<[f64; 3]>,
    /// `LogicPlayer._player_was_in_water` / `_waterwalk_timer`.
    pub(crate) was_in_water: bool,
    pub(crate) waterwalk_timer: f64,
}

impl PlayerSlot {
    pub fn new(body: Player, start: [f64; 3], arms: Arms) -> PlayerSlot {
        PlayerSlot {
            id: 0,
            name: String::new(),
            deathcam: false,
            prev_eye_pos: crate::session::eye_of(&body).pos,
            passage: None,
            kept: body.pos,
            body,
            start,
            input: InputState::default(),
            vitals: Vitals::default(),
            arms,
            trail: false,
            smoked: 0.0,
            above: String::new(),
            glow: None,
            overlay: None,
            keys: BTreeSet::new(),
            hands: Hands::default(),
            gui: GuiHand::default(),
            hud: Interaction::default(),
            camera: Default::default(),
            dolly: Default::default(),
            last: PlayerInput::default(),
            keys_down: Vec::new(),
            use_key: false,
            pending_damage: Vec::new(),
            teleported: false,
            crushed: None,
            killed_by: String::new(),
            held_body: None,
            seen_holes: Vec::new(),
            portal_pos: None,
            was_in_water: false,
            waterwalk_timer: 0.0,
        }
    }

    pub fn dead(&self) -> bool {
        self.vitals.dead
    }

    /// The body's middle, in doubles.
    pub fn pos(&self) -> [f64; 3] {
        crate::sounds::player_at(&self.body)
    }

    /// Whatever moved the player (its own speed, a push, a mover, a wire, a
    /// game, the console): out of the world, or where no number says, it is
    /// back where it last was, and still.
    pub(crate) fn keep_in_world(&mut self) {
        if fio_world::reach::in_world(self.pos()) {
            self.kept = self.body.pos;
            return;
        }
        self.body.pos = self.kept;
        self.body.velocity = fio_math::Vec3::ZERO;
        self.prev_eye_pos = crate::session::eye_of(&self.body).pos;
        self.passage = None;
    }

    /// The brush the player stands on, if it is one.
    pub fn ground(&self) -> Option<Handle> {
        match self.body.ground_object {
            Some(Ground::Brush(h)) => Some(h),
            _ => None,
        }
    }

    /// `player.pos += glm.vec3(d)`: moved by what carries it.
    pub fn carry(&mut self, d: [f64; 3]) {
        let p = &mut self.body.pos;
        p.x += d[0] as f32;
        p.y += d[1] as f32;
        p.z += d[2] as f32;
    }

    /// `_apply_player_damage(damage)` with its cry queued, heard from where
    /// the player is; `source`: where the blow came from.
    pub fn hurt(
        &mut self,
        damage: f64,
        source: Option<[f64; 3]>,
        rng: &mut PyRandom,
        sounds: &mut Vec<crate::sounds::SoundRequest>,
    ) {
        if let Some(file) = self.vitals.apply_damage(damage, source, rng) {
            sounds.push(crate::sounds::cry(file, self.pos()));
        }
    }

    /// Put where it now is, not walked there: no portal was crossed on the
    /// way, and nothing is drawn between.
    pub(crate) fn put_there(&mut self) {
        self.portal_pos = None;
        self.prev_eye_pos = crate::session::eye_of(&self.body).pos;
        self.passage = None;
    }
}

/// The players, in order, and the one who acts.
#[derive(Debug)]
pub struct Players {
    list: Vec<PlayerSlot>,
    acting: usize,
    next_id: u32,
}

impl Players {
    pub fn new(first: PlayerSlot) -> Players {
        let mut p = Players {
            list: Vec::new(),
            acting: 0,
            next_id: 1,
        };
        p.push(first);
        p
    }

    /// One more, at the end of the list. Its id.
    pub(crate) fn push(&mut self, mut slot: PlayerSlot) -> u32 {
        slot.id = self.next_id;
        self.next_id += 1;
        self.list.push(slot);
        self.next_id - 1
    }

    /// Out of the list. The last one left stays.
    pub(crate) fn remove(&mut self, place: usize) -> Option<PlayerSlot> {
        if self.list.len() < 2 || place >= self.list.len() {
            return None;
        }
        self.acting = 0;
        Some(self.list.remove(place))
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn iter(&self) -> std::slice::Iter<'_, PlayerSlot> {
        self.list.iter()
    }

    pub fn iter_mut(&mut self) -> std::slice::IterMut<'_, PlayerSlot> {
        self.list.iter_mut()
    }

    pub fn get(&self, place: usize) -> Option<&PlayerSlot> {
        self.list.get(place)
    }

    pub fn get_mut(&mut self, place: usize) -> Option<&mut PlayerSlot> {
        self.list.get_mut(place)
    }

    /// What the players are called, by place; those there is no name for have
    /// none.
    pub fn name_all(&mut self, names: impl IntoIterator<Item = String>) {
        let mut names = names.into_iter();
        for p in &mut self.list {
            p.name = names.next().unwrap_or_default();
        }
    }

    /// Where in the list player `id` is.
    pub fn place(&self, id: u32) -> Option<usize> {
        self.list.iter().position(|p| p.id == id)
    }

    /// The player of that id, or the first for 0
    /// ([`fio_logic::player_word`]).
    pub fn named(&self, id: u32) -> Option<&PlayerSlot> {
        if id == 0 { self.list.first() } else { self.by_id(id) }
    }

    /// The word wires use for player `id`: `!player` for the first.
    pub fn word(&self, id: u32) -> String {
        if self.list[0].id == id {
            fio_logic::PLAYER_TOKEN.to_string()
        } else {
            format!("{}{id}", fio_logic::PLAYER_TOKEN)
        }
    }

    pub fn by_id(&self, id: u32) -> Option<&PlayerSlot> {
        self.list.iter().find(|p| p.id == id)
    }

    /// Who acts now.
    pub fn acting(&self) -> usize {
        self.acting
    }

    /// From now on the player at `place` is "the player". Who it was before.
    pub fn act_as(&mut self, place: usize) -> usize {
        debug_assert!(place < self.list.len());
        std::mem::replace(&mut self.acting, place)
    }

    /// The id of the one who acts, as [`fio_logic::IoHost::acting_player`]
    /// gives it: 0 for the first.
    pub fn acting_id(&self) -> u32 {
        if self.acting == 0 { 0 } else { self.list[self.acting].id }
    }

    /// From now on player `id` acts (0: the first). False, and the first
    /// does, when there is none of that id.
    pub fn act_as_id(&mut self, id: u32) -> bool {
        let place = if id == 0 { Some(0) } else { self.place(id) };
        self.acting = place.unwrap_or(0);
        place.is_some()
    }

    /// Where each player is, in order; the first's alone when there is one.
    pub fn positions(&self) -> ([[f64; 3]; MAX_PLAYERS], usize) {
        let mut at = [[0.0; 3]; MAX_PLAYERS];
        for (at, p) in at.iter_mut().zip(&self.list) {
            *at = p.pos();
        }
        (at, self.list.len())
    }

    /// The one who acts, its fields free of each other.
    pub fn me(&mut self) -> &mut PlayerSlot {
        &mut self.list[self.acting]
    }

    /// What each player stands on, by place.
    pub fn grounds(&self) -> crate::movers::Grounds {
        let mut on = [None; MAX_PLAYERS];
        for (at, p) in on.iter_mut().zip(&self.list) {
            *at = p.ground();
        }
        on
    }

    /// The ids a save gives the players, by place (0: none): what it names
    /// them by is right again. Anyone beyond it gets an id no one has had.
    pub(crate) fn take_ids(&mut self, ids: &[u32]) {
        if ids.is_empty() {
            return;
        }
        self.next_id = self.next_id.max(ids.iter().max().map_or(0, |id| id + 1));
        for (place, p) in self.list.iter_mut().enumerate() {
            let id = ids
                .get(place)
                .copied()
                .filter(|&id| id != 0 && !ids[..place].contains(&id));
            p.id = id.unwrap_or_else(|| {
                self.next_id += 1;
                self.next_id - 1
            });
        }
    }

    /// Whether every player is dead.
    pub fn all_dead(&self) -> bool {
        self.list.iter().all(|p| p.vitals.dead)
    }

    /// The living player nearest to `at` (the first of equals).
    pub fn nearest_living(&self, at: [f64; 3]) -> Option<usize> {
        let mut best: Option<(usize, f64)> = None;
        for (i, p) in self.list.iter().enumerate().filter(|(_, p)| !p.vitals.dead) {
            let q = p.pos();
            let d = [q[0] - at[0], q[1] - at[1], q[2] - at[2]];
            let d = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
            if best.is_none_or(|(_, b)| d < b) {
                best = Some((i, d));
            }
        }
        best.map(|(i, _)| i)
    }
}

impl Deref for Players {
    type Target = PlayerSlot;
    fn deref(&self) -> &PlayerSlot {
        &self.list[self.acting]
    }
}

impl DerefMut for Players {
    fn deref_mut(&mut self) -> &mut PlayerSlot {
        &mut self.list[self.acting]
    }
}

impl Index<usize> for Players {
    type Output = PlayerSlot;
    fn index(&self, place: usize) -> &PlayerSlot {
        &self.list[place]
    }
}

impl IndexMut<usize> for Players {
    fn index_mut(&mut self, place: usize) -> &mut PlayerSlot {
        &mut self.list[place]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monsters::TRACE_SEED;

    #[test]
    fn damage_takes_armor_first_and_draws_one_pain_cry() {
        let mut c = Vitals::default();
        let mut rng = PyRandom::new(TRACE_SEED);
        let mut reference = PyRandom::new(TRACE_SEED);
        c.armor = 15.0;
        c.apply_damage(10.0, None, &mut rng);
        assert_eq!((c.health, c.armor), (100.0, 5.0));
        assert_eq!(c.last_pain, Some(pain_sound_index(&mut reference)));
        c.apply_damage(10.0, None, &mut rng);
        assert_eq!((c.health, c.armor), (95.0, 0.0));
        assert_eq!(c.last_pain, Some(pain_sound_index(&mut reference)));
        c.buddha_mode = true;
        c.apply_damage(500.0, None, &mut rng);
        assert_eq!(c.health, 2.0);
        c.buddha_mode = false;
        let before = c.last_pain;
        c.apply_damage(500.0, None, &mut rng);
        assert_eq!(c.health, 0.0);
        assert_eq!(c.last_pain, before, "the death cry draws nothing");
        c.god_mode = true;
        c.health = 50.0;
        c.apply_damage(20.0, None, &mut rng);
        assert_eq!(c.health, 50.0);
    }
}
