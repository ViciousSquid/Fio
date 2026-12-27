//! What a mover does for whoever would ride it: where it stops, what has it
//! come and go, and where one stands to press that. Read from the map's
//! wires, once; the scout, the editor and the monsters all go by this.
//!
//! Every button on a screen (a GUI on a brush or a prop) and every trigger is
//! tried as if it was pressed or walked into, and its wires are followed
//! through relays, timers, gates and doors to the inputs of movers they end
//! at ([`services`]). A lift whose buttons set where it goes and then close
//! its doors, which send it off, is found like that.
//!
//! Nothing here moves: whether a mover is there now, and who is in it, is
//! for whoever asks (`fio_ai::nav`, in Play).

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, HashMap, HashSet};
use std::sync::Arc;

use fio_json::{Map, Value};
use fio_world::{Kind, World};

use crate::body::{self, Walls};
use crate::doc::Mesh;
use crate::ride::{beside, reach, Line, WALKS};
use crate::turn;
use crate::{distance, paths, P3};

/// How far from the eye a screen is used.
const SCREEN: f64 = 128.0;
/// The most wires that are followed from one button.
const MOST_WIRES: usize = 512;
/// What calling a lift and choosing a floor count for in a route, in seconds.
const CALLING: f64 = 6.0;
/// Two places a mover is sent to that are nearer than this are one stop.
const ONE_STOP: f64 = 1.0;

/// Where pressing something sends a mover.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum To {
    /// To this one of its stops.
    Stop(usize),
    /// To the other of its two ends.
    Other,
    /// It starts to go, and goes on by itself.
    On,
}

/// How something is pressed.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum How {
    /// A button on a screen, by its name.
    Screen(String),
    /// A trigger that is used, from so far away.
    Use(u32),
    /// A trigger that is walked into.
    Touch,
}

/// Something that somebody can press.
#[derive(Clone, Debug, PartialEq)]
pub struct Press {
    /// The UUID of what it is on, and its name.
    pub object: String,
    pub name: String,
    pub how: How,
    /// What is written on the button.
    pub label: String,
    /// Its middle as the map starts, half its size, and the way a screen
    /// faces.
    pub at: P3,
    pub half: P3,
    pub faces: Option<P3>,
    /// It goes along with the mover.
    pub rides: bool,
}

impl Press {
    /// The same as one sees it who stands `up`.
    fn turned(&self, up: u8) -> Press {
        let own = |p| turn::local(up, p);
        Press { at: own(self.at), half: own(self.half).map(f64::abs), faces: self.faces.map(own), ..self.clone() }
    }

    /// For people: `the button CALL on Floor1_Panel`.
    pub fn words(&self) -> String {
        match &self.how {
            How::Screen(_) if self.name.is_empty() => format!("the button {}", self.label),
            How::Screen(_) => format!("the button {} on {}", self.label, self.name),
            How::Use(_) if self.name.is_empty() => "a trigger that is used".into(),
            How::Touch if self.name.is_empty() => "a trigger that is walked into".into(),
            How::Use(_) => format!("{}, when it is used", self.name),
            How::Touch => format!("{}, when it is walked into", self.name),
        }
    }

    /// Whether somebody so tall with their feet at `feet` can press it when
    /// it has moved by `by`.
    pub fn within(&self, feet: P3, tall: f64, by: P3) -> bool {
        let at = [0, 1, 2].map(|k| self.at[k] + by[k]);
        let far = |y: f64| [feet[0] - at[0], feet[1] + y - at[1], feet[2] - at[2]];
        match self.how {
            How::Screen(_) => {
                // (From the nearest point of it, a little nearer than need be.)
                let d = far(tall * 0.75);
                let d = [0, 1, 2].map(|k| (d[k].abs() - self.half[k]).max(0.0));
                let front = |n: P3| (feet[0] - at[0]) * n[0] + (feet[2] - at[2]) * n[2] > 0.0;
                crate::length(d) <= SCREEN - 24.0 && self.faces.is_none_or(|n| n[1].abs() > 0.7 || front(n))
            }
            How::Use(radius) => crate::length(far(tall * 0.5)) < f64::from(radius) - 8.0,
            How::Touch => {
                let d = far(tall * 0.5);
                d[0].abs() <= self.half[0] && d[2].abs() <= self.half[2] && d[1].abs() <= self.half[1] + tall * 0.5
            }
        }
    }

