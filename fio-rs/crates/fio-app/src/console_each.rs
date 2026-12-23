//! The console's `give`, `hurt`, `angle` and `each` (Rust only).

use crate::App;
use fio_app::console::{find_object, parse};
use fio_app::hierarchy_menu::{tag_colour, tag_name};
use fio_editor::Command;
use fio_json::Value;
use fio_logic::{player_word, PLAYER_TOKEN};
use fio_world::ObjectRef;

/// The commands `each` runs: those whose first word is whom they act on.
const EACH: [&str; 25] = [
    "setprop", "set", "getprop", "get", "hide", "show", "tint", "fire", "ent_fire", "send", "trigger", "toggle",
    "connect", "disconnect", "monster_kill", "kill_monster", "monster_revive", "setpos", "teleport", "walkto", "give",
    "hurt", "angle", "ent", "info",
];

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
            return self.log("Error", "Usage: give <monster or !player> <health, ammo, armour, key <name> or an item> [amount]");
        }
        let by_amount = |what: &str| matches!(what, "health" | "ammo" | "armour" | "armor");
        let (word, n) = amount_of(rest, 1);
        let lower = word.to_lowercase();
        let stock = by_amount(&lower);
        let (what, n) = if stock { (lower.as_str(), amount_of(rest, 25).1) } else { (word, n) };
        if n <= 0 {
            return self.log("Error", format!("give: {n} is not an amount above 0 ('hurt' takes health)"));
        }
        if let Some(id) = player_word(who) {
            let Some(s) = self.session.as_mut() else { return };
            // (One of an item or a key is all a player can have.)
            return match s.give_player(&mut self.ed.world, id, what, n) {
                Ok(()) if stock => self.log("Info", format!("Gave {who} {what} {n}")),
                Ok(()) => self.log("Info", format!("Gave {who} {what}")),
                Err(why) => self.log("Error", format!("give: {why}")),
            };
        }
        let Some((name, h)) = self.monster(who, "") else { return };
        let o = ObjectRef::Thing(h);
        let Some(rec) = self.record_of(o) else { return };
        let on = |k: &str| rec.get(k).is_some_and(Value::truthy);
        let why = if on("dead") {
            Some("is dead")
        } else if what == "ammo" && !on("limited_ammo") {
            Some("never runs out: its Limited ammo is off")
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
            _ => ("GiveItem", format!("{} {n}", what.strip_prefix("key ").unwrap_or(what).trim())),
        };
        let id = self.uuid_of(o);
        self.input_to(&id, input, &param);
        self.log("Info", format!("Gave '{name}' {what} {n}"));
    }

    /// `hurt <who> <amount>`; below 0 heals.
    pub(crate) fn cmd_hurt(&mut self, a: &str) {
        if !self.require_play("hurt") {
            return;
        }
        let mut words = a.split_whitespace();
        let (Some(who), Some(n), None) = (words.next(), words.next(), words.next()) else {
            return self.log("Error", "Usage: hurt <monster, !player or explosive Prop> <amount>");
        };
        let n = match n.parse::<f64>() {
            Ok(n) if n.is_finite() && n.abs() >= 1.0 => n.clamp(-1e9, 1e9) as i64,
            _ => return self.log("Error", format!("hurt: '{n}' is not an amount of 1 or more")),
        };
        if n < 0 {
            return self.cmd_give(&format!("{who} health {}", -n));
        }
        if let Some(id) = player_word(who) {
            let done = self.session.as_mut().is_some_and(|s| s.hurt_player(id, n));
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
                let id = self.uuid_of(o);
                self.input_to(&id, "Damage", &n.to_string());
                return self.log("Info", format!("Hurt '{who}' by {n}"));
            }
        }
        let Some((name, h)) = self.monster(who, "") else { return };
        if self.record_of(o).is_some_and(|r| r.get("dead").is_some_and(Value::truthy)) {
            return self.log("Error", format!("hurt: '{name}' is dead"));
        }
        if let Some(s) = self.session.as_mut() {
            s.hurt_monster(&mut self.ed.world, h, n);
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
        let (who, to) = a.trim().rsplit_once(char::is_whitespace).unwrap_or((PLAYER_TOKEN, a.trim()));
        let who = who.trim_end();
        if to.is_empty() {
            return self.log("Error", "Usage: angle [who] <degrees, or an entity to face>   (example: angle 180)");
        }
        let turn = match to.parse::<f64>() {
            Ok(d) if d.is_finite() => Turn::Right(d),
            _ => match self.place(to) {
                Some(at) => Turn::Toward(at),
                None => return,
            },
        };
        let object = find_object(&self.ed.world, who);
        let Some(s) = self.session.as_mut() else { return };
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

    /// Whom `each`'s first word means: every object with that tag colour or
    /// of that type, or every player.
    fn each_of(&self, kind: &str) -> Vec<String> {
        if kind.eq_ignore_ascii_case("player") {
            let players = self.session.iter().flat_map(|s| s.players.iter().enumerate());
            return players.map(|(n, p)| if n == 0 { PLAYER_TOKEN.into() } else { format!("{PLAYER_TOKEN}{}", p.id) }).collect();
        }
        let w = &self.ed.world;
        let tag = kind.to_lowercase();
        let objects = if tag_colour(&tag).is_some() {
            let brushes = (0..w.brushes.len()).map(|r| ObjectRef::Brush(w.brushes.handle(r)));
            let things = (0..w.things.len()).map(|r| ObjectRef::Thing(w.things.handle(r)));
            brushes.chain(things).filter(|&o| tag_name(w, o) == Some(&*tag)).collect()
        } else {
            self.entities_of_type(kind)
        };
        objects.into_iter().map(|o| self.uuid_of(o)).filter(|id| !id.is_empty()).collect()
    }

    /// `each <type or tag colour> <command>`: the command, with each one's
    /// UUID put in as its first word.
    pub(crate) fn cmd_each(&mut self, a: &str, from_map: bool) {
        let Some((kind, line)) = a.split_once(char::is_whitespace) else {
            return self.log("Error", "Usage: each <type or tag colour> <command>   (example: each monster setprop team 2)");
        };
        let Some((cmd, args)) = parse(line) else { return };
        if !EACH.contains(&cmd.as_str()) {
            return self.log("Error", format!("each: '{cmd}' does not act on an entity. It runs: {}", EACH.join(", ")));
        }
        let targets = self.each_of(kind);
        if targets.is_empty() {
            return self.log("Info", format!("each: there is no '{kind}'"));
        }
        let asked = matches!(cmd.as_str(), "get" | "getprop" | "ent" | "info");
        self.each = Some(Each { asked, ..Each::default() });
        for id in &targets {
            self.console_command(format!("{cmd} {id} {args}").trim_end(), from_map);
        }
        let Each { edits, faults, .. } = self.each.take().unwrap_or_default();
        if !edits.is_empty() {
            self.edit_now(Command::Together { label: format!("Each {kind}: {cmd}"), commands: edits });
        }
        if !asked {
            let failed = if faults > 0 { format!(", {faults} could not") } else { String::new() };
            self.log("Info", format!("each: {cmd} on {} '{kind}'{failed}", targets.len()));
        }
    }
}
