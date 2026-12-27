//! The Cutscene Wizard: a session with it, the cutscene file and camera it
//! leaves, and that its actors leave no trace.

use crate::logic_graph_tests::Desk;
use fio_editor::Command;
use fio_json::Value;
use fio_world::ObjectRef;

const STAGE: &str = r#"{"version": 5, "brushes": [], "things": [
    {"type": "monster", "pos": [100, 0, 50], "io_connections": [], "properties": {"id": "t-guard", "name": "guard", "monster_type": "human"}},
    {"type": "light", "pos": [0, 128, 0], "io_connections": [], "properties": {"id": "t-lamp", "name": "lamp"}}]}"#;

/// A cutscene of the map `stage.json`.
const OF_STAGE: &str = r#"{"version": 2, "id": "c", "name": "The Meeting", "map": {"file": "stage.json"},
    "actors": [{"id": "t-guard", "name": "guard"}], "camera": [], "actor_tracks": {}, "events": []}"#;

fn saved(d: &Desk) -> String {
    fio_json::dumps_compact(&d.app.ed.level_data())
}

fn desk(tag: &str) -> Desk {
    let d = Desk::new(tag, STAGE);
    let images = d.app.root.join("assets/textures");
    std::fs::create_dir_all(&images).unwrap();
    std::fs::write(images.join("title.png"), b"x").unwrap();
    let _ = std::fs::remove_dir_all(d.app.root.join("cutscenes"));
    d
}

/// Actors, waypoints of the chosen one, camera shots and events.
fn counts(d: &Desk) -> [usize; 4] {
    let w = &d.app.ui.cutscene;
    let waypoints = w.actor.as_ref().map_or(0, |id| w.data.waypoint_labels(id).len());
    [w.data.actors.len(), waypoints, w.data.camera_labels().len(), w.data.event_labels().len()]
}

fn place(d: &Desk, id: &str) -> [f64; 3] {
    fio_app::cutscene_wizard::pose_of(&d.app.ed.world, id).unwrap().pos
}

