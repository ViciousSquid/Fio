//! Messages between machines over one UDP socket: whole, in order and once.
//!
//! UDP, and not TCP, for home routers: one lets a packet in only from where
//! something was sent to before. Who joins opens their own router by
//! knocking; the host's is opened by the router's leave (`upnp.rs`) or by
//! sending to the one who knocks ([`Endpoint::punch`]).
//!
//! A message goes as numbered pieces. The other side says up to where it has
//! them all and which of the next 64 it has too; what is missing is sent
//! again. How many are on the way at once grows until some are lost.

use crate::code::{at_home, random};
use crate::stun;
use std::collections::{BTreeMap, VecDeque};
use std::io::ErrorKind;
use std::net::{SocketAddr, SocketAddrV4, UdpSocket};

const MAGIC: [u8; 2] = *b"FN";
const VERSION: u8 = 1;
/// Magic, version, kind, connection; and the check sum behind it all.
const HEAD: usize = 8;
const TAIL: usize = 4;
/// Bytes of a piece: with everything about it, less than any line's packet.
const CHUNK: usize = 1150;
const WINDOW: f64 = 512.0;
const FIRST_WINDOW: f64 = 16.0;
/// However much is lost, so many pieces are on the way at once: over the
/// Internet, and in a network at home. (A wireless one loses some by itself,
/// not because it is given too much; and everybody waits for what a match
/// begins from.) No more than the other side can say at once that it has, and
/// than Windows keeps for a program that has not looked yet, 64 KB.
const LEAST: f64 = 16.0;
const LEAST_AT_HOME: f64 = 48.0;
/// Pieces that may be waiting to be sent, before a peer is given up.
const BEHIND: usize = 128 * 1024;
const PING_EVERY: f64 = 0.5;
pub const TIMEOUT: f64 = 20.0;
const KNOCK_EVERY: f64 = 0.25;
const PUNCH_EVERY: f64 = 0.5;
/// Machines at a host's door or in, at most, and of one address.
const MAX_PEERS: usize = 24;
const MAX_OF_ONE: usize = 8;
/// The largest message a host takes, and one who joined (a whole game).
const FROM_GUEST: usize = 1 << 20;
const FROM_HOST: usize = 256 << 20;
/// Messages a second a guest may send.
const FLOOD: u32 = 2000;

mod kind {
    pub const KNOCK: u8 = 1;
    pub const COME: u8 = 2;
    pub const PIECE: u8 = 3;
    pub const HAVE: u8 = 4;
    pub const PING: u8 = 5;
    pub const PONG: u8 = 6;
    pub const BYE: u8 = 7;
    pub const PUNCH: u8 = 8;
    pub const FULL: u8 = 9;
    pub const WHO: u8 = 10;
    pub const HERE: u8 = 11;
    pub const QUICK: u8 = 12;
}

pub type PeerId = u32;

#[derive(Debug, PartialEq)]
pub enum Heard {
    Connected(PeerId),
    Message(PeerId, Vec<u8>),
    /// Sent once: not in order, and perhaps not all of them.
    Quick(PeerId, Vec<u8>),
    Gone(PeerId, String),
    /// The address the Internet sees this socket by.
    Seen(SocketAddrV4),
    /// Somebody of this network asks what is played here.
    Who(SocketAddrV4),
    Here(SocketAddrV4, Vec<u8>),
}

