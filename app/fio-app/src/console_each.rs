//! The console's `give`, `take`, `hurt`, `angle`, `push`, `respawn`,
//! `clone`, `speed`, `sound`, `pause` and `each` (Rust only).

use crate::App;
use fio_ai::blow::{Blow, By, KINDS};
use fio_app::console::{find_object, parse};
use fio_app::hierarchy_menu::{tag_colour, tag_name};
use fio_editor::Command;
use fio_json::Value;
use fio_logic::{player_word, PLAYER_TOKEN};
use fio_world::ObjectRef;

/// The commands `each` runs: those whose first word is whom they act on.
const EACH: [&str; 38] = [
    "setprop",
    "set",
    "getprop",
    "get",
    "hide",
    "show",
    "tint",
    "fire",
    "ent_fire",
    "send",
    "trigger",
    "toggle",
    "connect",
    "disconnect",
    "monster_kill",
    "kill_monster",
    "monster_revive",
    "setpos",
    "teleport",
    "walkto",
    "give",
    "hurt",
    "angle",
    "take",
    "push",
    "respawn",
    "clone",
    "speed",
    "firing",
    "trail",
    "above",
    "glow",
    "arrive",
    "overlay",
    "voice",
    "gib",
    "ent",
    "info",
];

const HURT_USAGE: &str = "Usage: hurt <monster, !player or explosive Prop> <amount> [by <whom>] [with <kind>]   (example: hurt Goblin 20 by !player with melee)";

/// `respawn`'s word for where who watches the game begins.
const SPECTATOR: &str = "!spectator";
/// The most `push` pushes at, in units a second.
const PUSH_MOST: f64 = 5000.0;
/// How long an `each` of a map's may take.
const MAP_EACH_LASTS: std::time::Duration = std::time::Duration::from_millis(500);

/// An `each` that is running: its commands' edits are one undo step, and of
/// what they say only the first fault is told, unless they were asked.
#[derive(Default)]
pub(crate) struct Each {
    edits: Vec<Command>,
    asked: bool,
    faults: usize,
}

impl Each {
    pub(crate) fn tells(&mut self, category: &str) -> bool {
        match category {
            "Error" | "Warning" => {
                self.faults += 1;
                self.faults == 1
            }
            _ => self.asked,
        }
    }
}

/// `name`, `name 5`: how many, `default` when it is not said.
fn amount_of(text: &str, default: i64) -> (&str, i64) {
    match text.rsplit_once(char::is_whitespace) {
        Some((what, n)) => n.parse().map_or((text, default), |n| (what.trim_end(), n)),
        None => (text, default),
    }
}

/// `<who> [red green blue]`: the last three words, if they are a colour's.
fn who_and_colour(a: &str) -> (String, Value) {
    let words: Vec<&str> = a.split_whitespace().collect();
    let (who, colour) = match words.len() {
        4.. => words.split_at(words.len() - 3),
        _ => (&words[..], &[][..]),
    };
    let parts = colour.iter().map(|w| w.parse::<u8>().ok());
    let (who, colour) = match parts.collect::<Option<Vec<u8>>>() {
        Some(colour) => (who.join(" "), colour),
        None => (words.join(" "), Vec::new()),
    };
    let colour = colour.iter().map(|&c| Value::from(i64::from(c))).collect();
    (who, Value::Array(colour))
}

use fio_sim::combat::Comer;

impl App {
    /// An edit of one object, applied now; `each`'s are kept for one step.
    pub(crate) fn edit_object(&mut self, c: Command) {
        match self.each.as_mut() {
            Some(each) => each.edits.push(c),
            None => {
                self.edit_now(c);
            }
        }
    }

    /// `give <who> <what> [amount]`.
    pub(crate) fn cmd_give(&mut self, a: &str) {
        if !self.require_play("give") {
            return;
        }
        let (who, rest) = a.split_once(char::is_whitespace).unwrap_or((a, ""));
        let rest = rest.trim();
        if rest.is_empty() {
            return self.log("Error", "Usage: give <monster or !player> <health, sml_health, ammo, armour, key <name> or an item> [amount]");
        }
        let by_amount =
            |what: &str| matches!(what, "health" | "sml_health" | "ammo" | "rockets" | "armour" | "armor");
        let (word, n) = amount_of(rest, 1);
        let lower = word.to_lowercase();
        let stock = by_amount(&lower);
        let (what, n) = if stock {
            let usual = if lower == "sml_health" { 5 } else { 25 };
            (lower.as_str(), amount_of(rest, usual).1)
        } else {
            (word, n)
        };
        if n <= 0 {
            return self.log(
                "Error",
                format!("give: {n} is not an amount above 0 ('hurt' takes health)"),
            );
        }
        if let Some(id) = player_word(who) {
            let Some(s) = self.session.as_mut() else {
                return;
            };
            // (One of an item or a key is all a player can have.)
            return match s.give_player(&mut self.ed.world, id, what, n) {
                Ok(()) if stock => self.log("Info", format!("Gave {who} {what} {n}")),
                Ok(()) => self.log("Info", format!("Gave {who} {what}")),
                Err(why) => self.log("Error", format!("give: {why}")),
            };
        }
        let Some((name, h)) = self.monster(who, "") else {
            return;
        };
        let o = ObjectRef::Thing(h);
        let Some(rec) = self.record_of(o) else { return };
        let on = |k: &str| rec.get(k).is_some_and(Value::truthy);
        let why = if on("dead") {
            Some("is dead")
        } else if what == "ammo" && !on("limited_ammo") {
            Some("never runs out: its Limited ammo is off")
        } else if what == "sml_health" {
            Some("takes Sml health only where it lies: give it health")
        } else if !matches!(what, "health" | "ammo") && !fio_ai::inventory::on(rec) {
            Some("carries nothing: its Inventory is off")
        } else {
            None
        };
        if let Some(why) = why {
            return self.log("Error", format!("give: '{name}' {why}"));
        }
        let (input, param) = match what {
            "health" => ("GiveHealth", n.to_string()),
            "ammo" => ("GiveAmmo", n.to_string()),
            _ => (
                "GiveItem",
                format!("{} {n}", what.strip_prefix("key ").unwrap_or(what).trim()),
            ),
        };
        let id = self.uuid_of(o);
        self.input_to(&id, input, &param);
        self.log("Info", format!("Gave '{name}' {what} {n}"));
    }

