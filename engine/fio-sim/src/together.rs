//! One match on several machines (Rust only; `docs/ARCHITECTURE.md`,
//! "Matches over the network").
//!
//! Every machine has the whole world and runs the same ticks: a tick comes of
//! the world before it and of what the players do in it, and of nothing else.
//! So all that goes from one machine to another is what each player does, a
//! [`SeatInput`] a tick. The host makes a [`Frame`] of them, everybody's for
//! one tick, and each machine runs the frames in their order; one that has
//! none yet stands still. What came of it is compared by [`digest`].
//!
//! All of this comes from other computers: whatever is too long, no number,
//! or not known is refused as it is read.

use std::collections::VecDeque;

use fio_world::World;

use crate::ahead::{Ahead, Open};
use crate::gui_runtime::ViewShape;
use crate::input::{Action, Actions, PlayerInput};
use crate::players::MAX_PLAYERS;
use crate::session::{PlaySession, TICK_DT};
use crate::together_bodies::{Told, Turns, MOST_BODIES};

/// Which way of writing a match's packets this is: one more whenever anything
/// in a [`Frame`] or a packet is written otherwise. Two builds of one version
/// of Fio that differ in it do not play together, and are told so.
pub const WRITTEN: u32 = 3;
/// Ticks from one comparison to the next.
pub const COMPARED_EVERY: u64 = 60;
/// Frames a machine keeps waiting to be run, at most: over a minute of them.
pub const MOST_FRAMES: usize = 5000;
/// As many keys, slots and arrows as one tick takes from a player.
const MOST_KEYS: usize = 32;
const MOST_SLOTS: usize = 16;
/// A turn in one tick, in counts of the mouse.
const MOST_LOOK: f32 = 1.0e6;
/// A turn that goes on, in radians a second.
const MOST_TURN: f32 = 100.0;
/// Of a step of the stick, -1 to 1.
const STEPS: f64 = 127.0;

/// What one player does in one tick, their hand on the game's screens too.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SeatInput {
    pub input: PlayerInput,
    /// A click on the view: whether it does anything is for the tick to say
    /// ([`PlaySession::click_of`]).
    pub click: bool,
    /// Where the system's pointer moved to, and whether its button is held.
    pub point: Option<(f64, f64)>,
    pub held: bool,
    /// Arrow keys for a GUI, right and down.
    pub arrows: Vec<(i8, i8)>,
    /// Notches of the mouse wheel over a GUI, down.
    pub wheel: i8,
    /// A Zoom screen is left; a GUI is hidden, or the game's menu shown.
    pub leave: bool,
    pub close: bool,
    pub open: bool,
    /// The view has another shape from now on.
    pub view: Option<ViewShape>,
}

/// What everybody does in one tick.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frame {
    /// Who leaves before it, by their places in the list as it is then, one
    /// after the other.
    pub gone: Vec<u8>,
    /// By place: how many of the inputs that player's machine sent are in it,
    /// and what they come to.
    pub seats: Vec<(u8, SeatInput)>,
    /// How some of the host's bodies are before it, and so everybody's.
    pub bodies: Vec<Told>,
}

/// Bytes being written.
#[derive(Default)]
pub struct Out(pub Vec<u8>);

impl Out {
    pub fn byte(&mut self, v: u8) {
        self.0.push(v);
    }
    pub fn u16(&mut self, v: u16) {
        self.0.extend(v.to_le_bytes());
    }
    pub fn u32(&mut self, v: u32) {
        self.0.extend(v.to_le_bytes());
    }
    pub fn f32(&mut self, v: f64) {
        self.0.extend((v as f32).to_le_bytes());
    }
}

/// Bytes being read; None: there are not that many.
pub struct In<'a>(pub &'a [u8]);

impl In<'_> {
    fn some<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (now, rest) = self.0.split_first_chunk::<N>()?;
        self.0 = rest;
        Some(*now)
    }
    pub fn byte(&mut self) -> Option<u8> {
        self.some::<1>().map(|b| b[0])
    }
    pub fn u16(&mut self) -> Option<u16> {
        self.some().map(u16::from_le_bytes)
    }
    pub fn u32(&mut self) -> Option<u32> {
        self.some().map(u32::from_le_bytes)
    }
    /// A number no further from 0 than `most`.
    pub fn f32(&mut self, most: f32) -> Option<f64> {
        let v = f32::from_le_bytes(self.some()?);
        (v.abs() <= most).then_some(f64::from(v))
    }
    fn count(&mut self, most: usize) -> Option<usize> {
        self.byte().map(usize::from).filter(|n| *n <= most)
    }
}

