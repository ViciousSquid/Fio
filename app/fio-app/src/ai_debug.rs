//! What Monster Debug (`editor/monster_debug.py`) and Bot Debug
//! (`editor/bot_debug.py`) show: every monster's AI state as text, sampled
//! a few times a second where the World is home, so nothing waits for it.
//!
//! The deathmatch plugin's bots are out of scope (PARITY), so Bot Debug's
//! rows are the Monster AI's.

use fio_ai::alert::{awareness_of, icon_of};
use fio_ai::constants::{
    monster_body_rise, monster_eye_rise, AWARENESS_NAMES, BODY_CAP_EXTRA_SECONDS,
    INVESTIGATE_MAX_SECONDS, MONSTER_SIGHT_RANGE,
};
use fio_ai::props::{hunts_player, py_float, py_int, truthy, truthy_or};
use fio_ai::state::{Kind, MonsterState, Phase};
use fio_geometry::py::py_str;
use fio_json::{Map, Value};
use fio_sim::session::PlaySession;
use fio_world::{Handle, World};

/// Monster Debug's tabs (`TABLES`): each a title and its columns.
pub const TABLES: [(&str, &[&str]); 3] = [
    (
        "Perception",
        &[
            "Monster",
            "Doing",
            "Awareness",
            "Icon (AI state)",
            "Target",
            "Distance",
            "Eye height",
            "Can hear",
            "Investigating",
            "Time left (s)",
        ],
    ),
    (
        "Combat",
        &[
            "Monster",
            "Health",
            "Damage",
            "Attacking",
            "Next shot (s)",
            "Eye height",
            "Hit sphere centre",
            "Hit sphere radius",
        ],
    ),
    (
        "Patrol",
        &[
            "Monster",
            "Patrols",
            "Mode",
            "Portal aware",
            "Heading to",
            "Waiting",
            "Wait left (s)",
            "Blocked updates",
            "Detour",
            "Finished",
            "Route",
        ],
    ),
];

/// Bot Debug's overview.
pub const OVERVIEW: [&str; 7] = [
    "Bot",
    "Controller",
    "Decision",
    "Target",
    "HP",
    "Route",
    "Weapon",
];

/// One monster as sampled.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub thing: Handle,
    pub name: String,
    pub decision: String,
    /// A row of each of [`TABLES`].
    pub cells: [Vec<String>; 3],
    /// Bot Debug's: the overview's row, the decision, and every detail.
    pub overview: Vec<String>,
    pub bot_decision: String,
    pub details: Vec<(&'static str, String)>,
    /// The decision, its target and its goal: a change is an event.
    pub event: [String; 3],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sample {
    pub playing: bool,
    pub paused: bool,
    pub projectiles: usize,
    pub rows: Vec<Row>,
}

const NONE: &str = "—";

fn yes(on: bool) -> String {
    if on { "yes" } else { "no" }.into()
}
fn place(p: [f64; 3]) -> String {
    format!("({:.0}, {:.0}, {:.0})", p[0], p[1], p[2])
}
fn or_none(v: Option<String>) -> String {
    v.filter(|s| !s.is_empty()).unwrap_or_else(|| NONE.into())
}
/// A tuple as `_format` writes it: the first twelve.
fn listed(v: &[String]) -> String {
    let more = if v.len() > 12 { " …" } else { "" };
    v[..v.len().min(12)].join(", ") + more
}
fn text(p: &Map, key: &str, default: &str) -> String {
    p.get(key).map_or_else(|| default.into(), py_str)
}

/// `_decision(props, state)`: what the monster is doing, in words
/// (`hidden`, `disabled`: whether it is, by its record or parked).
pub fn decision(
    p: &Map,
    (hidden, disabled): (bool, bool),
    st: Option<&MonsterState>,
) -> &'static str {
    let on = |k| truthy(p, k);
    if on("dead") {
        return "Dead";
    } else if disabled {
        return "Disabled";
    } else if hidden {
        return "Hidden";
    } else if !on("awake") {
        return "Asleep";
    } else if on("is_shooting") {
        return "Attacking";
    }
    if let Some(st) = st {
        if st.in_sight {
            return "Chasing";
        }
        if let Some(inv) = &st.investigation {
            return match (inv.kind, inv.phase) {
                (Kind::Lost, Phase::Investigate) => "Searching for player",
                (Kind::Lost, Phase::Look) => "Looking around for player",
                (Kind::Shout, Phase::Alert) => "Heard a shout",
                (Kind::Body, Phase::Alert) => "Found a body",
                (Kind::Death, Phase::Alert) => "Saw a death",
                (Kind::Hurt, Phase::Alert) => "Hurt from out of sight",
                (Kind::Shot, Phase::Alert) => "Shot landed nearby",
                (_, Phase::Alert) => "Heard a noise",
                (_, Phase::Investigate) => "Investigating noise",
                (_, Phase::Look) => "Looking around",
                (_, Phase::Hunt) => "Spotted player",
                (_, Phase::Return) => "Returning home",
            };
        }
        if st.patrol_waiting {
            return "Waiting at node";
        } else if st.patrol_finished {
            return "Patrol complete";
        }
    }
    if on("patrol") {
        "Patrolling"
    } else {
        "Searching"
    }
}

