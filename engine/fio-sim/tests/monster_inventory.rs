//! What monsters carry: items by name, keys that open doors, weapons they
//! pick up and choose among, and what they leave where they die (Rust only;
//! PARITY.md, "Monsters' inventories and weapons").

use fio_json::Value;
use fio_sim::input::TickInput;
use fio_sim::session::{PlaySession, TICK_DT};
use fio_world::{Handle, World};

const CALM: &str = r#","non_hostile":true"#;
const PACK: &str = r#","inventory_enabled":true"#;

fn monster(at: [i32; 2], more: &str) -> String {
    format!(
        r#"{{"type":"monster","pos":[{},96,{}],"properties":{{"type":"monster","id":"m","name":"M","health":100,"damage":10,"sprite_width":128,"sprite_height":192,"wake_on_sight":false{more}}}}}"#,
        at[0], at[1]
    )
}

fn pickup(name: &str, at: [i32; 2], more: &str) -> String {
    format!(
        r#"{{"type":"prop_physics","pos":[{},16,{}],"properties":{{"id":"{name}","name":"{name}","render_mode":"billboard","physics_enabled":false,"collect_enabled":true,"collect_activation":"walk_over",{more}}}}}"#,
        at[0], at[1]
    )
}

fn play(things: &[String], brushes: &str) -> (World, PlaySession) {
    let doc = format!(
        r#"{{"version":5,"brushes":[{{"pos":[0,-8,0],"size":[8192,16,8192],"id":"floor"}}{brushes}],"things":[{{"type":"playerstart","pos":[0,48,0],"properties":{{"name":"Start","primary":true,"angle":90}}}},{}]}}"#,
        things.join(",")
    );
    let mut w = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
    let mut s = PlaySession::start(&mut w).unwrap();
    s.gameplay.state.outputs = Some(Vec::new());
    (w, s)
}

fn run(s: &mut PlaySession, w: &mut World, seconds: f64) {
    for _ in 0..(seconds / TICK_DT) as usize {
        s.step(w, &TickInput::default());
        s.step_monster_ai(w); // (every other tick, as the game's)
    }
}

fn find(w: &World, name: &str) -> Option<Handle> {
    let t = &w.things;
    let row = (0..t.len()).find(|&r| t.props[r].get("name").and_then(Value::as_str) == Some(name));
    row.map(|r| t.handle(r))
}
fn get(w: &World, name: &str, key: &str) -> Option<Value> {
    w.things.props[w.things.row(find(w, name)?)?].get(key).cloned()
}
fn has(w: &World, item: &str) -> i64 {
    fio_ai::inventory::count(&w.things.props[w.things.row(find(w, "M").unwrap()).unwrap()], item)
}
fn collected(w: &World, name: &str) -> bool {
    get(w, name, "collect_collected") == Some(Value::Bool(true))
}
fn said(s: &mut PlaySession) -> Vec<(String, Option<String>)> {
    let all = std::mem::take(s.gameplay.state.outputs.as_mut().unwrap());
    all.into_iter().filter(|o| o.0 == "M").map(|o| (o.1, o.2)).collect()
}
fn hand(w: &World) -> Option<String> {
    get(w, "M", "weapon_in_hand").and_then(|v| v.as_str().map(str::to_string))
}