const MOVES: u16 = 1;
const LOOKS: u16 = 1 << 1;
const TURNS: u16 = 1 << 2;
const ACTS: u16 = 1 << 3;
const SLOTS: u16 = 1 << 4;
const KEYS: u16 = 1 << 5;
const POINTS: u16 = 1 << 6;
const HELD: u16 = 1 << 7;
const ARROWS: u16 = 1 << 8;
const LEAVES: u16 = 1 << 9;
const CLOSES: u16 = 1 << 10;
const OPENS: u16 = 1 << 11;
const VIEW: u16 = 1 << 12;
const CLICK: u16 = 1 << 13;
const WHEEL: u16 = 1 << 14;
const KNOWN: u16 = (1 << 15) - 1;

fn step(v: f64) -> i8 {
    (v.clamp(-1.0, 1.0) * STEPS).round() as i8
}

fn within(v: f64, most: f32) -> f64 {
    if v.is_nan() {
        0.0
    } else {
        v.clamp(-f64::from(most), f64::from(most))
    }
}

impl SeatInput {
    pub fn write(&self, out: &mut Out) {
        let i = &self.input;
        let moves = [step(i.move_x), step(i.move_z)];
        let mut has = 0;
        for (is, bit) in [
            (moves != [0, 0], MOVES),
            (i.look != (0.0, 0.0), LOOKS),
            (i.turn != (0.0, 0.0), TURNS),
            (i.actions != Actions::NONE, ACTS),
            (!i.slots.is_empty(), SLOTS),
            (!i.keys.is_empty(), KEYS),
            (self.point.is_some(), POINTS),
            (self.held, HELD),
            (!self.arrows.is_empty(), ARROWS),
            (self.leave, LEAVES),
            (self.close, CLOSES),
            (self.open, OPENS),
            (self.view.is_some(), VIEW),
            (self.click, CLICK),
            (self.wheel != 0, WHEEL),
        ] {
            has |= if is { bit } else { 0 };
        }
        out.u16(has);
        if has & MOVES != 0 {
            moves.into_iter().for_each(|m| out.byte(m as u8));
        }
        if has & LOOKS != 0 {
            [i.look.0, i.look.1]
                .into_iter()
                .for_each(|v| out.f32(within(v, MOST_LOOK)));
        }
        if has & TURNS != 0 {
            [i.turn.0, i.turn.1]
                .into_iter()
                .for_each(|v| out.f32(within(v, MOST_TURN)));
        }
        if has & ACTS != 0 {
            let bits = Action::ALL.iter().filter(|a| i.does(**a));
            out.u16(bits.fold(0, |all, a| all | 1 << *a as u16));
        }
        if has & SLOTS != 0 {
            let n = i.slots.len().min(MOST_SLOTS);
            out.byte(n as u8);
            out.0.extend(&i.slots[..n]);
        }
        if has & KEYS != 0 {
            let known = i.keys.iter().filter_map(|(k, down)| {
                Some(crate::game_keys::number_of(k)? | if *down { 0x80 } else { 0 })
            });
            let known: Vec<u8> = known.take(MOST_KEYS).collect();
            out.byte(known.len() as u8);
            out.0.extend(known);
        }
        if let Some((x, y)) = self.point {
            [x, y].into_iter().for_each(|v| out.f32(within(v, 100.0)));
        }
        if has & ARROWS != 0 {
            let n = self.arrows.len().min(MOST_SLOTS);
            out.byte(n as u8);
            for (x, y) in &self.arrows[..n] {
                [*x, *y]
                    .into_iter()
                    .for_each(|v| out.byte(v.signum() as u8));
            }
        }
        if has & WHEEL != 0 {
            out.byte(self.wheel as u8);
        }
        if let Some(v) = &self.view {
            [v.aspect, v.fov_y, v.height_px]
                .into_iter()
                .for_each(|v| out.f32(v));
        }
    }

