//! The rows the trigger runtime keeps of the triggers' records: a host that
//! names what has changed plays as one that has every record read again.

mod common;

use common::*;
use fio_json::Value;
use fio_logic::triggers::*;
use fio_logic::{register_all_input_handlers, EntityKind, EntityRef, IoManager, OutputConnection};

const TICK: f64 = 1.0 / 60.0;

/// Numbers that are the same every time.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) % n
    }
    fn place(&mut self) -> [f64; 3] {
        [0; 3].map(|_| self.roll(120) as f64 - 60.0)
    }
    fn of(&mut self, words: &[&str]) -> Value {
        s(words[self.roll(words.len() as u64) as usize])
    }
}

/// A key of a trigger's record and something to put there.
fn field(d: &mut Dice) -> (&'static str, Value) {
    match d.roll(12) {
        0 => ("disabled", Value::Bool(d.roll(3) == 0)),
        1 => ("pos", Value::vec3(d.place())),
        2 => ("size", Value::vec3([d.roll(90) as f64 + 1.0; 3])),
        3 => ("trigger_activation", d.of(&["touch", "use", " USE ", ""])),
        4 => ("trigger_type", d.of(&["Once", "Multiple", "multiple"])),
        5 => (
            "trigger_filters",
            d.of(&[
                "player",
                "props",
                "monsters, player",
                "props player monsters",
                "none",
            ]),
        ),
        6 => (
            "trigger_poll_interval",
            Value::Float([1.0, 0.5, 0.25][d.roll(3) as usize]),
        ),
        7 => ("use_radius", Value::Float(d.roll(100) as f64)),
        8 => ("trigger_action", d.of(&["target", "hurt", "other"])),
        9 => ("use_label", d.of(&["", "Open", "Close"])),
        10 => ("hurt_amount", Value::Int(d.roll(30) as i64)),
        _ => ("trigger_type", s("Multiple")),
    }
}

/// What a session of `seed` does, as text. `told`: the host names the brushes
/// it has written to.
fn play(seed: u64, told: bool) -> String {
    let mut d = Dice(seed * 0x9E37_79B9 + 1);
    let mut io = IoManager::new();
    register_all_input_handlers(&mut io);
    let mut host = MockHost::new();
    host.written = told.then(Vec::new);
    let mut movers = Vec::new();
    for (kind, n) in [("prop_physics", 6), ("monster", 5)] {
        for i in 0..n {
            let e = host.thing(kind, &format!("{kind}{i}"), &[]);
            movers.push(e);
        }
    }
    let mut triggers = Vec::new();
    for i in 0..14 {
        let t = host.brush(&format!("t{i}"), &[("is_trigger", Value::Bool(true))]);
        for _ in 0..8 {
            let (key, to) = field(&mut d);
            host.set_prop(t, key, to);
        }
        if i % 5 == 4 {
            // Two of one key: they share what is remembered of it.
            host.set_prop(t, "id", s(&format!("id-t{}", i - 1)));
        }
        triggers.push(t);
    }
    // Some switch others on and off, and set them again.
    for i in 0..10 {
        let output = ["OnTrigger", "OnStartTouch", "OnEndTouch"][i % 3];
        let input = ["Toggle", "Disable", "Enable", "Reset"][i % 4];
        let to = format!("t{}", d.roll(14));
        let from = triggers[d.roll(14) as usize];
        host.add_conn(from, OutputConnection::new(output, &to, input));
    }
    let view = |id, pos, angle| PlayerView {
        id,
        used: false,
        entity: None,
        pos,
        angle,
        flat_forward: None,
    };
    host.player = Some(view(1, [0.0; 3], 0.0));
    host.others = vec![view(2, [30.0; 3], 1.0)];
    let list = |io: &mut IoManager, host: &MockHost| {
        let ents = host.ents.iter().enumerate();
        let brushes = ents.filter(|(_, e)| e.kind == EntityKind::Brush);
        let brushes = brushes.map(|(i, e)| (EntityRef(i as u32), &e.props));
        io.triggers
            .rebuild_trigger_index(brushes.collect::<Vec<_>>());
    };
    list(&mut io, &host);
    io.triggers.poll_history = Some(Vec::new());
    let mut out = String::new();
    for tick in 0..900 {
        for e in &movers {
            if d.roll(20) == 0 {
                host.ents[e.0 as usize].pos = d.place();
            }
        }
        for p in host.player.iter_mut().chain(&mut host.others) {
            if d.roll(12) == 0 {
                p.pos = d.place();
                p.angle = d.roll(628) as f64 / 100.0;
            }
            p.used = d.roll(9) == 0;
        }
        if d.roll(6) == 0 {
            let (key, to) = field(&mut d);
            host.set_prop(triggers[d.roll(14) as usize], key, to);
        }
        if d.roll(200) == 0 {
            let t = triggers[d.roll(14) as usize];
            let is = host.get(t, "is_trigger").is_some_and(Value::truthy);
            host.set_prop(t, "is_trigger", Value::Bool(!is));
            list(&mut io, &host);
        }
        if d.roll(300) == 0 {
            let saved = io.triggers.to_saved(|e| e.0.to_string());
            io.triggers.restore_saved(&saved, |id| {
                let e = EntityRef(id.parse().ok()?);
                let category = match e.0 {
                    0..=5 => ActorCategory::Props,
                    _ => ActorCategory::Monsters,
                };
                Some(Contact {
                    category,
                    entity: Some(e),
                    player: 0,
                })
            });
        }
        // (Several polls in one call too.)
        let step = if d.roll(100) == 0 { 0.6 } else { TICK };
        io.handle_triggers(&mut host, false, step);
        if tick % 10 == 0 {
            let saved = Value::Object(io.triggers.to_saved(|e| e.0.to_string()));
            out += &fio_json::dumps_compact(&saved);
        }
        out += &format!(
            "{tick} {:?} {:?} {:?} {:?} {:?} {:?} {:?}\n",
            std::mem::take(&mut host.fired),
            std::mem::take(&mut host.prompts),
            std::mem::take(&mut host.damage),
            std::mem::take(&mut host.hurt),
            io.triggers.poll_history.replace(Vec::new()),
            io.triggers.player_in_triggers,
            io.triggers.fired_once,
        );
    }
    out
}

#[test]
fn a_host_that_names_what_changed_plays_as_one_that_does_not() {
    use std::hash::{Hash, Hasher};
    let mut all = std::collections::hash_map::DefaultHasher::new();
    let mut fired = 0;
    for seed in 1..=40 {
        let told = play(seed, true);
        let read = play(seed, false);
        let at = told.lines().zip(read.lines()).find(|(a, b)| a != b);
        assert_eq!(at, None, "seed {seed}");
        fired += read.matches("OnTrigger").count();
        read.hash(&mut all);
    }
    assert!(fired > 500, "{fired}");
    println!("{fired} fired; {:016x}", all.finish());
}