#[test]
fn a_session_makes_a_cutscene_and_leaves_no_actor() {
    let mut d = desk("cutscene");
    d.app.ed.path = Some(d.app.root.join("maps/stage.json"));
    let before = saved(&d);
    d.app.cam.pos = [0.0, 64.0, 256.0];
    d.app.cam.yaw = -std::f32::consts::FRAC_PI_2;
    d.app.cam.pitch = 0.0;
    d.app.cam.fov_y = 90.0;
    d.app.open_cutscene_wizard();
    assert!(!d.app.cutscene_unsaved());
    let title = |d: &mut Desk| d.app.ui.cutscene.said().first().map(|s| s[0].clone());
    d.app.save_cutscene();
    assert_eq!(title(&mut d).as_deref(), Some("No keyframes"));
    d.app.add_cutscene_waypoint();
    assert_eq!(title(&mut d).as_deref(), Some("Waypoint"), "whose?");

    // An actor of its own, in two places a second apart.
    d.app.add_cutscene_actor();
    let actor = d.app.ui.cutscene.actor.clone().unwrap();
    d.app.add_cutscene_waypoint();
    let start = place(&d, &actor);
    let Some(ObjectRef::Thing(thing)) = d.app.ed.world.lookup_id(&actor) else { panic!() };
    let end = [64.0, 8.5, -32.0];
    d.app.edit_now(Command::SetThingPos { thing, pos: end });
    d.app.add_cutscene_waypoint();
    assert_eq!(counts(&d), [1, 2, 0, 0]);
    assert!(d.app.cutscene_unsaved());
    // The map's own guard; a lamp is no actor.
    for (id, actors) in [("t-lamp", 1), ("t-guard", 2)] {
        let o = d.app.ed.world.lookup_id(id).unwrap();
        d.app.edit_now(Command::Select(vec![o]));
        d.app.capture_cutscene_actors();
        assert_eq!(counts(&d)[0], actors, "{id}");
    }
    // It attacks the guard.
    d.app.choose_cutscene_actor(Some(actor.clone()), true);
    d.app.ui.cutscene.attack = true;
    d.app.ui.cutscene.target = "t-guard".into();
    d.app.add_cutscene_waypoint();
    let c = &d.app.ui.cutscene.data;
    assert!(c.waypoint_labels(&actor)[2].ends_with("ATTACK guard"), "{:?}", c.waypoint_labels(&actor));

    // Two shots, four seconds apart; a message, an input and a picture.
    d.app.add_cutscene_shot();
    d.app.cam.pos = [10.5, 70.0, 200.0];
    d.app.ui.cutscene.look_at = "t-guard".into();
    d.app.ui.cutscene.camera_time = 4.0;
    d.app.add_cutscene_shot();
    d.app.ui.cutscene.data.add_message(3.0, "message2", "Who goes \"there\"? \u{e9}");
    d.app.ui.cutscene.fill_io(1.25, "t-lamp", "TurnOff", "x");
    d.app.add_cutscene_io();
    let picture = |image: &str| {
        let text = format!(r#"{{"image": {image:?}, "duration": 1.0, "fade_in": 1.0, "fade_out": 2.0, "placement": "top_left", "size": 35}}"#);
        fio_json::parse(&text).unwrap().as_object().unwrap().clone()
    };
    d.app.ui.cutscene.fill_image(2.0, &picture("assets/textures/title.png"));
    d.app.add_cutscene_image();
    assert_eq!(counts(&d), [2, 3, 2, 4], "the attack is a fight");
    // None from outside the assets, and none that is not there.
    for image in ["", "/etc/x.png", "C:\\x.png", "http://x/y.png", "//host/x.png", "assets/../x.png", "assets/a.txt", "assets/textures/none.png"] {
        d.app.ui.cutscene.fill_image(0.0, &picture(image));
        d.app.add_cutscene_image();
        assert_eq!(counts(&d)[3], 4, "{image:?}");
        assert!(!d.app.ui.cutscene.said().is_empty(), "{image:?}");
    }

    // A preview moves the actor and the camera, and puts all of it back.
    let camera = d.app.cam.pos;
    let level = fio_json::dumps_compact(&d.app.ed.world.to_level());
    d.app.preview_cutscene(1.0);
    for (t, want) in [(0.0, start), (1.0, end)] {
        d.app.seek_cutscene_preview(t);
        let at = place(&d, &actor);
        assert!((0..3).all(|k| (at[k] - want[k]).abs() < 1e-4), "{t}: {at:?}, not {want:?}");
    }
    d.app.seek_cutscene_preview(0.5);
    let at = place(&d, &actor);
    assert!(at != start && at != end);
    d.app.seek_cutscene_preview(4.0);
    assert!((0..3).all(|k| (d.app.cam.pos[k] - [10.5, 70.0, 200.0][k]).abs() < 1e-3));
    d.app.stop_cutscene_preview();
    assert_eq!(d.app.cam.pos, camera);
    assert_eq!(fio_json::dumps_compact(&d.app.ed.world.to_level()), level);

    // Applied: the file, and a camera that plays it.
    let c = &mut d.app.ui.cutscene.data;
    (c.name, c.filename) = (" The Meeting ".into(), "scenes/meeting".into());
    (c.radius, c.trigger, c.once) = (96.5, 2, false);
    d.app.apply_cutscene();
    d.settle();
    let file = std::fs::read_to_string(d.app.root.join("cutscenes/meeting.json")).unwrap();
    let file = fio_json::parse(&file).unwrap();
    let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let len = |k: &str| file.get(k).unwrap().as_array().unwrap().len();
    assert_eq!((text(&file, "name").as_str(), len("actors"), len("camera")), ("The Meeting", 2, 2));
    let tracks = file.get("actor_tracks").unwrap().as_object().unwrap();
    assert!(tracks.get(&actor).is_some());
    let things = |d: &Desk| d.app.ed.level_data().get("things").unwrap().as_array().unwrap().clone();
    let last = things(&d).pop().unwrap();
    assert_eq!((things(&d).len(), text(&last, "type").as_str()), (3, "logic_camera"), "no actor in the map");
    let camera = last.get("properties").unwrap();
    assert_eq!((text(camera, "cutscene_file").as_str(), text(camera, "cutscene_trigger_mode").as_str()), ("cutscenes/meeting.json", "manual"));
    assert_eq!(camera.get("cutscene_trigger_radius").and_then(Value::as_f64), Some(96.5));

    // Applied again it is the same camera.
    d.app.apply_cutscene();
    d.settle();
    assert_eq!(things(&d).len(), 3);

    // Closing takes the actors out, and undo goes back to the map as it was.
    d.app.close_cutscene_wizard();
    assert!(!d.app.ui.cutscene.open, "nothing was unsaved");
    assert_eq!(d.app.ed.world.things.len(), 3);
    let with_camera = saved(&d);
    d.app.edit_now(Command::Undo);
    assert_eq!(saved(&d), before);

    // Opened again, on the camera's file.
    d.app.edit_now(Command::Redo);
    assert_eq!(saved(&d), with_camera);
    d.app.open_cutscene_wizard();
    d.settle();
    let c = &d.app.ui.cutscene.data;
    assert_eq!((c.name.as_str(), c.trigger, c.radius, c.once), ("The Meeting", 2, 96.5, false));
    let c = counts(&d);
    assert_eq!([c[0], c[2], c[3]], [2, 2, 4]);
}

/// The window drawn on every tab, a preview running and ended by an edit.
#[test]
fn the_preview_ends_when_the_map_is_edited() {
    let mut d = desk("cutscene-edit");
    d.app.open_cutscene_wizard();
    d.app.add_cutscene_actor();
    d.app.add_cutscene_waypoint();
    let id = d.app.ui.cutscene.actor.clone().unwrap();
    let Some(ObjectRef::Thing(thing)) = d.app.ed.world.lookup_id(&id) else { panic!() };
    let home = d.app.ed.world.things.pos[d.app.ed.world.things.row(thing).unwrap()].to_array();
    d.app.edit_now(Command::SetThingPos { thing, pos: [500.0, 0.0, 0.0] });
    d.app.add_cutscene_waypoint();
    for tab in 0..4 {
        d.app.ui.cutscene.tab = tab;
        d.settle();
    }
    let x = |d: &Desk| d.app.ed.world.things.pos[d.app.ed.world.things.row(thing).unwrap()].x;
    d.app.preview_cutscene(1.0);
    d.app.seek_cutscene_preview(0.25);
    d.settle();
    assert!(x(&d) != 500.0 && x(&d) != home[0]);
    d.app.edit(Command::Select(Vec::new()));
    d.settle();
    assert_eq!(x(&d), 500.0);
    assert!(d.app.ui.cutscene.previewing().is_none());
    // Unsaved: it asks.
    d.app.close_cutscene_wizard();
    assert!(d.app.ui.cutscene.open);
    assert_eq!(d.app.ui.cutscene.said()[0][0], "close");
}

/// A cutscene of another map is asked about, and one that is none refused.
#[test]
fn files_that_do_not_fit_are_told() {
    let mut d = desk("cutscene-load");
    d.app.ed.path = Some(d.app.root.join("maps/other.json"));
    let dir = d.app.root.join("cutscenes");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.json"), OF_STAGE).unwrap();
    std::fs::write(dir.join("b.json"), "{}").unwrap();
    d.app.open_cutscene_wizard();
    d.app.load_cutscene("cutscenes/a.json");
    let said = d.app.ui.cutscene.said();
    assert!(said[0][1].starts_with("This cutscene was created for 'stage.json', but the current map is 'other.json'."), "{said:?}");
    d.app.load_cutscene("cutscenes/b.json");
    assert_eq!(d.app.ui.cutscene.said()[0][0], "Invalid cutscene");
    d.app.load_cutscene("cutscenes/none.json");
    assert_eq!(d.app.ui.cutscene.said()[0][0], "Load failed");
}