/// `_icon(props, state)`: the icon over its head and what it reads out.
fn icon(p: &Map, hidden: bool, st: Option<&MonsterState>) -> String {
    const WORDS: [&str; 5] = ["none", "yellow !", "red !", "yellow ?", "red ?"];
    let Some(st) = st else {
        return "none (calm)".into();
    };
    let doing = match &st.investigation {
        _ if st.in_sight => "chase".into(),
        None => "calm".into(),
        Some(inv) if inv.phase == Phase::Hunt => "hunt".into(),
        Some(inv) => format!("{} {}", inv.kind.name(), inv.phase.name()),
    };
    format!("{} ({doing})", WORDS[icon_of(st, p, hidden) as usize])
}

fn row(world: &World, r: usize, session: Option<&PlaySession>) -> Row {
    let p = &world.things.props[r];
    let thing = world.things.handle(r);
    let pos = world.things.pos[r].to_array();
    let num = |k: &str, d: f64| p.get(k).and_then(py_float).unwrap_or(d);
    let ai = session.map(|s| &s.monsters.ai);
    let st = ai.and_then(|a| a.states.get(&thing));
    let name = text(p, "name", "?");
    let playing = session.is_some();
    let off = (world.things.hidden(r), world.things.disabled(r));
    let doing = if playing {
        decision(p, off, st)
    } else {
        "Not running"
    };
    let named = |h: Handle| {
        world
            .things
            .row(h)
            .map(|r| text(&world.things.props[r], "name", "?"))
    };
    let foe = p
        .get("_aggro_target")
        .and_then(py_int)
        .and_then(fio_ai::projectile::owner_handle)
        .and_then(named);
    let in_sight = st.is_some_and(|s| s.in_sight);
    // Whom it is after, by the AI's own rule (Python: the monster that hurt
    // it, else "Player", whoever it is).
    let after = || {
        if let Some(Value::Str(to)) = p.get("target_name").filter(|v| v.truthy()) {
            return Some(to.to_string()); // sent there by `SetTarget`
        }
        let enemy = || ai.and_then(|a| a.enemy_of(world, thing)).and_then(named);
        foe.clone()
            .or_else(enemy)
            .or_else(|| hunts_player(p).then(|| "Player".into()))
    };
    let target = or_none(match truthy(p, "non_hostile") {
        true => None,
        false if in_sight => after(),
        false => foe,
    });
    let away = session.map(|s| {
        let q = s.players.body.pos;
        let d = [q.x, q.y, q.z].map(f64::from);
        ((0..3).map(|k| (d[k] - pos[k]).powi(2)).sum::<f64>()).sqrt()
    });
    let inv = st.and_then(|s| s.investigation.as_ref());
    let left = inv.map(|i| {
        let extra = if i.kind.about_body() {
            BODY_CAP_EXTRA_SECONDS
        } else {
            0.0
        };
        (INVESTIGATE_MAX_SECONDS + extra - i.elapsed).max(0.0)
    });
    let chain = st.map_or(&[][..], |s| &s.patrol_chain);
    let at = st.and_then(|s| usize::try_from(s.patrol_chain_idx).ok());
    let at = at.filter(|&i| i < chain.len());
    let node = at.map(|i| chain[i].clone());
    let node = node.or_else(|| {
        st.map(|s| s.patrol_walking_to.clone())
            .filter(|n| !n.is_empty())
    });
    let node = or_none(node.or_else(|| p.get("patrol_target").map(py_str)));
    let one = |v: Option<f64>| v.map_or_else(|| NONE.into(), |v| format!("{v:.1}"));
    let eye = format!("{:.1}", pos[1] + monster_eye_rise(p));
    let (centre, radius) = fio_sim::combat::hit_sphere(pos, p);
    let noise = or_none(inv.map(|i| place(i.target)));
    let shot = one(st.map(|s| s.shoot_timer));
    let mode = text(p, "patrol_mode", "loop");
    let waiting = st.is_some_and(|s| s.patrol_waiting);
    let wait = st.map_or(0.0, |s| s.patrol_wait_remaining);
    let blocked = st.map_or(0, |s| s.patrol_blocked_count).to_string();
    let detour = or_none(st.map(|s| s.detour_node.clone()));
    let aware = st.map(|s| AWARENESS_NAMES[awareness_of(s) as usize].to_string());
    let cells = [
        vec![
            name.clone(),
            doing.into(),
            or_none(aware.or_else(|| playing.then(|| AWARENESS_NAMES[0].into()))),
            or_none(playing.then(|| icon(p, off.0, st))),
            target.clone(),
            one(away),
            eye.clone(),
            yes(truthy(p, "can_hear")),
            noise.clone(),
            one(left),
        ],
        vec![
            name.clone(),
            text(p, "health", "100"),
            text(p, "damage", "20"),
            yes(truthy(p, "is_shooting")),
            shot.clone(),
            eye,
            place(centre),
            format!("{radius:.1}"),
        ],
        vec![
            name.clone(),
            yes(truthy(p, "patrol")),
            mode.clone(),
            yes(truthy(p, "portal_aware")),
            node.clone(),
            yes(waiting),
            format!("{wait:.1}"),
            blocked.clone(),
            detour.clone(),
            yes(st.is_some_and(|s| s.patrol_finished)),
            listed(chain),
        ],
    ];
    // `collect_bots`: the same facts, in Bot Debug's words.
    let bot = match doing {
        "Hidden" if !truthy(p, "awake") => "Asleep",
        "Chasing" => "Enemy in sight range",
        d if inv.is_some()
            && !matches!(d, "Dead" | "Disabled" | "Asleep" | "Attacking" | "Hidden") =>
        {
            "Investigating sound"
        }
        d => d,
    };
    let route = at.map_or(0, |i| chain.len() - i);
    let health = text(p, "health", "100");
    let overview = vec![
        name.clone(),
        "Monster AI".into(),
        bot.into(),
        target.clone(),
        health.clone(),
        route.to_string(),
        NONE.into(),
    ];
    let mut details = vec![
        ("Position", place(pos)),
        ("Facing (degrees)", format!("{:.2}", num("angle", 0.0))),
        ("Appearance", text(p, "monster_type", "human")),
        ("Health", health),
    ];
    if playing {
        details.extend([
            ("Decision", bot.to_string()),
            ("Target", target.clone()),
            ("Enemy in sight range", yes(in_sight)),
            ("Investigating sound", noise),
            ("Patrol mode", mode),
            ("Current node", node.clone()),
            ("Patrol chain", or_none(Some(listed(chain)))),
            ("Detour node", detour),
            ("Wait remaining (s)", format!("{wait:.2}")),
            ("Blocked updates", blocked),
            ("Attack timer (s)", shot),
            // What Bot Debug leaves to Monster Debug: here, in one place.
            ("Team", or_none(Some(text(p, "team", "")))),
            (
                "Attacks the player",
                yes(hunts_player(p) && !truthy(p, "non_hostile")),
            ),
            (
                "Ammo",
                if fio_ai::supplies::limited(p) {
                    fio_ai::supplies::ammo(p).to_string()
                } else {
                    "unlimited".into()
                },
            ),
            ("Carries", carried(p)),
            (
                "Wakes on seeing an enemy",
                yes(truthy_or(p, "wake_on_sight", true)),
            ),
            ("Sight range", format!("{MONSTER_SIGHT_RANGE:.0}")),
            (
                "Hearing range",
                format!("{:.0}", num("sight", MONSTER_SIGHT_RANGE)),
            ),
            (
                "Body height",
                format!("{:.1}", pos[1] + monster_body_rise(p)),
            ),
        ]);
    } else {
        details.extend([
            ("Patrol enabled", yes(truthy(p, "patrol"))),
            ("Patrol target", or_none(Some(text(p, "patrol_target", "")))),
        ]);
    }
    Row {
        thing,
        name,
        decision: doing.into(),
        cells,
        overview,
        bot_decision: bot.into(),
        details,
        event: [bot.into(), target, node],
    }
}

