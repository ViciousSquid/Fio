//! Who plays together. One machine hosts: the others are connected with it
//! and not with each other. The host lets in whoever types its friend code,
//! whoever is of its own network, and whom it lets in by hand; only machines
//! with the same Fio.

use crate::code::{self, at_home, Way};
use crate::udp::{Endpoint, Heard, PeerId};
use crate::{stun, upnp};
use fio_json::{dumps_compact, parse_bytes, Map, Value};
use std::net::{SocketAddrV4, ToSocketAddrs};
use std::sync::mpsc::{channel, Receiver, Sender};

/// Machines in a party, the host's with them.
pub const MOST: usize = 8;
/// The ports a host tries, the first that is free; and where it is looked
/// for on one's own network.
const PORTS: std::ops::Range<u16> = code::PORT..code::PORT + 4;
const LOOK_EVERY: f64 = 2.0;
const ASK_EVERY: f64 = 1.0;
/// Asked again this often, for the router to keep the way open.
const KEEP_OPEN: f64 = 20.0;
const NO_INTERNET_AFTER: f64 = 6.0;
const LET_IN_FOR: f64 = 180.0;
/// Until one who came must have said what it wants.
const SAY_BY: f64 = 5.0;
const TELL_EVERY: f64 = 1.0;
/// So many wrong codes in ten seconds, and none is looked at for a while.
const WRONG: usize = 5;
const NAME: usize = 24;

const CONTROL: u8 = b'c';
const GAME: u8 = b'g';

/// What the user, or the game, wants.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// See who hosts on this network; `code`: with this machine's own code
    /// too, for a friend on the Internet who hosts.
    Look {
        code: bool,
    },
    /// `internet`: for friends anywhere, by a code; else for this network.
    Host {
        internet: bool,
        router: bool,
        port: Option<u16>,
    },
    Join(Way),
    /// A friend's own code, or an address.
    LetIn(Way),
    Remove(u8),
    NewCode,
    /// Stop hosting, looking, or being in it.
    Leave,
    Name(String),
    /// What is played here, for the others' lists.
    Playing(String),
    /// To the host (from one who joined), or to one or all who joined.
    Send(Option<u8>, Vec<u8>),
}

#[derive(Debug, PartialEq)]
pub enum Event {
    Came(u8),
    Went(u8),
    Message(u8, Vec<u8>),
    /// This machine is in, as this one.
    In(u8),
    Over(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Stage {
    #[default]
    Off,
    Looking,
    Knocking,
    Host,
    Joined,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Machine {
    pub id: u8,
    pub name: String,
    /// Empty: not known here. Only the host knows where the others are.
    pub address: String,
    pub ping: Option<u32>,
    pub you: bool,
    pub host: bool,
    /// Let in by hand, and not here yet.
    pub waits: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub name: String,
    pub game: String,
    pub address: String,
    pub players: (usize, usize),
}

/// How well others can come in by the code.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum CodeIs {
    #[default]
    None,
    Finding,
    /// The router opened the way.
    Open,
    /// It works for most; some friends must be let in by theirs.
    Maybe,
    NoInternet,
}

/// What there is to show.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    /// One number for all who are together, another each time one hosts.
    pub roll: u32,
    pub stage: Stage,
    pub internet: bool,
    pub port: u16,
    /// This machine on its own network, for a host's friends there.
    pub local: String,
    /// This machine's code: the HOST's, or the CLIENT's own.
    pub code: Option<String>,
    pub code_is: CodeIs,
    pub game: String,
    pub machines: Vec<Machine>,
    pub found: Vec<Found>,
    /// What went wrong last.
    pub trouble: String,
}

struct Member {
    peer: PeerId,
    id: u8,
    name: String,
}

/// What a helper thread found.
enum Word {
    Router(u32, Option<upnp::Opened>),
    Server(u32, Option<SocketAddrV4>),
    Joins(u32, Result<SocketAddrV4, String>, u32),
    LetIn(u32, Result<SocketAddrV4, String>),
}

pub struct Party {
    version: String,
    name: String,
    playing: String,
    endpoint: Option<Endpoint>,
    /// Counts the endpoints: a word of an earlier one is not for this.
    turn: u32,
    shown: Shown,
    invitation: u32,
    seen: Option<SocketAddrV4>,
    server: Option<SocketAddrV4>,
    opened: Option<upnp::Opened>,
    router_asked: bool,
    began: f64,
    asked: f64,
    looked: f64,
    told: f64,
    found: Vec<(f64, Found)>,
    members: Vec<Member>,
    /// Came, and has not said what it wants; or is told why not, and goes.
    door: Vec<(PeerId, f64)>,
    let_in: Vec<(SocketAddrV4, f64)>,
    wrong: Vec<f64>,
    /// One who joins: the host, and the invitation of its code.
    host: Option<(PeerId, u32)>,
    me: u8,
    words: (Sender<Word>, Receiver<Word>),
    /// Test: nobody is of one's own network, and no server is asked.
    #[cfg(test)]
    strict: bool,
}

fn text(v: Option<&Value>) -> String {
    match v {
        Some(Value::Str(s)) => named(s),
        _ => String::new(),
    }
}

fn int(v: Option<&Value>) -> i64 {
    match v {
        Some(Value::Int(n)) => *n,
        _ => 0,
    }
}

/// A name as it may be shown: of one line, and short.
fn named(text: &str) -> String {
    let clean: String = text
        .chars()
        .filter(|c| !c.is_control())
        .take(NAME)
        .collect();
    clean.trim().to_string()
}

fn object<const N: usize>(of: [(&str, Value); N]) -> Value {
    let mut m = Map::new();
    of.into_iter().for_each(|(k, v)| drop(m.insert(k, v)));
    Value::Object(m)
}

fn control(v: &Value) -> Vec<u8> {
    let mut out = vec![CONTROL];
    out.extend(dumps_compact(v).into_bytes());
    out
}

fn s(text: &str) -> Value {
    Value::Str(text.into())
}

/// This machine's address on its own network. (Nothing is sent: a socket
/// that means to send there says from where it would.)
fn here() -> Option<std::net::Ipv4Addr> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("10.255.255.255:9").ok()?;
    match s.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(ip) if !ip.is_unspecified() => Some(ip),
        _ => None,
    }
}