    /// Places to try pressing it from, over the floor, the best first, for a
    /// body so wide.
    fn round(&self, wide: f64, by: P3) -> Vec<[f64; 2]> {
        let at = [self.at[0] + by[0], self.at[2] + by[2]];
        if self.how == How::Touch {
            let part = |k: f64, l: f64| [at[0] + self.half[0] * k, at[1] + self.half[2] * l];
            return vec![part(0.0, 0.0), part(-0.6, 0.0), part(0.6, 0.0), part(0.0, -0.6), part(0.0, 0.6)];
        }
        const WAYS: [[f64; 2]; 8] = [[0.0, 1.0], [0.0, -1.0], [1.0, 0.0], [-1.0, 0.0], [0.7, 0.7], [-0.7, 0.7], [0.7, -0.7], [-0.7, -0.7]];
        let mut out = Vec::new();
        let flat = self.faces.filter(|n| n[1].abs() < 0.7);
        for off in [8.0, 24.0, 48.0] {
            let mut put = |w: [f64; 2], aside: f64| {
                let edge = |k: usize, w: f64| w * (self.half[2 * k] + wide * 0.5 + off);
                out.push([at[0] + edge(0, w[0]) - w[1] * aside, at[1] + edge(1, w[1]) + w[0] * aside]);
            };
            match flat {
                Some(n) => [0.0, 24.0, -24.0, 48.0, -48.0].into_iter().for_each(|aside| put([n[0], n[2]], aside)),
                None => WAYS.into_iter().for_each(|w| put(w, 0.0)),
            }
        }
        out
    }

    /// Where somebody of `mesh`'s size whose feet are at `from` goes straight
    /// to press it, among `walls`: where they are, if that will do.
    pub fn stand(&self, walls: &impl Walls, mesh: &Mesh, from: P3) -> Option<P3> {
        let none = [0.0; 3];
        if self.within(from, mesh.tall, none) {
            return Some(from);
        }
        let tried = self.round(mesh.wide, none).into_iter().filter_map(|[x, z]| {
            let y = body::floor(walls, [x, from[1], z], mesh.step_up.max(8.0) * 4.0)?;
            let feet = [x, y, z];
            (self.within(feet, mesh.tall, none) && body::stands(walls, feet, mesh.wide, mesh.tall, mesh.step_up)).then_some(feet)
        });
        tried.filter(|to| body::way(walls, mesh, from, *to, false).clear).min_by(|a, b| distance(*a, from).total_cmp(&distance(*b, from)))
    }

    /// The same for one who stands on a mover of which the middle was at
    /// `was` as the map started and is at `now`, half its size `half`.
    pub fn stand_aboard(&self, mesh: &Mesh, half: P3, was: P3, now: P3, from: P3) -> Option<P3> {
        let by = if self.rides { [0, 1, 2].map(|k| now[k] - was[k]) } else { [0.0; 3] };
        let deck = now[1] + half[1];
        let from = [from[0], deck, from[2]];
        if self.within(from, mesh.tall, by) {
            return Some(from);
        }
        // (Well on it.)
        let edge = |k: usize| (half[k] - mesh.wide * 0.5).max(half[k] * 0.5).max(0.0);
        let on = |[x, z]: [f64; 2]| [x.clamp(now[0] - edge(0), now[0] + edge(0)), deck, z.clamp(now[2] - edge(2), now[2] + edge(2))];
        let all = self.round(mesh.wide, by).into_iter().map(on).filter(|p| self.within(*p, mesh.tall, by));
        all.min_by(|a, b| distance(*a, from).total_cmp(&distance(*b, from)))
    }
}

/// What has a mover go, and where to.
#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    pub to: To,
    pub press: Press,
}

/// A mover, for those who would ride it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Service {
    /// Its UUID and name.
    pub mover: String,
    pub name: String,
    pub half: P3,
    /// It goes by itself as the map starts.
    pub runs: bool,
    /// Where it goes once it runs.
    pub line: Line,
    /// Where it can be sent (its centre there), where it starts first; and
    /// what each is called, if it has a name.
    pub stops: Vec<P3>,
    pub names: Vec<String>,
    pub calls: Vec<Call>,
    pub(crate) speed: f64,
}