    /// What a `hurt` strikes with, by the words after its amount: `[by
    /// <whom>] [with <kind>]`. By nobody it is a `command`'s, from nowhere;
    /// none when it says something else, or whom is nobody there.
    fn blow_of(&mut self, words: &[&str]) -> Option<Blow> {
        let with = words
            .iter()
            .rposition(|w| *w == "with")
            .unwrap_or(words.len());
        let kind = match words.get(with..).unwrap_or(&[]) {
            [] => Some("command"),
            [_, kind] => KINDS.into_iter().find(|k| k == kind),
            _ => None,
        };
        let Some(kind) = kind else {
            self.log("Error", format!("hurt: with one of {}", KINDS.join(", ")));
            return None;
        };
        let whom = match &words[..with] {
            [] => return Some(Blow::new(kind, By::Nobody)),
            ["by", whom @ ..] if !whom.is_empty() => whom.join(" "),
            _ => {
                self.log("Error", HURT_USAGE);
                return None;
            }
        };
        let (w, s) = (&self.ed.world, self.session.as_ref()?);
        let found = match player_word(&whom) {
            Some(id) => s
                .players
                .named(id)
                .map(|p| (By::Player(p.id), Some(p.pos()))),
            None => find_object(w, &whom).map(|o| (By::Object(o), s.position_now(w, o))),
        };
        let Some((by, from)) = found else {
            self.log("Error", format!("hurt: there is no '{whom}' to do it"));
            return None;
        };
        Some(Blow {
            from,
            ..Blow::new(kind, by)
        })
    }

    /// `hurt <who> <amount> [by <whom>] [with <kind>]`; below 0 heals.
    pub(crate) fn cmd_hurt(&mut self, a: &str) {
        if !self.require_play("hurt") {
            return;
        }
        let words: Vec<&str> = a.split_whitespace().collect();
        let [who, n, ref how @ ..] = words[..] else {
            return self.log("Error", HURT_USAGE);
        };
        let n = match n.parse::<f64>() {
            Ok(n) if n.is_finite() && n.abs() >= 1.0 => n.clamp(-1e9, 1e9) as i64,
            _ => {
                return self.log(
                    "Error",
                    format!("hurt: '{n}' is not an amount of 1 or more"),
                )
            }
        };
        let Some(blow) = self.blow_of(how) else {
            return;
        };
        if n < 0 {
            return self.cmd_give(&format!("{who} health {}", -n));
        }
        if let Some(id) = player_word(who) {
            let done = self
                .session
                .as_mut()
                .is_some_and(|s| s.hurt_player(id, n, blow));
            return match done {
                true => self.log("Info", format!("Hurt {who} by {n}")),
                false => self.log("Error", format!("hurt: '{who}' is nobody alive")),
            };
        }
        let Some(o) = find_object(&self.ed.world, who) else {
            return self.log("Error", format!("Entity '{who}' not found"));
        };
        if let ObjectRef::Thing(h) = o {
            if fio_sim::explosions::thing_is_explosive(&self.ed.world, h) {
                if how.is_empty() {
                    let id = self.uuid_of(o);
                    self.input_to(&id, "Damage", &n.to_string());
                } else if let Some(s) = self.session.as_mut() {
                    s.hurt_prop(&mut self.ed.world, h, n, blow);
                }
                return self.log("Info", format!("Hurt '{who}' by {n}"));
            }
        }
        let Some((name, h)) = self.monster(who, "") else {
            return;
        };
        if self
            .record_of(o)
            .is_some_and(|r| r.get("dead").is_some_and(Value::truthy))
        {
            return self.log("Error", format!("hurt: '{name}' is dead"));
        }
        if let Some(s) = self.session.as_mut() {
            s.hurt_monster(&mut self.ed.world, h, n, blow);
        }
        self.log("Info", format!("Hurt '{name}' by {n}"));
    }