fn find(host: &str, port: u16) -> Result<SocketAddrV4, String> {
    let all = (host, port)
        .to_socket_addrs()
        .map_err(|_| format!("Nothing is known of '{host}'."))?;
    let v4 = all.into_iter().find_map(|a| match a {
        std::net::SocketAddr::V4(a) => Some(a),
        _ => None,
    });
    v4.ok_or_else(|| format!("'{host}' has no IPv4 address."))
}

/// `find`, aside: a name may take seconds. (An address written in numbers is
/// one already.)
fn look_up(
    host: String,
    port: u16,
    then: impl FnOnce(Result<SocketAddrV4, String>) + Send + 'static,
) {
    match host.parse() {
        Ok(ip) => then(Ok(SocketAddrV4::new(ip, port))),
        Err(_) => drop(std::thread::spawn(move || then(find(&host, port)))),
    }
}

impl Party {
    pub fn new(version: &str) -> Party {
        Party {
            version: version.into(),
            name: String::new(),
            playing: String::new(),
            endpoint: None,
            turn: 0,
            shown: Shown::default(),
            invitation: 0,
            seen: None,
            server: None,
            opened: None,
            router_asked: false,
            began: 0.0,
            asked: f64::MIN,
            looked: f64::MIN,
            told: f64::MIN,
            found: Vec::new(),
            members: Vec::new(),
            door: Vec::new(),
            let_in: Vec::new(),
            wrong: Vec::new(),
            host: None,
            me: 0,
            words: channel(),
            #[cfg(test)]
            strict: false,
        }
    }

    pub fn shown(&self) -> &Shown {
        &self.shown
    }

    /// Whether there is anything to poll.
    pub fn on(&self) -> bool {
        self.endpoint.is_some()
    }

    fn my_name(&self) -> String {
        if self.name.is_empty() {
            "Player".into()
        } else {
            self.name.clone()
        }
    }

    fn close(&mut self) {
        if let Some(mut e) = self.endpoint.take() {
            let all = self
                .members
                .iter()
                .map(|m| m.peer)
                .chain(self.door.iter().map(|d| d.0));
            let all: Vec<_> = all.chain(self.host.map(|h| h.0)).collect();
            all.into_iter().for_each(|p| e.drop(p));
        }
        if let Some(o) = self.opened.take() {
            o.close();
        }
        self.turn += 1;
        (self.seen, self.server, self.host, self.router_asked) = (None, None, None, false);
        (self.asked, self.looked, self.told) = (f64::MIN, f64::MIN, f64::MIN);
        self.found.clear();
        self.members.clear();
        self.door.clear();
        self.let_in.clear();
        self.shown = Shown::default();
    }

