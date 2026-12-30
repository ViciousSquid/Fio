//! How the inputs and the frames of a match on several machines go to and
//! fro (`crate::together`): no socket is here, only what is in a packet and
//! what follows from it.
//!
//! The host [leads](Lead): it goes at its own pace and never waits for one
//! packet. Each guest sends what its player does, a tick at a time, and the
//! host puts the next of it into the next frame; where a guest's has not come
//! in time its player goes on with what they held, and where more has come
//! than was used for a while two go into one tick. So a guest's own way
//! there and back is all that a guest is behind, and nobody else feels it.
//!
//! A packet may be lost, come twice or late: each repeats all that the other
//! side has not said it has. Each has its number, so that both know how many
//! are [lost](Line); and while nothing at all comes from the other side, only
//! one goes now and then, so that a line that is stuck is not filled up.

use std::collections::VecDeque;

use crate::players::MAX_PLAYERS;
use crate::together::{Digest, Frame, In, Out, SeatInput, MOST_FRAMES, PARTS};
use crate::together_bodies::Told;

/// What fits a packet that no network cuts in two.
const PACKET: usize = 1100;
/// Packets of frames to one guest at a time.
const AT_ONCE: usize = 4;
/// While more than so many bytes of frames are still to come to a guest, no
/// bodies are told of: a slow or a long line has room for the players.
const FULL: usize = 2 * PACKET;
/// Inputs a guest repeats at most, and those that a host keeps of one.
const MOST_INPUTS: usize = 120;
/// Ticks a player goes on with what they held when nothing more comes.
const GOES_ON: u32 = 20;
/// Over so many ticks it is seen whether a guest's inputs lie waiting.
const WATCHED: u32 = 40;
/// Ticks without one missing, after which the next that is missing is no
/// habit of the connection's: once it is there, nothing is kept in reserve.
const RARE: u32 = 240;
/// So many are too many at once: the rest go into one.
const TOO_MANY: usize = 10;
/// The digests of this many comparisons are kept.
const KEPT_DIGESTS: usize = 90;

/// After so many turns without a word from the other side a packet goes only
/// every so many turns (0.3 s, and ten in a second).
const STUCK: u32 = 18;
const SELDOM: u32 = 6;
/// The newest packets that did not come may be on their way still, and of
/// fewer than so many nothing is said.
const ON_THE_WAY: u32 = 4;
const ENOUGH: u32 = 30;

const FROM_GUEST: u8 = 1;
const FROM_HOST: u8 = 2;

/// Which match of those begun since the machines came together a packet is of.
pub fn epoch_of(packet: &[u8]) -> Option<u32> {
    let mut from = In(packet);
    from.byte()?;
    from.u32()
}

/// The packets to and from one machine, by their numbers.
#[derive(Clone, Debug, Default)]
struct Line {
    sent: u32,
    /// The newest that came, and by bit whether it and those before it did,
    /// of so many.
    newest: u32,
    came: u128,
    of: u32,
    /// How many of a hundred of ours do not come there, as they say.
    theirs: u8,
    /// Turns since any came.
    quiet: u32,
}

impl Line {
    /// What each packet has after its match: its number, and how many of a
    /// hundred of theirs are lost.
    fn head(&mut self, out: &mut Out) {
        self.sent = self.sent.wrapping_add(1);
        out.u32(self.sent);
        out.byte(self.lost_here());
    }

    fn came(&mut self, number: u32, lost: u8) {
        if number > self.newest {
            let on = number - self.newest;
            self.came = self.came.checked_shl(on).unwrap_or(0) | 1;
            self.of = self.of.saturating_add(on).min(u128::BITS);
            if self.newest == 0 {
                self.of = 1;
            }
            (self.newest, self.theirs, self.quiet) = (number, lost.min(100), 0);
        } else {
            self.came |= 1u128.checked_shl(self.newest - number).unwrap_or(0);
        }
    }

    fn lost_here(&self) -> u8 {
        if self.of < ENOUGH {
            return 0;
        }
        let of = self.of - ON_THE_WAY;
        let all = u128::MAX >> (u128::BITS - of);
        let came = (self.came >> ON_THE_WAY & all).count_ones();
        ((of - came) * 100 / of) as u8
    }

    /// The worse of both ways.
    fn lost(&self) -> u8 {
        self.lost_here().max(self.theirs)
    }