    /// `angle [who] <degrees>` turns the player, or an entity, that far to
    /// the right; `angle [who] <entity>` until it faces that one.
    pub(crate) fn cmd_angle(&mut self, a: &str) {
        use fio_sim::session::Turn;
        if !self.require_play("angle") {
            return;
        }
        let (who, to) = a
            .trim()
            .rsplit_once(char::is_whitespace)
            .unwrap_or((PLAYER_TOKEN, a.trim()));
        let who = who.trim_end();
        if to.is_empty() {
            return self.log(
                "Error",
                "Usage: angle [who] <degrees, or an entity to face>   (example: angle 180)",
            );
        }
        let turn = match to.parse::<f64>() {
            Ok(d) if d.is_finite() => Turn::Right(d),
            _ => match self.place(to) {
                Some(at) => Turn::Toward(at),
                None => return,
            },
        };
        let object = find_object(&self.ed.world, who);
        let Some(s) = self.session.as_mut() else {
            return;
        };
        let done = match (player_word(who), object) {
            (Some(id), _) => s.turn_player(id, turn),
            (_, None) => return self.log("Error", format!("Entity '{who}' not found")),
            (_, Some(ObjectRef::Thing(h))) => s.turn_thing(&mut self.ed.world, h, turn),
            (_, Some(ObjectRef::Brush(_))) => false,
        };
        match (done, turn) {
            (true, Turn::Right(_)) => self.log("Info", format!("Turned {who} by {to} degrees")),
            (true, Turn::Toward(_)) => self.log("Info", format!("{who} faces {to}")),
            (false, _) => self.log("Error", format!("angle: '{who}' does not face any way")),
        }
    }

    /// `take <who> <what> [amount, or all]`: `give`'s other way about.
    pub(crate) fn cmd_take(&mut self, a: &str) {
        if !self.require_play("take") {
            return;
        }
        let (who, rest) = a.split_once(char::is_whitespace).unwrap_or((a, ""));
        let rest = rest.trim();
        if rest.is_empty() {
            return self.log("Error", "Usage: take <monster or !player> <ammo, armour, key <name>, an item or all> [amount, or all]");
        }
        // `None`: all there is.
        let (word, n) = match rest.rsplit_once(char::is_whitespace) {
            Some((what, "all")) => (what.trim_end(), None),
            _ => {
                let (what, n) = amount_of(rest, 0);
                (what, Some(if what == rest { 1 } else { n }))
            }
        };
        let lower = word.to_lowercase();
        if lower == "health" {
            return self.log("Error", "take: 'hurt' takes health");
        }
        let stock = matches!(&*lower, "ammo" | "rockets" | "armour" | "armor" | "all");
        let what = if stock { &*lower } else { word };
        let n = if stock && word == rest { Some(25) } else { n };
        if n.is_some_and(|n| n <= 0) {
            return self.log("Error", "take: the amount is to be above 0");
        }
        let said = match n {
            _ if what == "all" => "all it carried".to_string(),
            Some(n) => format!("{what} {n}"),
            None => format!("all its {what}"),
        };
        if let Some(id) = player_word(who) {
            let Some(s) = self.session.as_mut() else {
                return;
            };
            return match s.take_from_player(id, what, n) {
                Ok(()) => self.log("Info", format!("Took {said} from {who}")),
                Err(why) => self.log("Error", format!("take: {why}")),
            };
        }
        let Some((name, h)) = self.monster(who, "") else {
            return;
        };
        let o = ObjectRef::Thing(h);
        let Some(rec) = self.record_of(o) else { return };
        let item = what.strip_prefix("key ").unwrap_or(what).trim();
        let carries = fio_ai::inventory::on(rec);
        let shots = fio_ai::supplies::limited(rec).then(|| fio_ai::supplies::ammo(rec));
        // Its shots are its own, with or without an inventory.
        let mut takes: Vec<(String, i64)> = Vec::new();
        let mut missing = false;
        if item == "all" {
            takes.extend(shots.filter(|n| *n > 0).map(|n| ("ammo".to_string(), n)));
            takes.extend(fio_ai::inventory::contents(rec));
        } else {
            let has = match shots {
                Some(n) if item == "ammo" => n,
                _ if carries => fio_ai::inventory::count(rec, item),
                _ => {
                    return self.log(
                        "Error",
                        format!("take: '{name}' carries nothing: its Inventory is off"),
                    )
                }
            };
            let n = n.unwrap_or(has.max(1));
            missing = has < n;
            takes.push((item.to_string(), n));
        }
        let id = self.uuid_of(o);
        for (item, n) in &takes {
            if carries {
                // (One with too few fires its OnItemMissing.)
                self.input_to(&id, "TakeItem", &format!("{item} {n}"));
            } else if !missing {
                self.write_prop(o, "ammo", Value::Int(shots.unwrap_or(0) - n));
            }
        }
        match missing {
            true => self.log(
                "Error",
                format!(
                    "take: '{name}' does not have {}",
                    said.trim_start_matches("all its ")
                ),
            ),
            false => self.log("Info", format!("Took {said} from '{name}'")),
        }
    }