    fn over(&mut self, why: &str) -> Event {
        self.close();
        self.shown.trouble = why.into();
        Event::Over(why.into())
    }

    fn open(&mut self, host: bool, port: Option<u16>, now: f64) -> bool {
        self.close();
        let ports: Vec<u16> = match (host, port) {
            (true, Some(p)) => vec![p],
            (true, None) => PORTS.chain([0]).collect(),
            _ => vec![0],
        };
        let opened = ports.iter().find_map(|&p| Endpoint::open(host, p).ok());
        match opened {
            Some(e) => {
                self.shown.port = e.port();
                if host {
                    self.shown.local = here().map_or(String::new(), |ip| format!("{ip}:{}", e.port()));
                }
                self.endpoint = Some(e);
                self.began = now;
                true
            }
            None => {
                self.shown.trouble = match port {
                    Some(p) => format!("Port {p} is taken by another program."),
                    None => "This machine lets Fio open no port.".into(),
                };
                false
            }
        }
    }

    /// Have this machine's address on the Internet found.
    fn find_code(&mut self) {
        #[cfg(test)]
        if self.strict {
            return;
        }
        self.shown.internet = true;
        if self.server.is_some() || self.shown.code_is != CodeIs::None {
            return;
        }
        self.shown.code_is = CodeIs::Finding;
        let (tell, turn) = (self.words.0.clone(), self.turn);
        std::thread::spawn(move || {
            let (host, port) = stun::SERVER
                .split_once(':')
                .unwrap_or((stun::SERVER, "3478"));
            let _ = tell.send(Word::Server(
                turn,
                find(host, port.parse().unwrap_or(3478)).ok(),
            ));
        });
    }

    pub fn act(&mut self, what: Do, now: f64) {
        self.shown.trouble.clear();
        match what {
            Do::Name(name) => self.name = named(&name),
            Do::Playing(game) => {
                self.playing = named(&game);
                self.told = f64::MIN;
            }
            Do::Look { code } => {
                if self.shown.stage != Stage::Looking && !self.open(false, None, now) {
                    return;
                }
                self.shown.stage = Stage::Looking;
                if code {
                    self.find_code();
                }
            }
            Do::Host {
                internet,
                router,
                port,
            } => {
                if !self.open(true, port, now) {
                    return;
                }
                (self.shown.stage, self.me, self.invitation) = (Stage::Host, 0, code::invitation());
                self.shown.roll = code::invitation();
                if internet {
                    self.find_code();
                    if router {
                        self.router_asked = true;
                        let (tell, turn, port) = (self.words.0.clone(), self.turn, self.shown.port);
                        std::thread::spawn(move || {
                            let _ = tell.send(Word::Router(turn, upnp::open(port)));
                        });
                    }
                }
                self.show(now);
            }
            Do::Join(way) => {
                // (From the socket its code is of, if there is one.)
                if self.shown.stage != Stage::Looking && !self.open(false, None, now) {
                    return;
                }
                self.shown.stage = Stage::Knocking;
                let (tell, turn) = (self.words.0.clone(), self.turn);
                match way {
                    Way::Code { at, invitation } => {
                        let _ = tell.send(Word::Joins(turn, Ok(at), invitation));
                    }
                    Way::Address { host, port } => {
                        look_up(host, port, move |at| {
                            drop(tell.send(Word::Joins(turn, at, 0)))
                        });
                    }
                }
            }
            Do::LetIn(way) if self.shown.stage == Stage::Host => {
                let (tell, turn) = (self.words.0.clone(), self.turn);
                match way {
                    Way::Code { at, .. } => {
                        let _ = tell.send(Word::LetIn(turn, Ok(at)));
                    }
                    Way::Address { host, port } => {
                        look_up(host, port, move |at| drop(tell.send(Word::LetIn(turn, at))));
                    }
                }
            }
            Do::Remove(id) if self.shown.stage == Stage::Host => {
                if let Some(i) = self.members.iter().position(|m| m.id == id) {
                    // (It goes when it has been told, or soon.)
                    let peer = self.members[i].peer;
                    self.refuse(peer, "The host has sent you away.", now);
                    self.let_in.clear();
                } else if let Some(i) = (id as usize)
                    .checked_sub(MOST)
                    .filter(|i| *i < self.let_in.len())
                {
                    self.let_in.remove(i);
                }
                self.show(now);
            }
            Do::NewCode if self.shown.stage == Stage::Host => {
                self.invitation = code::invitation();
                self.show(now);
            }
            Do::Leave => self.close(),
            Do::Send(to, data) => {
                let Some(e) = self.endpoint.as_mut() else {
                    return;
                };
                let mut message = vec![GAME];
                message.extend(data);
                match self.shown.stage {
                    Stage::Host => {
                        let to = self.members.iter().filter(|m| to.is_none_or(|t| t == m.id));
                        to.for_each(|m| e.send(m.peer, &message));
                    }
                    Stage::Joined => self.host.iter().for_each(|h| e.send(h.0, &message)),
                    _ => {}
                }
            }
            Do::LetIn(_) | Do::Remove(_) | Do::NewCode => {}
        }
    }

