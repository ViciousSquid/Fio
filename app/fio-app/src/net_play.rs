//! One match on several machines (`docs/ARCHITECTURE.md`, "Matches over the
//! network"): what the app does for `fio_sim::together`.
//!
//! The host's machine leads. When it plays and others are connected, all of
//! them begin alike: the host's world as it is now goes to everybody (its
//! level, what a saved game has, and every setting that has a say in it), and
//! each machine, the host's too, loads that and goes on from there. It is so
//! when Play starts, when somebody comes into a match that runs, on every
//! change of level, and where two worlds were found to differ. From then on
//! only what the players do goes to and fro (`together_link`).
//!
//! What another machine says names no file and runs no command: a package is
//! found here by its mark, and a map's name is only shown.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use fio_app::game_code::Home;
use fio_app::monster_looks::Look;
use fio_editor::Editor;
use fio_format::game_data::GameData;
use fio_format::package_session::PackageSession;
use fio_format::savegame as doc;
use fio_game::Files;
use fio_json::{Map, Value};
use fio_net::{Do, Stage};
use fio_sim::players::MAX_PLAYERS;
use fio_sim::session::{Held, PlaySession, TICK_DT};
use fio_sim::together::SeatInput;
use fio_sim::together_link::{Apart, Follow, Lead};

use crate::guest_map::Guest;
use crate::loading::{Source, Then};
use crate::play_with::title_of;
use crate::App;

/// The first byte of what is said to be read as this.
const SAYS: u8 = 1;
/// What a message comes to at most, unpacked.
const MOST: usize = 512 << 20;
/// What a guest says is short.
const SHORT: usize = 4096;
const LONG: usize = 80;
/// Somebody who is not ready by then is not waited for.
const READY_IN: Duration = Duration::from_secs(60);
/// A guest so many ticks behind is waited for, and for so long.
const BEHIND: u64 = 90;
const PATIENCE: Duration = Duration::from_secs(8);
/// A guest who has heard nothing for so long is shown it.
const STUCK: Duration = Duration::from_millis(500);
/// Between two packets when nothing moves.
const BEAT: Duration = Duration::from_millis(40);
/// So long the host's bots may have for finding their ways, before others
/// come in.
const SCOUTS: Duration = Duration::from_secs(20);
/// Worlds that differ so often in so long do not go together.
const MENDS: usize = 3;
const MENDS_IN: Duration = Duration::from_secs(180);
/// That loose things are put right is said so often at most.
const BODIES_TOLD: Duration = Duration::from_secs(10);
/// Ticks the host's world runs by itself first: what a map does as it starts
/// is over then.
const ALONE: u64 = 3;
/// The network's word for a player who has no name.
const NOBODY: &str = "A friend";

/// Somebody in the match, as every machine is told of them.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Seat {
    /// None: the host.
    pub machine: Option<u8>,
    pub name: String,
    pub look: [String; 5],
    /// The player's number here: places change when somebody leaves.
    pub id: u32,
}

/// What a match begins from, or goes on from.
pub(crate) struct Begin {
    epoch: u32,
    /// The game: its title and its mark.
    package: Option<(String, String)>,
    /// The package's map, or else the kit its map is played with.
    member: Option<String>,
    kit: Option<String>,
    map: String,
    /// The level as it was made; none: the package's.
    level: Option<Value>,
    save: Map,
    navigation: Option<Value>,
    key: [u8; 16],
    seats: Vec<Seat>,
    physics: bool,
    roll: Option<u64>,
    gore: u8,
    memory: String,
    see_through: Vec<String>,
    /// Data of the game's that is made here: a file's name and what is in it.
    data: Vec<(String, String)>,
    /// The mark of the code of a game that is no package.
    code: Option<String>,
    /// What the map asked for and is still to be done.
    commands: Vec<String>,
    /// The game has the whole window at the host's.
    whole: bool,
}

/// What a Play that begins for all is given instead of this machine's own.
pub(crate) struct Given {
    pub physics: bool,
    pub seed: u64,
    pub roll: Option<u64>,
    pub gore: u8,
    pub memory: String,
    pub navigation: Option<Arc<fio_nav::Navigation>>,
    pub see_through: Vec<String>,
    pub data: Vec<(String, String)>,
}

enum Side {
    Lead(Box<Leading>),
    Follow(Box<Following>),
}

struct Leading {
    lead: Lead,
    /// Machines that have not said they are ready, and since when.
    awaited: Vec<u8>,
    since: Instant,
    /// Somebody is far behind, since then.
    late: Option<(u8, Instant)>,
    sent: Instant,
}

struct Following {
    follow: Follow,
    clock: f64,
    ready: bool,
    sent: Instant,
    heard: Instant,
}

/// Somebody connected with this host.
struct Friend {
    machine: u8,
    look: [String; 5],
    /// The match goes on without them, until the next.
    out: bool,
}

#[derive(Default)]
pub(crate) struct NetPlay {
    side: Option<Side>,
    /// By place in the match.
    seats: Vec<Seat>,
    epoch: u32,
    /// As host: all are to begin (again).
    due: Option<Instant>,
    friends: Vec<Friend>,
    /// Quick packets that came since the last frame of Play.
    inbox: Vec<(u8, Vec<u8>)>,
    coming: Option<Box<Begin>>,
    /// Of the Play that is about to start.
    pub given: Option<Given>,
    /// Play stops only to start again, for all.
    pub turns: bool,
    /// Play stops because the host said so.
    over: bool,
    /// The host's level as it was made, of the Play that runs.
    authored: Option<Value>,
    /// What this player does until the next tick takes it.
    own: SeatInput,
    view: Option<fio_sim::gui_runtime::ViewShape>,
    mended: Vec<Instant>,
    /// When it was last said that a guest's loose things were put right.
    bodies_told: Option<Instant>,
    /// As guest: the package that was open before.
    back: Option<Arc<PackageSession>>,
    /// What was open as the match ended, of which that is to take the place.
    left: Option<Arc<PackageSession>>,
    /// As guest: what the host was told of this player.
    told: Option<[String; 5]>,
    /// Why nothing moves, and when that was shown last.
    waiting: Option<(String, Option<Instant>)>,
    /// Who are in the match now, as they were when that was looked at last.
    seen: Vec<u32>,
    /// What every digest was, for tests.
    #[cfg(test)]
    pub digests: Vec<(u32, u64, fio_sim::together::Digest)>,
    /// As guest: what the match began from, and what came of it since; for
    /// tests.
    #[cfg(test)]
    pub came: Vec<Vec<u8>>,
}

