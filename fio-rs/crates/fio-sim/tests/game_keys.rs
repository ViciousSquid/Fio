//! The keys a map gives its game (Player Start's `game_keys`): what the wires
//! and the game's code are told, and when.

use fio_game::{Event, Game, Hit, Host};
use fio_sim::session::PlaySession;
use fio_world::World;
use std::sync::{Arc, Mutex};

/// A game that keeps what it is told.
#[derive(Clone, Default)]
struct Hears(Arc<Mutex<Vec<Event>>>);

impl Hears {
    /// The keys it was told of, and those the session still has for it.
    fn keys(&self, s: &PlaySession) -> Vec<Event> {
        let told = self.0.lock().unwrap();
        told.iter().chain(&s.game_events).filter(|e| matches!(e, Event::Key { .. })).cloned().collect()
    }
}

impl Game for Hears {
    fn start(&mut self, _: &mut dyn Host) {}
    fn tick(&mut self, _: &mut dyn Host, _: f64) {}
    fn event(&mut self, _: &mut dyn Host, e: &Event) {
        self.0.lock().unwrap().push(e.clone());
    }
    fn before_hit(&mut self, hit: &Hit) -> f64 {
        hit.damage
    }
    fn minds_hits(&self) -> bool {
        false
    }
    fn save(&mut self) -> Vec<u8> {
        Vec::new()
    }
    fn load(&mut self, _: &mut dyn Host, _: &[u8]) {}
    fn take_fault(&mut self) -> Option<String> {
        None
    }
    fn running(&self) -> bool {
        true
    }
}

/// Two starts, the primary one with `keys` and wires that each run a command.
fn world(keys: &str) -> World {
    let wire = |output: &str, text: &str| {
        format!(r#"{{"output":"{output}","target":"cmd","input":"RunCommand","parameter":"{text}","delay":0.0,"fire_once":false}}"#)
    };
    let wires = [
        wire("OnKeyDown", "down {value} !activator"),
        wire("OnKeyUp", "up {value} !activator"),
        wire("OnKey_Tab", "tab"),
    ]
    .join(",");
    let doc = format!(
        r#"{{"version":5,"brushes":[{{"pos":[0,-8,0],"size":[4096,16,4096],"id":"floor"}}],"things":[
          {{"type":"playerstart","pos":[0,48,0],"properties":{{"type":"playerstart","name":"Start","id":"start","primary":true,"angle":90{keys}}},"io_connections":[{wires}]}},
          {{"type":"playerstart","pos":[500,48,0],"properties":{{"type":"playerstart","name":"other","id":"other","game_keys":"Q"}}}},
          {{"type":"logic_command","pos":[0,300,0],"properties":{{"type":"logic_command","name":"cmd","id":"cmd"}}}}]}}"#
    );
    World::from_level(&fio_json::parse(&doc).unwrap()).unwrap()
}

fn play(keys: &str) -> (World, PlaySession) {
    let mut w = world(keys);
    let mut s = PlaySession::start(&mut w).unwrap();
    s.gameplay.state.console_commands.clear();
    (w, s)
}

fn said(s: &mut PlaySession) -> Vec<String> {
    std::mem::take(&mut s.gameplay.state.console_commands).into_iter().map(|c| c.to_string()).collect()
}

const LISTED: &str = r#","game_keys":"tab, r""#;

#[test]
fn a_listed_key_is_told_in_the_next_tick_and_no_other() {
    let (mut w, mut s) = play(LISTED);
    s.queue_game_key(0, "Tab", true);
    s.queue_game_key(0, "Tab", true); // no repeats
    s.queue_game_key(0, "Q", true); // not listed (the other start's)
    s.queue_game_key(0, "R", true);
    s.queue_game_key(0, "R", false);
    s.queue_game_key(0, "R", false);
    assert!(said(&mut s).is_empty(), "not before the tick");
    s.tick_on(&mut w);
    assert_eq!(said(&mut s), ["down Tab !player", "tab", "down R !player", "up R !player"]);
    assert!(s.game_events.is_empty(), "there is no game");
    s.tick_on(&mut w);
    assert!(said(&mut s).is_empty(), "once");
    // Taken from the list while it is down, a key still comes up.
    let row = w.things.row(w.things.handle(0)).unwrap();
    w.things.props[row].insert("game_keys", fio_json::Value::Str(String::new()));
    s.queue_game_key(0, "R", true);
    s.queue_game_key(0, "Tab", false);
    s.tick_on(&mut w);
    assert_eq!(said(&mut s), ["up Tab !player"]);
}

#[test]
fn a_map_that_lists_none_gives_none() {
    let (mut w, mut s) = play("");
    let game = Hears::default();
    s.game = Some(Box::new(game.clone()));
    s.queue_game_key(0, "Tab", true);
    s.tick_on(&mut w);
    assert!(said(&mut s).is_empty());
    assert!(game.keys(&s).is_empty());
}

/// The dead are heard too (a game may ask them to press a key), and each
/// player is named.
#[test]
fn the_games_code_is_told_which_player_it_was() {
    let (mut w, mut s) = play(LISTED);
    let game = Hears::default();
    s.game = Some(Box::new(game.clone()));
    s.add_player(&w).unwrap();
    s.players[0].vitals.dead = true;
    s.queue_game_key(1, "R", true);
    s.queue_game_key(0, "R", true);
    s.queue_game_key(0, "R", false);
    s.queue_game_key(7, "R", true); // nobody
    s.tick_on(&mut w);
    assert_eq!(said(&mut s), ["down R !player", "up R !player", "down R !player2"]);
    let key = |player: &str, down| Event::Key { player: player.into(), key: "R".into(), down };
    assert_eq!(game.keys(&s), [key("!player", true), key("!player", false), key("!player2", true)]);
}

/// The primary start's keys count wherever Play begins.
#[test]
fn the_keys_are_the_worlds() {
    let mut w = world(LISTED);
    let mut prep = Default::default();
    let root = fio_sim::assets::default_project_root();
    let s = PlaySession::start_prepared_at(&mut w, &root, &mut prep, Some("other")).unwrap();
    assert_eq!((s.start.pos[0], s.game_keys(&w)), (500.0, "tab, r"));
}