    /// Tell `peer` why not, and let it go.
    fn refuse(&mut self, peer: PeerId, why: &str, now: f64) {
        if let Some(e) = self.endpoint.as_mut() {
            e.send(peer, &control(&object([("no", s(why))])));
        }
        self.door.retain(|d| d.0 != peer);
        self.door.push((peer, now + 1.0));
    }

    fn home(&self, at: SocketAddrV4) -> bool {
        #[cfg(test)]
        if self.strict {
            return false;
        }
        at_home((*at.ip()).into())
    }

    /// Somebody at the door says who they are: in, or why not.
    fn admit(&mut self, peer: PeerId, hello: &Map, now: f64) -> Option<Event> {
        let at = self.endpoint.as_ref()?.address(peer)?;
        let version = text(hello.get("version"));
        let invited = int(hello.get("invitation"));
        self.wrong.retain(|t| now - t < 10.0);
        let asked = self.let_in.iter().any(|l| l.0.ip() == at.ip());
        let no = if version != self.version {
            format!(
                "The host has Fio {}, and this is Fio {version}. Both must have the same.",
                self.version
            )
        } else if self.members.len() + 1 >= MOST {
            format!("The party is full: {MOST} machines.")
        } else if !self.home(at) && !asked && self.wrong.len() >= WRONG {
            "Too many wrong codes were tried. Wait ten seconds.".into()
        } else if !self.home(at) && !asked && invited != self.invitation as i64 {
            self.wrong.push(now);
            "The host does not know that code any more: ask for the new one.".into()
        } else {
            String::new()
        };
        if !no.is_empty() {
            self.refuse(peer, &no, now);
            return None;
        }
        let id = (1..MOST as u8).find(|i| self.members.iter().all(|m| m.id != *i))?;
        let name = match text(hello.get("name")) {
            n if n.is_empty() => "Player".into(),
            n => n,
        };
        self.door.retain(|d| d.0 != peer);
        self.let_in.retain(|l| l.0.ip() != at.ip());
        self.members.push(Member { peer, id, name });
        let welcome = object([
            ("you", Value::Int(id.into())),
            ("host", s(&self.my_name())),
            ("roll", Value::Int(self.shown.roll.into())),
        ]);
        self.endpoint
            .as_mut()?
            .send(peer, &control(&object([("welcome", welcome)])));
        self.told = f64::MIN;
        Some(Event::Came(id))
    }