    pub fn read(from: &mut In) -> Option<SeatInput> {
        let has = from.u16()?;
        if has & !KNOWN != 0 {
            return None;
        }
        let mut s = SeatInput {
            click: has & CLICK != 0,
            held: has & HELD != 0,
            leave: has & LEAVES != 0,
            close: has & CLOSES != 0,
            open: has & OPENS != 0,
            ..SeatInput::default()
        };
        let i = &mut s.input;
        if has & MOVES != 0 {
            let mut way = || Some((f64::from(from.byte()? as i8) / STEPS).clamp(-1.0, 1.0));
            (i.move_x, i.move_z) = (way()?, way()?);
        }
        if has & LOOKS != 0 {
            i.look = (from.f32(MOST_LOOK)?, from.f32(MOST_LOOK)?);
        }
        if has & TURNS != 0 {
            i.turn = (from.f32(MOST_TURN)?, from.f32(MOST_TURN)?);
        }
        if has & ACTS != 0 {
            let bits = from.u16()?;
            for a in Action::ALL {
                i.actions.set(a, bits & 1 << a as u16 != 0);
            }
        }
        if has & SLOTS != 0 {
            for _ in 0..from.count(MOST_SLOTS)? {
                i.slots.push(from.byte()?);
            }
        }
        if has & KEYS != 0 {
            for _ in 0..from.count(MOST_KEYS)? {
                let k = from.byte()?;
                i.keys
                    .push((crate::game_keys::numbered(k & 0x7f)?, k & 0x80 != 0));
            }
        }
        if has & POINTS != 0 {
            s.point = Some((from.f32(100.0)?, from.f32(100.0)?));
        }
        if has & ARROWS != 0 {
            for _ in 0..from.count(MOST_SLOTS)? {
                let mut way = || Some((from.byte()? as i8).signum());
                s.arrows.push((way()?, way()?));
            }
        }
        if has & WHEEL != 0 {
            s.wheel = from.byte()? as i8;
        }
        if has & VIEW != 0 {
            let [aspect, fov_y, height_px] = [from.f32(100.0)?, from.f32(3.1)?, from.f32(1.0e5)?];
            if aspect < 0.01 || fov_y < 0.01 || height_px < 1.0 {
                return None;
            }
            s.view = Some(ViewShape {
                aspect,
                fov_y,
                height_px,
            });
        }
        Some(s)
    }

    /// As every machine reads it: the numbers go in fewer bytes than they had.
    pub fn as_sent(&self) -> SeatInput {
        let mut out = Out::default();
        self.write(&mut out);
        SeatInput::read(&mut In(&out.0)).unwrap_or_default()
    }

    /// `next` in the same tick, after this: turns add up, no press is lost,
    /// and what is held is as it was last.
    pub fn and(&mut self, next: SeatInput) {
        let was = std::mem::replace(self, next);
        let (i, had) = (&mut self.input, was.input);
        (i.look.0, i.look.1) = (i.look.0 + had.look.0, i.look.1 + had.look.1);
        for a in Action::ALL
            .into_iter()
            .filter(|a| !a.is_held() && had.does(*a))
        {
            i.actions.set(a, true);
        }
        let before = |all: &mut Vec<_>, mut had: Vec<_>, most| {
            had.append(all);
            had.truncate(most);
            *all = had;
        };
        before(&mut i.keys, had.keys, MOST_KEYS);
        let slots = std::mem::take(&mut i.slots);
        i.slots = had
            .slots
            .into_iter()
            .chain(slots)
            .take(MOST_SLOTS)
            .collect();
        let arrows = std::mem::take(&mut self.arrows);
        self.arrows = was
            .arrows
            .into_iter()
            .chain(arrows)
            .take(MOST_SLOTS)
            .collect();
        self.wheel = was.wheel.saturating_add(self.wheel);
        self.point = self.point.or(was.point);
        self.view = self.view.take().or(was.view);
        self.click |= was.click;
        self.leave |= was.leave;
        self.close |= was.close;
        self.open |= was.open;
    }

    /// What goes on when a machine has not said what is next: what was held.
    pub fn goes_on(&self) -> SeatInput {
        let mut on = SeatInput {
            held: self.held,
            ..SeatInput::default()
        };
        let i = &self.input;
        (on.input.move_x, on.input.move_z, on.input.turn) = (i.move_x, i.move_z, i.turn);
        for a in Action::ALL.into_iter().filter(|a| a.is_held()) {
            on.input.actions.set(a, i.does(a));
        }
        on
    }
}