    /// One turn more. Whether something is to be sent in it.
    fn turn(&mut self) -> bool {
        self.quiet = self.quiet.saturating_add(1);
        self.quiet <= STUCK || self.quiet.is_multiple_of(SELDOM)
    }
}

/// The host's side.
#[derive(Debug)]
pub struct Lead {
    epoch: u32,
    /// By place.
    seats: Vec<Seat>,
    guests: Vec<Guest>,
    /// Who leaves in the next frame.
    leaves: Vec<u8>,
    /// How many frames there have been; the last of them, as sent.
    pub made: u64,
    log: VecDeque<Vec<u8>>,
    digests: VecDeque<(u64, Digest)>,
}

#[derive(Debug, Default)]
struct Seat {
    /// None: the host's own.
    machine: Option<u8>,
    waiting: VecDeque<SeatInput>,
    last: SeatInput,
    /// Ticks without any.
    silent: u32,
    /// Ticks that went on without one that is still to come.
    owed: usize,
    /// Ticks since one was missing last, and whether that was long before.
    calm: u32,
    rare: bool,
    /// The fewest that lay waiting after a tick, of so many.
    fewest: usize,
    seen: u32,
}

#[derive(Clone, Debug)]
struct Guest {
    machine: u8,
    /// The next input of theirs that is not here.
    next: u32,
    /// The frames they have, and have run.
    has: u64,
    ran: u64,
    /// The last comparison that was made with them.
    compared: u64,
    line: Line,
}

/// A guest's world is another than the host's.
#[derive(Clone, Debug, PartialEq)]
pub struct Apart {
    pub machine: u8,
    pub frame: u64,
    pub parts: Vec<&'static str>,
}

impl Seat {
    /// What this player does in the next tick, and how many of the inputs
    /// that came are in it.
    fn next(&mut self) -> (u8, SeatInput) {
        let Some(mut now) = self.waiting.pop_front() else {
            if self.silent == 0 {
                (self.rare, self.calm) = (self.calm > RARE, 0);
            }
            self.silent += 1;
            self.owed += 1;
            (self.fewest, self.seen) = (0, 0);
            self.last = match self.silent <= GOES_ON {
                true => self.last.goes_on(),
                false => SeatInput::default(),
            };
            return (0, self.last.clone());
        };
        self.silent = 0;
        self.calm = self.calm.saturating_add(1);
        let mut used = 1;
        let more = match self.waiting.len() {
            // (Their player has gone on already for what comes late: it goes
            // into one tick, and all is as quick as it was. Where that
            // happens again and again, some are to lie waiting.)
            n if self.owed > 0 && self.rare => self.owed.min(n),
            n if n > TOO_MANY => n - 2,
            n if n > 0 && self.seen >= WATCHED && self.fewest > 0 => 1,
            _ => 0,
        };
        for next in self.waiting.drain(..more) {
            now.and(next);
            used += 1;
        }
        self.owed = 0;
        if self.seen >= WATCHED || more > 0 {
            (self.fewest, self.seen) = (usize::MAX, 0);
        }
        self.fewest = self.fewest.min(self.waiting.len());
        self.seen += 1;
        self.last = now.clone();
        (used, now)
    }
}

impl Lead {
    /// `seats`: whose machine each player is at, by place; None: the host's.
    pub fn new(epoch: u32, seats: &[Option<u8>]) -> Lead {
        let seat = |machine: &Option<u8>| Seat {
            machine: *machine,
            fewest: usize::MAX,
            ..Seat::default()
        };
        let guest = |machine| Guest {
            machine,
            next: 0,
            has: 0,
            ran: 0,
            compared: 0,
            line: Line::default(),
        };
        Lead {
            epoch,
            seats: seats.iter().take(MAX_PLAYERS).map(seat).collect(),
            guests: seats.iter().flatten().copied().map(guest).collect(),
            leaves: Vec::new(),
            made: 0,
            log: VecDeque::new(),
            digests: VecDeque::new(),
        }
    }

    pub fn epoch(&self) -> u32 {
        self.epoch
    }

    /// Whether anybody else is in it.
    pub fn alone(&self) -> bool {
        self.guests.is_empty()
    }

    pub fn has(&self, machine: u8) -> bool {
        self.guests.iter().any(|g| g.machine == machine)
    }

    /// Whether there is room for bodies in the next frame.
    pub fn roomy(&self) -> bool {
        let had = self.guests.iter().map(|g| g.has).min().unwrap_or(self.made);
        let first = self.made - self.log.len() as u64;
        let late = self.log.iter().skip(had.saturating_sub(first) as usize);
        late.map(Vec::len).sum::<usize>() < FULL
    }