    /// `push <who> <up, down, forward, back, left, right or a place> <speed>`.
    pub(crate) fn cmd_push(&mut self, a: &str) {
        use fio_sim::session::Way;
        use std::f64::consts::{FRAC_PI_2, PI};
        if !self.require_play("push") {
            return;
        }
        let parts = a
            .trim()
            .split_once(char::is_whitespace)
            .and_then(|(who, rest)| {
                let (way, speed) = rest.trim().rsplit_once(char::is_whitespace)?;
                Some((
                    who,
                    way.trim(),
                    speed.parse::<f64>().ok().filter(|v| v.is_finite())?,
                ))
            });
        let Some((who, to, speed)) = parts else {
            return self.log("Error", "Usage: push <monster, !player or Prop> <up, down, forward, back, left, right or a place> <speed>   (example: push !player up 600)");
        };
        let speed = speed.clamp(-PUSH_MOST, PUSH_MOST);
        let way = match &*to.to_lowercase() {
            "up" => Way::Up(1.0),
            "down" => Way::Up(-1.0),
            "forward" => Way::Facing(0.0),
            "back" => Way::Facing(PI),
            "left" => Way::Facing(FRAC_PI_2),
            "right" => Way::Facing(-FRAC_PI_2),
            _ => match self.place(to) {
                Some(at) => Way::Toward(at),
                None => return,
            },
        };
        let object = find_object(&self.ed.world, who);
        let Some(s) = self.session.as_mut() else {
            return;
        };
        let done = match (player_word(who), object) {
            (Some(id), _) => s.push_player(id, way, speed),
            (_, None) => return self.log("Error", format!("Entity '{who}' not found")),
            (_, Some(ObjectRef::Thing(h))) => s.push_thing(&mut self.ed.world, h, way, speed),
            (_, Some(ObjectRef::Brush(_))) => Err("is a brush"),
        };
        match done {
            Ok(()) => self.log("Info", format!("Pushed {who} {to} at {speed}")),
            Err(why) => self.log("Error", format!("push: '{who}' {why}")),
        }
    }

    /// `respawn !player !spectator`: at a LogicCamera ticked **Show to
    /// spectators**, looking as it does; in a map without one they stay.
    fn respawn_to_watch(&mut self, who: &str) {
        let Some(id) = player_word(who) else {
            return self.log(
                "Error",
                format!("respawn: {SPECTATOR} is a place for players"),
            );
        };
        if !self.require_play("respawn") {
            return;
        }
        let w = &self.ed.world;
        let Some(s) = self.session.as_mut() else {
            return;
        };
        let Some(camera) = s.camera_for_spectators(w) else {
            return self.log("Info", "respawn: no camera of this map is for spectators");
        };
        let at = w
            .things
            .row(camera)
            .map(|r| (w.things.pos[r].to_array(), Some(camera)));
        match s.respawn_player(w, id, at) {
            true => self.log("Info", format!("{who} watches")),
            false => self.log("Error", format!("There is no player '{who}'")),
        }
    }

    /// `respawn <who> [place]`.
    pub(crate) fn cmd_respawn(&mut self, a: &str) {
        let (who, to) = a
            .trim()
            .split_once(char::is_whitespace)
            .unwrap_or((a.trim(), ""));
        let to = to.trim();
        if who.is_empty() {
            return self.log("Error", "Usage: respawn <monster, !player or Prop> [place]   (example: respawn !player Temple)");
        }
        if to.eq_ignore_ascii_case(SPECTATOR) {
            return self.respawn_to_watch(who);
        }
        let at = match to {
            "" => None,
            _ => match self.place(to) {
                Some(at) => Some(at),
                None => return,
            },
        };
        if let Some(id) = player_word(who) {
            if !self.require_play("respawn") {
                return;
            }
            let start = match find_object(&self.ed.world, to) {
                Some(ObjectRef::Thing(h)) => Some(h),
                _ => None,
            };
            let done = self
                .session
                .as_mut()
                .is_some_and(|s| s.respawn_player(&self.ed.world, id, at.map(|p| (p, start))));
            return match done {
                true => self.log("Info", format!("Respawned {who}")),
                false => self.log("Error", format!("There is no player '{who}'")),
            };
        }
        let w = &self.ed.world;
        let h = match find_object(w, who) {
            None => return self.log("Error", format!("Entity '{who}' not found")),
            Some(ObjectRef::Thing(h))
                if w.things.row(h).is_some_and(|r| {
                    matches!(
                        &*w.things.kind[r],
                        "monster" | "prop" | fio_sim::pickups::PROP_PHYSICS_KIND
                    )
                }) =>
            {
                h
            }
            Some(_) => {
                return self.log(
                    "Error",
                    format!("respawn: '{who}' is neither a Monster nor a Prop"),
                )
            }
        };
        let o = ObjectRef::Thing(h);
        let monster = self
            .record_of(o)
            .is_some_and(|r| r.get("type").and_then(Value::as_str) == Some("monster"));
        if !self.playing() {
            // In the editor: alive again, where it is.
            return match monster {
                true => {
                    self.revive(h);
                    self.log("Info", format!("Respawned '{who}'"));
                }
                false => self.log(
                    "Error",
                    format!("respawn: '{who}' is a Prop, which has gone nowhere outside Play"),
                ),
            };
        }
        let id = self.uuid_of(o);
        self.input_to(&id, "Respawn", "");
        if monster {
            self.write_prop(o, "hidden", Value::Bool(false));
            // (One that was dead to begin with began with none.)
            if self
                .record_of(o)
                .and_then(|r| r.get("health")?.as_f64())
                .is_some_and(|n| n <= 0.0)
            {
                self.write_prop(o, "health", Value::Int(100));
            }
        }
        if let Some(s) = self.session.as_mut() {
            s.respawn_thing_at(&mut self.ed.world, h, at);
        }
        self.log("Info", format!("Respawned '{who}'"));
    }