impl Frame {
    pub fn write(&self, out: &mut Out) {
        out.byte(self.gone.len() as u8);
        out.0.extend(&self.gone);
        out.byte(self.seats.len() as u8);
        for (used, seat) in &self.seats {
            out.byte(*used);
            seat.write(out);
        }
        out.byte(self.bodies.len() as u8);
        self.bodies.iter().for_each(|b| b.write(out));
    }

    pub fn read(from: &mut In) -> Option<Frame> {
        let mut f = Frame::default();
        for _ in 0..from.count(MAX_PLAYERS)? {
            f.gone.push(from.byte()?);
        }
        for _ in 0..from.count(MAX_PLAYERS)? {
            f.seats.push((from.byte()?, SeatInput::read(from)?));
        }
        for _ in 0..from.count(MOST_BODIES)? {
            f.bodies.push(Told::read(from)?);
        }
        Some(f)
    }
}

/// How fast a guest's world goes. Where no frame has come in time it stands
/// still until there is one, and is that much further behind from then on: so
/// as many lie waiting as the connection needs. Where more do, it catches up.
#[derive(Clone, Copy, Debug)]
struct Pace {
    /// The fewest that lay waiting after its ticks, and for how long that has
    /// been looked at.
    least: usize,
    seen: f64,
    /// Seconds it is to catch up.
    owed: f64,
    /// It stands still now, for so long already; how long before it last did;
    /// and what it makes good of that at twice the speed.
    dry: bool,
    still: f64,
    calm: f64,
    rush: f64,
}

/// It is looked at over so many seconds.
const WATCHED: f64 = 2.0;
/// It catches up no faster than this: nobody sees it.
const HASTE: f64 = 0.05;
/// Further behind than so many frames, it hurries, so many times as fast.
const FAR_BEHIND: usize = 20;
const HURRY: f64 = 4.0;
/// Seconds without standing still, after which the next time is no habit of
/// the connection's: what was missed is made good at once. Where it happens
/// again and again, frames are to lie waiting.
const RARE: f64 = 4.0;

impl Pace {
    fn new() -> Pace {
        Pace {
            least: usize::MAX,
            seen: 0.0,
            owed: 0.0,
            dry: false,
            still: 0.0,
            calm: 0.0,
            rush: 0.0,
        }
    }

    /// The time that goes by in the world in `elapsed` seconds.
    fn goes(&mut self, elapsed: f64, waiting: usize) -> f64 {
        self.seen += elapsed;
        if self.dry && waiting == 0 {
            self.still += elapsed;
            return elapsed;
        }
        if std::mem::take(&mut self.dry) {
            self.rush = if self.calm > RARE { self.still } else { 0.0 };
            (self.still, self.calm) = (0.0, 0.0);
        }
        self.calm += elapsed;
        if self.seen > WATCHED {
            let more = if self.least == usize::MAX {
                0
            } else {
                self.least
            };
            self.owed = more as f64 * TICK_DT;
            (self.least, self.seen) = (usize::MAX, 0.0);
        }
        if waiting > FAR_BEHIND {
            return elapsed * HURRY;
        }
        if self.rush > 0.0 && waiting > 1 {
            let more = elapsed.min(self.rush);
            self.rush -= more;
            return elapsed + more;
        }
        let more = (elapsed * HASTE).min(self.owed);
        self.owed -= more;
        elapsed + more
    }
}

/// What a machine's session knows of the match it is one machine's part of.
#[derive(Debug, Default)]
pub struct Together {
    /// Whose eyes this machine sees through: their place in the list.
    pub mine: usize,
    frames: VecDeque<Frame>,
    /// The host's goes as time does.
    pace: Option<Pace>,
    /// How many have been run.
    pub ran: u64,
    /// The turns sent to the host that are in no frame run yet, and what has
    /// been turned since: the view has turned by them already.
    open: VecDeque<Open>,
    pub unsent: (f64, f64),
    /// This machine's own player is shown where all that takes them
    /// (`crate::ahead`; a guest's).
    pub foresees: bool,
    pub(crate) ahead: Ahead,
    /// What it all came to, with how many frames had been run then.
    pub digests: Vec<(u64, Digest)>,
    /// The host's: which bodies are to be told of.
    pub(crate) turns: Turns,
}

impl Together {
    /// One more to run, after those that wait. False: too many wait.
    pub fn push(&mut self, frame: Frame) -> bool {
        let room = self.frames.len() < MOST_FRAMES;
        if room {
            self.frames.push_back(frame);
        }
        room
    }