    /// The next frame, with what the host's own player does.
    pub fn make(&mut self, own: &SeatInput) -> Frame {
        self.make_with(own, Vec::new())
    }

    /// [`make`](Self::make), with those of the host's bodies that are told of
    /// ([`crate::session::PlaySession::bodies_to_tell`]).
    pub fn make_with(&mut self, own: &SeatInput, bodies: Vec<Told>) -> Frame {
        let mut frame = Frame {
            gone: std::mem::take(&mut self.leaves),
            seats: Vec::with_capacity(self.seats.len()),
            bodies,
        };
        for seat in &mut self.seats {
            frame.seats.push(match seat.machine {
                None => (1, own.as_sent()),
                // (Two in one: as it is read.)
                Some(_) => {
                    let (used, does) = seat.next();
                    (used, does.as_sent())
                }
            });
        }
        let mut out = Out::default();
        frame.write(&mut out);
        self.made += 1;
        self.log.push_back(out.0);
        let had = self.guests.iter().map(|g| g.has).min().unwrap_or(self.made);
        let first = self.made - self.log.len() as u64;
        self.log.drain(..had.saturating_sub(first) as usize);
        while self.log.len() > MOST_FRAMES {
            self.log.pop_front();
        }
        frame
    }

    /// The player at `machine` is no longer in it, from the next frame on.
    pub fn leave(&mut self, machine: u8) {
        self.guests.retain(|g| g.machine != machine);
        while let Some(at) = self.seats.iter().position(|s| s.machine == Some(machine)) {
            self.seats.remove(at);
            self.leaves.push(at as u8);
        }
    }

    /// A packet of a guest's. None: it is no such packet, or of another match.
    pub fn hear(&mut self, machine: u8, packet: &[u8]) -> Option<Option<Apart>> {
        let mut from = In(packet);
        if from.byte()? != FROM_GUEST || from.u32()? != self.epoch {
            return None;
        }
        let made = self.made;
        let guest = self.guests.iter_mut().find(|g| g.machine == machine)?;
        let (number, lost) = (from.u32()?, from.byte()?);
        let (has, ran) = (u64::from(from.u32()?), u64::from(from.u32()?));
        if has > made || ran > has {
            return None;
        }
        guest.line.came(number, lost);
        (guest.has, guest.ran) = (guest.has.max(has), guest.ran.max(ran));
        let mut n = from.u32()?;
        let seat = self.seats.iter_mut().find(|s| s.machine == Some(machine))?;
        for _ in 0..from.byte()? {
            let input = SeatInput::read(&mut from)?;
            if n == guest.next && seat.waiting.len() < MOST_INPUTS {
                seat.waiting.push_back(input);
                guest.next += 1;
            }
            n = n.checked_add(1)?;
        }
        if from.byte()? == 0 {
            return Some(None);
        }
        let frame = u64::from(from.u32()?);
        let mut theirs = Digest::default();
        for part in &mut theirs {
            *part = from.u32()?;
        }
        if frame <= guest.compared {
            return Some(None);
        }
        let Some((_, ours)) = self.digests.iter().find(|d| d.0 == frame) else {
            return Some(None);
        };
        guest.compared = frame;
        let parts = crate::together::differs(ours, &theirs);
        Some((!parts.is_empty()).then_some(Apart {
            machine,
            frame,
            parts,
        }))
    }

    /// What the host's own world has come to.
    pub fn came_to(&mut self, digests: impl IntoIterator<Item = (u64, Digest)>) {
        self.digests.extend(digests);
        while self.digests.len() > KEPT_DIGESTS {
            self.digests.pop_front();
        }
    }