    /// `clone <name> [place]`.
    pub(crate) fn cmd_clone(&mut self, a: &str) {
        let (who, to) = a
            .trim()
            .split_once(char::is_whitespace)
            .unwrap_or((a.trim(), ""));
        let to = to.trim();
        if who.is_empty() {
            return self.log(
                "Error",
                "Usage: clone <entity> [place]   (example: clone Goblin !player)",
            );
        }
        let Some(o) = find_object(&self.ed.world, who) else {
            return self.log("Error", format!("Entity '{who}' not found"));
        };
        // (Beside it, as `pick`'s `clone` puts one.)
        let at = if to.is_empty() {
            self.place(who)
                .map(|[x, y, z]| [x + crate::console_tools::PICK_CLONE_OFFSET, y, z])
        } else {
            self.place(to)
        };
        let Some(at) = at else { return };
        let Some(s) = self.session.as_mut() else {
            // In the editor: what Clone makes, for good, and one undo step.
            return match self.ed.clone_object(o, at) {
                Some(copy) => {
                    let name = self
                        .record_of(copy)
                        .and_then(|r| r.get("name")?.as_str())
                        .unwrap_or("")
                        .to_string();
                    let id = self.uuid_of(copy);
                    self.log("Info", format!("Cloned '{who}' as '{name}' (UUID {id})"));
                }
                None => self.log(
                    "Error",
                    format!("clone: this map may have only one '{who}'"),
                ),
            };
        };
        let ObjectRef::Thing(h) = o else {
            return self.log(
                "Error",
                format!("clone: '{who}' is a brush, which is cloned in the editor only"),
            );
        };
        match s.clone_as_began(&mut self.ed.world, h, at) {
            Some((copy, id)) => self.log("Info", format!("Cloned '{who}' as '{copy}' (UUID {id})")),
            None if !s.gameplay.state.room_for_another() => {
                self.log("Error", format!("clone: {}", fio_sim::io_host::NO_ROOM))
            }
            None => self.log("Error", format!("clone: '{who}' is gone")),
        }
    }

    /// `speed <world, sky or who> <times>`: 1 is as usual.
    pub(crate) fn cmd_speed(&mut self, a: &str) {
        use fio_ai::props::{MOST_SPEED, SPEED_SCALE};
        use fio_sim::savegame::SLOWEST_WORLD;
        if !self.require_play("speed") {
            return;
        }
        let parts = a.trim().rsplit_once(char::is_whitespace);
        let Some((who, n)) = parts.and_then(|(who, n)| {
            Some((
                who.trim_end(),
                n.parse::<f64>()
                    .ok()
                    .filter(|n| *n >= 0.0 && n.is_finite())?,
            ))
        }) else {
            return self.log("Error", "Usage: speed <world, sky, !player or monster> <times>   (example: speed !player 1.5; 1 is as usual)");
        };
        let times = n.min(MOST_SPEED);
        match (who, player_word(who)) {
            ("sky", _) => {
                let Some(s) = self.session.as_mut().filter(|s| s.sky_cycle.active()) else {
                    return self.log("Error", "speed: this map has no sky cycle");
                };
                let n = n.min(10000.0);
                s.sky_cycle_mut().0.speed = n;
                return self.log("Info", format!("Speed of sky: {n}"));
            }
            ("world", _) => {
                let times = times.max(SLOWEST_WORLD);
                if let Some(s) = self.session.as_mut() {
                    s.world_speed = times;
                }
                return self.log("Info", format!("Speed of world: {times}"));
            }
            (_, Some(id)) => {
                if !self
                    .session
                    .as_mut()
                    .is_some_and(|s| s.set_player_speed(id, times))
                {
                    return self.log("Error", format!("There is no player '{who}'"));
                }
            }
            _ => {
                let Some((_, h)) = self.monster(who, "") else {
                    return;
                };
                self.write_prop(ObjectRef::Thing(h), SPEED_SCALE, Value::Float(times));
            }
        }
        self.log("Info", format!("Speed of {who}: {times}"));
    }

    /// `firing <who> <times>`: how fast they shoot, 1 as usual.
    pub(crate) fn cmd_firing(&mut self, a: &str) {
        use fio_ai::props::{FIRE_SCALE, LEAST_FIRE, MOST_SPEED};
        let parts = a.trim().rsplit_once(char::is_whitespace);
        let Some((who, times)) = parts.and_then(|(who, n)| {
            Some((
                who.trim_end(),
                n.parse::<f64>()
                    .ok()
                    .filter(|n| *n >= 0.0 && n.is_finite())?,
            ))
        }) else {
            return self.log("Error", "Usage: firing <!player or monster> <times>   (example: firing !player 2; 1 is as usual)");
        };
        let times = times.clamp(LEAST_FIRE, MOST_SPEED);
        if self.give_each("firing", who, FIRE_SCALE, Value::Float(times), |p| {
            p.arms.fires = times
        }) {
            self.log(
                "Info",
                format!("{who} shoots {times} times as fast as usual"),
            );
        }
    }