const TABLE: [u32; 256] = {
    let (mut table, mut i) = ([0u32; 256], 0);
    while i < 256 {
        let (mut c, mut bit) = (i as u32, 0);
        while bit < 8 {
            c = if c & 1 == 1 {
                c >> 1 ^ 0xEDB8_8320
            } else {
                c >> 1
            };
            bit += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
};

fn crc(data: &[u8]) -> u32 {
    !data
        .iter()
        .fold(!0, |c: u32, b| TABLE[(c as u8 ^ b) as usize] ^ c >> 8)
}

fn packet(kind: u8, conn: u32, body: &[&[u8]]) -> Vec<u8> {
    let mut out = vec![MAGIC[0], MAGIC[1], VERSION, kind];
    out.extend(conn.to_be_bytes());
    body.iter().for_each(|b| out.extend_from_slice(b));
    out.extend(crc(&out).to_be_bytes());
    out
}

/// Kind, connection and body; `None`: no packet of ours, or a damaged one.
fn open(data: &[u8]) -> Option<(u8, u32, &[u8])> {
    let (body, sum) = data.split_at_checked(data.len().checked_sub(TAIL)?)?;
    if body.len() < HEAD || body[..2] != MAGIC || body[2] != VERSION {
        return None;
    }
    (crc(body).to_be_bytes() == sum).then(|| (body[3], number(&body[4..8]), &body[HEAD..]))
}

fn number(b: &[u8]) -> u32 {
    b.iter().take(4).fold(0, |n, &b| n << 8 | b as u32)
}

struct Sent {
    seq: u32,
    packet: Vec<u8>,
    at: f64,
    times: u32,
    /// Later pieces that came before it.
    passed: u32,
}

struct Peer {
    id: PeerId,
    at: SocketAddrV4,
    conn: u32,
    /// Let in: the other side answers.
    open: bool,
    knocked: f64,
    // Out.
    next: u32,
    queue: VecDeque<(bool, Vec<u8>)>,
    unacked: VecDeque<Sent>,
    window: f64,
    enough: f64,
    /// No loss before this shrinks the window again.
    shrunk: f64,
    // In.
    expected: u32,
    early: BTreeMap<u32, (bool, Vec<u8>)>,
    whole: Vec<u8>,
    owes: bool,
    count: (f64, u32),
    // Time.
    heard: f64,
    pinged: f64,
    trip: Option<f64>,
    vary: f64,
}

impl Peer {
    fn new(id: PeerId, at: SocketAddrV4, conn: u32, now: f64) -> Peer {
        Peer {
            id,
            at,
            conn,
            open: false,
            knocked: f64::MIN,
            next: 1,
            queue: VecDeque::new(),
            unacked: VecDeque::new(),
            window: FIRST_WINDOW,
            enough: WINDOW,
            shrunk: f64::MIN,
            expected: 1,
            early: BTreeMap::new(),
            whole: Vec::new(),
            owes: false,
            count: (now, 0),
            heard: now,
            pinged: f64::MIN,
            trip: None,
            vary: 0.1,
        }
    }

    fn wait(&self) -> f64 {
        (self.trip.unwrap_or(0.2) + 4.0 * self.vary).clamp(0.05, 1.5)
    }

    fn have(&mut self, expected: u32, bits: u64) {
        let before = self.unacked.len();
        let has = |seq: u32| {
            seq < expected
                || (seq > expected && seq - expected <= 64 && bits >> (seq - expected - 1) & 1 == 1)
        };
        let last = self
            .unacked
            .iter()
            .rev()
            .find(|s| has(s.seq))
            .map(|s| s.seq);
        self.unacked.retain_mut(|s| {
            s.passed += last.is_some_and(|l| l > s.seq) as u32;
            !has(s.seq)
        });
        let got = (before - self.unacked.len()) as f64;
        self.window += if self.window < self.enough {
            got
        } else {
            got / self.window
        };
        self.window = self.window.min(WINDOW);
    }

    fn pong(&mut self, trip: f64) {
        if !(0.0..10.0).contains(&trip) {
            return;
        }
        match self.trip {
            None => (self.trip, self.vary) = (Some(trip), trip / 2.0),
            Some(t) => {
                self.vary += ((trip - t).abs() - self.vary) / 4.0;
                self.trip = Some(t + (trip - t) / 8.0);
            }
        }
    }

    /// A piece that came; the messages it makes whole. Err: it is to go.
    fn piece(
        &mut self,
        seq: u32,
        last: bool,
        data: &[u8],
        most: usize,
    ) -> Result<Vec<Vec<u8>>, &'static str> {
        self.owes = true;
        if seq < self.expected || seq - self.expected > 2 * WINDOW as u32 {
            return Ok(Vec::new());
        }
        self.early
            .entry(seq)
            .or_insert_with(|| (last, data.to_vec()));
        let mut out = Vec::new();
        while let Some((last, data)) = self.early.remove(&self.expected) {
            self.expected += 1;
            self.whole.extend(data);
            if self.whole.len() > most {
                return Err("It sent more than it may.");
            }
            if last {
                out.push(std::mem::take(&mut self.whole));
            }
        }
        Ok(out)
    }

    /// What is to be sent now.
    fn due(&mut self, now: f64) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        if std::mem::take(&mut self.owes) {
            let has = |i: &u32| self.early.contains_key(&(self.expected + 1 + i));
            let bits = (0..64).filter(has).fold(0u64, |b, i| b | 1 << i);
            out.push(packet(
                kind::HAVE,
                self.conn,
                &[&self.expected.to_be_bytes(), &bits.to_be_bytes()],
            ));
        }
        let (wait, mut lost) = (self.wait(), false);
        for s in &mut self.unacked {
            // Three that came past it: it is lost, there is no need to wait.
            let slow = now - s.at >= wait * f64::from(1 << (s.times - 1).min(3));
            if slow || (s.passed >= 3 && s.times == 1) {
                (s.at, s.times, s.passed) = (now, s.times + 1, 0);
                lost = true;
                out.push(s.packet.clone());
            }
        }
        if lost && now >= self.shrunk {
            let least = match at_home((*self.at.ip()).into()) {
                true => LEAST_AT_HOME,
                false => LEAST,
            };
            self.enough = (self.window / 2.0).max(least);
            self.window = self.enough;
            self.shrunk = now + wait;
        }
        while (self.unacked.len() as f64) < self.window {
            let Some((last, data)) = self.queue.pop_front() else {
                break;
            };
            let packet = packet(
                kind::PIECE,
                self.conn,
                &[&self.next.to_be_bytes(), &[last as u8], &data],
            );
            out.push(packet.clone());
            self.unacked.push_back(Sent {
                seq: self.next,
                packet,
                at: now,
                times: 1,
                passed: 0,
            });
            self.next += 1;
        }
        if now - self.pinged >= PING_EVERY {
            self.pinged = now;
            out.push(packet(
                kind::PING,
                self.conn,
                &[&now.to_bits().to_be_bytes()],
            ));
        }
        out
    }
}

