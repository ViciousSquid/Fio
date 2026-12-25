//! A portal's "Rim gives light" and "Light comes through" as the map keeps
//! them: undone, saved and loaded; and in Play, what they put in the picture.
//! (What the lights are: `portal_lights`.)

use fio_app::scene::Scene;
use fio_editor::{default_registry, Command, Editor, Outcome};
use fio_entities::EntityContext;
use fio_json::{Map, Value};
use fio_sim::session::{Held, PlaySession};
use fio_world::World;

const ROOMS: &str = r#"{"version": 5,
    "brushes": [{"id": "floor", "pos": [0, -8, 0], "size": [8192, 16, 8192]}],
    "things": [
        {"type": "playerstart", "pos": [0, 48, 200], "properties": {"id": "start", "primary": true}},
        {"type": "portal", "pos": [0, 80, 0], "properties": {"id": "near", "name": "near", "portal_target": "far", "active": true, "color": [255, 128, 0]}},
        {"type": "portal", "pos": [3000, 80, 0], "properties": {"id": "far", "name": "far", "portal_target": "near", "active": true}},
        {"type": "light", "pos": [3000, 120, 150], "properties": {"id": "lamp", "intensity": 2.0, "radius": 600}}]}"#;

fn editor() -> Editor {
    Editor::load_doc(
        &fio_json::parse(ROOMS).unwrap(),
        default_registry(None),
        EntityContext::deterministic(),
        || "2026-01-01T00:00:00".into(),
    )
    .unwrap()
}

fn level(ed: &Editor) -> String {
    fio_json::dumps_compact(&ed.level_data())
}

/// The options set as the form sets them.
fn lit(p: &mut Map) {
    for (k, v) in [
        ("rim_light", Value::Bool(true)),
        ("rim_light_strength", Value::Float(1.5)),
        ("rim_light_reach", Value::Float(320.0)),
        ("light_through", Value::Bool(true)),
        ("light_through_strength", Value::Float(0.5)),
        ("light_through_reach", Value::Float(1024.0)),
    ] {
        p.insert(k, v);
    }
}

#[test]
fn they_are_undone_saved_and_loaded() {
    let mut ed = editor();
    let before = level(&ed);
    assert!(!before.contains("rim_light") && !before.contains("light_through"));
    let row = (0..ed.world.things.len())
        .find(|&r| &*ed.world.things.ids[r] == "near")
        .unwrap();
    let mut props = ed.world.things.props[row].clone();
    lit(&mut props);
    let set = Command::SetThingProps {
        thing: ed.world.things.handle(row),
        label: "Change Portal".into(),
        props: props.clone(),
    };
    assert!(matches!(ed.apply(&set), Outcome::Changed(_)));
    let after = level(&ed);
    assert!(ed.undo());
    assert_eq!(level(&ed), before);
    assert!(ed.redo());
    assert_eq!(level(&ed), after);
    let again = World::from_level(&fio_json::parse(&after).unwrap()).unwrap();
    let kept = &again.things.props[row];
    let mut want = Map::new();
    lit(&mut want);
    for (k, v) in want.iter() {
        assert_eq!(kept.get(k), Some(v), "{k}");
    }
}

/// The rims lit and the beams, after `frames` in which the picture of the
/// near portal was drawn, or not.
fn play(
    w: &mut World,
    s: &mut PlaySession,
    scene: &mut Scene,
    frames: usize,
    seen: bool,
) -> [usize; 2] {
    for _ in 0..frames {
        s.tick(w, Held::default());
        scene.sync(w, &[]);
        scene.sync_portals(w, Some(s));
        scene.sprites.portal_views = vec![(0, 1)];
        scene.portals_in_view.clear();
        scene.portals_in_view.extend(seen.then_some(0));
        scene.sync_portal_lights(Some(s), [0.0, 80.0, 200.0]);
    }
    let beams = scene.lights.iter();
    let beams = beams.filter(|l| fio_app::portal_lights::is_portal(&l.row));
    [scene.portal_lights.rims.len(), beams.count()]
}

#[test]
fn off_is_nothing_and_on_is_a_light_while_it_may_be_seen() {
    for on in [false, true] {
        let mut w = World::from_level(&fio_json::parse(ROOMS).unwrap()).unwrap();
        let near = (0..w.things.len()).find(|&r| &*w.things.ids[r] == "near");
        if on {
            lit(&mut w.things.props[near.unwrap()]);
        }
        let mut s = PlaySession::start(&mut w).unwrap();
        let mut scene = Scene::new();
        let mut run = |frames, seen| {
            let lights = play(&mut w, &mut s, &mut scene, frames, seen);
            let sent = (scene.portal_lights.version, scene.lights_version);
            (lights, sent)
        };
        if !on {
            let (lights, sent) = run(3, false);
            assert_eq!((lights, sent.0), ([0, 0], 0));
            assert_eq!(run(40, true), ([0, 0], sent), "nothing is sent anew");
            continue;
        }
        assert_eq!(run(40, true).0, [1, 1]);
        // Out of sight: the rim gives none, and what came through stays.
        assert_eq!(run(40, false).0, [0, 1]);
        let (lights, sent) = run(40, true);
        assert_eq!(lights, [1, 1]);
        assert_eq!(
            run(40, true),
            ([1, 1], sent),
            "at rest nothing is sent anew"
        );
    }
}