fn s(text: &str) -> Value {
    Value::Str(text.into())
}

fn object<const N: usize>(all: [(&str, Value); N]) -> Map {
    let mut m = Map::new();
    for (key, v) in all {
        m.insert(key, v);
    }
    m
}

/// A word of another machine as it may be shown.
fn line(v: Option<&Value>, most: usize) -> String {
    let text = v.and_then(Value::as_str).unwrap_or_default();
    text.chars()
        .filter(|c| !c.is_control())
        .take(most)
        .collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn key_of(text: &str) -> Option<[u8; 16]> {
    let mut key = [0; 16];
    if text.len() != 32 || !text.is_ascii() {
        return None;
    }
    for (i, b) in key.iter_mut().enumerate() {
        *b = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(key)
}

/// The match's key for what it does second: nothing made by one is ever
/// called as something made by the other.
fn other(mut key: [u8; 16]) -> [u8; 16] {
    key[0] ^= 0xff;
    key
}

fn packed(m: Map) -> Vec<u8> {
    let text = fio_json::dumps_compact(&Value::Object(m));
    let mut out = vec![SAYS];
    out.extend(fio_format::zip::deflate(text.as_bytes()));
    out
}

fn unpacked(bytes: &[u8], most: usize) -> Option<Map> {
    let (first, rest) = bytes.split_first()?;
    if *first != SAYS {
        return None;
    }
    let text = fio_format::zip::inflate(rest, most)?;
    match fio_json::parse_bytes(&text).ok()? {
        Value::Object(m) => Some(m),
        _ => None,
    }
}

fn look_said(look: &[String; 5]) -> Value {
    Value::Array(look.iter().map(|t| s(t)).collect())
}

fn look_heard(v: Option<&Value>) -> [String; 5] {
    let all = v.and_then(Value::as_array);
    [0, 1, 2, 3, 4].map(|i| line(all.and_then(|a| a.get(i)), 40))
}

fn texts(v: Option<&Value>, most: usize, long: usize) -> Vec<String> {
    let all = v.and_then(Value::as_array).into_iter().flatten();
    let text = |v: &Value| Some(v.as_str()?.chars().take(long).collect());
    all.filter_map(text).take(most).collect()
}

impl Begin {
    fn said(self) -> Map {
        let or_none = |t: &Option<String>| t.as_deref().map_or(Value::Null, s);
        let seats = self.seats.iter().map(|seat| {
            let machine = seat.machine.map_or(Value::Null, |m| Value::Int(m.into()));
            Value::Object(object([
                ("machine", machine),
                ("name", s(&seat.name)),
                ("look", look_said(&seat.look)),
            ]))
        });
        let list = |all: &[String]| Value::Array(all.iter().map(|t| s(t)).collect());
        let mut m = object([
            ("says", s("begin")),
            ("epoch", Value::Int(self.epoch.into())),
            ("member", or_none(&self.member)),
            ("kit", or_none(&self.kit)),
            ("map", s(&self.map)),
            ("key", s(&hex(&self.key))),
            ("seats", Value::Array(seats.collect())),
            ("physics", Value::Bool(self.physics)),
            ("roll", self.roll.map_or(Value::Null, |r| s(&r.to_string()))),
            ("gore", Value::Int(self.gore.into())),
            ("memory", s(&self.memory)),
            ("see_through", list(&self.see_through)),
            ("code", or_none(&self.code)),
            ("commands", list(&self.commands)),
            ("whole", Value::Bool(self.whole)),
        ]);
        if let Some((title, mark)) = &self.package {
            m.insert(
                "package",
                Value::Object(object([("name", s(title)), ("mark", s(mark))])),
            );
        }
        let data = self
            .data
            .iter()
            .map(|(name, text)| Value::Array(vec![s(name), s(text)]));
        m.insert("data", Value::Array(data.collect()));
        m.insert("navigation", self.navigation.unwrap_or(Value::Null));
        m.insert("level", self.level.unwrap_or(Value::Null));
        m.insert("save", Value::Object(self.save));
        m
    }

    fn heard(mut m: Map) -> Option<Begin> {
        let text = |m: &Map, key: &str, most| {
            m.get(key)
                .and_then(Value::as_str)
                .map(|_| line(m.get(key), most))
        };
        let on = |m: &Map, key: &str| m.get(key).is_some_and(Value::truthy);
        let seat = |v: &Value| {
            let m = v.as_object()?;
            let machine = m.get("machine").and_then(Value::as_i64);
            Some(Seat {
                machine: machine.and_then(|n| u8::try_from(n).ok()),
                name: line(m.get("name"), LONG),
                look: look_heard(m.get("look")),
                id: 0,
            })
        };
        let seats: Vec<Seat> = m
            .get("seats")?
            .as_array()?
            .iter()
            .map(seat)
            .collect::<Option<_>>()?;
        if seats.is_empty() || seats.len() > MAX_PLAYERS {
            return None;
        }
        let package = m.get("package").and_then(Value::as_object);
        let package = package.map(|p| (line(p.get("name"), LONG), line(p.get("mark"), LONG)));
        let pair = |v: &Value| {
            let v = v.as_array()?;
            Some((line(v.first(), LONG), v.get(1)?.as_str()?.to_string()))
        };
        let data = m
            .get("data")
            .and_then(Value::as_array)
            .into_iter()
            .flatten();
        Some(Begin {
            epoch: u32::try_from(m.get("epoch")?.as_i64()?).ok()?,
            package,
            member: text(&m, "member", 200),
            kit: text(&m, "kit", 200),
            map: line(m.get("map"), LONG),
            key: key_of(m.get("key")?.as_str()?)?,
            seats,
            physics: on(&m, "physics"),
            roll: m
                .get("roll")
                .and_then(Value::as_str)
                .and_then(|r| r.parse().ok()),
            gore: m
                .get("gore")
                .and_then(Value::as_i64)
                .unwrap_or_default()
                .clamp(0, 3) as u8,
            memory: m
                .get("memory")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .into(),
            see_through: texts(m.get("see_through"), 100_000, 1000),
            data: data.filter_map(pair).take(8).collect(),
            code: text(&m, "code", LONG),
            commands: texts(m.get("commands"), 10_000, 4000),
            whole: on(&m, "whole"),
            level: m.remove("level").filter(|l| l.as_object().is_some()),
            navigation: m.remove("navigation").filter(|l| l.as_object().is_some()),
            save: match m.remove("save")? {
                Value::Object(save) => save,
                _ => return None,
            },
        })
    }
}

impl NetPlay {
    fn lead(&mut self) -> Option<&mut Leading> {
        match &mut self.side {
            Some(Side::Lead(l)) => Some(l),
            _ => None,
        }
    }

    fn follow(&mut self) -> Option<&mut Following> {
        match &mut self.side {
            Some(Side::Follow(f)) => Some(f),
            _ => None,
        }
    }

    fn name_of(&self, machine: u8) -> String {
        let seat = self.seats.iter().find(|s| s.machine == Some(machine));
        seat.map_or(NOBODY.into(), |s| s.name.clone())
    }

    /// How much of this player's next tick has gone by, at a guest's.
    pub fn part(&self) -> f64 {
        match &self.side {
            Some(Side::Follow(f)) => f.clock / TICK_DT,
            _ => 1.0,
        }
    }

    /// How many of a hundred packets to or from `machine` are lost. As a
    /// guest: to or from the host.
    pub fn lost(&self, machine: u8, host: bool) -> Option<u8> {
        match self.side.as_ref()? {
            Side::Lead(l) => l.lead.has(machine).then(|| l.lead.lost(machine)),
            Side::Follow(f) => host.then(|| f.follow.lost()),
        }
    }

    /// Whether nothing comes from the host at the moment.
    pub fn stuck(&self) -> bool {
        match &self.side {
            Some(Side::Follow(f)) => f.ready && f.heard.elapsed() > STUCK,
            _ => false,
        }
    }

    /// Packets that came, for the next frame of Play.
    pub fn hears(&mut self, machine: u8, packet: Vec<u8>) {
        if self.side.is_some() && self.inbox.len() < 4096 {
            #[cfg(test)]
            self.came.push(packet.clone());
            self.inbox.push((machine, packet));
        }
    }
}

impl App {
    /// Whether what is played here is played on other machines too.
    pub(crate) fn shares_play(&self) -> bool {
        self.net.play.side.is_some()
    }

    /// Whether another machine leads what is played here.
    pub(crate) fn follows_play(&self) -> bool {
        matches!(self.net.play.side, Some(Side::Follow(_)))
    }

    /// Whether the match stands still for somebody who is not there yet.
    pub(crate) fn play_awaits(&self) -> bool {
        match &self.net.play.side {
            Some(Side::Lead(l)) => !l.awaited.is_empty() || l.late.is_some(),
            _ => false,
        }
    }

    /// Something the user wants that would change the world of one machine
    /// alone. True: it is not done.
    pub(crate) fn not_while_shared(&mut self) -> bool {
        let shared = self.shares_play();
        if shared {
            self.play_toast("Not while others play with you".into());
        }
        shared
    }

    /// Who is connected with this host, without itself.
    fn connected(&self) -> Vec<(u8, String)> {
        let Some(net) = &self.net.net else {
            return Vec::new();
        };
        let shown = net.shown();
        if shown.stage != Stage::Host {
            return Vec::new();
        }
        let in_it = shown.machines.into_iter().filter(|m| !m.you && !m.waits);
        in_it.map(|m| (m.id, m.name)).collect()
    }

    /// Who can come into the match: they are connected and have said so.
    fn friends_in(&self) -> Vec<(u8, String)> {
        let has = |id: u8| {
            self.net
                .play
                .friends
                .iter()
                .any(|f| f.machine == id && !f.out)
        };
        self.connected().into_iter().filter(|m| has(m.0)).collect()
    }

    fn own_look(&self) -> [String; 5] {
        let ini = self.ui.settings.read_text();
        let get = |k| fio_app::settings::get_ini(&ini, "Appearance", k).unwrap_or_default();
        Look::keys(0).map(get)
    }

    fn own_name(&self) -> String {
        let shown = self.net.net.as_ref().map(|n| n.shown());
        let me = shown.and_then(|s| s.machines.into_iter().find(|m| m.you));
        me.map_or(NOBODY.into(), |m| m.name)
    }

    /// Who are flyers among the players, by place.
    pub(crate) fn flyers(&self) -> [bool; MAX_PLAYERS] {
        let of = |p: usize| match self.scene.chosen.is_empty() {
            true => self.scene.looks.get(p),
            false => self.scene.chosen.get(p),
        };
        std::array::from_fn(|p| of(p).is_some_and(|l| l.flies()))
    }

    /// Play starts: what it is made of, before it changes that.
    pub(crate) fn share_when_it_runs(&mut self) {
        if self.net.play.turns {
            return;
        }
        self.net.play.authored = None;
        self.net.play.due = None;
        if self.net_stage() != Stage::Host {
            return;
        }
        // (A package's own map is the same everywhere, if it has all its ids.)
        let whole = self.package.is_some()
            && self.saves.guest.is_none()
            && self.ed.mended.as_ref().is_none_or(|m| m.changed.is_empty());
        if !whole {
            self.net.play.authored = Some(self.ed.level_data());
        }
        self.net.play.friends.iter_mut().for_each(|f| f.out = false);
        self.net.play.due = Some(Instant::now());
    }

    /// Play has begun for all: it has what they have, and nothing of this
    /// machine's own.
    pub(crate) fn given_to_play(&mut self) {
        let (Some(g), Some(play)) = (self.net.play.given.as_mut(), self.session.as_mut()) else {
            return;
        };
        play.see_through_textures = std::mem::take(&mut g.see_through).into_iter().collect();
        play.set_game_memory(&g.memory);
        play.set_navigation(&self.ed.world, g.navigation.take());
        play.set_camera_mode(Default::default());
        play.gunfire.set_gore_level(g.gore.into());
        self.ui.nav.play = None;
        self.ui.nav.show.begin();
    }

    /// Everybody begins anew, when that can be.
    fn share_anew(&mut self) {
        self.net.play.due.get_or_insert_with(Instant::now);
    }

    fn say_to(&mut self, to: Option<u8>, m: Map) {
        self.net_act(Do::Send(to, packed(m)));
    }

    /// Something was said by another machine.
    pub(crate) fn net_play_said(&mut self, from: u8, bytes: &[u8]) {
        if self.net_stage() == Stage::Host {
            let Some(m) = unpacked(bytes, SHORT) else {
                return;
            };
            let epoch = m.get("epoch").and_then(Value::as_i64);
            match m.get("says").and_then(Value::as_str) {
                Some("here") => {
                    let look = look_heard(m.get("look"));
                    match self.net.play.friends.iter_mut().find(|f| f.machine == from) {
                        Some(f) => f.look = look,
                        None => {
                            self.net.play.friends.push(Friend {
                                machine: from,
                                look,
                                out: false,
                            });
                            if self.playing() {
                                self.share_anew();
                            }
                        }
                    }
                }
                Some("ready") => self.guest_ready(from, epoch),
                Some("cannot") => {
                    let why = line(m.get("why"), 200);
                    let name = self.net.play.name_of(from);
                    self.leaves_out(from);
                    self.goes_without(from, None);
                    self.net_line(format!("{name} cannot play along: {why}"));
                }
                _ => {}
            }
            return;
        }
        if self.net_stage() != Stage::Joined {
            return;
        }
        let Some(m) = unpacked(bytes, MOST) else {
            return;
        };
        let why = line(m.get("why"), 200);
        match m.get("says").and_then(Value::as_str) {
            Some("begin") => match Begin::heard(m) {
                Some(b) => {
                    #[cfg(test)]
                    {
                        self.net.play.came = vec![bytes.to_vec()];
                    }
                    self.begin_shared(b)
                }
                None => self.log("Warning", "Networking: the host's match could not be read"),
            },
            Some("hold") => self.net.play.waiting = Some((why, None)),
            Some("end") => self.shared_play_ends(&why),
            _ => {}
        }
    }

    fn guest_ready(&mut self, from: u8, epoch: Option<i64>) {
        let now = i64::from(self.net.play.epoch);
        match self.net.play.lead() {
            Some(l) if epoch == Some(now) && l.lead.has(from) => l.awaited.retain(|m| *m != from),
            // (It took too long, and comes in now.)
            Some(_) => {
                self.net
                    .play
                    .friends
                    .iter_mut()
                    .filter(|f| f.machine == from)
                    .for_each(|f| f.out = false);
                self.share_anew();
            }
            None => {}
        }
    }

    /// `machine` is not taken into the match any more, until the next.
    fn leaves_out(&mut self, machine: u8) {
        self.net
            .play
            .friends
            .iter_mut()
            .filter(|f| f.machine == machine)
            .for_each(|f| f.out = true);
    }

    /// The match goes on without `machine`; `why`: what it is told.
    fn goes_without(&mut self, machine: u8, why: Option<&str>) {
        let play = &mut self.net.play;
        let Some(l) = play.lead().filter(|l| l.lead.has(machine)) else {
            return;
        };
        l.lead.leave(machine);
        l.awaited.retain(|m| *m != machine);
        l.late = l.late.filter(|w| w.0 != machine);
        if let Some(why) = why {
            self.say_to(Some(machine), object([("says", s("end")), ("why", s(why))]));
        }
    }

    /// The match is over here, as the host says or as it is gone.
    fn shared_play_ends(&mut self, why: &str) {
        self.net.play.waiting = None;
        self.net.play.coming = None;
        if !self.follows_play() {
            if !why.is_empty() {
                self.net_line(why.into());
            }
            return;
        }
        self.net.play.over = true;
        if self.playing() {
            self.sim_home();
            self.toggle_play();
        }
        self.net.play.over = false;
        self.net.play.side = None;
        if !why.is_empty() {
            self.net_line(why.into());
        }
    }

    /// Play has stopped, and with it this machine's part of a match.
    pub(crate) fn shared_play_stopped(&mut self) {
        if self.net.play.turns {
            return;
        }
        let side = self.net.play.side.take();
        let others = self.net.play.seats.iter().any(|s| s.machine.is_some());
        self.net.play.due = None;
        self.net.play.waiting = None;
        self.net.play.inbox.clear();
        self.net.play.own = SeatInput::default();
        self.scene.chosen.clear();
        self.net.play.seats.clear();
        match side {
            Some(Side::Follow(_)) => {
                if !self.net.play.over {
                    self.net_act(Do::Leave);
                    self.net_line("You have left the match".into());
                }
                self.net.play.left = self.package.clone();
            }
            // (Also between two maps, when nobody is led.)
            _ if others && self.net_stage() == Stage::Host => {
                let why = format!("{} has ended the match", self.own_name());
                self.say_to(None, object([("says", s("end")), ("why", s(&why))]));
            }
            _ => {}
        }
    }

    /// Once a frame, whether Play runs or not.
    pub(crate) fn net_play_frame(&mut self) {
        match self.net_stage() {
            Stage::Host => self.lead_frame(),
            Stage::Joined => self.follow_frame(),
            _ => {
                self.net.play.told = None;
                self.net.play.friends.clear();
                self.net.play.due = None;
                self.net.play.coming = None;
                if self.follows_play() {
                    self.shared_play_ends("The host is gone: the match is over");
                } else if self.shares_play() {
                    // (Nobody is in it any more: it goes on as one's own.)
                    self.plays_alone();
                }
            }
        }
        self.tell_waiting();
        self.go_back();
    }

    /// The match is over here: the game that was open before is again.
    fn go_back(&mut self) {
        if self.playing() || self.loading.is_some() {
            return;
        }
        let Some(left) = self.net.play.left.take() else {
            return;
        };
        let Some(before) = self.net.play.back.take() else {
            return;
        };
        // (Unless something else was opened meanwhile.)
        if self.package.as_ref().is_some_and(|p| Arc::ptr_eq(p, &left)) {
            let first = before.start_map.clone();
            self.load(Source::Package(before, first), Then::Package);
        }
    }

    /// The host's Play goes on for nobody else.
    fn plays_alone(&mut self) {
        self.sim_home();
        self.net.play.side = None;
        self.net.play.waiting = None;
        self.net.play.inbox.clear();
        let Some(play) = self.session.as_mut() else {
            return;
        };
        play.players.act_as(0);
        play.together = None;
        while play.players.len() > 1 {
            play.remove_player(&mut self.ed.world, 1);
        }
        // (Nobody has a name where one plays at one computer.)
        play.players.name_all(std::iter::empty());
        self.scene.chosen.clear();
        self.net.play.seats.clear();
    }

    fn lead_frame(&mut self) {
        let there = self.connected();
        let gone: Vec<u8> = self
            .net
            .play
            .friends
            .iter()
            .map(|f| f.machine)
            .filter(|m| !there.iter().any(|t| t.0 == *m))
            .collect();
        for m in gone {
            self.net.play.friends.retain(|f| f.machine != m);
            self.goes_without(m, None);
        }
        let Some(l) = self.net.play.lead() else {
            return self.share_if_due();
        };
        // Who takes too long is not waited for.
        let slow = match l.since.elapsed() > READY_IN {
            true => std::mem::take(&mut l.awaited),
            false => Vec::new(),
        };
        let lost = l.late.filter(|w| w.1.elapsed() > PATIENCE).map(|w| w.0);
        for m in slow.into_iter().chain(lost) {
            let name = self.net.play.name_of(m);
            self.net_line(format!(
                "The match goes on without {name}, whose connection is too slow"
            ));
            self.leaves_out(m);
            self.goes_without(
                m,
                Some("The match went on without you: your connection is too slow at the moment"),
            );
        }
        self.share_if_due();
        let waits = match self.net.play.lead() {
            Some(l) => l.awaited.first().copied().or(l.late.map(|w| w.0)),
            None => None,
        };
        self.net.play.waiting = waits.map(|m| {
            let text = format!("Waiting for {}", self.net.play.name_of(m));
            match self.net.play.waiting.take() {
                Some(w) if w.0 == text => w,
                _ => (text, None),
            }
        });
    }

    fn follow_frame(&mut self) {
        let look = self.own_look();
        if self.net.play.told.as_ref() != Some(&look) {
            self.say_to(
                None,
                object([("says", s("here")), ("look", look_said(&look))]),
            );
            self.net.play.told = Some(look);
        }
        let busy = self.loading.is_some();
        let epoch = self.net.play.epoch;
        if let Some(f) = self.net.play.follow() {
            if !f.ready && !busy {
                f.ready = true;
                self.say_to(
                    None,
                    object([("says", s("ready")), ("epoch", Value::Int(epoch.into()))]),
                );
            }
        }
    }

    /// Why the match stands still, over the game.
    fn tell_waiting(&mut self) {
        let Some((text, told)) = self.net.play.waiting.as_mut() else {
            return;
        };
        if told.is_none_or(|t| t.elapsed() > Duration::from_secs(2)) && !text.is_empty() {
            *told = Some(Instant::now());
            let text = text.clone();
            if self.playing() {
                self.over_the_game(&text);
            } else {
                self.ui.status = text;
            }
        }
    }

    /// As host: have all begin from the world as it is, if that is wanted
    /// and can be.
    fn share_if_due(&mut self) {
        let Some(since) = self.net.play.due else {
            return;
        };
        if !self.playing() || self.net.play.turns {
            return;
        }
        let friends = self.friends_in();
        let shared = self.net.play.lead().is_some();
        if friends.is_empty() && !shared {
            return;
        }
        if self.loading.is_some() || self.load_pending() || self.net.same.busy() {
            return;
        }
        self.sim_home();
        let Some(play) = self.session.as_mut() else {
            return;
        };
        let scouting = self.ui.nav.itself.is_out() && since.elapsed() < SCOUTS;
        if !shared && (play.ticks < ALONE || scouting) {
            return;
        }
        if !shared && self.world_paused() {
            // (They cannot come in to a world that stands still.)
            return;
        }
        self.finish_ticks();
        let Some(play) = self.session.as_mut() else {
            return;
        };
        if play.gameplay.state.level_change.is_some()
            || self.loading.is_some()
            || play.gameplay.state.commands_due != 0
        {
            return;
        }
        self.net.play.due = None;
        self.share_play(friends);
    }

    /// The host's world, for everybody in it.
    fn share_play(&mut self, friends: Vec<(u8, String)>) {
        self.whole_world();
        let me = Seat {
            machine: None,
            name: self.own_name(),
            look: self.own_look(),
            id: 0,
        };
        let had = std::mem::take(&mut self.net.play.seats);
        let Some(play) = self.session.as_mut() else {
            return;
        };
        let seat = |id: u32| had.iter().find(|s| s.id == id && id != 0).cloned();
        let mut seats: Vec<Option<Seat>> = play.players.iter().map(|p| seat(p.id)).collect();
        // Whoever is no longer connected, and a second player at this
        // machine, is not in it.
        play.players.act_as(0);
        for place in (1..play.players.len()).rev() {
            let machine = seats[place].as_ref().and_then(|s| s.machine);
            if !machine.is_some_and(|m| friends.iter().any(|f| f.0 == m)) {
                play.remove_player(&mut self.ed.world, place);
                seats.remove(place);
            }
        }
        seats[0] = Some(me);
        let mut seats: Vec<Seat> = seats.into_iter().flatten().collect();
        for (machine, name) in &friends {
            let look = self.net.play.friends.iter().find(|f| f.machine == *machine);
            let look = look.map(|f| f.look.clone()).unwrap_or_default();
            let seat = Seat {
                machine: Some(*machine),
                name: name.clone(),
                look,
                id: 0,
            };
            match seats.iter().position(|s| s.machine == Some(*machine)) {
                Some(at) => seats[at] = seat,
                None if seats.len() < MAX_PLAYERS => seats.push(seat),
                None => {}
            }
        }
        let map = self.world_name();
        let Some(play) = self.session.as_mut() else {
            return;
        };
        let (mut save, kept) = play.capture_apart(|s| s.capture_save(&self.ed.world, &map, ""));
        kept.put_in(&mut save);
        let state = &play.gameplay.state;
        let commands = state.console_commands.clone();
        let navigation = play.navigation_now().map(|n| n.to_value());
        let memory = play.game_memory().to_string();
        let mut see_through: Vec<String> = play.see_through_textures.iter().cloned().collect();
        see_through.sort();
        let mut key = [0; 16];
        fio_format::ids::random_bytes(&mut key);
        let marked = self
            .package
            .as_ref()
            .map(|p| (title_of(p), self.net.same.mark_here(&p.path, &self.root)));
        let package = match marked {
            Some((title, Some(mark))) => Some((title, mark)),
            Some((_, None)) => {
                return self
                    .net_line("The game's file could not be read, so nobody can play along".into())
            }
            None => None,
        };
        let (member, kit) = match (&self.package, &self.saves.guest) {
            (Some(_), Some(g)) => (None, Some(g.kit().to_string())),
            (Some(_), None) => (self.saves.world.clone(), None),
            _ => (None, None),
        };
        let data = self
            .game_code
            .data
            .as_ref()
            .map_or(Vec::new(), |(_, data)| self.made_data(data));
        self.net.play.epoch = self.net.play.epoch.wrapping_add(1).max(1);
        let begin = Begin {
            epoch: self.net.play.epoch,
            package,
            member,
            kit,
            map,
            level: self.net.play.authored.clone(),
            save,
            navigation,
            key,
            seats,
            physics: !self.ed.world.physics_off,
            roll: self.ed.world.play_roll,
            gore: self.ui.settings.prefs.gore.min(3) as u8,
            memory,
            see_through,
            data,
            code: self.code_mark(),
            commands,
            whole: self.kiosk.on,
        };
        let to: Vec<u8> = begin.seats.iter().filter_map(|s| s.machine).collect();
        // (This machine begins from the very same bytes.)
        let said = packed(begin.said());
        for m in &to {
            self.net_act(Do::Send(Some(*m), said.clone()));
        }
        match unpacked(&said, MOST).and_then(Begin::heard) {
            Some(b) => self.begin_shared(b),
            None => self.log(
                "Error",
                "Networking: this world could not be written for the others",
            ),
        }
    }

    /// The files of the game's data that are made on this machine, as text.
    fn made_data(&self, data: &GameData) -> Vec<(String, String)> {
        let rules = self.own_match.rules();
        let names = [Some(crate::guest_map::LIST.to_string()), rules];
        let text = |name: String| {
            let bytes = Files::read(data, &name)?;
            Some((name, String::from_utf8_lossy(&bytes).into_owned()))
        };
        names.into_iter().flatten().filter_map(text).collect()
    }

    /// The mark of the code a map of no package is played with.
    fn code_mark(&self) -> Option<String> {
        let home = self
            .game_home()
            .filter(|h| !matches!(h, Home::Package(_)))?;
        let code = home.read().ok()??;
        Some(fio_format::sha256::sha256_hex(&code)[..32].into())
    }

    /// Load what the match begins from.
    fn begin_shared(&mut self, b: Begin) {
        let leads = self.net_stage() == Stage::Host;
        self.net.play.epoch = b.epoch;
        // (What still comes of the last is not for this.)
        self.net.play.inbox.clear();
        match self.source_of(&b, leads) {
            Ok(source) => {
                if self.loading.is_some() {
                    self.drop_loading();
                }
                let level = b.level.clone();
                self.net.play.waiting = None;
                self.net.play.coming = Some(Box::new(b));
                if !self.load_level(source, Then::Shared, level) {
                    self.shared_failed("the map could not be read");
                }
            }
            Err(why) => self.shared_failed(&why),
        }
    }

    /// This machine cannot be in it: the others are told.
    pub(crate) fn shared_failed(&mut self, why: &str) {
        self.net.play.coming = None;
        if self.net_stage() == Stage::Joined {
            self.say_to(None, object([("says", s("cannot")), ("why", s(why))]));
            self.shared_play_ends("");
            self.net_line(format!("You cannot play along: {why}"));
        } else {
            self.net_line(format!("Nobody can play along: {why}"));
            if self.playing() {
                self.toggle_play();
            }
        }
    }

    /// Where this machine has what the host plays.
    fn source_of(&self, b: &Begin, leads: bool) -> Result<Source, String> {
        let file = format!("{}.json", b.map.trim_end_matches(".json"));
        let Some((title, mark)) = &b.package else {
            let path = match leads {
                true => self.ed.path.clone().or(self.own_match.map()),
                false => self
                    .maps_called(b.map.trim_end_matches(".json"))
                    .into_iter()
                    .next(),
            };
            return Ok(Source::File(path.unwrap_or_else(|| PathBuf::from(file))));
        };
        let package = match &self.package {
            Some(p) if self.net.same.mark_here(&p.path, &self.root).as_ref() == Some(mark) => {
                p.clone()
            }
            _ => {
                let is =
                    |p: &PathBuf| self.net.same.mark_here(p, &self.root).as_ref() == Some(mark);
                let found = crate::play_with::packages(&self.root).into_iter().find(is);
                let found = found.ok_or(format!("your copy of '{title}' is another one"))?;
                Arc::new(PackageSession::open(&found)?)
            }
        };
        let own = |name: &str| {
            package
                .member(name)
                .ok_or(format!("'{title}' has no map '{name}'"))
        };
        Ok(match (&b.member, &b.kit) {
            (Some(member), _) => {
                let member = own(member)?;
                Source::Package(package, member)
            }
            (None, Some(kit)) => {
                let kit = own(kit)?;
                let (file, map) = match (&self.saves.guest, leads) {
                    (Some(g), true) => (g.name().to_string(), g.map.clone()),
                    _ => (file.clone(), PathBuf::from(file)),
                };
                Source::Guest(package, Guest::of_editor(file, map, kit))
            }
            _ => return Err("the host plays a map without a name".into()),
        })
    }

    /// The match's map is read: Play starts on it, the same as everywhere.
    pub(crate) fn shared_read(&mut self, ed: Editor, source: &Source) -> bool {
        let Some(b) = self.net.play.coming.take() else {
            return false;
        };
        self.sim_home();
        let leads = self.net_stage() == Stage::Host;
        let was = self.shares_play();
        let path = match source {
            Source::File(p) if p.parent().is_some_and(|d| d != Path::new("")) => Some(p.clone()),
            _ => None,
        };
        let view = self.view_hold.take();
        self.net.play.turns = true;
        if self.playing() {
            let stays = leads || was;
            self.stop_and_keep(stays);
        }
        if self.own_match.parked.is_none() && self.package.is_none() {
            self.ed.end_bend(true);
            self.write_view_filters();
            self.park(ed, b.map.clone(), path.clone(), None);
        } else {
            if !leads && !was && self.own_match.parked.is_none() {
                self.net.play.back = self.package.clone();
            }
            self.ed = ed;
        }
        self.settle_package(source);
        self.after_load();
        self.let_go_of_code();
        self.ed.path = path;
        let base = self.ed.level_data();
        let had = b
            .save
            .get(doc::PLAYERS)
            .and_then(Value::as_array)
            .map_or(1, |p| p.len());
        let navigation = b
            .navigation
            .as_ref()
            .and_then(|v| fio_nav::Navigation::from_value(v, &mut 0).ok());
        self.net.play.given = Some(Given {
            physics: b.physics,
            seed: u64::from_le_bytes(b.key[..8].try_into().expect("eight of sixteen")),
            roll: b.roll,
            gore: b.gore,
            memory: b.memory.clone(),
            navigation: navigation.map(Arc::new),
            see_through: b.see_through.clone(),
            data: b.data.clone(),
        });
        let code = self.code_mark();
        self.toggle_play();
        self.net.play.given = None;
        self.net.play.turns = false;
        if !self.playing() {
            self.shared_play_stopped();
            self.own_match_over();
            self.shared_failed("the map has no Player Start");
            return false;
        }
        if code != b.code
            || (self.game_home().is_some_and(|h| h.size().is_some())
                && !self.ui.settings.prefs.run_game_code)
        {
            self.net.play.side = None;
            self.toggle_play();
            self.shared_failed("the game's own code is another one here, or is turned off in Settings > Play Modes");
            return false;
        }
        let (map, epoch, seats) = (b.map.clone(), b.epoch, b.seats.clone());
        let me = self.my_seat(&seats, leads);
        let plan = doc::plan(b.save, Some(&base), &map, false);
        let (Ok(plan), Some(me), Some(play)) = (plan, me, self.session.as_mut()) else {
            self.toggle_play();
            self.shared_failed("the host's world could not be put here");
            return false;
        };
        play.share(0, other(b.key));
        while play.players.len() < had.min(MAX_PLAYERS) {
            play.add_player(&self.ed.world);
        }
        // (The game may ask for the names as soon as it goes on.)
        let names = || seats.iter().map(|s| s.name.clone());
        play.players.name_all(names());
        play.restore_save(&mut self.ed.world, plan);
        while play.players.len() < seats.len() {
            play.add_player(&self.ed.world);
        }
        let state = &mut play.gameplay.state;
        (state.commands_held, state.commands_due) = ((play.ticks, b.commands.len()), 0);
        state.console_commands = b.commands;
        play.share(me, b.key);
        play.players.name_all(names());
        self.scene.sprites.forget_bodies();
        self.clear_play_input();
        self.net.play.own = SeatInput::default();
        self.net.play.view = None;
        self.net.play.side = Some(match leads {
            true => {
                let by: Vec<Option<u8>> = seats.iter().map(|s| s.machine).collect();
                Side::Lead(Box::new(Leading {
                    lead: Lead::new(epoch, &by),
                    awaited: by.into_iter().flatten().collect(),
                    since: Instant::now(),
                    late: None,
                    sent: Instant::now(),
                }))
            }
            false => Side::Follow(Box::new(Following {
                follow: Follow::new(epoch),
                clock: 0.0,
                ready: false,
                sent: Instant::now(),
                heard: Instant::now(),
            })),
        });
        self.net.play.seats = seats;
        self.number_seats();
        self.seats_seen();
        // (Each machine by its own disk: a record that is late is waited for,
        // so how fast one is cannot show in the world.)
        self.stream_play();
        self.view_goes_on(view.filter(|_| was));
        if !leads && !was {
            let host = self.net.play.seats[0].name.clone();
            self.net_line(format!("You are in {host}'s match"));
            if b.whole && !self.kiosk.on && self.waits_for_loads() {
                self.enter_kiosk();
            }
        }
        true
    }

    fn my_seat(&self, seats: &[Seat], leads: bool) -> Option<usize> {
        if leads {
            return Some(0);
        }
        let shown = self.net.net.as_ref()?.shown();
        let me = shown.machines.iter().find(|m| m.you)?.id;
        seats.iter().position(|s| s.machine == Some(me))
    }

    /// The players of the session now are those of the list, in its order.
    fn number_seats(&mut self) {
        let Some(play) = self.session.as_ref() else {
            return;
        };
        for (seat, p) in self.net.play.seats.iter_mut().zip(play.players.iter()) {
            seat.id = p.id;
        }
        self.net.play.seen.clear();
    }

    /// Everybody as they chose to look, by the places they have now.
    pub(crate) fn seats_seen(&mut self) {
        let Some(play) = self.session.as_ref() else {
            return;
        };
        let now = play.players.iter().map(|p| p.id);
        if self.net.play.seats.is_empty() || now.clone().eq(self.net.play.seen.iter().copied()) {
            return;
        }
        let look = |id: u32| {
            let seat = self.net.play.seats.iter().find(|s| s.id == id);
            seat.map_or(Look::default(), |s| {
                Look::of_player(0, s.look.each_ref().map(String::as_str))
            })
        };
        self.scene.chosen = now.clone().map(look).collect();
        self.net.play.seen = now.collect();
    }

    /// A frame of Play that is shared: what this player does goes to the
    /// host, or into the next frames; what came is there to be run.
    pub(crate) fn shared_feed(
        &mut self,
        play: &mut PlaySession,
        held: Held,
        mouse: (f64, f64),
        dt: f64,
        run: bool,
    ) {
        let inbox = std::mem::take(&mut self.net.play.inbox);
        if let Some(l) = self.net.play.lead() {
            let mut apart = Vec::new();
            for (machine, packet) in inbox {
                apart.extend(l.lead.hear(machine, &packet).flatten());
            }
            for a in apart {
                match fio_sim::together::bodies_alone(&a.parts) {
                    true => self.bodies_differ(play, &a),
                    false => self.worlds_differ(&a),
                }
            }
        } else if let Some(f) = self.net.play.follow() {
            let mut came = false;
            for (_, packet) in inbox {
                for frame in f.follow.hear(&packet).into_iter().flatten() {
                    came |= play.together.as_mut().is_some_and(|t| t.push(frame));
                }
            }
            if came {
                f.heard = Instant::now();
                self.net.play.waiting = None;
            }
        }
        if run {
            self.gather(held, mouse);
        } else {
            // (What is done while nothing moves is not done after.)
            self.net.play.own = SeatInput::default();
            self.shot = false;
        }
        let digests: Vec<_> = play
            .together
            .as_mut()
            .map(|t| std::mem::take(&mut t.digests))
            .unwrap_or_default();
        #[cfg(test)]
        {
            let epoch = self.net.play.epoch;
            self.net
                .play
                .digests
                .extend(digests.iter().map(|(n, d)| (epoch, *n, *d)));
        }
        match self.net.play.side.as_mut() {
            Some(Side::Lead(l)) => {
                l.lead.came_to(digests);
                let due = if run { play.frames_due(dt) } else { 0 };
                for i in 0..due {
                    let own = &mut self.net.play.own;
                    let does = if i == 0 {
                        std::mem::take(own)
                    } else {
                        own.clone()
                    };
                    if i == 0 {
                        *own = does.goes_on();
                    }
                    // (Those that move, as they are before this frame's
                    // tick: none for a frame that others wait before.)
                    let next = play.together.as_ref().is_some_and(|t| t.waiting() == 0);
                    let bodies = match next && l.lead.roomy() {
                        true => play.bodies_to_tell(&self.ed.world),
                        false => Vec::new(),
                    };
                    let frame = l.lead.make_with(&does, bodies);
                    if let Some(t) = play.together.as_mut() {
                        t.push(frame);
                    }
                }
                l.late = match l.lead.behind().filter(|b| b.1 > BEHIND) {
                    Some((m, _)) => {
                        Some(l.late.filter(|w| w.0 == m).unwrap_or((m, Instant::now())))
                    }
                    None => None,
                };
                if due > 0 || l.sent.elapsed() > BEAT {
                    l.sent = Instant::now();
                    let to: Vec<u8> = self
                        .net
                        .play
                        .seats
                        .iter()
                        .filter_map(|s| s.machine)
                        .collect();
                    let packets: Vec<_> = to
                        .into_iter()
                        .filter(|m| !l.awaited.contains(m))
                        .flat_map(|m| l.lead.packets(m).into_iter().map(move |p| (m, p)))
                        .collect();
                    packets
                        .into_iter()
                        .for_each(|(m, p)| self.net_quick(Some(m), p));
                }
            }
            Some(Side::Follow(f)) => {
                f.follow.came_to(digests);
                let mut news = false;
                if run {
                    f.clock = (f.clock + dt * play.world_speed).min(TICK_DT * 8.0);
                    while f.clock >= TICK_DT {
                        f.clock -= TICK_DT;
                        let own = &mut self.net.play.own;
                        let does = std::mem::take(own).as_sent();
                        *own = does.goes_on();
                        if f.follow.does(&does) {
                            if let Some(t) = play.together.as_mut() {
                                t.sent(&does);
                            }
                        }
                        news = true;
                    }
                }
                if f.ready && (news || f.sent.elapsed() > BEAT) {
                    f.sent = Instant::now();
                    let ran = play.together.as_ref().map_or(0, |t| t.ran);
                    let packet = f.follow.packet(ran);
                    let quiet = f.heard.elapsed() > Duration::from_secs(2);
                    if let Some(packet) = packet {
                        self.net_quick(None, packet);
                    }
                    if quiet && self.net.play.waiting.is_none() {
                        self.net.play.waiting = Some(("Waiting for the host".into(), None));
                    }
                }
            }
            None => {}
        }
        if let Some(t) = play.together.as_mut() {
            t.unsent = self.net.play.own.input.look;
        }
    }

    /// What this player does now, with what they did since the last tick.
    fn gather(&mut self, held: Held, (dx, dy): (f64, f64)) {
        let mut now = SeatInput {
            input: held.to_keys().into(),
            ..SeatInput::default()
        };
        now.input.look = (dx, dy);
        now.click = std::mem::take(&mut self.shot);
        now.input.slots.extend(self.slot.take());
        self.gui_play.hand(&mut now);
        now.input.keys = self.game_input.pressed();
        let shape = self.view_sizes[0].map(|size| crate::gui_zoom::shape(size, crate::PLAY_FOV));
        if shape.is_some() && shape != self.net.play.view {
            (now.view, self.net.play.view) = (shape, shape);
        }
        self.net.play.own.and(now);
    }

    fn net_quick(&self, to: Option<u8>, packet: Vec<u8>) {
        if let Some(net) = &self.net.net {
            net.act(Do::Quick(to, packet));
        }
    }

    /// Nothing but some loose things is not the same at a guest's: they are
    /// all told of, and nobody notices.
    fn bodies_differ(&mut self, play: &mut PlaySession, a: &Apart) {
        play.tell_all_bodies();
        let told = &mut self.net.play.bodies_told;
        if !told.is_some_and(|t| t.elapsed() < BODIES_TOLD) {
            *told = Some(Instant::now());
            let name = self.net.play.name_of(a.machine);
            self.log("Info", format!("Networking: loose things were not where they are here at {name}'s at tick {}: they are put right", a.frame));
        }
    }

    /// A guest's world is not the host's: it is put right, or if that does
    /// not help the match is over.
    fn worlds_differ(&mut self, a: &Apart) {
        let name = self.net.play.name_of(a.machine);
        self.log("Warning", format!("Networking: {name}'s world was not the same as here at tick {} ({}): it is sent anew", a.frame, a.parts.join(", ")));
        let mended = &mut self.net.play.mended;
        mended.retain(|t| t.elapsed() < MENDS_IN);
        mended.push(Instant::now());
        if mended.len() > MENDS {
            mended.clear();
            let why = format!("{name} left the match: the two machines did not agree about it. Is something of the game different there?");
            self.goes_without(a.machine, Some("You left the match: your machine and the host's did not agree about it. Is something of the game different here?"));
            self.leaves_out(a.machine);
            return self.net_line(why);
        }
        self.share_anew();
    }

    /// The host is about to load another level: the others wait for it.
    pub(crate) fn hold_others(&mut self, name: &str) {
        if self.net.play.lead().is_some() {
            let why = format!("Next: {}", name.trim_end_matches(".json"));
            self.say_to(None, object([("says", s("hold")), ("why", s(&why))]));
        }
    }

    /// Play is about to go on in another level (true), and has (false): with
    /// everybody who is in it. Until all begin there it is the host's alone.
    pub(crate) fn takes_others(&mut self, goes: bool) {
        if self.net_stage() != Stage::Host || self.net.play.seats.is_empty() {
            return;
        }
        if goes {
            let had = std::mem::take(&mut self.net.play.seats);
            let there = self.session.iter().flat_map(|s| s.players.iter());
            let seat = |id: u32| had.iter().find(|s| s.id == id).cloned();
            self.net.play.seats = there.filter_map(|p| seat(p.id)).collect();
            self.net.play.side = None;
            self.net.play.turns = true;
            return;
        }
        self.net.play.turns = false;
        let n = self.net.play.seats.len();
        match self.session.as_mut() {
            Some(play) => {
                play.whole_view = true;
                while play.players.len() < n {
                    play.add_player(&self.ed.world);
                }
                self.number_seats();
                self.seats_seen();
            }
            None => self.shared_play_stopped(),
        }
    }
}

#[cfg(test)]
#[path = "net_play_tests.rs"]
mod tests;