/// Whether a packet is lost.
#[cfg(test)]
type Lose = Box<dyn FnMut(&[u8]) -> bool + Send>;

/// The socket and all it is connected with. Times are in seconds, of any
/// clock that only goes forward.
pub struct Endpoint {
    socket: UdpSocket,
    host: bool,
    peers: Vec<Peer>,
    last_id: PeerId,
    /// Until when, when next, and where to.
    punches: Vec<(f64, f64, SocketAddrV4)>,
    asked: Option<stun::Asked>,
    buffer: Vec<u8>,
    #[cfg(test)]
    pub lose: Option<Lose>,
}

impl Endpoint {
    /// A host's, which lets machines knock, or that of one who joins.
    pub fn open(host: bool, port: u16) -> std::io::Result<Endpoint> {
        let socket = UdpSocket::bind(("0.0.0.0", port))?;
        socket.set_nonblocking(true)?;
        socket.set_broadcast(true)?;
        Ok(Endpoint {
            socket,
            host,
            peers: Vec::new(),
            last_id: 0,
            punches: Vec::new(),
            asked: None,
            buffer: vec![0; 65536],
            #[cfg(test)]
            lose: None,
        })
    }

    pub fn port(&self) -> u16 {
        self.socket.local_addr().map_or(0, |a| a.port())
    }

    fn put(&mut self, packet: &[u8], to: SocketAddrV4) {
        #[cfg(test)]
        if self.lose.as_mut().is_some_and(|lose| lose(packet)) {
            return;
        }
        // (What does not go is as if lost: it is sent again.)
        let _ = self.socket.send_to(packet, to);
    }

