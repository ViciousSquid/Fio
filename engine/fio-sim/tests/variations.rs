//! What a map has in more than one way (`fio_sim::variations`), and what the
//! shipped CTF_Tunnel has in the flag modes only.

use fio_sim::session::PlaySession;
use fio_world::World;

fn map() -> World {
    let prop = |n: usize| {
        format!(
            r#"{{"type": "prop", "pos": [{n}, 0, 0], "properties": {{"name": "p{n}", "model_path": "green",
            "gui_faces": [{{"phosphor": "amber", "page": "{n}"}}],
            "variations": [{{"dice": "Chairs", "sides": [{{}}, {{"model_path": "orange"}}, {{"model_path": "cream"}}]}},
            {{"dice": "Mail", "deal": ["gui_faces"]}},
            {{"dice": "Screens", "sides": [{{"gui_phosphor": "green"}}, {{}}]}}]}}}}"#
        )
    };
    let props: Vec<String> = (0..5).map(prop).collect();
    let start = r#"{"type": "playerstart", "pos": [0, 80, 0], "properties": {}}"#;
    let text = format!(
        r#"{{"version": 5, "brushes": [], "things": [{start}, {}]}}"#,
        props.join(",")
    );
    World::from_level(&fio_json::parse(&text).unwrap()).unwrap()
}

fn seen(w: &World) -> Vec<(String, String)> {
    let props = w
        .things
        .props
        .iter()
        .filter(|p| p.contains_key("model_path"));
    props
        .map(|p| {
            (
                format!("{:?}", p.get("model_path")),
                format!("{:?}", p.get("gui_faces")),
            )
        })
        .collect()
}

#[test]
fn a_map_is_another_each_time_and_as_it_was_after() {
    let mut w = map();
    let made = seen(&w);
    let s = PlaySession::start(&mut w).unwrap();
    assert_eq!(seen(&w), made, "no roll: as it was made");
    s.stop(&mut w);
    let (mut models, mut greens, mut hands) = (Vec::new(), Vec::new(), Vec::new());
    for roll in 0..60 {
        w.play_roll = Some(roll);
        let s = PlaySession::start(&mut w).unwrap();
        let now = seen(&w);
        assert!(now.iter().all(|p| p.0 == now[0].0), "one throw for all");
        let green = |p: &(String, String)| p.1.contains("green");
        assert!(now.iter().all(|p| green(p) == green(&now[0])));
        let pages: Vec<String> = now.iter().map(|p| p.1.replace("green", "amber")).collect();
        let (mut a, mut b) = (
            pages.clone(),
            made.iter().map(|p| p.1.clone()).collect::<Vec<_>>(),
        );
        (a.sort(), b.sort());
        assert_eq!(a, b, "none lost, none twice");
        models.push(now[0].0.clone());
        greens.push(green(&now[0]).to_string());
        hands.push(pages.join(""));
        s.stop(&mut w);
        assert_eq!(seen(&w), made, "Stop puts it back");
    }
    for (all, least) in [(&mut models, 3), (&mut greens, 2), (&mut hands, 30)] {
        all.sort();
        all.dedup();
        assert!(all.len() >= least, "{}", all.len());
    }
}

#[test]
fn the_sides_signs_are_there_in_the_flag_modes_alone() {
    let root = fio_sim::assets::default_project_root();
    let text = std::fs::read_to_string(root.join("maps/CTF_Tunnel.json")).unwrap();
    let mut w = World::from_level(&fio_json::parse(&text).unwrap()).unwrap();
    let mut s = PlaySession::start(&mut w).unwrap();
    let hidden = |w: &World| {
        let on = |r: &fio_json::Map| r.get("hidden").is_some_and(|v| v.truthy());
        let name = |r: &fio_json::Map| format!("{:?}{:?}", r.get("name"), r.get("texture"));
        let all = w.brushes.records.iter().chain(w.things.props.iter());
        let signs = all.filter(|r| {
            let n = name(r);
            [
                "sign west",
                "sign east",
                "number plate",
                "ts_arrow",
                "dn_band",
            ]
            .iter()
            .any(|k| n.contains(k))
        });
        let signs: Vec<bool> = signs.map(on).collect();
        assert!(signs.len() > 20, "{}", signs.len());
        (signs.iter().all(|h| *h), signs.iter().any(|h| *h))
    };
    for (relay, all) in [("Flags off", (true, true)), ("Flags on", (false, false))] {
        s.fire_input(&mut w, relay, "Trigger", "");
        for _ in 0..3 {
            s.step(&mut w, &Default::default());
        }
        assert_eq!(hidden(&w), all, "{relay}");
    }
}