    pub fn waiting(&self) -> usize {
        self.frames.len()
    }

    /// This machine's input has gone to the host.
    pub fn sent(&mut self, does: &SeatInput) {
        self.unsent = (0.0, 0.0);
        self.open.push_back(Open::of(does));
        self.ahead.fresh += 1;
    }

    /// What it sent that is in no frame run yet.
    pub(crate) fn open(&mut self) -> &mut [Open] {
        self.open.make_contiguous()
    }

    pub(crate) fn shots_early(&self) -> u64 {
        self.open.iter().filter(|o| o.shot).count() as u64
    }

    /// How many inputs of this machine's are in no frame run yet.
    pub fn on_the_way(&self) -> usize {
        self.open.len()
    }

    /// Another machine makes the frames.
    pub(crate) fn follows(&self) -> bool {
        self.pace.is_some()
    }

    /// The time that goes by in the world in `elapsed` seconds.
    pub(crate) fn goes(&mut self, elapsed: f64) -> f64 {
        let waiting = self.frames.len();
        match self.pace.as_mut() {
            Some(p) => p.goes(elapsed, waiting),
            None => elapsed,
        }
    }

    /// There is no frame for the next tick.
    pub(crate) fn stands(&mut self) {
        if let Some(p) = self.pace.as_mut() {
            p.dry = true;
        }
    }

    /// A frame's ticks are over.
    pub(crate) fn rests(&mut self) {
        if let Some(p) = self.pace.as_mut() {
            p.least = p.least.min(self.frames.len());
        }
    }

    fn ahead(&self) -> (f64, f64) {
        let all = self.open.iter().map(|o| o.look);
        all.fold(self.unsent, |a, l| (a.0 + l.0, a.1 + l.1))
    }
}

/// The parts of a world that are compared, each as one number: so that what
/// differs can be told.
pub const PARTS: [&str; 6] = ["players", "things", "bodies", "shots", "chance", "monsters"];
pub type Digest = [u32; PARTS.len()];

#[derive(Clone, Copy)]
struct Fold(u64);

impl Fold {
    fn add(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(23) ^ v).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
    fn end(self) -> u32 {
        (self.0 ^ self.0 >> 32) as u32
    }
}

/// What the world has come to. Two machines that ran the same frames from the
/// same beginning have the same.
pub fn digest(s: &PlaySession, world: &World) -> Digest {
    let mut all = [Fold(1); PARTS.len()];
    let [players, things, bodies, shots, chance, monsters] = &mut all;
    for p in s.players.iter() {
        let b = &p.body;
        for v in b.pos.to_array().into_iter().chain(b.velocity.to_array()) {
            players.add(v.to_bits().into());
        }
        for v in [b.angle, b.pitch, p.vitals.health, p.vitals.armor] {
            players.add(v.to_bits());
        }
        players.add(p.id.into());
        players.add(p.arms.shots_left() as u64);
        players.add(p.smoked.to_bits());
    }
    s.smoke.numbers().for_each(|v| players.add(v.to_bits()));
    for (r, at) in world.things.pos.iter().enumerate() {
        // (Where a body is it is itself, and compared as one.)
        if s.props.has_body(world.things.handle(r)) {
            continue;
        }
        at.to_array()
            .iter()
            .for_each(|v| things.add(v.to_bits().into()));
    }
    for id in &world.things.ids {
        for part in id.as_bytes().chunks(8) {
            let mut eight = [0; 8];
            eight[..part.len()].copy_from_slice(part);
            things.add(u64::from_le_bytes(eight));
        }
    }
    let rows = &s.props.soma.rows;
    for i in 0..rows.len() {
        rows.position[i]
            .iter()
            .for_each(|v| bodies.add(v.to_bits()));
        rows.velocity[i]
            .iter()
            .for_each(|v| bodies.add(v.to_bits()));
    }
    let store = &s.monsters.combat.projectiles;
    for (at, way) in store.pos.iter().zip(&store.vel) {
        at.iter()
            .chain(way)
            .for_each(|v| shots.add(v.to_bits().into()));
    }
    chance.add(s.ticks);
    chance.add(s.monsters.combat.rng.clone().getrandbits(32).into());
    chance.add(s.gameplay.io.random.state());
    for &h in s.monsters.handles() {
        let Some(r) = world.things.row(h) else {
            continue;
        };
        let has = &world.things.props[r];
        for key in ["health", "angle"] {
            let v = has.get(key).and_then(fio_json::Value::as_f64);
            monsters.add(v.map_or(1, f64::to_bits));
        }
        for key in ["dead", "awake"] {
            let is = world.things.live_value(r, key);
            monsters.add(is.is_some_and(fio_json::Value::truthy).into());
        }
    }
    all.map(Fold::end)
}

