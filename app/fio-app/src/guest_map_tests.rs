//! Maps of a person's own, played in the package `sdk/examples/multiplayer`
//! (`guest_map.rs`): the console's `map <file> with <kit>`, and the menu's
//! ALL MAPS.

use std::path::Path;

use crate::example_game_tests::{command, everything, folder, key, play, run, said, state};
use crate::files_tests::one_package;
use crate::multiplayer_tests::{arenas, choose_arena, press, rows, set_to, tap, whole};
use crate::nav_itself::When;
use crate::App;
use fio_json::Value;
use fio_math::DVec3;
use winit::keyboard::KeyCode;

const SECOND: usize = 60;
const FIGHT: [(&str, &str); 3] = [("menu", "no"), ("bots", "8"), ("time_limit", "0")];

/// The game, played in a Fio that has these maps, and in the person's own
/// folder those of `own`: a name, and what it is a copy of.
fn game(dir: &Path, maps: &[&str], own: &[(&str, &str)], rules: &[(&str, &str)]) -> App {
    let file = whole(&dir.join("made"), "courtyard", rules);
    let there = dir.join("played/Fio");
    let from = fio_sim::assets::default_project_root().join("maps");
    let maps = maps.iter().map(|m| ("maps", *m, *m));
    for (to, name, of) in maps.chain(own.iter().map(|(name, of)| ("own maps", *name, *of))) {
        std::fs::create_dir_all(there.join(to)).unwrap();
        std::fs::copy(from.join(format!("{of}.json")), there.join(to).join(format!("{name}.json"))).unwrap();
    }
    let mut a = play(&dir.join("played"), &file);
    a.ui.nav.itself.when = When::First;
    a
}

/// Ticks, with the scout that goes over a map without navigation.
fn plays(a: &mut App, ticks: usize) {
    for _ in 0..ticks {
        run(a, 1);
        a.nav_itself_see();
    }
}

/// Which map this is: what a save calls it, and what the match does.
fn here(a: &App) -> (String, String) {
    let t = &a.ed.world.things;
    let of = |r: usize, key: &str| t.props[r].get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    let state = (0..t.len()).find(|&r| of(r, "name") == "Match").unwrap();
    (a.world_name(), of(state, "arena"))
}

fn guest(map: &str) -> (String, String) {
    (format!("{map}.json with kit"), map.into())
}

/// The monsters: the bots, or those that are the map's own.
fn monsters(a: &App, bots: bool) -> Vec<usize> {
    let t = &a.ed.world.things;
    let bot = |r: usize| t.props[r].get("bot").is_some_and(Value::truthy);
    (0..t.len()).filter(|&r| &*t.kind[r] == "monster" && bot(r) == bots).collect()
}

/// The places the game found on the floor.
fn places(a: &mut App) -> Vec<[f64; 3]> {
    let text = state(a);
    let of = |l: &str| l.strip_prefix("place\t")?.split('\t').map(|v| v.parse().ok()).collect::<Option<Vec<f64>>>()?.try_into().ok();
    text.lines().filter_map(of).collect()
}

/// Those of them that are inside a plain solid brush, looked at a step above
/// the floor.
fn in_a_wall(a: &mut App) -> Vec<[f64; 3]> {
    let all = places(a);
    let b = &a.ed.world.brushes;
    let odd = ["is_trigger", "hidden", "rotation", "geometry", "no_collision", "is_fog", "is_gravity_volume"];
    let plain = |r: &usize| odd.iter().all(|k| !b.records[*r].get(k).is_some_and(Value::truthy)) && b.records[*r].get("shader").and_then(Value::as_str) != Some("Water");
    let boxes: Vec<(DVec3, DVec3)> = (0..b.len()).filter(plain).map(|r| (b.pos[r], b.size[r] * 0.5)).collect();
    let inside = |[x, y, z]: &[f64; 3]| {
        let within = |(pos, half): &(DVec3, DVec3)| {
            let off = [x - pos.x, y + 24.0 - pos.y, z - pos.z];
            (0..3).all(|k| off[k].abs() < half.to_array()[k])
        };
        boxes.iter().any(within)
    };
    all.into_iter().filter(inside).collect()
}