    /// Knock at a host's until it answers or [`Endpoint::drop`] is called.
    pub fn knock(&mut self, at: SocketAddrV4, now: f64) -> PeerId {
        self.last_id += 1;
        let conn = u32::from_le_bytes(random());
        self.peers.push(Peer::new(self.last_id, at, conn, now));
        self.last_id
    }

    /// Send towards `to` until `until`, for this router to let it in.
    pub fn punch(&mut self, to: SocketAddrV4, until: f64) {
        self.punches.retain(|p| p.2 != to);
        self.punches.push((until, f64::MIN, to));
    }

    /// Ask `server` where the Internet sees this socket.
    pub fn ask(&mut self, server: SocketAddrV4) {
        let id = *self.asked.get_or_insert_with(random);
        self.put(&stun::question(id), server);
    }

    /// Ask this network who hosts, at the ports a host may have.
    pub fn who(&mut self, ports: std::ops::Range<u16>) {
        let who = packet(kind::WHO, 0, &[]);
        for port in ports {
            self.put(&who, SocketAddrV4::new(std::net::Ipv4Addr::BROADCAST, port));
        }
    }

    pub fn here(&mut self, to: SocketAddrV4, about: &[u8]) {
        self.put(&packet(kind::HERE, 0, &[about]), to);
    }

    fn peer(&mut self, id: PeerId) -> Option<&mut Peer> {
        self.peers.iter_mut().find(|p| p.id == id)
    }

    pub fn send(&mut self, to: PeerId, message: &[u8]) {
        let Some(p) = self.peer(to) else { return };
        let n = message.len().div_ceil(CHUNK).max(1);
        for i in 0..n {
            let piece = &message[i * CHUNK..message.len().min((i + 1) * CHUNK)];
            p.queue.push_back((i + 1 == n, piece.to_vec()));
        }
    }

    /// `message` once, now: it may be lost, come late or twice. One that fits
    /// no packet does not go.
    pub fn quick(&mut self, to: PeerId, message: &[u8]) {
        let Some(p) = self.peer(to).filter(|p| p.open) else {
            return;
        };
        if message.len() <= CHUNK {
            let (packet, at) = (packet(kind::QUICK, p.conn, &[message]), p.at);
            self.put(&packet, at);
        }
    }

    pub fn address(&self, id: PeerId) -> Option<SocketAddrV4> {
        self.peers.iter().find(|p| p.id == id).map(|p| p.at)
    }

    /// The round trip in seconds, once it is known.
    pub fn trip(&self, id: PeerId) -> Option<f64> {
        self.peers.iter().find(|p| p.id == id)?.trip
    }

    /// Pieces that have not come to `id` yet.
    #[cfg(test)]
    fn waiting(&self, id: PeerId) -> usize {
        let p = self.peers.iter().find(|p| p.id == id);
        p.map_or(0, |p| p.queue.len() + p.unacked.len())
    }

    /// End it with `id`, and tell it.
    pub fn drop(&mut self, id: PeerId) {
        let Some(i) = self.peers.iter().position(|p| p.id == id) else {
            return;
        };
        let p = self.peers.remove(i);
        let bye = packet(kind::BYE, p.conn, &[]);
        (0..3).for_each(|_| self.put(&bye, p.at));
    }