#[test]
fn dm_retro_hangs_one_of_its_three_buntings() {
    let root = fio_sim::assets::default_project_root();
    let text = std::fs::read_to_string(root.join("maps/DM_Retro.json")).unwrap();
    let mut w = World::from_level(&fio_json::parse(&text).unwrap()).unwrap();
    let mut seen = std::collections::BTreeSet::new();
    for roll in 0..12 {
        w.play_roll = Some(roll);
        let s = PlaySession::start(&mut w).unwrap();
        let of = |p: &fio_json::Map| {
            p.get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string()
        };
        let all = w
            .things
            .props
            .iter()
            .filter(|p| of(p).starts_with("Bunting/"));
        let there = all.filter(|p| !p.get("hidden").is_some_and(|v| v.truthy()));
        let kinds: std::collections::BTreeSet<String> = there
            .map(|p| of(p).split(' ').next().unwrap().to_string())
            .collect();
        assert_eq!(kinds.len(), 1, "{roll}: {kinds:?}");
        println!("{roll} {kinds:?}");
        seen.extend(kinds);
        s.stop(&mut w);
    }
    assert_eq!(seen.len(), 3, "{seen:?}");
}

/// Its carpets, its squid, its lift doors and its screens are orange together
/// or avocado together, at three times of day.
#[test]
fn dm_retro_is_of_one_colour_throughout() {
    let root = fio_sim::assets::default_project_root();
    let text = std::fs::read_to_string(root.join("maps/DM_Retro.json")).unwrap();
    let made = fio_json::parse(&text).unwrap();
    let mut w = World::from_level(&made).unwrap();
    let (mut looks, mut skies) = (
        std::collections::BTreeSet::new(),
        std::collections::BTreeSet::new(),
    );
    for roll in 0..12 {
        w.play_roll = Some(roll);
        let s = PlaySession::start(&mut w).unwrap();
        let mut now = String::new();
        for b in &w.brushes.records {
            now += &fio_json::dumps_compact(b.get("geometry").unwrap_or(&fio_json::Value::Null));
        }
        let mut squids = std::collections::BTreeSet::new();
        for p in &w.things.props {
            let is = |k: &str| p.get(k).and_then(|v| v.as_str()).unwrap_or("");
            if is("texture").starts_with("tt_medal") {
                squids.insert(is("texture").contains("green"));
            }
            if is("name").starts_with("Terminal ") {
                let faces = fio_json::dumps_compact(p.get("gui_faces").unwrap());
                squids.insert(faces.contains("\"green\""));
            }
            if p.get("hd_sun_azimuth").is_some() {
                skies.insert(is("sky_image").to_string());
            }
        }
        let orange = now.contains("carpet_pile_orange") || now.contains("steel_orange");
        let green = now.contains("carpet_pile_avocado") && now.contains("steel_avocado");
        assert_ne!(orange, green, "{roll}");
        assert_eq!(squids, [green].into(), "{roll}");
        looks.insert(green);
        s.stop(&mut w);
    }
    assert_eq!((looks.len(), skies.len()), (2, 3), "{skies:?}");
    let back = |w: &World| {
        let all = w.brushes.records.iter().filter_map(|b| b.get("geometry"));
        all.map(fio_json::dumps_compact).collect::<String>()
    };
    assert_eq!(back(&w), back(&World::from_level(&made).unwrap()));
}