/// GiveItem, TakeItem and CheckItem: any name, a count or one; what it has
/// too few of stays. Respawn and Stop put back what the map gave it.
#[test]
fn wires_give_take_and_ask() {
    let more = format!(r#"{CALM}{PACK},"inventory":{{"gold":3}}"#);
    let (mut w, mut s) = play(&[monster([600, 0], &more)], "");
    let mut send = |w: &mut World, input: &str, p: &str| {
        s.fire_input(w, "M", input, p);
        said(&mut s)
    };
    let one = |o: &str, v: &str| vec![(o.to_string(), Some(v.to_string()))];
    assert_eq!(send(&mut w, "GiveItem", "gold 5"), one("OnItemGiven", "gold"));
    assert_eq!(has(&w, "gold"), 8);
    assert_eq!(send(&mut w, "TakeItem", "gold 9"), one("OnItemMissing", "gold"));
    assert_eq!(has(&w, "gold"), 8);
    assert_eq!(send(&mut w, "TakeItem", "gold 8"), one("OnItemTaken", "gold"));
    assert_eq!(get(&w, "M", "inventory"), Some(Value::Object(Default::default())));
    assert_eq!(send(&mut w, "GiveItem", " old map "), one("OnItemGiven", "old map"));
    assert_eq!(send(&mut w, "CheckItem", "old map"), one("OnHasItem", "old map"));
    assert_eq!(send(&mut w, "CheckItem", "old map 2"), one("OnItemMissing", "old map"));
    for bad in ["", "gold 0", "gold -4"] {
        assert_eq!(send(&mut w, "GiveItem", bad), []);
    }
    assert_eq!((has(&w, "gold"), has(&w, "old map")), (0, 1));
    s.fire_input(&mut w, "M", "Kill", "");
    s.fire_input(&mut w, "M", "Respawn", "");
    assert_eq!((has(&w, "gold"), has(&w, "old map")), (3, 0));
    s.fire_input(&mut w, "M", "TakeItem", "gold");
    s.stop(&mut w);
    assert_eq!(has(&w, "gold"), 3);
}

/// Off, it has no inventory: nothing is given, asked or taken up.
#[test]
fn off_it_carries_nothing() {
    let more = r#","inventory":{"gun2":1,"red_key":1},"uses_weapons":true,"takes_keys":true"#;
    let things = [monster([400, 0], more), pickup("K", [410, 0], r#""collect_type":"item","collect_item":"gun1""#)];
    let (mut w, mut s) = play(&things, "");
    s.fire_input(&mut w, "M", "GiveItem", "gold");
    s.fire_input(&mut w, "M", "CheckItem", "gun2");
    run(&mut s, &mut w, 4.0);
    assert!(!said(&mut s).iter().any(|o| o.0.contains("Item")));
    assert!(!collected(&w, "K"));
    assert_eq!(hand(&w), None);
    assert!(s.player_health() < 100.0, "it shoots as ever");
}

/// Its shots are the item `ammo` when it counts them: one store.
#[test]
fn ammo_is_an_item() {
    let more = format!(r#"{CALM}{PACK},"limited_ammo":true,"ammo":6"#);
    let (mut w, mut s) = play(&[monster([600, 0], &more)], "");
    s.fire_input(&mut w, "M", "TakeItem", "ammo 4");
    assert_eq!(get(&w, "M", "ammo"), Some(Value::Int(2)));
    s.fire_input(&mut w, "M", "GiveItem", "ammo 50");
    assert_eq!((has(&w, "ammo"), get(&w, "M", "inventory")), (6, None), "no more than it began with");
}

const DOOR: &str = r#",{"pos":[300,96,0],"size":[16,192,320],"id":"door","name":"door","is_door":true,"door_direction":"up","door_distance":260,"door_needs_key":true,"door_key_name":"red_key"},{"pos":[300,96,1184],"size":[16,192,2048],"id":"w1"},{"pos":[300,96,-1184],"size":[16,192,2048],"id":"w2"}"#;

/// A key lying about opens its door to the monster that takes it, and stays
/// with it; without the key, or with a lock, the door is a wall.
#[test]
fn a_key_opens_its_door_to_it() {
    let nodes = [r#"{"type":"path_node","pos":[100,96,0],"properties":{"type":"path_node","name":"N1","radius":32}}"#.to_string()];
    for (takes, lock, through) in [(true, false, true), (false, false, false), (true, true, false)] {
        let more = format!(
            r#"{CALM}{PACK},"awake":true,"patrol":true,"patrol_target":"N1","patrol_mode":"once"{}"#,
            if takes { r#","takes_keys":true"# } else { "" }
        );
        let key = pickup("K", [520, 0], r#""collect_type":"key","collect_key_name":"red_key""#);
        let mut things = vec![monster([560, 0], &more), key];
        things.extend(nodes.iter().cloned());
        let door = if lock { DOOR.replace(r#""is_door":true"#, r#""is_door":true,"door_locked":true"#) } else { DOOR.into() };
        let (mut w, mut s) = play(&things, &door);
        run(&mut s, &mut w, 14.0);
        assert_eq!(collected(&w, "K"), takes);
        assert_eq!(has(&w, "red_key"), takes as i64);
        let x = w.things.pos[w.things.row(find(&w, "M").unwrap()).unwrap()].x;
        assert_eq!(x < 260.0, through, "takes {takes} lock {lock}: {x}");
    }
}

/// It takes a weapon it has not got, loaded, and shoots with it: harder with
/// the shotgun, by its own Damage; and again only what it lacks.
#[test]
fn it_takes_up_a_weapon() {
    let more = format!(r#"{PACK},"uses_weapons":true,"limited_ammo":true,"ammo":0"#);
    let gun = r#""collect_type":"item","collect_item":"gun2""#;
    let things = [monster([250, 0], &more), pickup("G", [250, 30], gun), pickup("G2", [250, -30], gun)];
    let (mut w, mut s) = play(&things, "");
    run(&mut s, &mut w, 0.1);
    assert_eq!([collected(&w, "G"), collected(&w, "G2")].iter().filter(|c| **c).count(), 1);
    assert_eq!((has(&w, "gun2"), has(&w, "ammo")), (1, 8));
    assert!(said(&mut s).contains(&("OnPickup".into(), Some("gun2".into()))));
    run(&mut s, &mut w, 2.0);
    assert_eq!(hand(&w).as_deref(), Some("gun2"));
    // 10 with a pistol: 31 with this.
    assert_eq!((s.player_health(), has(&w, "ammo")), (69.0, 7));
    s.stop(&mut w);
    assert_eq!((has(&w, "gun2"), hand(&w)), (0, None));
}

/// With all three: the shotgun near, rockets further off, and the pistol,
/// which needs no ammo, once the shots are gone. A rocket blasts. Shells and
/// rockets are counted apart: of each it has its own.
#[test]
fn it_switches_by_distance_and_ammo() {
    for (x, ammo, rockets, want) in [
        (150, 9, 9, "gun2"),
        (150, 9, 0, "gun2"),
        (150, 0, 9, "gun1"),
        (700, 0, 9, "gun3"),
        (700, 9, 0, "gun2"),
        (700, 0, 0, "gun1"),
    ] {
        let all = format!(r#""inventory":{{"gun1":1,"gun2":1,"gun3":1,"rockets":{rockets}}},"uses_weapons":true"#);
        let more = format!(r#"{PACK},{all},"limited_ammo":true,"ammo":{ammo}"#);
        let (mut w, mut s) = play(&[monster([x, 0], &more)], "");
        let mut fired = false;
        for _ in 0..240 {
            run(&mut s, &mut w, TICK_DT * 1.5);
            fired |= hand(&w).is_some();
            if fired {
                break;
            }
        }
        assert_eq!(hand(&w).as_deref(), Some(want), "{x} {ammo} {rockets}");
        run(&mut s, &mut w, 1.4);
        assert!(s.player_health() < 100.0, "{want}");
        if want == "gun3" {
            assert_eq!((has(&w, "rockets"), has(&w, "ammo")), (rockets - 1, ammo));
            // 20 where it strikes, and the blast's.
            assert!(s.player_health() < 80.0, "{}", s.player_health());
            assert_eq!(s.gunfire.projectile_blasts, 1);
        }
    }
}

/// What it picked up last is not what it shoots with: near its enemy it stays
/// with the shotgun though it has just found the launcher, and takes that to
/// one who is further off though it has just found the shotgun.
#[test]
fn what_it_found_last_is_not_what_it_takes() {
    for (x, had, found, want) in [(150, "gun2", "gun3", "gun2"), (700, "gun3", "gun2", "gun3"), (600, "gun2", "gun3", "gun3")] {
        let more = format!(r#"{PACK},"inventory":{{"gun1":1,"{had}":1}},"uses_weapons":true,"limited_ammo":true,"ammo":9"#);
        let gun = pickup("G", [x, 20], &format!(r#""collect_type":"item","collect_item":"{found}""#));
        let (mut w, mut s) = play(&[monster([x, 0], &more), gun], "");
        for _ in 0..240 {
            run(&mut s, &mut w, TICK_DT * 1.5);
            if hand(&w).is_some() {
                break;
            }
        }
        assert!(collected(&w, "G"));
        assert_eq!(hand(&w).as_deref(), Some(want), "{x}: had {had}, found {found}");
    }
}

/// A launcher the map gives it without a word of rockets is loaded, as one it
/// finds is; what it finds more it takes, up to twenty, with or without the
/// launcher for them. All of them gone is not the same as not said.
#[test]
fn rockets_are_an_item() {
    let count = r#","uses_weapons":true,"limited_ammo":true,"ammo":5,"takes_ammo":true"#;
    let of = |inventory: &str| format!(r#"{CALM}{PACK}{count},"inventory":{{{inventory}}}"#);
    let box_of = |n: i32| pickup("B", [600, 30], &format!(r#""collect_type":"rockets","collect_value":{n}"#));
    let gun = pickup("G", [600, -30], r#""collect_type":"item","collect_item":"gun3""#);
    for (inventory, things, want) in [
        (r#""gun3":1"#, vec![], (1, 10)),
        (r#""gun3":1"#, vec![box_of(3)], (1, 13)),
        (r#""gun3":1,"rockets":18"#, vec![box_of(3)], (1, 20)),
        (r#""gun3":1,"rockets":20"#, vec![box_of(3)], (1, 20)),
        (r#""gun1":1"#, vec![box_of(3)], (0, 3)),
        (r#""gun1":1"#, vec![gun], (1, 10)),
    ] {
        let lies = !things.is_empty();
        let (mut w, mut s) = play(&[vec![monster([600, 0], &of(inventory))], things].concat(), "");
        run(&mut s, &mut w, 0.2);
        let has_now = (has(&w, "gun3"), has(&w, "rockets"));
        assert_eq!((has_now, has(&w, "ammo")), (want, 5), "{inventory}");
        assert_eq!(collected(&w, "B"), lies && find(&w, "B").is_some() && !inventory.contains("20"), "{inventory}");
        s.fire_input(&mut w, "M", "TakeItem", &format!("rockets {}", want.1));
        assert_eq!(has(&w, "rockets"), 0, "none left");
        s.stop(&mut w);
    }
}

/// A careful one fires no rocket at a friend's feet, nor with somebody in its
/// way: it takes something else for that shot.
#[test]
fn a_careful_one_minds_its_rockets() {
    let kit = r#","team":"1","inventory":{"gun1":1,"gun3":1},"uses_weapons":true,"damage":1"#;
    let other = |at: [i32; 2], more: &str| {
        monster(at, &format!("{CALM}{more}")).replace(r#""m","name":"M""#, r#""o","name":"O""#)
    };
    let friend = r#","team":"1""#;
    let shoots = |careful: bool, other: String| {
        let more = format!(r#"{PACK}{kit},"careful_fire":{careful}"#);
        let (mut w, mut s) = play(&[monster([700, 0], &more), other], "");
        for _ in 0..240 {
            run(&mut s, &mut w, TICK_DT * 1.5);
            if hand(&w).is_some() {
                break;
            }
        }
        hand(&w).unwrap_or_default()
    };
    for (careful, at, more, want) in [
        (false, [0, 150], friend, "gun3"),
        (true, [0, 150], friend, "gun1"),
        // Out of the blast's reach, and out of the way.
        (true, [0, 400], friend, "gun3"),
        // On the line: a friend anywhere, a stranger only near by.
        (true, [350, 20], friend, "gun1"),
        (true, [560, 0], "", "gun1"),
        (true, [150, 20], "", "gun3"),
    ] {
        assert_eq!(shoots(careful, other(at, more)), want, "{careful} {at:?} {more}");
    }
}

/// With none, one that looks for pickups goes and gets a weapon.
#[test]
fn it_goes_for_a_weapon() {
    let more = format!(r#"{CALM}{PACK},"uses_weapons":true,"seeks_pickups":true"#);
    let gun = |n: &str| format!(r#""collect_type":"item","collect_item":"{n}""#);
    let things = [monster([600, 0], &more), pickup("G", [900, 200], &gun("gun1")), pickup("Far", [1000, 700], &gun("gun2"))];
    let (mut w, mut s) = play(&things, "");
    run(&mut s, &mut w, 9.0);
    assert!(collected(&w, "G"));
    assert!(!collected(&w, "Far"), "one is enough to go out of its way for");
}

/// What Fio has a pickup for is left where it dies, once, and can be taken;
/// the rest stays with the body. Stop takes it all away.
#[test]
fn it_leaves_what_it_carried() {
    let kit = r#""inventory":{"gun2":1,"red_key":1,"gold":4},"limited_ammo":true,"ammo":5"#;
    for (drops, dead) in [(true, false), (false, false), (true, true)] {
        let more = format!(r#"{CALM}{PACK},{kit},"drops_items":{drops},"dead":{dead}"#);
        let (mut w, mut s) = play(&[monster([600, 0], &more)], "");
        let count = w.things.len();
        if !dead {
            run(&mut s, &mut w, 0.1);
            assert_eq!(w.things.len(), count);
            s.fire_input(&mut w, "M", "Kill", "");
        }
        run(&mut s, &mut w, 1.5);
        let left = drops && !dead;
        assert_eq!(w.things.len(), count + if left { 3 } else { 0 });
        assert_eq!((has(&w, "gun2"), has(&w, "gold")), (!left as i64, 4));
        if left {
            let y = w.things.pos[w.things.row(find(&w, "Dropped gun2").unwrap()).unwrap()].y;
            assert!(y < 40.0, "on the floor: {y}");
            let key = find(&w, "Dropped red_key").unwrap();
            let id = w.things.props[w.things.row(key).unwrap()].get("id").cloned();
            assert!(id.is_some_and(|v| v.as_str().is_some_and(|v| v.len() == 36)), "a UUID of its own");
        }
        s.stop(&mut w);
        assert_eq!(w.things.len(), count);
        assert_eq!((has(&w, "gun2"), has(&w, "ammo")), (1, 5));
    }
}

/// Saved with the game.
#[test]
fn a_save_keeps_what_it_carries() {
    let more = format!(r#"{CALM}{PACK},"inventory":{{"gold":3}}"#);
    let (mut w, mut s) = play(&[monster([600, 0], &more)], "");
    s.fire_input(&mut w, "M", "GiveItem", "red_key");
    s.fire_input(&mut w, "M", "TakeItem", "gold 2");
    let save = s.capture_save(&w, "m.json", "2026-01-01T00:00:00");
    s.stop(&mut w);
    let mut s = PlaySession::start(&mut w).unwrap();
    let plan = fio_format::savegame::plan(save, None, "m.json", false).expect("accepted");
    s.restore_save(&mut w, plan);
    assert_eq!((has(&w, "gold"), has(&w, "red_key")), (1, 1));
}

/// Hurt by another monster for the first time, it knows in that same tick
/// that this is not all the health it began with.
#[test]
fn it_knows_at_once_that_it_is_hurt() {
    let (mut w, _) = play(&[monster([600, 0], "")], "");
    let m = find(&w, "M").unwrap();
    let mut log = fio_sim::writes::WriteLog::default();
    assert_eq!(log.began(m, (100, 20)), (100, 20));
    log.about_to_change(m, (100, 20));
    w.set_thing_property(m, "health", Value::Int(37));
    log.about_to_change(m, (37, 20));
    assert_eq!(log.began(m, (37, 20)), (100, 20));
    log.changes_logged();
    assert_eq!(log.began(m, (37, 20)), (37, 20), "from here on the log is asked");
}

/// A flyer with Weapons on takes one up as a walker does, and has its mouth
/// where that has a pistol: for nothing, when it has nothing better.
#[test]
fn a_flyer_takes_up_weapons_too() {
    let flyer = |more: &str| {
        monster([500, 0], &format!(r#","monster_type":"flying"{PACK},"uses_weapons":true,"limited_ammo":true{more}"#))
            .replace(r#""sprite_width":128,"sprite_height":192"#, r#""sprite_width":160,"sprite_height":160"#)
    };
    let (mut w, mut s) = play(&[flyer(r#","ammo":0"#)], "");
    let mut most = 0;
    for _ in 0..240 {
        run(&mut s, &mut w, TICK_DT * 1.5);
        most = most.max(s.monsters.combat.projectiles.len());
    }
    assert!(most > 0, "its mouth needs no ammo");
    assert_eq!((hand(&w), get(&w, "M", "ammo")), (None, Some(Value::Int(0))));
    // The shotgun in its way.
    let gun = pickup("G", [400, 0], r#""collect_type":"item","collect_item":"gun2""#);
    let (mut w, mut s) = play(&[flyer(r#","ammo":8,"seeks_pickups":true"#), gun], "");
    run(&mut s, &mut w, 8.0);
    assert!(collected(&w, "G") && has(&w, "gun2") == 1);
    assert_eq!(hand(&w).as_deref(), Some("gun2"));
    assert!(s.player_health() < 100.0);
}