    fn take(&mut self, peer: PeerId, message: Vec<u8>, now: f64) -> Option<Event> {
        let (&first, body) = message.split_first()?;
        let member = self.members.iter().find(|m| m.peer == peer).map(|m| m.id);
        let hosts = self.shown.stage == Stage::Host;
        if first == GAME {
            let from = if hosts {
                member
            } else {
                (self.shown.stage == Stage::Joined).then_some(0)
            };
            return Some(Event::Message(from?, body.to_vec()));
        }
        let Value::Object(m) = parse_bytes(body).ok()? else {
            return None;
        };
        if hosts {
            let waits = self.door.iter().any(|d| d.0 == peer);
            return match m.get("hello") {
                Some(Value::Object(hello)) if member.is_none() && waits => {
                    self.admit(peer, hello, now)
                }
                _ => None,
            };
        }
        if let Some(Value::Str(why)) = m.get("no") {
            let why: String = why.chars().filter(|c| !c.is_control()).take(200).collect();
            return Some(self.over(&why));
        }
        if let Some(Value::Object(w)) = m.get("welcome") {
            self.shown.stage = Stage::Joined;
            self.shown.roll = int(w.get("roll")).clamp(0, u32::MAX.into()) as u32;
            self.me = int(w.get("you")).clamp(1, MOST as i64 - 1) as u8;
            return Some(Event::In(self.me));
        }
        if let Some(Value::Array(all)) = m.get("machines") {
            let (at, trip) = self.host_is();
            let all = all.iter().filter_map(|v| match v {
                Value::Object(m) => Some(m),
                _ => None,
            });
            self.shown.game = text(m.get("game"));
            self.shown.machines = all
                .take(MOST)
                .map(|m| {
                    let id = int(m.get("id")).clamp(0, MOST as i64 - 1) as u8;
                    let ping = m.get("ping").map(|p| int(Some(p)).clamp(0, 9999) as u32);
                    let host = id == 0;
                    Machine {
                        id,
                        name: text(m.get("name")),
                        address: if host { at.clone() } else { String::new() },
                        ping: if host { trip } else { ping },
                        you: id == self.me,
                        host,
                        waits: false,
                    }
                })
                .collect();
        }
        None
    }

    fn host_is(&self) -> (String, Option<u32>) {
        let Some((e, h)) = self.endpoint.as_ref().zip(self.host) else {
            return Default::default();
        };
        let at = e.address(h.0).map_or(String::new(), |a| a.to_string());
        (at, e.trip(h.0).map(millis))
    }

    /// What a host shows, itself and to the others.
    fn show(&mut self, now: f64) {
        self.told = now;
        let Some(e) = self.endpoint.as_mut() else {
            return;
        };
        let mut all = vec![Machine {
            name: if self.name.is_empty() {
                "Player".into()
            } else {
                self.name.clone()
            },
            you: true,
            host: true,
            ..Default::default()
        }];
        all.extend(self.members.iter().map(|m| Machine {
            id: m.id,
            name: m.name.clone(),
            address: e.address(m.peer).map_or(String::new(), |a| a.to_string()),
            ping: e.trip(m.peer).map(millis),
            ..Default::default()
        }));
        let told = all.iter().map(|m| {
            let mut v = object([("id", Value::Int(m.id.into())), ("name", s(&m.name))]);
            if let (Value::Object(o), Some(p)) = (&mut v, m.ping) {
                o.insert("ping", Value::Int(p.into()));
            }
            v
        });
        let told = control(&object([
            ("game", s(&self.playing)),
            ("machines", Value::Array(told.collect())),
        ]));
        self.members.iter().for_each(|m| e.send(m.peer, &told));
        all.extend(self.let_in.iter().enumerate().map(|(i, l)| Machine {
            id: (MOST + i) as u8,
            name: "A friend".into(),
            address: l.0.to_string(),
            waits: true,
            ..Default::default()
        }));
        self.shown.machines = all;
        self.shown.game = self.playing.clone();
        self.show_code();
    }

    fn show_code(&mut self) {
        let Some(seen) = self.seen else { return };
        let host = self.shown.stage == Stage::Host;
        // (At the port the router was asked for, if it said yes.)
        let port = if self.opened.is_some() {
            self.shown.port
        } else {
            seen.port()
        };
        let invitation = if host { self.invitation } else { 0 };
        self.shown.code = Some(code::encode(
            SocketAddrV4::new(*seen.ip(), port),
            invitation,
        ));
        // A router whose own address is not the one seen has another before it.
        let ours = |o: &upnp::Opened| o.outside.is_none_or(|ip| ip == *seen.ip());
        self.shown.code_is = match &self.opened {
            Some(o) if ours(o) => CodeIs::Open,
            _ if host && self.router_asked => CodeIs::Finding,
            _ => CodeIs::Maybe,
        };
    }