    /// `always_run [on|off]`: Shift is for walking.
    /// `damage_numbers [on|off]`, `alert_marks [on|off]`: what is seen over
    /// heads in Play.
    pub(crate) fn cmd_marks(&mut self, cmd: &str, a: &str) {
        if !self.require_play(cmd) {
            return;
        }
        let Some(s) = self.session.as_mut() else {
            return;
        };
        let hurt = cmd == "damage_numbers";
        let is = if hurt { s.hurt_numbers.on } else { !s.no_alert_marks };
        let on = match a.trim() {
            "on" => true,
            "off" => false,
            "" => !is,
            _ => {
                return self.log("Error", format!("Usage: {cmd} [on|off]   (example: {cmd} on)"))
            }
        };
        if hurt {
            s.show_hurt(&self.ed.world, on);
        } else {
            s.no_alert_marks = !on;
        }
        self.log("Info", format!("{cmd}: {}", if on { "on" } else { "off" }));
    }

    pub(crate) fn cmd_always_run(&mut self, a: &str) {
        if !self.require_play("always_run") {
            return;
        }
        let Some(s) = self.session.as_mut() else {
            return;
        };
        s.always_run = match a.trim() {
            "on" => true,
            "off" => false,
            "" => !s.always_run,
            _ => {
                return self.log(
                    "Error",
                    "Usage: always_run [on|off]   (example: always_run on)",
                )
            }
        };
        let what = if s.always_run {
            "run; Shift walks"
        } else {
            "walk; Shift runs"
        };
        self.log("Info", format!("Players {what}"));
    }

    /// `trail <who> [on|off]`: a flyer's trail behind them.
    pub(crate) fn cmd_trail(&mut self, a: &str) {
        let (who, on) = match a.trim().rsplit_once(char::is_whitespace) {
            Some((who, "on")) => (who.trim_end(), true),
            Some((who, "off")) => (who.trim_end(), false),
            _ => (a.trim(), true),
        };
        if who.is_empty() {
            return self.log(
                "Error",
                "Usage: trail <!player or monster> [on|off]   (example: trail !player on)",
            );
        }
        if self.give_each("trail", who, fio_ai::props::TRAIL, Value::Bool(on), |p| {
            p.trail = on
        }) {
            self.log(
                "Info",
                format!(
                    "{who} {} a trail",
                    if on { "leaves" } else { "no longer leaves" }
                ),
            );
        }
    }

    /// `above <who> [picture] [| picture]`: shown over their heads and, after
    /// the bar, on their bodies; none takes it away.
    pub(crate) fn cmd_above(&mut self, a: &str) {
        let a = a.trim();
        let begins = [a.find("assets/"), a.find('|')];
        let (who, picture) = match begins.into_iter().flatten().min() {
            Some(at) => (a[..at].trim_end(), a[at..].trim()),
            None => (a, ""),
        };
        if who.is_empty() {
            return self.log("Error", "Usage: above <!player or monster> [picture]   (example: above !player assets/sprites/health.png; after a |: on the body; without a picture: nothing)");
        }
        let value = Value::Str(picture.into());
        if self.give_each("above", who, fio_ai::props::ABOVE, value, |p| {
            p.above = picture.into()
        }) {
            self.log(
                "Info",
                format!(
                    "Above {who}: {}",
                    if picture.is_empty() {
                        "nothing"
                    } else {
                        picture
                    }
                ),
            );
        }
    }

    /// `glow <who> [red green blue]`: they give off light in that colour.
    pub(crate) fn cmd_glow(&mut self, a: &str) {
        let (who, value) = who_and_colour(a);
        if who.is_empty() {
            return self.log("Error", "Usage: glow <!player or monster> [red green blue]   (example: glow !player 255 31 26; without a colour: no more)");
        }
        let lit = fio_sim::entity_table::glow_of(&value);
        let said = match lit {
            Some(_) => format!("{who} glows"),
            None => format!("{who} does not glow"),
        };
        if self.give_each("glow", &who, fio_ai::props::GLOW, value, |p| p.glow = lit) {
            self.log("Info", said);
        }
    }

    /// `arrive <who> [red green blue]`: light, fire and rings round them, as
    /// round who has just come (`arrival.rs`).
    pub(crate) fn cmd_arrive(&mut self, a: &str) {
        let (who, value) = who_and_colour(a);
        if who.is_empty() {
            return self.log("Error", "Usage: arrive <who or place> [red green blue]   (example: arrive !player 255 125 8; without a colour: white)");
        }
        if !self.require_play("arrive") {
            return;
        }
        let Some(at) = self.place(&who) else { return };
        let part = |n: usize| value.as_array().and_then(|c| c.get(n)?.as_i64());
        let tint = [0, 1, 2].map(|n| part(n).unwrap_or(255) as u8);
        let come = match player_word(&who) {
            Some(id) => self.session.as_ref().and_then(|s| {
                let p = s.players.named(id)?;
                Some(Comer::Player(p.id))
            }),
            None => match find_object(&self.ed.world, &who) {
                Some(ObjectRef::Thing(h)) => Some(Comer::Thing(h)),
                _ => None,
            },
        };
        if let Some(s) = self.session.as_mut() {
            s.arrive(&self.ed.world, come.unwrap_or(Comer::Place), at, tint);
        }
        self.log("Info", format!("{who} arrives"));
    }