    /// What `machine` is to be sent in this turn: every frame it has not said
    /// it has, as many as go at once. While nothing comes from it, seldom, and
    /// the oldest alone.
    pub fn packets(&mut self, machine: u8) -> Vec<Vec<u8>> {
        let Some(g) = self.guests.iter_mut().find(|g| g.machine == machine) else {
            return Vec::new();
        };
        if !g.line.turn() {
            return Vec::new();
        }
        let most = if g.line.quiet > STUCK { 1 } else { AT_ONCE };
        let first = self.made - self.log.len() as u64;
        let mut at = g.has.max(first);
        let mut all = Vec::new();
        while all.len() < most {
            let mut out = Out::default();
            out.byte(FROM_HOST);
            out.u32(self.epoch);
            g.line.head(&mut out);
            out.u32(g.next);
            out.u32(at as u32);
            let count = out.0.len();
            out.byte(0);
            while at < self.made && out.0[count] < u8::MAX {
                let frame = &self.log[(at - first) as usize];
                if out.0.len() + frame.len() > PACKET && out.0[count] > 0 {
                    break;
                }
                out.0.extend(frame);
                out.0[count] += 1;
                at += 1;
            }
            // (One at least: it says what has come of theirs.)
            let done = out.0[count] == 0;
            if !done || all.is_empty() {
                all.push(out.0);
            }
            if done || at == self.made {
                break;
            }
        }
        all
    }

    /// How many of a hundred packets to or from `machine` are lost.
    pub fn lost(&self, machine: u8) -> u8 {
        let guest = self.guests.iter().find(|g| g.machine == machine);
        guest.map_or(0, |g| g.line.lost())
    }

    /// The guest who is furthest behind, and by how many frames.
    pub fn behind(&self) -> Option<(u8, u64)> {
        let all = self.guests.iter().map(|g| (g.machine, self.made - g.ran));
        all.max_by_key(|g| g.1)
    }
}

/// A guest's side.
#[derive(Debug, Default)]
pub struct Follow {
    epoch: u32,
    /// Inputs the host has not said it has, and which is the first.
    sent: VecDeque<Vec<u8>>,
    first: u32,
    /// The frames that have come.
    has: u64,
    digest: Option<(u64, Digest)>,
    line: Line,
}

impl Follow {
    pub fn new(epoch: u32) -> Follow {
        Follow {
            epoch,
            ..Follow::default()
        }
    }

    pub fn epoch(&self) -> u32 {
        self.epoch
    }

    /// One tick more of what the player here does. False: the host has taken
    /// none for so long that it is not kept.
    pub fn does(&mut self, input: &SeatInput) -> bool {
        let room = self.sent.len() < MOST_INPUTS;
        if room {
            let mut out = Out::default();
            input.write(&mut out);
            self.sent.push_back(out.0);
        }
        room
    }

    /// What this world has come to: the last is told.
    pub fn came_to(&mut self, digests: impl IntoIterator<Item = (u64, Digest)>) {
        self.digest = digests.into_iter().last().or(self.digest);
    }

    /// How many of a hundred packets to or from the host are lost.
    pub fn lost(&self) -> u8 {
        self.line.lost()
    }

    /// The packet for the host in this turn, `ran` frames having been run.
    /// While nothing comes from there, only seldom one.
    pub fn packet(&mut self, ran: u64) -> Option<Vec<u8>> {
        if !self.line.turn() {
            return None;
        }
        let mut out = Out::default();
        out.byte(FROM_GUEST);
        out.u32(self.epoch);
        self.line.head(&mut out);
        out.u32(self.has as u32);
        out.u32(ran.min(self.has) as u32);
        out.u32(self.first);
        let count = out.0.len();
        out.byte(0);
        for input in &self.sent {
            if out.0.len() + input.len() + 4 * (PARTS.len() + 1) + 1 > PACKET {
                break;
            }
            out.0.extend(input);
            out.0[count] += 1;
        }
        match &self.digest {
            Some((frame, parts)) => {
                out.byte(1);
                out.u32(*frame as u32);
                parts.iter().for_each(|p| out.u32(*p));
            }
            None => out.byte(0),
        }
        Some(out.0)
    }