/// `collect_monsters(owner)`, `collect_bots(owner)`.
pub fn sample(world: &World, session: Option<&PlaySession>, paused: bool) -> Sample {
    let monsters = (0..world.things.len())
        .filter(|&r| matches!(&*world.things.kind[r], "monster" | "deathmatchbot"));
    Sample {
        playing: session.is_some(),
        paused: paused && session.is_some(),
        projectiles: session.map_or(0, |s| s.monsters.combat.projectiles.len()),
        rows: monsters.map(|r| row(world, r, session)).collect(),
    }
}

/// `1 monster`, `2 monsters`.
fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// `n decision` for each decision, in alphabetical order.
fn tally<'a>(rows: impl Iterator<Item = &'a str>) -> Vec<(&'a str, usize)> {
    let mut count = std::collections::BTreeMap::new();
    for d in rows {
        *count.entry(d).or_insert(0) += 1;
    }
    count.into_iter().collect()
}

impl Sample {
    /// Monster Debug's status line.
    pub fn monster_status(&self) -> String {
        let n = count(self.rows.len(), "monster");
        if !self.playing {
            return format!("Editor · {n} — start Play to see the AI live");
        }
        let state = if self.paused { "Paused" } else { "Live" };
        let doing = tally(self.rows.iter().map(|r| r.decision.as_str()));
        let doing: Vec<_> = doing
            .iter()
            .map(|(d, n)| format!("{n} {}", d.to_lowercase()))
            .collect();
        let doing = doing.join(", ");
        format!(
            "{state} · {n} · {doing} · {} in flight",
            count(self.projectiles, "projectile")
        )
    }