    fn word(&mut self, word: Word, now: f64) -> Option<Event> {
        match word {
            Word::Router(turn, opened) => {
                if turn != self.turn {
                    // (Hosting ended meanwhile.)
                    opened.iter().for_each(|o| o.close());
                    return None;
                }
                (self.opened, self.router_asked) = (opened, false);
                self.show_code();
            }
            Word::Server(turn, at) if turn == self.turn => {
                self.server = at;
                if at.is_none() {
                    self.shown.code_is = CodeIs::NoInternet;
                }
            }
            Word::Joins(turn, at, invitation) if turn == self.turn => match at {
                Ok(at) => {
                    let peer = self.endpoint.as_mut()?.knock(at, now);
                    self.host = Some((peer, invitation));
                    if !self.home(at) {
                        self.find_code();
                    }
                }
                Err(why) => return Some(self.over(&why)),
            },
            Word::LetIn(turn, at) if turn == self.turn => match at {
                Ok(at) => {
                    self.endpoint.as_mut()?.punch(at, now + LET_IN_FOR);
                    self.let_in.retain(|l| l.0 != at);
                    self.let_in.push((at, now + LET_IN_FOR));
                    self.show(now);
                }
                Err(why) => self.shown.trouble = why,
            },
            _ => {}
        }
        None
    }

    pub fn poll(&mut self, now: f64) -> Vec<Event> {
        let mut out = Vec::new();
        while let Ok(word) = self.words.1.try_recv() {
            out.extend(self.word(word, now));
        }
        let Some(e) = self.endpoint.as_mut() else {
            return out;
        };
        for heard in e.poll(now) {
            match heard {
                Heard::Connected(peer) if self.shown.stage == Stage::Host => {
                    self.door.push((peer, now + SAY_BY))
                }
                Heard::Connected(peer) => {
                    let invitation = self.host.map_or(0, |h| h.1);
                    let hello = object([
                        ("version", s(&self.version)),
                        ("name", s(&self.my_name())),
                        ("invitation", Value::Int(invitation.into())),
                    ]);
                    if let Some(e) = self.endpoint.as_mut() {
                        e.send(peer, &control(&object([("hello", hello)])));
                    }
                }
                Heard::Message(peer, m) => out.extend(self.take(peer, m, now)),
                Heard::Gone(peer, why) => {
                    self.door.retain(|d| d.0 != peer);
                    if let Some(i) = self.members.iter().position(|m| m.peer == peer) {
                        out.push(Event::Went(self.members.remove(i).id));
                        self.told = f64::MIN;
                    } else if self.host.is_some_and(|h| h.0 == peer) {
                        let why = if why.is_empty() {
                            "The host has ended it.".into()
                        } else {
                            why
                        };
                        out.push(self.over(&why));
                    }
                }
                Heard::Seen(at) => {
                    if self.seen != Some(at) {
                        self.seen = Some(at);
                        self.show_code();
                    }
                }
                Heard::Who(from) => {
                    let n = self.members.len() as i64 + 1;
                    let about = object([
                        ("version", s(&self.version)),
                        ("name", s(&self.my_name())),
                        ("game", s(&self.playing)),
                        ("players", Value::Int(n)),
                    ]);
                    if let Some(e) = self.endpoint.as_mut() {
                        e.here(from, dumps_compact(&about).as_bytes());
                    }
                }
                Heard::Here(from, about) => {
                    let Ok(Value::Object(m)) = parse_bytes(&about) else {
                        continue;
                    };
                    let address = from.to_string();
                    self.found.retain(|f| f.1.address != address);
                    let players = (int(m.get("players")).clamp(0, MOST as i64) as usize, MOST);
                    let found = Found {
                        name: text(m.get("name")),
                        game: text(m.get("game")),
                        address,
                        players,
                    };
                    self.found.push((now, found));
                }
            }
            if self.endpoint.is_none() {
                return out;
            }
        }
        self.keep(now, &mut out);
        out
    }