    /// The frames in a packet of the host's that are new, in order. None: it
    /// is no such packet, or of another match.
    pub fn hear(&mut self, packet: &[u8]) -> Option<Vec<Frame>> {
        let mut from = In(packet);
        if from.byte()? != FROM_HOST || from.u32()? != self.epoch {
            return None;
        }
        let (number, lost) = (from.u32()?, from.byte()?);
        let taken = from.u32()?.checked_sub(self.first);
        let mut at = u64::from(from.u32()?);
        let mut new = Vec::new();
        for _ in 0..from.byte()? {
            let frame = Frame::read(&mut from)?;
            if at == self.has + new.len() as u64 {
                new.push(frame);
            }
            at += 1;
        }
        self.line.came(number, lost);
        self.has += new.len() as u64;
        // (What came late says less than is known.)
        let taken = taken.map_or(0, |n| (n as usize).min(self.sent.len()));
        self.sent.drain(..taken);
        self.first += taken as u32;
        Some(new)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::Action;

    fn press(n: u8) -> SeatInput {
        let mut s = SeatInput::default();
        s.input.slots = vec![n];
        s.input.look = (1.0, 0.0);
        s.input.actions.set(Action::Jump, true);
        s
    }

    /// Whatever is lost, every press arrives once and in order, and the
    /// guest has every frame the host made.
    #[test]
    fn nothing_is_lost_where_every_other_packet_is() {
        let mut lead = Lead::new(7, &[None, Some(3)]);
        let mut follow = Follow::new(7);
        let mut drop = 0u32;
        let mut lost = move || {
            drop = drop.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            drop >> 16 & 1 == 1
        };
        let (mut made, mut got) = (Vec::new(), Vec::new());
        for tick in 0..600u32 {
            if tick < 400 {
                assert!(follow.does(&press((tick % 200) as u8)));
            }
            if !lost() {
                assert!(lead
                    .hear(3, &follow.packet(got.len() as u64).unwrap())
                    .is_some());
            }
            made.push(lead.make(&press(9)));
            for packet in lead.packets(3) {
                assert!(packet.len() <= PACKET);
                if !lost() {
                    got.extend(follow.hear(&packet).unwrap());
                }
            }
        }
        for _ in 0..20 {
            lead.hear(3, &follow.packet(got.len() as u64).unwrap())
                .unwrap();
            for packet in lead.packets(3) {
                got.extend(follow.hear(&packet).unwrap());
            }
        }
        assert_eq!(made, got);
        let slots: Vec<u8> = got
            .iter()
            .flat_map(|f| f.seats[1].1.input.slots.clone())
            .collect();
        let all: Vec<u8> = (0..400).map(|n| (n % 200) as u8).collect();
        assert_eq!(slots, all);
        let turned: f64 = got.iter().map(|f| f.seats[1].1.input.look.0).sum();
        assert_eq!(turned, 400.0);
        let used: usize = got.iter().map(|f| usize::from(f.seats[1].0)).sum();
        assert_eq!(used, 400);
        // Who says nothing any more stands still.
        assert_eq!(got.last().unwrap().seats[1], (0, SeatInput::default()));
        assert_eq!(lead.behind(), Some((3, 0)));
    }

    /// What comes late goes into one tick, with every press, and none of the
    /// ticks between them shot by itself.
    #[test]
    fn what_comes_late_is_made_good_at_once() {
        let mut lead = Lead::new(1, &[None, Some(3)]);
        let mut follow = Follow::new(1);
        let mut shoots = press(1);
        shoots.click = true;
        shoots.input.actions.set(Action::Fire, true);
        shoots.input.move_z = 1.0;
        let own = SeatInput::default();
        for _ in 0..=RARE + 1 {
            follow.does(&shoots);
            lead.hear(3, &follow.packet(0).unwrap()).unwrap();
            lead.make(&own);
            for p in lead.packets(3) {
                follow.hear(&p);
            }
        }
        for _ in 0..6 {
            follow.does(&shoots);
            let f = lead.make(&own).seats.remove(1);
            assert_eq!(f.0, 0);
            assert!(f.1.input.move_z == 1.0 && !f.1.click && !f.1.input.does(Action::Fire));
        }
        follow.does(&shoots);
        lead.hear(3, &follow.packet(0).unwrap()).unwrap();
        let (used, all) = lead.make(&own).seats.remove(1);
        assert_eq!((used, all.input.slots.len(), all.input.look.0), (7, 7, 7.0));
        assert_eq!(lead.make(&own).seats[1].0, 0);
    }

    #[test]
    fn who_leaves_is_told_in_a_frame() {
        let mut lead = Lead::new(1, &[None, Some(1), Some(2)]);
        lead.make(&SeatInput::default());
        lead.leave(1);
        let f = lead.make(&SeatInput::default());
        assert_eq!((f.gone, f.seats.len()), (vec![1], 2));
        assert!(!lead.has(1) && lead.has(2) && !lead.alone());
        assert!(lead.make(&SeatInput::default()).gone.is_empty());
    }

    #[test]
    fn worlds_that_differ_are_told_apart_once() {
        let mut lead = Lead::new(1, &[None, Some(1)]);
        let mut follow = Follow::new(1);
        for _ in 0..3 {
            lead.make(&SeatInput::default());
        }
        for p in lead.packets(1) {
            follow.hear(&p).unwrap();
        }
        lead.came_to([(0, [1; PARTS.len()]), (2, [1; PARTS.len()])]);
        follow.came_to([(2, [1, 2, 1, 1, 1, 1])]);
        let apart = lead.hear(1, &follow.packet(3).unwrap()).unwrap().unwrap();
        assert_eq!((apart.frame, apart.parts), (2, vec!["things"]));
        assert_eq!(lead.hear(1, &follow.packet(3).unwrap()), Some(None));
    }

    #[test]
    fn nonsense_is_refused() {
        let mut lead = Lead::new(1, &[None, Some(1)]);
        let mut follow = Follow::new(1);
        follow.does(&press(1));
        let good = follow.packet(0).unwrap();
        for n in 0..good.len() {
            assert!(lead.hear(1, &good[..n]).is_none() || n > 19, "{n}");
        }
        assert_eq!(lead.hear(2, &good), None);
        assert_eq!(Follow::new(2).hear(&lead.packets(1)[0]), None);
        // Of a frame that never was.
        let mut far = good.clone();
        far[10] = 9;
        assert_eq!(lead.hear(1, &far), None);
        for at in 0..good.len() {
            let mut bad = good.clone();
            bad[at] ^= 0xff;
            let _ = lead.hear(1, &bad);
        }
        let sent = {
            lead.make(&press(2));
            lead.packets(1).remove(0)
        };
        for at in 0..sent.len() {
            let mut bad = sent.clone();
            bad[at] ^= 0xff;
            let _ = follow.hear(&bad);
        }
    }

    /// Every fifth is lost one way, none the other: both know.
    #[test]
    fn what_is_lost_is_counted() {
        let mut lead = Lead::new(1, &[None, Some(1)]);
        let mut follow = Follow::new(1);
        for n in 0..400 {
            follow.does(&press(1));
            let packet = follow.packet(0).unwrap();
            assert!(lead.hear(1, &packet).is_some());
            // (Twice is once.)
            assert!(lead.hear(1, &packet).is_some());
            lead.make(&press(2));
            // (Of the frames each is told alone here.)
            lead.guests[0].has = lead.made - 1;
            follow.has = lead.made - 1;
            for p in lead.packets(1) {
                if n % 5 > 0 {
                    follow.hear(&p).unwrap();
                }
            }
        }
        assert!((18..=22).contains(&follow.lost()), "{}", follow.lost());
        assert_eq!(follow.line.theirs, 0);
        assert!((18..=22).contains(&lead.lost(1)), "{}", lead.lost(1));
        assert_eq!((lead.guests[0].line.lost_here(), lead.lost(7)), (0, 0));
    }

    #[test]
    fn packets_out_of_order_and_far_apart_are_counted_right() {
        let mut line = Line::default();
        let all = 1..=200u32;
        all.map(|n| n ^ 1).for_each(|n| line.came(n, 0));
        assert_eq!(line.lost_here(), 0);
        line.came(u32::MAX, 200);
        assert_eq!((line.lost_here(), line.theirs), (100, 100));
        line.came(0, 0);
        assert_eq!(line.newest, u32::MAX);
    }

    /// Nothing comes for two seconds: ten packets a second go, and after the
    /// first word all of it is there at once.
    #[test]
    fn a_stuck_line_is_not_filled_up() {
        let mut lead = Lead::new(1, &[None, Some(1)]);
        let mut follow = Follow::new(1);
        let mut sent = [0, 0];
        for _ in 0..120 {
            follow.does(&press(1));
            lead.make(&press(2));
            sent[0] += usize::from(follow.packet(0).is_some());
            sent[1] += lead.packets(1).len();
        }
        assert!(sent.iter().all(|n| (30..=40).contains(n)), "{sent:?}");
        let word = (0..SELDOM).find_map(|_| follow.packet(0));
        lead.hear(1, &word.unwrap()).unwrap();
        let mut came = 0;
        for p in lead.packets(1) {
            came += follow.hear(&p).unwrap().len();
        }
        assert_eq!(came, 120);
        // (All they did does not fit one packet: it is there after the next.)
        let used = lead.make(&press(2)).seats[1].0;
        for p in lead.packets(1) {
            follow.hear(&p).unwrap();
        }
        lead.hear(1, &follow.packet(121).unwrap()).unwrap();
        assert_eq!(
            u32::from(used) + lead.make(&press(2)).seats[1].0 as u32,
            118
        );
    }
}