/// Whether nothing but where loose things are is not the same: the frames put
/// that right (`crate::together_bodies`).
pub fn bodies_alone(parts: &[&str]) -> bool {
    parts == ["bodies"]
}

/// The parts in which two worlds are not one, by name; none: they are.
pub fn differs(a: &Digest, b: &Digest) -> Vec<&'static str> {
    let parts = PARTS.iter().zip(a.iter().zip(b));
    parts
        .filter(|(_, (a, b))| a != b)
        .map(|(p, _)| *p)
        .collect()
}

impl PlaySession {
    /// From now on this is one machine's part of a match on several, begun
    /// alike on all: it runs frames, and sees through the eyes of the player
    /// at `mine` (the first is the host's). `key`: the match's, another each time; what is made in it
    /// has the same UUIDs on every machine, and no other match has them.
    pub fn share(&mut self, mine: usize, key: [u8; 16]) {
        let mine = mine.min(self.players.len() - 1);
        self.together = Some(Box::new(Together {
            mine,
            pace: (mine > 0).then(Pace::new),
            foresees: true,
            ..Together::default()
        }));
        self.accumulator = 0.0;
        self.ids_from(key);
        for p in self.players.iter_mut() {
            p.input.clear();
        }
        self.players.act_as(mine);
    }

    /// Whose eyes this machine sees through.
    pub fn seat(&self) -> usize {
        let mine = self.together.as_ref().map_or(0, |t| t.mine);
        mine.min(self.players.len() - 1)
    }

    /// Two players at this machine, each with half of the view.
    pub fn split(&self) -> bool {
        self.players.len() > 1 && self.together.is_none() && !self.whole_view
    }

    /// How many frames are to be made for `elapsed` seconds more, besides
    /// those that wait.
    pub fn frames_due(&self, elapsed: f64) -> usize {
        let time = self.accumulator + elapsed.max(0.0) * self.world_speed;
        let ticks = (time / TICK_DT + 1e-9).floor() as usize;
        let waiting = self.together.as_ref().map_or(0, |t| t.waiting());
        ticks
            .min(crate::session::MAX_TICKS_PER_FRAME as usize)
            .saturating_sub(waiting)
    }

    /// The next frame, before its tick. False: there is none yet.
    pub(crate) fn take_frame(&mut self, world: &mut World) -> bool {
        let Some(t) = self.together.as_mut() else {
            return true;
        };
        let Some(frame) = t.frames.pop_front() else {
            return false;
        };
        self.players.act_as(0);
        self.take_bodies(world, &frame.bodies);
        let Some(t) = self.together.as_mut() else {
            return true;
        };
        if t.ran.is_multiple_of(COMPARED_EVERY) {
            let came_to = (t.ran, digest(self, world));
            if let Some(t) = self.together.as_mut() {
                t.digests.push(came_to);
            }
        }
        for place in frame.gone {
            let place = usize::from(place);
            let gone = self.remove_player(world, place);
            if let Some(t) = self.together.as_mut().filter(|t| gone && place < t.mine) {
                t.mine -= 1;
            }
        }
        for (place, (used, seat)) in frame.seats.into_iter().enumerate() {
            if let Some(t) = self.together.as_mut().filter(|t| t.mine == place) {
                let used = usize::from(used).min(t.open.len());
                t.ahead.heard = t.open.drain(..used).filter(|o| o.shot).count() > 0;
            }
            self.take_seat(place, seat);
        }
        if let Some(t) = self.together.as_mut() {
            t.ran += 1;
        }
        true
    }