/// A trip that has to be asked for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Trip {
    /// The stop it is called to and the one it is sent to.
    pub from: usize,
    pub to: usize,
    /// What it counts for in a route.
    pub cost: f64,
}

impl Service {
    /// The same as one sees it who stands `up`: every place in their frame.
    pub fn turned(&self, up: u8) -> Service {
        let own = |p: &P3| turn::local(up, *p);
        Service {
            half: own(&self.half).map(f64::abs),
            line: self.line.turned(up),
            stops: self.stops.iter().map(own).collect(),
            calls: self.calls.iter().map(|c| Call { to: c.to, press: c.press.turned(up) }).collect(),
            ..self.clone()
        }
    }

    /// Where the mover ends up that is at stop `at` when `call` is pressed.
    pub fn leads(&self, call: &Call, at: usize) -> Option<usize> {
        match call.to {
            To::Stop(s) => Some(s),
            To::Other => (self.stops.len() == 2).then_some(1 - at.min(1)),
            To::On => None,
        }
    }

    /// The stop it is at, if it is at one.
    pub fn stop_at(&self, now: P3, within: f64) -> Option<usize> {
        self.stops.iter().position(|s| distance(*s, now) <= within)
    }

    /// Somebody can have it go, or it goes by itself.
    pub fn is_called(&self) -> bool {
        self.runs || !self.calls.is_empty()
    }

    /// Its stops, for people: `Floor1, Floor2, Floor3`, from the lowest up.
    pub fn floors(&self) -> String {
        let of = |stops: &[P3]| match stops.iter().map(|s| s[1]).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), y| (a.min(y), b.max(y))) {
            (a, b) if b - a > 1.0 => format!("{} stops, {:.0} high", stops.len(), b - a),
            _ => format!("{} stops, on one level", stops.len()),
        };
        let stops = if self.stops.len() > 1 { &self.stops } else { &self.line.stops };
        if stops.len() < 2 {
            return "Nowhere".into();
        }
        let mut named: Vec<(f64, &str)> = self.stops.iter().zip(&self.names).map(|(p, n)| (p[1], n.as_str())).collect();
        if self.stops.len() < 2 || named.iter().any(|n| n.1.is_empty()) {
            return of(stops);
        }
        named.sort_by(|a, b| a.0.total_cmp(&b.0));
        named.iter().map(|n| n.1).collect::<Vec<_>>().join(", ")
    }

    /// What has it come and go, for people, each once.
    pub fn callers(&self) -> Vec<String> {
        let mut all = Vec::new();
        for c in &self.calls {
            let words = c.press.words();
            if !all.contains(&words) {
                all.push(words);
            }
        }
        all
    }

    /// What one who stands on it at stop `at` presses to be taken to `to`.
    pub fn inside(&self, mesh: &Mesh, at: usize, to: usize) -> Option<&Call> {
        let now = self.stops[at];
        self.calls.iter().filter(|c| self.leads(c, at) == Some(to)).find(|c| {
            // (Walked into by itself as one gets on, or pressed there.)
            c.press.stand_aboard(mesh, self.half, self.stops[0], now, now).is_some()
        })
    }

    /// What brings it to stop `to` from elsewhere.
    pub fn bring(&self, to: usize) -> impl Iterator<Item = &Call> {
        let other = move |at: usize| self.stops.len() == 2 && at != to;
        self.calls.iter().filter(move |c| match c.to {
            To::Stop(s) => s == to,
            To::Other => other(1 - to.min(1)),
            To::On => false,
        })
    }

    /// What starts it, if it does not go by itself.
    pub fn starters(&self) -> impl Iterator<Item = &Call> {
        self.calls.iter().filter(|c| c.to == To::On)
    }

    /// The trip from beside `a` to beside `b` by asking for it, for a body
    /// of `mesh`: from those of its stops they are beside, where something
    /// on it (or by it) sends it on, and where it is brought to by something
    /// they get to (or was as the map started).
    pub fn trip(&self, walls: &impl Walls, mesh: &Mesh, a: P3, b: P3) -> Option<Trip> {
        let near = |p: P3| move |s: P3| beside(self.half, s, p, reach(mesh.wide), mesh.step_up);
        let at = |p: P3| {
            let near = near(p);
            (0..self.stops.len()).filter(move |i| near(self.stops[*i])).collect::<Vec<_>>()
        };
        let mut best: Option<Trip> = None;
        let to = at(b);
        for from in at(a) {
            let comes = |c: &Call| !c.press.rides && c.press.stand(walls, mesh, a).is_some();
            if from != 0 && !self.bring(from).any(comes) {
                continue;
            }
            for &to in to.iter().filter(|t| **t != from) {
                let secs = distance(self.stops[from], self.stops[to]) / self.speed.max(1.0) + CALLING;
                let cost = secs * WALKS;
                if best.is_none_or(|t| cost < t.cost) && self.inside(mesh, from, to).is_some() {
                    best = Some(Trip { from, to, cost });
                }
            }
        }
        best
    }
}