/// In maps nobody made for it the bots come in at places of their own, get
/// about and fight; the map's own monsters are away, and alive.
#[test]
fn bots_play_in_maps_that_were_made_for_something_else() {
    let _one = one_package();
    let maps = ["_SHOWCASE", "MonsterTest", "Simple_Map_Test", "Topdown_example", "conference_room"];
    let dir = folder("guest-maps");
    let mut a = game(&dir, &maps, &[], &FIGHT);
    plays(&mut a, 30);
    for map in maps {
        command(&mut a, &format!("map {map} with kit"));
        assert!(a.playing() && a.package.is_some(), "{map}: {}", a.ui.status);
        assert_eq!(here(&a), guest(map));
        plays(&mut a, 30);
        // (Of the twelve there are, those that play.)
        let mut bots = monsters(&a, true);
        assert_eq!(bots.len(), 12);
        bots.retain(|&r| !a.ed.world.things.hidden(r));
        assert_eq!(bots.len(), 8);
        let stand = |a: &App| -> Vec<DVec3> { bots.iter().map(|&r| a.ed.world.things.pos[r]).collect() };
        let (mut at, mut ways) = (stand(&a), vec![0.0; 8]);
        for _ in 0..12 {
            plays(&mut a, 5 * SECOND);
            let now = stand(&a);
            (0..8).for_each(|b| ways[b] += now[b].distance(at[b]));
            at = now;
        }
        let still: Vec<_> = (0..8).filter(|&b| ways[b] <= 150.0).map(|b| (at[b], &a.ed.world.things.props[bots[b]])).collect();
        // (That map is one room of 358 by 518 full of chairs, with eight in it:
        // one who flies, 160 wide, may be hemmed in where it comes back.)
        let flies = |p: &fio_json::Map| p.get("monster_type").and_then(Value::as_str) == Some("flying");
        let hemmed = map == "conference_room" && still.len() == 1 && flies(still[0].1);
        assert!(still.is_empty() || hemmed, "{map}: somebody stands about: {ways:?} {still:?}");
        let deaths: i32 = rows(&mut a).iter().filter(|r| r.bot && !r.out).map(|r| r.deaths).sum();
        assert!(deaths >= 6, "{map}: nobody fights: {deaths}");
        let places = places(&mut a).len();
        assert!(places >= 3, "{map}: {places} places besides its Player Start");
        assert_eq!(in_a_wall(&mut a), [[0.0; 3]; 0], "{map}");
        let t = &a.ed.world.things;
        let floor = a.ed.world.brushes.pos.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
        assert!(at.iter().all(|at| at.y > floor), "{map}: somebody fell out of it: {at:?}");
        for r in monsters(&a, false) {
            let is = |key: &str| t.props[r].get(key).is_some_and(Value::truthy);
            assert!(t.hidden(r) && is("disabled") && !is("dead"), "{map}: {:?}", t.props[r]);
        }
        assert!(a.session.as_ref().unwrap().game.as_ref().unwrap().running(), "{map}: {}", a.ui.status);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// The menu has them after the arenas; the match goes on there and back
/// again, and one that was saved there is loaded there.
#[test]
fn a_map_of_ones_own_is_chosen_in_the_menu() {
    let _one = one_package();
    let dir = folder("guest-menu");
    let own = [("DM_My_hall", "Simple_Map_Test"), ("DM_Retro", "Glass_Test")];
    let mut a = game(&dir, &["_SHOWCASE", "Simple_Map_Test"], &own, &[]);
    run(&mut a, 10);
    press(&mut a, "Host");
    // Four arenas are played on foot; one's own called as one of them is not
    // among the rest, and what is called neither DM_ nor CTF_ is in no list.
    assert_eq!(set_to(&mut a, "ARENA").as_deref(), Some("COURTYARD"));
    let all = arenas(&mut a);
    assert_eq!(all, ["DM RETRO", "DM FAN", "CTF TUNNEL", "CTF HEXAGON", "DM MY HALL"]);
    choose_arena(&mut a, "DM MY HALL");
    assert_eq!(set_to(&mut a, "ARENA").as_deref(), Some("DM MY HALL"));
    press(&mut a, "Next");
    press(&mut a, "Play");
    plays(&mut a, 70);
    assert_eq!(here(&a), guest("DM_My_hall"));
    assert_eq!(a.ed.path, None, "nothing is saved over it");
    assert_eq!(rows(&mut a).iter().filter(|r| r.bot && !r.out).count(), 7);
    assert_eq!(set_to(&mut a, "ARENA"), None);

    // Saved, gone away from and loaded: it is this one, as it was.
    run(&mut a, 5 * SECOND);
    command(&mut a, "save there");
    let was = everything(&mut a);
    run(&mut a, 5 * SECOND);
    let on = everything(&mut a);
    assert_ne!(on, was);
    command(&mut a, "map courtyard");
    assert_eq!(here(&a), ("courtyard.json".into(), "courtyard".into()));
    command(&mut a, "load there");
    assert_eq!(here(&a), guest("DM_My_hall"));
    assert_eq!(everything(&mut a), was);
    run(&mut a, 5 * SECOND);
    assert_eq!(everything(&mut a), on);

    // And back to an arena, from the menu.
    // (The app looks each frame which keys are the game's; a load is new.)
    key(&mut a, KeyCode::KeyM, false);
    tap(&mut a, KeyCode::KeyM);
    assert_eq!(set_to(&mut a, "ARENA").as_deref(), Some("DM MY HALL"));
    choose_arena(&mut a, "DM FAN");
    press(&mut a, "Next");
    press(&mut a, "Play");
    a.poll_saves(true);
    run(&mut a, 30);
    assert_eq!(here(&a), ("DM_Fan.json".into(), "DM_Fan".into()));
    std::fs::remove_dir_all(dir).unwrap();
}

/// The list has the arenas that are played on foot, each once.
#[test]
fn the_list_goes_along_the_arenas_too() {
    let _one = one_package();
    let dir = folder("guest-five");
    let mut a = game(&dir, &[], &[], &[]);
    run(&mut a, 10);
    press(&mut a, "Host");
    assert_eq!(arenas(&mut a), ["DM RETRO", "DM FAN", "CTF TUNNEL", "CTF HEXAGON"]);
    choose_arena(&mut a, "DM RETRO");
    assert_eq!(set_to(&mut a, "ARENA").as_deref(), Some("DM RETRO"));
    std::fs::remove_dir_all(dir).unwrap();
}

/// The mouse wheel goes along a list that is longer than what it shows at
/// once, no further than to its ends; what is no whole notch yet waits.
#[test]
fn the_wheel_goes_along_the_list_of_arenas() {
    let _one = one_package();
    let dir = folder("guest-wheel");
    let own = ["DM_A", "CTF_B", "DM_C", "Hall"].map(|n| (n, "Glass_Test"));
    let mut a = game(&dir, &[], &own, &[]);
    run(&mut a, 10);
    press(&mut a, "Host");
    choose_arena(&mut a, "DM RETRO");
    press(&mut a, "ArenaPick");
    press(&mut a, "ArenaUp");
    let first = |a: &mut App| crate::example_game_tests::on_screen(a, "Menu", "Arena1Name").unwrap();
    assert_eq!(first(&mut a), "DM RETRO");
    a.gui_play.read(a.session.as_ref().unwrap());
    for (up, name) in [(-0.5, "DM RETRO"), (-0.5, "DM FAN"), (-9.0, "DM FAN"), (1.0, "DM RETRO"), (3.0, "DM RETRO")] {
        assert!(a.gui_play.scroll(up));
        a.gui_play.feed(a.session.as_mut().unwrap(), None, 60.0);
        run(&mut a, 6);
        assert_eq!(first(&mut a), name, "{up}");
        // DM Retro is the chosen one only while it is to be seen.
        assert_eq!(crate::multiplayer_tests::is_chosen(&mut a, "Arena1"), name == "DM RETRO", "{up}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// A map that is none, is outside, or has no way in leaves everything as it
/// is, and says why; and a map leads on to the next with the same kit.
#[test]
fn what_cannot_be_played_is_said_and_changes_nothing() {
    let _one = one_package();
    let dir = folder("guest-not");
    let mut a = game(&dir, &["Glass_Test", "MonsterTest", "Simple_Map_Test"], &[], &FIGHT);
    std::fs::write(a.root.join("outside.json"), "{}").unwrap();
    std::fs::write(a.root.join("maps/broken.json"), "{").unwrap();
    run(&mut a, 30);
    for (map, why) in [
        ("nowhere with kit", "map: 'nowhere.json' not found"),
        ("../outside with kit", "'../outside.json' is outside the maps folder"),
        ("Simple_Map_Test with nothing", "this game has no map 'nothing' to play others with"),
        ("Glass_Test with kit", "has no Player Start"),
        ("broken with kit", "broken.json"),
    ] {
        assert_eq!(said(&a, why), 0, "{map}");
        command(&mut a, &format!("map {map}"));
        assert!(a.playing(), "{map}: {}", a.ui.status);
        assert!(said(&a, why) > 0, "{map}");
        assert_eq!(here(&a), ("courtyard.json".into(), "courtyard".into()), "{map}");
        run(&mut a, 5);
    }
    // One of the game's own needs no kit.
    command(&mut a, "map crossfire with kit");
    assert_eq!(here(&a).0, "crossfire.json");
    command(&mut a, "map MonsterTest with kit");
    command(&mut a, "map Simple_Map_Test");
    assert_eq!(here(&a), guest("Simple_Map_Test"));
    std::fs::remove_dir_all(dir).unwrap();
}

/// Without a game there is no kit.
#[test]
fn a_kit_is_a_games() {
    let _one = one_package();
    let dir = folder("guest-none");
    let mut a = crate::example_game_tests::app(&dir, None);
    a.console_command("map Simple_Map_Test with kit", false);
    assert!(said(&a, "only while a game package is played") > 0);
    std::fs::remove_dir_all(dir).unwrap();
}

/// Prints how a minute goes in every map of Fio's `maps` folder, or in those
/// that `FIO_GUEST_MAPS` names, with `FIO_GUEST_BOTS` bots.
#[test]
#[ignore = "a minute in every map, to look at"]
fn a_minute_in_every_map() {
    let _one = one_package();
    let dir = folder("guest-all");
    let from = fio_sim::assets::default_project_root().join("maps");
    let files = std::fs::read_dir(from).unwrap().flatten().map(|f| f.path());
    let maps = files.filter(|f| f.extension().is_some_and(|e| e == "json"));
    let mut maps: Vec<String> = maps.map(|f| f.file_stem().unwrap().to_string_lossy().into()).collect();
    maps.sort();
    if let Ok(only) = std::env::var("FIO_GUEST_MAPS") {
        maps.retain(|m| only.split(',').any(|o| o == m));
    }
    let names: Vec<&str> = maps.iter().map(|m| &**m).collect();
    let bots = std::env::var("FIO_GUEST_BOTS").unwrap_or("4".into());
    let mut a = game(&dir, &names, &[], &[FIGHT[0], ("bots", &bots), FIGHT[2]]);
    // (Its rules are read by the first tick.)
    plays(&mut a, 30);
    for map in names {
        let began = std::time::Instant::now();
        command(&mut a, &format!("map {map} with kit"));
        let took = began.elapsed().as_millis();
        if here(&a) != guest(map) {
            println!("{map}: not played");
            continue;
        }
        let stand = |a: &App| -> Vec<DVec3> { monsters(a, true).iter().map(|&r| a.ed.world.things.pos[r]).collect() };
        plays(&mut a, 30);
        let (mut at, mut ways) = (stand(&a), vec![0; 8]);
        for _ in 0..12 {
            plays(&mut a, 5 * SECOND);
            let now = stand(&a);
            (0..8).for_each(|b| ways[b] += now[b].distance(at[b]) as i32);
            at = now;
        }
        let deaths: i32 = rows(&mut a).iter().map(|r| r.deaths).sum();
        let (places, walls) = (places(&mut a).len(), in_a_wall(&mut a));
        let runs = a.session.as_ref().unwrap().game.as_ref().unwrap().running();
        let low = at.iter().map(|p| p.y as i32).min();
        println!("{map}: {took} ms, {places} places, in walls {walls:?}, {deaths} deaths, ways {ways:?}, lowest {low:?}, runs {runs}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}