    /// Bot Debug's.
    pub fn bot_status(&self) -> String {
        let state = match (self.paused, self.playing) {
            (true, _) => "Paused",
            (_, true) => "Live",
            _ => "Editor — start Play to see decisions",
        };
        let modes = tally(self.rows.iter().map(|r| r.bot_decision.as_str()));
        let modes: Vec<_> = modes.iter().map(|(m, n)| format!("{n} {m}")).collect();
        format!(
            "{state} · {} · {}",
            count(self.rows.len(), "bot"),
            modes.join(", ")
        )
    }
}

/// Bot Debug's "Recent decision changes": the last forty of each bot.
#[derive(Default)]
pub struct History {
    bots: Vec<(Handle, [String; 3], Vec<String>)>,
}

impl History {
    pub fn note(&mut self, sample: &Sample, seconds: f64) {
        self.bots
            .retain(|b| sample.rows.iter().any(|r| r.thing == b.0));
        for r in &sample.rows {
            let bot = match self.bots.iter().position(|b| b.0 == r.thing) {
                Some(i) => &mut self.bots[i],
                None => {
                    self.bots.push((r.thing, Default::default(), Vec::new()));
                    self.bots.last_mut().expect("just added")
                }
            };
            if bot.1 != r.event {
                bot.1.clone_from(&r.event);
                let [mode, target, goal] = &r.event;
                bot.2.push(format!(
                    "{seconds:6.1}s  {mode} · target: {target} · goal: {goal}"
                ));
                let extra = bot.2.len().saturating_sub(40);
                bot.2.drain(..extra);
            }
        }
    }