    /// What is done now and then.
    fn keep(&mut self, now: f64, out: &mut Vec<Event>) {
        let Some(e) = self.endpoint.as_mut() else {
            return;
        };
        if let Some(server) = self.server {
            let every = if self.seen.is_some() {
                KEEP_OPEN
            } else {
                ASK_EVERY
            };
            if now - self.asked >= every {
                self.asked = now;
                e.ask(server);
            }
            if self.seen.is_none() && now - self.began > NO_INTERNET_AFTER {
                self.shown.code_is = CodeIs::NoInternet;
            }
        }
        let sent = |e: &Endpoint, d: &(PeerId, f64)| e.address(d.0).is_none() || now >= d.1;
        let gone: Vec<_> = self
            .door
            .iter()
            .filter(|d| sent(e, d))
            .map(|d| d.0)
            .collect();
        for peer in gone {
            e.drop(peer);
            self.door.retain(|d| d.0 != peer);
            if let Some(i) = self.members.iter().position(|m| m.peer == peer) {
                out.push(Event::Went(self.members.remove(i).id));
                self.told = f64::MIN;
            }
        }
        match self.shown.stage {
            Stage::Looking => {
                if now - self.looked >= LOOK_EVERY {
                    self.looked = now;
                    e.who(PORTS);
                }
                self.found.retain(|f| now - f.0 < 3.0 * LOOK_EVERY);
                self.shown.found = self.found.iter().map(|f| f.1.clone()).collect();
                self.shown.found.sort_by(|a, b| a.address.cmp(&b.address));
            }
            Stage::Host => {
                self.let_in.retain(|l| now < l.1);
                if now - self.told >= TELL_EVERY {
                    self.show(now);
                }
            }
            _ => {}
        }
    }
}

impl Drop for Party {
    fn drop(&mut self) {
        self.close();
    }
}