    /// `overlay <who> [red green blue]`: it writhes round the edges of their
    /// screen in that colour (`overlay.rs`).
    pub(crate) fn cmd_overlay(&mut self, a: &str) {
        let (who, value) = who_and_colour(a);
        if who.is_empty() {
            return self.log("Error", "Usage: overlay <!player or monster> [red green blue]   (example: overlay !player 255 72 20; without a colour: no more)");
        }
        let lit = fio_sim::entity_table::glow_of(&value);
        let said = match lit {
            Some(_) => format!("{who} has an overlay on the screen"),
            None => format!("{who} has no overlay on the screen"),
        };
        if self.give_each("overlay", &who, fio_ai::props::OVERLAY, value, |p| p.overlay = lit) {
            self.log("Info", said);
        }
    }

    /// A player's by `to`, a monster's as its property `key`. False: nobody.
    fn give_each(
        &mut self,
        cmd: &str,
        who: &str,
        key: &str,
        value: Value,
        to: impl FnOnce(&mut fio_sim::players::PlayerSlot),
    ) -> bool {
        if !self.require_play(cmd) {
            return false;
        }
        if let Some(id) = player_word(who) {
            let player = self.session.as_mut().and_then(|s| s.player_named(id));
            if let Some(p) = player {
                to(p);
                return true;
            }
            self.log("Error", format!("There is no player '{who}'"));
            return false;
        }
        let Some((_, h)) = self.monster(who, "") else {
            return false;
        };
        self.write_prop(ObjectRef::Thing(h), key, value);
        true
    }

    /// `voice <who> [sound]`: a sound that goes along with them.
    pub(crate) fn cmd_voice(&mut self, a: &str) {
        use fio_sim::hurt_numbers::Whose;
        if !self.require_play("voice") {
            return;
        }
        // (The file is the last word, if that is one of a sound.)
        let path = fio_format::audio_paths::speaker_sound_path;
        let (who, file) = match a.trim().rsplit_once(char::is_whitespace) {
            Some((who, file)) if path(file).is_some() => (who.trim_end(), path(file)),
            _ => (a.trim(), None),
        };
        if who.is_empty() {
            return self.log("Error", "Usage: voice <!player or monster> [sound]   (example: voice !player engine-room.wav; without a sound: it ends)");
        }
        let whose = match player_word(who) {
            Some(id) => {
                let s = self.session.as_ref();
                let is = |(n, p): (usize, &fio_sim::players::PlayerSlot)| match id {
                    0 => n == 0,
                    id => p.id == id,
                };
                let place = s.and_then(|s| s.players.iter().enumerate().position(is));
                match place {
                    Some(place) => Whose::Player(place),
                    None => return self.log("Error", format!("There is no player '{who}'")),
                }
            }
            None => match self.monster(who, "") {
                Some((_, h)) => Whose::Monster(h),
                None => return,
            },
        };
        let said = match &file {
            Some(file) => format!("Voice of {who}: {file}"),
            None => format!("Voice of {who}: none"),
        };
        if let Some(s) = self.session.as_mut() {
            s.set_voice(whose, file);
        }
        self.log("Info", said);
    }

    /// `gib <who> [by <whom>]`: a dead body is blown to pieces.
    pub(crate) fn cmd_gib(&mut self, a: &str) {
        if !self.require_play("gib") {
            return;
        }
        let (who, by) = match a.trim().rsplit_once(" by ") {
            Some((who, by)) => (who.trim_end(), by.trim()),
            None => (a.trim(), ""),
        };
        if who.is_empty() {
            return self.log(
                "Error",
                "Usage: gib <!player or monster> [by <whom>]   (example: gib Goblin by !player)",
            );
        }
        let done = match player_word(who) {
            Some(id) => {
                let s = self.session.as_mut();
                s.is_some_and(|s| s.gib_player(&mut self.ed.world, id))
            }
            None => {
                let Some((_, h)) = self.monster(who, "") else {
                    return;
                };
                let s = self.session.as_mut();
                s.is_some_and(|s| s.gib_monster(&mut self.ed.world, h))
            }
        };
        if !done {
            return self.log("Error", format!("gib: '{who}' is not dead"));
        }
        if let (Some(_), Some(s)) = (player_word(by), self.session.as_mut()) {
            s.shake_killer();
        }
        self.log("Info", format!("{who} is in pieces"));
    }

    /// `sound <file> [place]`: a Speaker's sound, once, with no Speaker.
    pub(crate) fn cmd_sound(&mut self, a: &str) {
        if !self.require_play("sound") {
            return;
        }
        // `{options.announcer}` in its name: what each player has chosen.
        let mut a = a.to_string();
        let own = a.contains("{options.");
        if own {
            self.tell_options();
            let options = self.session.as_ref().and_then(|s| s.players.iter().next());
            for (key, value) in options.into_iter().flat_map(|p| p.gui.options.iter()) {
                a = a.replace(&format!("{{options.{key}}}"), &value.to_lowercase());
            }
        }
        let (file, to) = fio_format::package::sound_and_place(&a);
        if file.is_empty() {
            return self.log(
                "Error",
                "Usage: sound <file> [place]   (example: sound hit.mp3 !player)",
            );
        }
        let Some(path) = fio_format::audio_paths::speaker_sound_path(file) else {
            return self.log(
                "Error",
                format!("sound: '{file}' is not a sound in assets/sounds or assets/music"),
            );
        };
        // (Not every voice has every word.)
        if own && !self.audio.view.library.has(&path) {
            return self.log("Info", format!("There is no {file}"));
        }
        let at = match to {
            "" => None,
            _ => match self.place(to) {
                Some(at) => Some(at),
                None => return,
            },
        };
        if let Some(s) = self.session.as_mut() {
            s.play_sound(path, at);
        }
        self.log("Info", format!("Played {file}"));
    }