    /// What the player at `place` does in the tick to come, and nothing else.
    pub fn take_seat(&mut self, place: usize, seat: SeatInput) {
        let Some(p) = self.players.get_mut(place) else {
            return;
        };
        p.input.clear();
        p.input.feed(seat.input);
        if let Some(shape) = seat.view {
            p.gui.view = shape;
        }
        if seat.leave {
            p.gui.request_leave();
        }
        if seat.close {
            p.gui.request_close();
        }
        if seat.open {
            p.gui.request_open();
        }
        p.gui.point(seat.point, seat.held);
        for way in seat.arrows {
            self.arrow_in_gui(place, way);
        }
        self.scroll_in_gui(place, i32::from(seat.wheel));
        if seat.click {
            self.click_of(place);
        }
    }

    /// The turn the view of the player at `place` has made that no tick has
    /// taken yet.
    pub(crate) fn turned_ahead(&self, place: usize) -> (f64, f64) {
        let p = &self.players[place];
        match &self.together {
            // (Who is dead, or has a pointer to move, does not turn.)
            Some(t) if t.mine == place => match p.vitals.dead || p.gui.holds_player() {
                true => (0.0, 0.0),
                false => t.ahead(),
            },
            Some(_) => (0.0, 0.0),
            None => p.input.pending().look,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn busy() -> SeatInput {
        let mut input = PlayerInput {
            move_x: -1.0,
            move_z: 1.0,
            look: (12.5, -3.25),
            turn: (1.5, 0.0),
            slots: vec![1, 5],
            keys: vec![("Tab", true), ("R", false), ("Mouse5", true)],
            ..PlayerInput::default()
        };
        input.actions = Actions::NONE.with(Action::Jump).with(Action::PrevWeapon);
        SeatInput {
            input,
            click: true,
            point: Some((0.25, -0.5)),
            held: true,
            arrows: vec![(1, 0), (0, -1)],
            wheel: -3,
            leave: true,
            close: true,
            open: true,
            view: Some(ViewShape {
                aspect: 1.5,
                fov_y: 1.25,
                height_px: 720.0,
            }),
        }
    }

    #[test]
    fn what_a_player_does_is_read_as_it_was_written() {
        assert_eq!(busy().as_sent(), busy());
        assert_eq!(SeatInput::default().as_sent(), SeatInput::default());
        let mut out = Out::default();
        SeatInput::default().write(&mut out);
        assert_eq!(out.0.len(), 2);
        // Once sent it goes on as it is, however often.
        let mut odd = SeatInput::default();
        odd.input.move_x = 0.3;
        odd.input.look = (0.1, f64::NAN);
        let sent = odd.as_sent();
        assert_eq!(sent.as_sent(), sent);
        assert_eq!(sent.input.look.1, 0.0);
    }

    #[test]
    fn a_frame_is_read_as_it_was_written_and_nonsense_is_refused() {
        let f = Frame {
            gone: vec![2],
            seats: vec![(1, busy()), (0, SeatInput::default())],
            ..Frame::default()
        };
        let mut out = Out::default();
        f.write(&mut out);
        assert_eq!(Frame::read(&mut In(&out.0)), Some(f));
        // Cut short anywhere it is none.
        for n in 0..out.0.len() {
            assert_eq!(Frame::read(&mut In(&out.0[..n])), None, "{n}");
        }
        // And whatever a byte is changed to, it is read or refused.
        for at in 0..out.0.len() {
            for to in [0, 1, 0x7f, 0x80, 0xff] {
                let mut bad = out.0.clone();
                bad[at] = to;
                if let Some(f) = Frame::read(&mut In(&bad)) {
                    assert!(f.seats.len() <= MAX_PLAYERS);
                }
            }
        }
    }

    #[test]
    fn two_in_one_tick_lose_no_press() {
        let mut a = busy();
        let mut b = SeatInput::default();
        b.input.look = (1.0, 1.0);
        b.input.move_z = -1.0;
        b.input.keys = vec![("R", true)];
        a.and(b);
        assert_eq!(a.input.look, (13.5, -2.25));
        assert_eq!((a.input.move_x, a.input.move_z), (0.0, -1.0));
        assert!(a.input.does(Action::PrevWeapon) && !a.input.does(Action::Jump));
        assert_eq!(a.input.keys.last(), Some(&("R", true)));
        assert_eq!(a.input.keys.len(), 4);
        assert!(a.click && a.open && a.view.is_some());
        let on = busy().goes_on();
        assert!(on.input.does(Action::Jump) && !on.input.does(Action::PrevWeapon));
        assert_eq!((on.input.move_z, on.input.look), (1.0, (0.0, 0.0)));
        assert!(!on.click && on.input.keys.is_empty());
    }
}
