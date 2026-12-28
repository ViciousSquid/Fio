//! LogicSwap: what its list says, how a look is picked, and what one makes
//! of an object.

use fio_dice::Random;
use fio_json::{Map, Value};
use fio_logic::swap::{outputs_of, wrong_condition, Swap};
use fio_logic::StateValue;

fn map(text: &str) -> Map {
    fio_json::parse(text).unwrap().as_object().unwrap().clone()
}

fn swap(rest: &str, looks: &str) -> Swap {
    Swap::of(&map(&format!(r#"{{"looks":[{looks}]{rest}}}"#)))
}

const TWO: &str = r#"{"name":"Orange"},{"name":"Avocado","rows":[
    {"what":"model","from":"Bin_orange.obj","to":"assets/models/Bin_avocado.obj"},
    {"what":"texture","from":"carpet_orange.webp","to":"carpet_avocado.webp"},
    {"what":"cable","from":"orange_green","to":"vintage"},
    {"what":"show","to":"g"}]}"#;

fn changed(s: &Swap, look: Option<usize>, kind: &str, made: &str, now: &str) -> Map {
    let (made, mut now) = (map(made), map(now));
    for (k, v) in s.changes(look, kind, |k| made.get(k).cloned(), &now.clone()) {
        match v {
            Some(v) => drop(now.insert(k, v)),
            None => drop(now.remove(k)),
        }
    }
    now
}

#[test]
fn a_row_changes_only_what_matches_it_and_restore_gives_it_back() {
    let s = swap("", TWO);
    let bin = r#"{"type":"prop_physics","model_path":"assets\\models\\Bin_orange.obj","x":1}"#;
    let green = changed(&s, Some(1), "prop", bin, bin);
    let path = |m: &Map| m.get("model_path").unwrap().as_str().unwrap().to_string();
    assert_eq!(path(&green), "assets/models/Bin_avocado.obj");
    // The first look has no rows: as made.
    let green = fio_json::dumps_compact(&Value::Object(green));
    for look in [Some(0), None] {
        assert_eq!(changed(&s, look, "prop", bin, &green), map(bin));
    }
    let chair = r#"{"type":"prop_physics","model_path":"chair.obj"}"#;
    assert_eq!(changed(&s, Some(1), "prop", chair, chair), map(chair));
    // Another swap's change of what is not this one's stays.
    let mug = r#"{"type":"prop","model_path":"mug_red.obj"}"#;
    assert_eq!(changed(&s, Some(0), "prop", chair, mug), map(mug));

    let flags = r#"{"type":"path_node","cable_look":"bunting","cable_bunting":"orange_green"}"#;
    let got = changed(&s, Some(1), "pathnode", flags, flags);
    assert_eq!(got.get("cable_bunting").unwrap().as_str(), Some("vintage"));
    assert_eq!(got.get("cable_look").unwrap().as_str(), Some("bunting"));
    assert_eq!(s.groups(), ["g"]);
    assert_eq!(
        [0, 1].map(|i| s.shows(Some(i), "g")),
        [Some(false), Some(true)]
    );
    assert_eq!(s.shows(None, "g"), None);
}

#[test]
fn a_brushs_faces_are_changed_but_for_the_tools() {
    let s = swap("", TWO);
    let plain = r#"{"textures":{"top":"carpet_orange.webp","down":"wood.png"}}"#;
    let got = changed(&s, Some(1), "brush", plain, plain);
    let faces = got.get("textures").unwrap();
    let face = |k: &str| faces.get(k).unwrap().as_str().unwrap().to_string();
    assert_eq!(
        [face("top"), face("down")],
        ["carpet_avocado.webp", "wood.png"]
    );

    let any = swap(
        "",
        r#"{"rows":[{"what":"texture","from":"","to":"red.png"}]}"#,
    );
    let cut = r#"{"geometry":{"planes":[{"texture":"a.png"},{"texture":"tools/nodraw.png"},{}]}}"#;
    let got = changed(&any, Some(0), "brush", cut, cut);
    let planes = got.get("geometry").unwrap().get("planes").unwrap();
    let of: Vec<_> = (planes.as_array().unwrap().iter())
        .map(|p| p.get("texture").and_then(Value::as_str))
        .collect();
    assert_eq!(of, [Some("red.png"), Some("tools/nodraw.png"), None]);
    // And no face is given a tool's.
    let tool = swap("", r#"{"rows":[{"what":"texture","to":"tools/clip.png"}]}"#);
    assert_eq!(changed(&tool, Some(0), "brush", plain, plain), map(plain));
}

#[test]
fn a_look_whose_condition_is_so_is_picked_before_the_rest() {
    let s = swap(
        "",
        r#"{"name":"a","chance":2},{"name":"b"},{"name":"c","when":"Story.visits >= 1"},{"name":"d","when":"Story.gone == 1"}"#,
    );
    let visits = |n: i64| {
        s.chances(|store, key| ((store, key) == ("Story", "visits")).then_some(StateValue::Int(n)))
    };
    assert_eq!(visits(0), [2.0, 1.0, 0.0, 0.0]);
    assert_eq!(visits(3), [0.0, 0.0, 1.0, 0.0]);
    assert_eq!(s.chances(|_, _| None), [2.0, 1.0, 0.0, 0.0], "no such key");
    assert!(wrong_condition("Story.visits >= 1").is_none() && wrong_condition(" ").is_none());
    for bad in ["visits", "visits >= 1", ".x == 1", "a.b =="] {
        assert!(wrong_condition(bad).is_some(), "{bad}");
    }
}

#[test]
fn looks_are_drawn_dealt_and_gone_through() {
    let looks = r#"{"name":"a","chance":2},{"name":"b"},{"name":"never","chance":0}"#;
    let mut from = Random::new(7);
    let odds = [2.0, 1.0, 0.0];
    let count = |of: &[Option<usize>], i: usize| of.iter().filter(|l| **l == Some(i)).count();

    let one = swap("", looks);
    let got = one.draw(5, &[], &odds, &mut from);
    assert!(got.iter().all(|l| *l == got[0] && l.is_some()));
    let each = swap(r#","pick":"each""#, looks).draw(3000, &[], &odds, &mut from);
    assert!((1900..2100).contains(&count(&each, 0)) && count(&each, 2) == 0);
    // Dealt: exactly as many as the chances say.
    let deal = swap(r#","pick":"deal""#, looks).draw(9, &[], &odds, &mut from);
    assert_eq!([0, 1, 2].map(|i| count(&deal, i)), [6, 3, 0]);

    let other = swap(r#","no_repeat":true"#, looks);
    let mut now = vec![None];
    for _ in 0..20 {
        let next = other.draw(1, &now, &odds, &mut from);
        assert_ne!(next, now);
        now = next;
    }
    // Where there is but one, it is that one again.
    assert_eq!(
        other.draw(1, &[Some(0)], &[1.0, 0.0, 0.0], &mut from),
        [Some(0)]
    );
    let next = |now| one.after(now, &odds);
    assert_eq!(
        [next(None), next(Some(0)), next(Some(1))],
        [Some(0), Some(1), Some(0)]
    );
    assert_eq!(one.after(None, &[]), None);
    assert_eq!(
        ["B", "2", "3.0", "4", "0", ""].map(|t| one.named(t)),
        [Some(1), Some(1), Some(2), None, None, None]
    );
}

#[test]
fn what_its_targets_have_is_written_and_read_again() {
    for (rest, now) in [
        ("", vec![Some(1); 3]),
        ("", vec![None; 3]),
        (r#","pick":"deal""#, vec![Some(1), None, Some(0)]),
    ] {
        let s = swap(rest, TWO);
        let mut props = Map::new();
        if let (key, Some(v)) = s.written(&now) {
            props.insert(key, v);
        }
        assert_eq!(s.now(&props, 3), now);
    }
    let of = |pick: &str| {
        outputs_of(&map(&format!(
            r#"{{"type":"logic_swap","pick":"{pick}","looks":[{{}},{{}}]}}"#
        )))
    };
    assert_eq!(of("one"), ["OnSwapped_1", "OnSwapped_2"]);
    assert!(of("each").is_empty());
}