    /// Take in what came, and send what is due.
    pub fn poll(&mut self, now: f64) -> Vec<Heard> {
        let mut heard = Vec::new();
        let mut buffer = std::mem::take(&mut self.buffer);
        for _ in 0..4096 {
            match self.socket.recv_from(&mut buffer) {
                Ok((n, SocketAddr::V4(from))) => self.take(&buffer[..n], from, now, &mut heard),
                Ok(_) => {}
                // Windows says here that nobody was at an address sent to.
                Err(e)
                    if matches!(
                        e.kind(),
                        ErrorKind::ConnectionReset | ErrorKind::Interrupted
                    ) => {}
                Err(_) => break,
            }
        }
        self.buffer = buffer;
        let punch = packet(kind::PUNCH, 0, &[]);
        self.punches.retain(|p| now < p.0);
        for i in 0..self.punches.len() {
            if now - self.punches[i].1 >= PUNCH_EVERY {
                self.punches[i].1 = now;
                self.put(&punch, self.punches[i].2);
            }
        }
        let mut gone = Vec::new();
        for i in 0..self.peers.len() {
            let p = &mut self.peers[i];
            let to = p.at;
            let out = if p.open {
                if now - p.heard > TIMEOUT {
                    gone.push((p.id, "The connection was lost."));
                } else if p.queue.len() > BEHIND {
                    gone.push((p.id, "The connection could not keep up."));
                }
                p.due(now)
            } else if now - p.knocked >= KNOCK_EVERY {
                p.knocked = now;
                vec![packet(kind::KNOCK, p.conn, &[])]
            } else {
                Vec::new()
            };
            out.iter().for_each(|o| self.put(o, to));
        }
        for (id, why) in gone {
            self.drop(id);
            heard.push(Heard::Gone(id, why.into()));
        }
        heard
    }

    fn take(&mut self, data: &[u8], from: SocketAddrV4, now: f64, heard: &mut Vec<Heard>) {
        if let Some((id, at)) = stun::answer(data) {
            if self.asked == Some(id) {
                self.asked = None;
                heard.push(Heard::Seen(at));
            }
            return;
        }
        let Some((kind, conn, body)) = open(data) else {
            return;
        };
        match kind {
            kind::WHO if self.host && at_home((*from.ip()).into()) => {
                return heard.push(Heard::Who(from))
            }
            kind::HERE if !self.host => return heard.push(Heard::Here(from, body.to_vec())),
            _ => {}
        }
        let Some(i) = self
            .peers
            .iter()
            .position(|p| p.at == from && p.conn == conn)
        else {
            if kind == kind::KNOCK && self.host {
                self.come(from, conn, now, heard);
            }
            return;
        };
        let most = if self.host { FROM_GUEST } else { FROM_HOST };
        let p = &mut self.peers[i];
        let (id, mut answer) = (p.id, None);
        p.heard = now;
        let mut bad = None;
        match kind {
            kind::COME if !p.open && !self.host => {
                p.open = true;
                heard.push(Heard::Connected(id));
            }
            // (The answer was lost.)
            kind::KNOCK if self.host => answer = Some(packet(kind::COME, conn, &[])),
            kind::FULL if !p.open => bad = Some("The host has no room for more machines."),
            kind::PIECE if p.open && body.len() >= 5 => {
                match p.piece(number(body), body[4] & 1 == 1, &body[5..], most) {
                    Ok(messages) => {
                        if now - p.count.0 >= 1.0 {
                            p.count = (now, 0);
                        }
                        p.count.1 += messages.len() as u32;
                        if self.host && p.count.1 > FLOOD {
                            bad = Some("It sent more than it may.");
                        }
                        heard.extend(messages.into_iter().map(|m| Heard::Message(id, m)));
                    }
                    Err(why) => bad = Some(why),
                }
            }
            kind::QUICK if p.open => {
                if now - p.count.0 >= 1.0 {
                    p.count = (now, 0);
                }
                p.count.1 += 1;
                match self.host && p.count.1 > FLOOD {
                    true => bad = Some("It sent more than it may."),
                    false => heard.push(Heard::Quick(id, body.to_vec())),
                }
            }
            kind::HAVE if body.len() >= 12 => {
                let bits = (number(&body[4..]) as u64) << 32 | number(&body[8..]) as u64;
                p.have(number(body), bits);
            }
            kind::PING if body.len() == 8 => answer = Some(packet(kind::PONG, conn, &[body])),
            kind::PONG if body.len() == 8 => {
                p.pong(
                    now - f64::from_bits((number(body) as u64) << 32 | number(&body[4..]) as u64),
                );
            }
            kind::BYE => {
                self.peers.remove(i);
                return heard.push(Heard::Gone(id, String::new()));
            }
            _ => {}
        }
        if let Some(a) = answer {
            self.put(&a, from);
        }
        if let Some(why) = bad {
            self.drop(id);
            heard.push(Heard::Gone(id, why.into()));
        }
    }