// ---- the map's wires ----

/// A brush or a thing, by its row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Who {
    Brush(usize),
    Thing(usize),
}

/// What an input at the end of the wires has a mover do.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Sent {
    /// To a PathNode, and to stay there.
    Node(String),
    /// Along the path from a PathNode.
    Path(String),
    /// To its end or its start.
    End(bool),
    On,
}

fn text<'a>(m: &'a Map, key: &str) -> &'a str {
    m.get(key).and_then(Value::as_str).unwrap_or("").trim()
}

fn on(m: &Map, key: &str) -> bool {
    m.get(key).is_some_and(Value::truthy)
}

struct Wires<'w> {
    world: &'w World,
    by_id: HashMap<&'w str, Who>,
    by_name: HashMap<&'w str, Vec<Who>>,
    /// The relays, timers and gates that are off and stay off: no wire turns
    /// them on.
    dead: HashSet<usize>,
}

impl<'w> Wires<'w> {
    fn of(world: &'w World) -> Wires<'w> {
        let (b, t) = (&world.brushes, &world.things);
        let mut w = Wires { world, by_id: HashMap::new(), by_name: HashMap::new(), dead: HashSet::new() };
        let brushes = (0..b.len()).map(|r| (Who::Brush(r), &*b.ids[r], text(&b.records[r], "name")));
        let things = (0..t.len()).map(|r| (Who::Thing(r), &*t.ids[r], &*t.names[r]));
        for (who, id, name) in brushes.chain(things) {
            w.by_id.entry(id).or_insert(who);
            if !name.is_empty() {
                w.by_name.entry(name).or_default().push(who);
            }
        }
        let logic = |r: usize| matches!(t.kinds[r], Kind::LogicRelay | Kind::LogicTimer | Kind::LogicGate);
        let mut off: HashSet<usize> = (0..t.len()).filter(|&r| logic(r) && on(&t.props[r], "disabled")).collect();
        if !off.is_empty() {
            let all = (0..b.len()).map(Who::Brush).chain((0..t.len()).map(Who::Thing));
            for c in all.flat_map(|who| w.io(who)).filter_map(Value::as_object) {
                if matches!(text(c, "input").to_lowercase().as_str(), "enable" | "toggle" | "start") {
                    for who in w.ends(None, c) {
                        if let Who::Thing(r) = who {
                            off.remove(&r);
                        }
                    }
                }
            }
        }
        w.dead = off;
        w
    }

    fn io(&self, who: Who) -> &'w [Value] {
        match who {
            Who::Brush(r) => self.world.brushes.records[r].get("io_connections").and_then(Value::as_array).map_or(&[], |a| &a[..]),
            Who::Thing(r) => &self.world.things.io[r],
        }
    }

    /// Whom a wire goes to.
    fn ends(&self, from: Option<Who>, wire: &Map) -> Vec<Who> {
        let (id, name) = (text(wire, "target_id"), text(wire, "target"));
        if name.eq_ignore_ascii_case("!self") {
            return from.into_iter().collect();
        }
        match self.by_id.get(id) {
            Some(who) => vec![*who],
            None => self.by_name.get(name).cloned().unwrap_or_default(),
        }
    }