    /// `music [file] [times]`: what plays over and over until it is another.
    pub(crate) fn cmd_music(&mut self, a: &str) {
        if !self.require_play("music") {
            return;
        }
        let (file, times) = fio_format::package::sound_and_place(a);
        let loud = match times {
            "" => Some(1.0),
            n => n.parse::<f64>().ok().filter(|n| (0.0..=1.0).contains(n)),
        };
        let path = fio_format::audio_paths::music_path(file);
        let (music, said) = match (file, path, loud) {
            ("", ..) => (None, "Music: none".to_string()),
            (_, Some(path), Some(loud)) => (Some((path, loud)), format!("Music: {file}")),
            _ => {
                return self.log(
                    "Error",
                    "Usage: music [file] [0 to 1]   (example: music \"Track 01.ogg\" 0.4; without a file: it ends)",
                )
            }
        };
        if let Some(s) = self.session.as_mut() {
            s.music = music;
        }
        self.log("Info", said);
    }

    /// `pause [on|off]`: the pause menu.
    pub(crate) fn cmd_pause(&mut self, a: &str) {
        if !self.require_play("pause") {
            return;
        }
        let on = match a.trim() {
            "" => self.pause.is_none(),
            word => match fio_app::console::switch(word) {
                Some(on) => on,
                None => return self.log("Error", "Usage: pause [on|off]"),
            },
        };
        match on {
            true => self.open_pause(),
            false => self.close_pause(),
        }
        self.log("Info", if on { "Paused" } else { "Playing on" });
    }

    /// Whom `each`'s first word means: every object with that tag colour or
    /// of that type, or every player.
    fn each_of(&self, kind: &str) -> Vec<String> {
        if kind.eq_ignore_ascii_case("player") {
            let players = self
                .session
                .iter()
                .flat_map(|s| s.players.iter().enumerate());
            return players
                .map(|(n, p)| {
                    if n == 0 {
                        PLAYER_TOKEN.into()
                    } else {
                        format!("{PLAYER_TOKEN}{}", p.id)
                    }
                })
                .collect();
        }
        let w = &self.ed.world;
        let tag = kind.to_lowercase();
        let objects = if tag_colour(&tag).is_some() {
            let brushes = (0..w.brushes.len()).map(|r| ObjectRef::Brush(w.brushes.handle(r)));
            let things = (0..w.things.len()).map(|r| ObjectRef::Thing(w.things.handle(r)));
            brushes
                .chain(things)
                .filter(|&o| tag_name(w, o) == Some(&*tag))
                .collect()
        } else {
            self.entities_of_type(kind)
        };
        objects
            .into_iter()
            .map(|o| self.uuid_of(o))
            .filter(|id| !id.is_empty())
            .collect()
    }

    /// `each <type or tag colour> <command>`: the command, with each one's
    /// UUID put in as its first word.
    pub(crate) fn cmd_each(&mut self, a: &str, from_map: bool) {
        let Some((kind, line)) = a.split_once(char::is_whitespace) else {
            return self.log("Error", "Usage: each <type or tag colour> <command>   (example: each monster setprop team 2)");
        };
        let Some((cmd, args)) = parse(line) else {
            return;
        };
        if !EACH.contains(&cmd.as_str()) {
            return self.log(
                "Error",
                format!(
                    "each: '{cmd}' does not act on an entity. It runs: {}",
                    EACH.join(", ")
                ),
            );
        }
        let targets = self.each_of(kind);
        if targets.is_empty() {
            return self.log("Info", format!("each: there is no '{kind}'"));
        }
        let asked = matches!(cmd.as_str(), "get" | "getprop" | "ent" | "info");
        self.each = Some(Each {
            asked,
            ..Each::default()
        });
        // (The copies are made as they are asked for, in the one step.)
        let step = cmd == "clone" && !self.playing();
        if step {
            self.ed.begin(&format!("Each {kind}: {cmd}"));
        }
        let began = std::time::Instant::now();
        let mut done = targets.len();
        for (n, id) in targets.iter().enumerate() {
            // A map must not keep Fio from the user: a person may wait.
            if from_map && began.elapsed() > MAP_EACH_LASTS {
                done = n;
                break;
            }
            self.console_command(format!("{cmd} {id} {args}").trim_end(), from_map);
        }
        if step {
            self.ed.commit();
        }
        let Each { edits, faults, .. } = self.each.take().unwrap_or_default();
        if !edits.is_empty() {
            self.edit_now(Command::Together {
                label: format!("Each {kind}: {cmd}"),
                commands: edits,
            });
        }
        if done < targets.len() {
            self.log(
                "Warning",
                format!(
                    "each: {cmd} took too long and was stopped after {done} of {} '{kind}'",
                    targets.len()
                ),
            );
        } else if !asked {
            let failed = if faults > 0 {
                format!(", {faults} could not")
            } else {
                String::new()
            };
            self.log(
                "Info",
                format!("each: {cmd} on {} '{kind}'{failed}", targets.len()),
            );
        }
    }
}