    /// Somebody knocks.
    fn come(&mut self, from: SocketAddrV4, conn: u32, now: f64, heard: &mut Vec<Heard>) {
        let of_one = self.peers.iter().filter(|p| p.at.ip() == from.ip()).count();
        if self.peers.len() >= MAX_PEERS || of_one >= MAX_OF_ONE {
            return self.put(&packet(kind::FULL, conn, &[]), from);
        }
        self.last_id += 1;
        let mut peer = Peer::new(self.last_id, from, conn, now);
        peer.open = true;
        self.peers.push(peer);
        heard.push(Heard::Connected(self.last_id));
        self.put(&packet(kind::COME, conn, &[]), from);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(port: u16) -> SocketAddrV4 {
        SocketAddrV4::new([127, 0, 0, 1].into(), port)
    }

    /// Every `n`th packet is lost.
    fn losing(n: u32) -> Option<Lose> {
        let mut i = 0;
        Some(Box::new(move |_| {
            i += 1;
            i % n == 0
        }))
    }

    #[test]
    fn messages_come_whole_in_order_and_once_though_packets_are_lost() {
        let (mut host, mut guest) = (
            Endpoint::open(true, 0).unwrap(),
            Endpoint::open(false, 0).unwrap(),
        );
        (host.lose, guest.lose) = (losing(5), losing(7));
        let to = guest.knock(home(host.port()), 0.0);
        let sent: Vec<Vec<u8>> = (0..60usize)
            .map(|i| vec![i as u8; [0, 1, 1150, 1151, 90_000][i % 5]])
            .collect();
        sent.iter().for_each(|m| guest.send(to, m));
        let (mut got, mut back, mut now, mut from) = (Vec::new(), Vec::new(), 0.0, None);
        while (got.len() < sent.len() || back.len() < sent.len()) && now < 60.0 {
            now += 0.01;
            for h in host.poll(now) {
                match h {
                    Heard::Connected(id) => {
                        assert_eq!(from.replace(id), None, "it came in once");
                        sent.iter().for_each(|m| host.send(id, m));
                    }
                    Heard::Message(_, m) => got.push(m),
                    h => panic!("{h:?}"),
                }
            }
            for h in guest.poll(now) {
                match h {
                    Heard::Connected(id) => assert_eq!(id, to),
                    Heard::Message(_, m) => back.push(m),
                    h => panic!("{h:?}"),
                }
            }
        }
        assert!(
            got == sent && back == sent,
            "{} and {} of {} by {now}",
            got.len(),
            back.len(),
            sent.len()
        );
        for _ in 0..100 {
            now += 0.02;
            assert_eq!((host.poll(now), guest.poll(now)), (vec![], vec![]));
        }
        assert_eq!((host.waiting(from.unwrap()), guest.waiting(to)), (0, 0));
        assert!(guest.trip(to).is_some_and(|t| t < 0.2));
    }

    /// The seconds until a message of so many bytes has come from a host to a
    /// guest, when each looks at what came every `step` of one.
    fn brought(bytes: usize, step: f64, host_loses: Lose, guest_loses: Lose) -> f64 {
        let (mut host, mut guest) = (
            Endpoint::open(true, 0).unwrap(),
            Endpoint::open(false, 0).unwrap(),
        );
        guest.knock(home(host.port()), 0.0);
        let (mut now, mut to) = (0.0, None);
        while to.is_none() && now < 10.0 {
            now += step;
            guest.poll(now);
            to = host.poll(now).into_iter().find_map(|h| match h {
                Heard::Connected(id) => Some(id),
                _ => None,
            });
        }
        let sent: Vec<u8> = (0..bytes).map(|i| (i * 7 + i / 251) as u8).collect();
        host.send(to.expect("they met"), &sent);
        (host.lose, guest.lose) = (Some(host_loses), Some(guest_loses));
        let from = now;
        while now < from + 60.0 {
            now += step;
            // (A Mac hands on what was sent a moment later: each finds all of
            // it, or how long it takes is chance.)
            let sent_on = || std::thread::sleep(std::time::Duration::from_millis(2));
            assert_eq!(host.poll(now), vec![]);
            sent_on();
            let came = guest.poll(now);
            sent_on();
            for h in came {
                if let Heard::Message(_, m) = h {
                    assert!(m == sent, "whole, and as it was");
                    return now - from;
                }
            }
        }
        panic!("it never came");
    }

    /// Two megabytes on a line that loses one packet in twenty each way, to
    /// machines that look every 40 ms: five or six seconds, and it was ten.
    #[test]
    fn a_large_message_is_soon_there_though_packets_are_lost() {
        let lose = |mut n: u64| -> Lose {
            Box::new(move |_| {
                n ^= n << 13;
                n ^= n >> 7;
                n ^= n << 17;
                n % 100 < 5
            })
        };
        let took = brought(2_300_000, 0.04, lose(0x1234_5678_9abc), lose(0xfeed_beef));
        println!("{took:.1} s");
        assert!(took < 8.0, "{took}");
    }

    /// Nothing depends on any one packet: each piece is lost the first time.
    #[test]
    fn a_message_comes_though_each_piece_is_lost_at_first() {
        let mut seen = std::collections::HashSet::new();
        let first: Lose = Box::new(move |p| p[3] == kind::PIECE && seen.insert(p.to_vec()));
        let took = brought(200_000, 0.01, first, Box::new(|_| false));
        assert!(took < 20.0, "{took}");
    }

    #[test]
    fn what_no_peer_sent_changes_nothing() {
        let mut host = Endpoint::open(true, 0).unwrap();
        let stranger = UdpSocket::bind("127.0.0.1:0").unwrap();
        let piece = packet(kind::PIECE, 7, &[&[0, 0, 0, 1, 1], b"x"]);
        let mut damaged = packet(kind::KNOCK, 7, &[]);
        damaged[5] ^= 1;
        for p in [&piece[..], &damaged, b"", b"FN", b"FN\x01\x01", &[0; 1400]] {
            stranger.send_to(p, home(host.port())).unwrap();
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert_eq!(host.poll(1.0), []);
    }

    #[test]
    fn a_silent_machine_is_let_go_and_one_that_leaves_at_once() {
        let mut host = Endpoint::open(true, 0).unwrap();
        let mut guests = [
            Endpoint::open(false, 0).unwrap(),
            Endpoint::open(false, 0).unwrap(),
        ];
        let ids = [0, 1].map(|i| guests[i].knock(home(host.port()), 0.0));
        let settle = |host: &mut Endpoint, guests: &mut [Endpoint], now| {
            let mut heard = Vec::new();
            for _ in 0..5 {
                guests.iter_mut().for_each(|g| drop(g.poll(now)));
                std::thread::sleep(std::time::Duration::from_millis(5));
                heard.extend(host.poll(now));
            }
            heard
        };
        assert_eq!(settle(&mut host, &mut guests, 0.1).len(), 2);
        guests[0].drop(ids[0]);
        assert!(
            matches!(&settle(&mut host, &mut [], 0.2)[..], [Heard::Gone(_, why)] if why.is_empty())
        );
        assert!(
            matches!(&host.poll(0.2 + TIMEOUT + 1.0)[..], [Heard::Gone(_, why)] if why.contains("lost"))
        );
        assert!(host.peers.is_empty());
    }

    #[test]
    fn a_host_takes_no_giant_from_a_guest() {
        let mut p = Peer::new(1, home(1), 1, 0.0);
        let piece = [0; CHUNK];
        let end = (1..)
            .find(|&i| p.piece(i, false, &piece, FROM_GUEST).is_err())
            .unwrap();
        assert_eq!(end as usize, FROM_GUEST / CHUNK + 1);
        // And keeps nothing of what is far ahead.
        assert!(
            p.piece(end + 5000, false, &piece, FROM_GUEST)
                .unwrap()
                .is_empty()
                && p.early.is_empty()
        );
    }
}