    /// What the movers do, by their row, when `outputs` of `from` fire.
    fn follow(&self, from: Who, outputs: &[&str]) -> Vec<(usize, Sent)> {
        // By when it happens (thousandths of a second), then in order.
        let mut due = BinaryHeap::new();
        let mut held: Vec<(Who, String, String)> = Vec::new();
        let mut seen: HashSet<(Who, String, String)> = HashSet::new();
        let mut targets: HashMap<usize, String> = HashMap::new();
        let mut out = Vec::new();
        let mut fire = |who: Who, outputs: &[&str], at: u64, due: &mut BinaryHeap<Reverse<(u64, usize)>>, held: &mut Vec<(Who, String, String)>| {
            for c in self.io(who).iter().filter_map(Value::as_object) {
                if held.len() >= MOST_WIRES || !outputs.iter().any(|o| o.eq_ignore_ascii_case(text(c, "output"))) {
                    continue;
                }
                let input = text(c, "input").to_lowercase();
                let with = c.get("parameter").map_or(String::new(), |v| v.as_str().map_or_else(|| fio_geometry::py::py_str(v), String::from));
                let delay = c.get("delay").and_then(Value::as_f64).filter(|d| d.is_finite()).unwrap_or(0.0).clamp(0.0, 3600.0);
                for to in self.ends(Some(who), c) {
                    if seen.insert((to, input.clone(), with.clone())) {
                        due.push(Reverse((at + (delay * 1000.0) as u64, held.len())));
                        held.push((to, input.clone(), with.trim().to_string()));
                    }
                }
            }
        };
        fire(from, outputs, 0, &mut due, &mut held);
        while let Some(Reverse((at, i))) = due.pop() {
            let (who, input, with) = held[i].clone();
            let input = input.as_str();
            let (then, later): (&[&str], u64) = match who {
                Who::Thing(r) if self.dead.contains(&r) => (&[], 0),
                Who::Thing(r) => match (self.world.things.kinds[r], input) {
                    (Kind::LogicRelay | Kind::LogicGate, "trigger") => (&["OnTrigger"], 0),
                    (Kind::LogicTimer, "enable" | "start" | "toggle" | "firetimer") => (&["OnTimer", "OnFinished"], 1000),
                    _ => (&[], 0),
                },
                Who::Brush(r) => {
                    let rec = &self.world.brushes.records[r];
                    if on(rec, "is_door") {
                        match input {
                            "open" => (&["OnOpen", "OnFullyOpen"], 1000),
                            "close" => (&["OnClose", "OnFullyClosed"], 1000),
                            "toggle" => (&["OnOpen", "OnFullyOpen", "OnClose", "OnFullyClosed"], 1000),
                            _ => (&[], 0),
                        }
                    } else if on(rec, "is_mover") {
                        let target = || Some(with.clone()).filter(|w| !w.is_empty()).or_else(|| targets.get(&r).cloned()).unwrap_or_else(|| text(rec, "path_target").into());
                        let sent = match input {
                            "setpathtarget" => {
                                targets.insert(r, with.clone());
                                None
                            }
                            "movetopathnode" => Some(Sent::Node(target())),
                            "followpath" => Some(Sent::Path(target())),
                            "open" => Some(Sent::End(true)),
                            "close" => Some(Sent::End(false)),
                            "enable" | "toggle" | "reverse" => Some(Sent::On),
                            _ => None,
                        };
                        out.extend(sent.map(|s| (r, s)));
                        (&[], 0)
                    } else if on(rec, "is_trigger") && input == "touchtest" {
                        (&["OnTrigger"], 0)
                    } else {
                        (&[], 0)
                    }
                }
            };
            fire(who, then, at + later, &mut due, &mut held);
        }
        out
    }

    /// The mover stops where it gets to: its own wires stop it there.
    fn parks(&self, r: usize) -> bool {
        let stops = |c: &Map| {
            let output = text(c, "output").to_lowercase();
            let input = text(c, "input").to_lowercase();
            matches!(output.as_str(), "onfullyopen" | "onfullyclosed") && matches!(input.as_str(), "disable" | "stop") && self.ends(Some(Who::Brush(r)), c).contains(&Who::Brush(r))
        };
        self.io(Who::Brush(r)).iter().filter_map(Value::as_object).any(stops)
    }
}