fn millis(trip: f64) -> u32 {
    (trip * 1000.0).round() as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Table {
        now: f64,
        all: Vec<Party>,
        events: Vec<Vec<Event>>,
    }

    impl Table {
        /// The first hosts; nobody is of its own network.
        fn new(versions: &[&str]) -> Table {
            let all = versions.iter().enumerate().map(|(i, v)| {
                let mut p = Party::new(v);
                p.strict = true;
                p.act(Do::Name(format!("N{i}")), 0.0);
                p
            });
            let mut t = Table {
                now: 0.0,
                all: all.collect(),
                events: versions.iter().map(|_| vec![]).collect(),
            };
            t.all[0].act(Do::Playing("Multiplayer".into()), 0.0);
            t.all[0].act(
                Do::Host {
                    internet: true,
                    router: false,
                    port: None,
                },
                0.0,
            );
            let port = t.all[0].shown.port;
            t.all[0].seen = Some(SocketAddrV4::new([127, 0, 0, 1].into(), port));
            t.all[0].show_code();
            t
        }

        fn run(&mut self, seconds: f64) {
            for _ in 0..(seconds / 0.02) as usize {
                self.now += 0.02;
                // (The clock is made up but the sockets are real: the system has
                // to have a moment to hand things over.)
                std::thread::sleep(std::time::Duration::from_micros(300));
                for (p, e) in self.all.iter_mut().zip(&mut self.events) {
                    e.extend(p.poll(self.now));
                }
            }
        }

        fn join(&mut self, i: usize, code: &str) {
            let now = self.now;
            self.all[i].act(Do::Join(code::read(code).unwrap()), now);
            self.run(1.0);
        }

        fn code(&self) -> String {
            self.all[0].shown.code.clone().unwrap()
        }
    }

    #[test]
    fn friends_come_by_the_code_talk_and_go() {
        let mut t = Table::new(&["4", "4", "4"]);
        let code = t.code();
        t.join(1, &code);
        t.join(2, &code);
        assert_eq!(t.events[0], [Event::Came(1), Event::Came(2)]);
        assert_eq!(
            (&t.events[1][..], &t.events[2][..]),
            (&[Event::In(1)][..], &[Event::In(2)][..])
        );
        t.run(1.5);
        for (i, p) in t.all.iter().enumerate() {
            let names: Vec<_> = p
                .shown
                .machines
                .iter()
                .map(|m| (m.name.as_str(), m.you, m.host))
                .collect();
            assert_eq!(
                names,
                [
                    ("N0", i == 0, true),
                    ("N1", i == 1, false),
                    ("N2", i == 2, false)
                ]
            );
            assert_eq!(p.shown.game, "Multiplayer");
            // Only the host is told where the others are.
            let known = p
                .shown
                .machines
                .iter()
                .filter(|m| !m.address.is_empty())
                .count();
            assert_eq!(known, if i == 0 { 2 } else { 1 });
        }
        t.events.iter_mut().for_each(Vec::clear);
        let now = t.now;
        t.all[0].act(Do::Send(None, b"all".to_vec()), now);
        t.all[0].act(Do::Send(Some(2), b"two".to_vec()), now);
        t.all[1].act(Do::Send(None, b"up".to_vec()), now);
        t.run(0.5);
        assert_eq!(t.events[0], [Event::Message(1, b"up".to_vec())]);
        assert_eq!(t.events[1], [Event::Message(0, b"all".to_vec())]);
        assert_eq!(
            t.events[2],
            [
                Event::Message(0, b"all".to_vec()),
                Event::Message(0, b"two".to_vec())
            ]
        );
        t.events.iter_mut().for_each(Vec::clear);
        t.all[1].act(Do::Leave, now);
        let now = t.now;
        t.all[0].act(Do::Remove(2), now);
        t.run(2.0);
        assert_eq!(t.events[0].len(), 2);
        assert!(t.events[0].contains(&Event::Went(1)) && t.events[0].contains(&Event::Went(2)));
        assert_eq!(
            t.events[2],
            [Event::Over("The host has sent you away.".into())]
        );
        assert_eq!(
            (t.all[0].shown.machines.len(), t.all[2].shown.stage),
            (1, Stage::Off)
        );
    }

    #[test]
    fn nobody_else_comes_in() {
        let mut t = Table::new(&["4", "4", "4.1"]);
        let old = t.code();
        t.all[0].act(Do::NewCode, 0.0);
        let code = t.code();
        assert_ne!(old, code);
        t.join(1, &old);
        assert!(
            t.all[1].shown.trouble.contains("new one"),
            "{:?}",
            t.all[1].shown
        );
        // One who has another Fio, though with the code.
        t.join(2, &code);
        assert!(t.all[2]
            .shown
            .trouble
            .contains("Fio 4, and this is Fio 4.1"));
        // An address alone is not enough from outside.
        let address = format!("127.0.0.1:{}", t.all[0].shown.port);
        t.join(1, &address);
        assert_eq!(t.all[1].shown.stage, Stage::Off);
        assert_eq!(t.events[0], []);
        // Codes are not to be tried out: after some wrong ones the right
        // one waits too.
        (0..4).for_each(|_| t.join(1, &old));
        t.join(1, &code);
        assert!(
            t.all[1].shown.trouble.contains("Wait"),
            "{}",
            t.all[1].shown.trouble
        );
        t.run(10.0);
        t.join(1, &code);
        assert_eq!(t.events[0], [Event::Came(1)]);
    }

    #[test]
    fn a_friend_is_let_in_by_their_own_code() {
        let mut t = Table::new(&["4", "4"]);
        // (What it was given by the host is out of date.)
        let old = t.code();
        t.all[0].act(Do::NewCode, 0.0);
        t.all[1].act(Do::Look { code: true }, 0.0);
        let port = t.all[1].shown.port;
        t.all[1].seen = Some(SocketAddrV4::new([127, 0, 0, 1].into(), port));
        t.all[1].show_code();
        let theirs = t.all[1].shown.code.clone().unwrap();
        assert!(matches!(
            code::read(&theirs),
            Ok(Way::Code { invitation: 0, .. })
        ));
        t.all[0].act(Do::LetIn(code::read(&theirs).unwrap()), 0.0);
        t.run(0.1);
        assert!(t.all[0].shown.machines[1].waits);
        t.join(1, &old);
        assert_eq!(t.events[0], [Event::Came(1)]);
        t.run(1.5);
        assert_eq!(
            t.all[0]
                .shown
                .machines
                .iter()
                .map(|m| m.waits)
                .collect::<Vec<_>>(),
            [false, false]
        );
    }

    #[test]
    fn it_is_full_at_eight() {
        let mut t = Table::new(&["4"; 9]);
        let code = t.code();
        (1..9).for_each(|i| t.join(i, &code));
        assert_eq!(t.all[0].members.len(), 7);
        assert!(
            t.all[8].shown.trouble.contains("full"),
            "{}",
            t.all[8].shown.trouble
        );
    }

    #[test]
    fn a_name_cannot_spoil_the_list() {
        assert_eq!(named("  a\nb\u{7}  "), "ab");
        assert_eq!(named(&"x".repeat(500)).len(), NAME);
    }
}