    pub fn of(&self, thing: Handle) -> &[String] {
        let bot = self.bots.iter().find(|b| b.0 == thing);
        bot.map_or(&[], |b| &b.2)
    }
}

/// A sight line's colour in the 3D view (`_render_monster_debug_rays`).
pub fn sight_colour(s: fio_ai::debug::Sight) -> [f32; 4] {
    use fio_ai::debug::Sight;
    match s {
        Sight::Clear => [0.0, 1.0, 0.0, 1.0],
        Sight::Blocked => [1.0, 0.0, 0.0, 1.0],
        Sight::Portal | Sight::Noise => [0.94, 0.5, 0.0, 1.0],
    }
}

/// What a monster has in its inventory, for the panel.
fn carried(p: &fio_json::Map) -> String {
    if !fio_ai::inventory::on(p) {
        return "no inventory".into();
    }
    let name = |id: &str| {
        crate::forms::CARRIED
            .iter()
            .find(|k| k.0 == id)
            .map_or(id.to_string(), |k| k.1.to_string())
    };
    let in_hand = p.get("weapon_in_hand").and_then(fio_json::Value::as_str);
    let one = |(id, n): (String, i64)| {
        let count = if n > 1 {
            format!(" x{n}")
        } else {
            String::new()
        };
        let held = if in_hand == Some(id.as_str()) {
            " (in hand)"
        } else {
            ""
        };
        format!("{}{count}{held}", name(&id))
    };
    let all: Vec<String> = fio_ai::inventory::contents(p)
        .into_iter()
        .map(one)
        .collect();
    if all.is_empty() {
        "nothing".into()
    } else {
        all.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fio_ai::state::Investigation;

    #[test]
    fn decisions_read_as_python_words_them() {
        let p = |s: &str| fio_json::parse(s).unwrap().as_object().unwrap().clone();
        let mut st = MonsterState::new();
        assert_eq!(
            decision(&p(r#"{"dead":true,"awake":true}"#), (false, false), None),
            "Dead"
        );
        assert_eq!(decision(&p("{}"), (false, false), Some(&st)), "Asleep");
        let awake = p(r#"{"awake":true,"patrol":true}"#);
        assert_eq!(decision(&awake, (false, false), Some(&st)), "Patrolling");
        st.investigation = Some(Investigation::bare(Kind::Body, Phase::Alert, false));
        assert_eq!(decision(&awake, (false, false), Some(&st)), "Found a body");
        assert_eq!(icon(&awake, false, Some(&st)), "yellow ! (body alert)");
        st.investigation = Some(Investigation::bare(Kind::Lost, Phase::Look, false));
        assert_eq!(
            decision(&awake, (false, false), Some(&st)),
            "Looking around for player"
        );
        assert_eq!(icon(&awake, false, Some(&st)), "red ? (lost look)");
        st.in_sight = true;
        assert_eq!(decision(&awake, (false, false), Some(&st)), "Chasing");
    }

    /// A monster in the open is watched along a green line; behind a wall
    /// along a red one; and watching changes nothing it does.
    #[test]
    fn sight_lines_show_what_the_ai_sees_and_change_nothing() {
        let doc = |wall: bool| {
            let wall = if wall {
                r#",{"id":"w","pos":[0,100,100],"size":[800,400,16],"type":"brush"}"#
            } else {
                ""
            };
            let text = format!(
                r#"{{"version":5,"brushes":[{{"id":"f","pos":[0,-8,0],"size":[1024,16,1024],"type":"brush"}}{wall}],"things":[{{"type":"playerstart","pos":[0,50,0],"properties":{{"name":"P","primary":true,"angle":0}}}},{{"type":"monster","pos":[0,96,300],"properties":{{"id":"m","name":"Mo","awake":true,"wake_on_sight":false,"sprite_width":128,"sprite_height":192}}}}]}}"#
            );
            fio_json::parse(&text).unwrap()
        };
        let run = |wall: bool, watched: bool| {
            let mut world = World::from_level(&doc(wall)).unwrap();
            let mut s = PlaySession::start(&mut world).unwrap();
            s.monsters.ai.set_watched(watched);
            for _ in 0..30 {
                s.tick(&mut world, Default::default());
            }
            let seen = s.monsters.ai.watch.take();
            let row = sample(&world, Some(&s), false).rows.remove(0);
            (seen, row)
        };
        use fio_ai::debug::Sight;
        for (wall, sight) in [(false, Sight::Clear), (true, Sight::Blocked)] {
            let (seen, row) = run(wall, true);
            let seen = seen.expect("watched");
            assert_eq!(seen.lines.len(), 1);
            assert_eq!(seen.lines[0].sight, sight);
            assert!(seen
                .log
                .iter()
                .any(|l| l == "Mo spotted the player" || l.contains("engaging")));
            assert_eq!(run(wall, false).1, row);
        }
    }

    /// The target shown is the one the AI goes for: an ally's enemy, not the
    /// player; and a non-hostile one has none.
    #[test]
    fn the_target_is_whom_it_is_after() {
        let mo = |name: &str, x: i32, more: &str| {
            format!(
                r#"{{"type":"monster","pos":[{x},96,0],"properties":{{"id":"{name}","name":"{name}","health":900,"wake_on_sight":false,"sprite_width":128,"sprite_height":192{more}}}}}"#
            )
        };
        let things = [
            mo("Ally", 200, r#","team":"player""#),
            mo("Foe", 500, ""),
            mo("Npc", -300, r#","non_hostile":true"#),
        ];
        let doc = format!(
            r#"{{"version":5,"brushes":[{{"id":"f","pos":[0,-8,0],"size":[4096,16,4096],"type":"brush"}}],"things":[{{"type":"playerstart","pos":[0,50,0],"properties":{{"name":"P","primary":true,"angle":0}}}},{}]}}"#,
            things.join(",")
        );
        let mut world = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
        let mut s = PlaySession::start(&mut world).unwrap();
        for _ in 0..10 {
            s.tick(&mut world, Default::default());
        }
        let shown: Vec<_> = sample(&world, Some(&s), false)
            .rows
            .into_iter()
            .map(|r| (r.name, r.event[1].clone()))
            .collect();
        let want = [("Ally", "Foe"), ("Foe", "Player"), ("Npc", NONE)];
        assert_eq!(shown, want.map(|(n, t)| (n.to_string(), t.to_string())));
    }

    #[test]
    fn the_history_keeps_changes_only() {
        let doc = fio_json::parse(
            r#"{"version":5,"brushes":[],"things":[{"type":"monster","pos":[0,0,0],"properties":{"id":"m","name":"Mo"}}]}"#,
        );
        let world = World::from_level(&doc.unwrap()).unwrap();
        let s = sample(&world, None, false);
        assert_eq!(
            s.monster_status(),
            "Editor · 1 monster — start Play to see the AI live"
        );
        let mut h = History::default();
        h.note(&s, 1.0);
        h.note(&s, 2.0);
        let mo = s.rows[0].thing;
        assert_eq!(h.of(mo), ["   1.0s  Not running · target: — · goal: —"]);
    }
}