/// What a screen's button fires when it is pressed: `On<Name>`.
fn fired_by(name: &str) -> String {
    let word: String = name.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
    let mut chars = word.chars();
    let Some(first) = chars.next() else { return String::new() };
    let word = first.to_uppercase().collect::<String>() + chars.as_str();
    let mut third = word.chars().skip(2);
    match word.to_lowercase().starts_with("on") && third.next().is_some_and(char::is_uppercase) {
        true => word,
        false => format!("On{word}"),
    }
}

/// The way a face of a brush is turned, by its key.
fn way_of(face: &str) -> Option<P3> {
    Some(match face {
        "north" => [0.0, 0.0, 1.0],
        "south" => [0.0, 0.0, -1.0],
        "east" => [1.0, 0.0, 0.0],
        "west" => [-1.0, 0.0, 0.0],
        "top" => [0.0, 1.0, 0.0],
        "bottom" | "down" => [0.0, -1.0, 0.0],
        _ => return None,
    })
}

/// The buttons of the screens a brush or a prop has: the way each faces, its
/// name, and what is written on it.
fn buttons(rec: &Map) -> Vec<(Option<P3>, String, String)> {
    let mut out = Vec::new();
    for (face, layout) in rec.get("gui_faces").and_then(Value::as_object).into_iter().flat_map(Map::iter) {
        // (Not one on the player's own screen, nor one behind a lock.)
        let Some(layout) = layout.as_object().filter(|l| !on(l, "on_screen") && !on(l, "needs_key")) else { continue };
        for e in layout.get("elements").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_object) {
            if text(e, "type") == "button" && !text(e, "name").is_empty() {
                let label = if text(e, "text").is_empty() { text(e, "name") } else { text(e, "text") };
                out.push((way_of(face), text(e, "name").to_string(), label.to_string()));
            }
        }
    }
    out
}

/// Everything in the map that is pressed, with what it fires.
fn presses(world: &World) -> Vec<(Who, Press, Vec<String>)> {
    let mut out = Vec::new();
    let solver = fio_geometry::GeoCache::new();
    let b = &world.brushes;
    for r in 0..b.len() {
        let rec = &b.records[r];
        let has = rec.get("io_connections").and_then(Value::as_array).is_some_and(|a| !a.is_empty());
        if !has || on(rec, "disabled") {
            continue;
        }
        let trigger = on(rec, "is_trigger");
        if !trigger && !rec.contains_key("gui_faces") {
            continue;
        }
        let c = fio_physics::grid::collider_from_record(b.handle(r), rec, &solver, None, 0).bounds;
        let at = [0, 1, 2].map(|k| (c[k] + c[k + 3]) * 0.5);
        let half = [0, 1, 2].map(|k| (c[k + 3] - c[k]) * 0.5);
        if at.iter().chain(&half).any(|v| !v.is_finite()) {
            continue;
        }
        let press = |how: How, label: String, faces| Press { object: b.ids[r].to_string(), name: text(rec, "name").into(), how, label, at, half, faces, rides: false };
        if trigger {
            let action = text(rec, "trigger_action");
            if !(action.is_empty() || action == "target") {
                continue;
            }
            let how = match text(rec, "trigger_activation").to_lowercase().as_str() {
                "use" => How::Use(rec.get("use_radius").and_then(Value::as_f64).filter(|v| v.is_finite()).unwrap_or(96.0).clamp(0.0, 4096.0) as u32),
                _ => How::Touch,
            };
            out.push((Who::Brush(r), press(how, String::new(), None), vec!["OnStartTouch".into(), "OnTrigger".into()]));
            continue;
        }
        for (faces, name, label) in buttons(rec) {
            let output = fired_by(&name);
            out.push((Who::Brush(r), press(How::Screen(name), label, faces), vec![output]));
        }
    }
    let t = &world.things;
    for r in (0..t.len()).filter(|&r| t.props[r].contains_key("gui_faces") && !t.io[r].is_empty()) {
        for (_, name, label) in buttons(&t.props[r]) {
            let output = fired_by(&name);
            let press = Press { object: t.ids[r].to_string(), name: t.names[r].to_string(), how: How::Screen(name), label, at: t.pos[r].to_array(), half: [16.0; 3], faces: None, rides: false };
            out.push((Who::Thing(r), press, vec![output]));
        }
    }
    out
}

/// What every mover of the map does for those who would ride it, by its UUID.
pub fn services(world: &World) -> BTreeMap<String, Arc<Service>> {
    let b = &world.brushes;
    let movers: Vec<usize> = (0..b.len()).filter(|&r| on(&b.records[r], "is_mover") && !on(&b.records[r], "is_door")).collect();
    if movers.is_empty() {
        return BTreeMap::new();
    }
    let wires = Wires::of(world);
    let mut sent: HashMap<usize, Vec<(Sent, Press)>> = HashMap::new();
    let group = |who: Who| match who {
        Who::Brush(r) => text(&b.records[r], "brush_group"),
        Who::Thing(r) => text(&world.things.props[r], "brush_group"),
    };
    for (who, press, outputs) in presses(world) {
        let outputs: Vec<&str> = outputs.iter().map(String::as_str).collect();
        for (mover, how) in wires.follow(who, &outputs) {
            let own = group(Who::Brush(mover));
            let rides = who == Who::Brush(mover) || (!own.is_empty() && own == group(who));
            sent.entry(mover).or_default().push((how, Press { rides, ..press.clone() }));
        }
    }
    let solver = fio_geometry::GeoCache::new();
    let mut out = BTreeMap::new();
    for r in movers {
        let rec = &b.records[r];
        let c = fio_physics::grid::collider_from_record(b.handle(r), rec, &solver, None, 0).bounds;
        let centre = [0, 1, 2].map(|k| (c[k] + c[k + 3]) * 0.5);
        let half = [0, 1, 2].map(|k| (c[k + 3] - c[k]) * 0.5);
        if centre.iter().chain(&half).any(|v| !v.is_finite()) {
            continue;
        }
        let sent = sent.remove(&r).unwrap_or_default();
        out.insert(b.ids[r].to_string(), Arc::new(service(world, &wires, r, centre, half, sent)));
    }
    out
}

fn service(world: &World, wires: &Wires, r: usize, centre: P3, half: P3, sent: Vec<(Sent, Press)>) -> Service {
    let rec = &world.brushes.records[r];
    let mut own = rec.clone();
    // One that has no path of its own goes along the first it is sent on.
    let long = |first: &str| {
        let (stops, back) = paths::stops_from(world, first);
        stops.len() > 1 || back.is_some()
    };
    if text(rec, "path_target").is_empty() {
        let path = sent.iter().find_map(|(s, _)| match s {
            Sent::Path(p) if long(p) => Some(p.clone()),
            _ => None,
        });
        if let Some(path) = path {
            own.insert("path_target", Value::Str(path));
        }
    }
    let line = Line::of(world, &own, centre);
    let speed = rec.get("speed").and_then(Value::as_f64).filter(|v| v.is_finite()).unwrap_or(64.0).abs();
    let goes = line.stops.len() > 1;
    let mut s = Service {
        mover: world.brushes.ids[r].to_string(),
        name: text(rec, "name").into(),
        half,
        runs: goes && on(rec, "start_on") && !on(rec, "move_once"),
        stops: vec![centre],
        names: vec![String::new()],
        calls: Vec::new(),
        speed,
        line,
    };
    let ends = text(&own, "path_target").is_empty() && goes && wires.parks(r);
    if ends {
        s.stops.push(s.line.stops[1]);
        s.names.push(String::new());
    }
    let stop = |s: &mut Service, first: &str| {
        let stops = paths::stops_from(world, first).0;
        let at = stops.first()?;
        let known = s.stops.iter().position(|p| distance(*p, at.pos) <= ONE_STOP);
        let i = known.unwrap_or_else(|| {
            s.stops.push(at.pos);
            s.names.push(String::new());
            s.stops.len() - 1
        });
        s.names[i] = at.name.clone();
        Some(To::Stop(i))
    };
    for (how, press) in sent {
        let to = match how {
            Sent::Node(n) => stop(&mut s, &n),
            Sent::Path(p) if !long(&p) => stop(&mut s, &p),
            Sent::Path(_) => Some(To::On),
            Sent::End(far) if ends => Some(To::Stop(usize::from(far))),
            Sent::On if ends => Some(To::Other),
            Sent::End(_) | Sent::On => goes.then_some(To::On),
        };
        let call = to.map(|to| Call { to, press });
        s.calls.extend(call.filter(|c| !s.calls.contains(c)).into_iter().collect::<Vec<_>>());
    }
    s
}
