//! The Cutscene Wizard against Python's (`tests/diff/fixtures/cutscene_wizard`,
//! written by `diff/python/emit_cutscene_wizard_fixtures.py`): the same
//! session gives the same lists, messages, preview, cutscene file and
//! camera; and the actors leave no trace.

use crate::logic_graph_tests::Desk;
use fio_editor::Command;
use fio_json::Value;
use fio_world::ObjectRef;

fn fixture() -> Value {
    let p = fio_diff::workspace_root().join("tests/diff/fixtures/cutscene_wizard/session.json");
    fio_json::parse_bytes(&std::fs::read(p).unwrap()).unwrap()
}

fn text<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

fn num(v: &Value, k: &str) -> f64 {
    v.get(k).and_then(Value::as_f64).unwrap_or(0.0)
}

fn floats(v: &Value) -> [f64; 3] {
    let a = v.as_array().unwrap();
    std::array::from_fn(|i| a[i].as_f64().unwrap())
}

fn strings(v: &Value, k: &str) -> Vec<String> {
    v.get(k).and_then(Value::as_array).map(|a| a.iter().map(|s| s.as_str().unwrap().to_string()).collect()).unwrap_or_default()
}

fn saved(d: &Desk) -> String {
    fio_json::dumps_compact(&d.app.ed.level_data())
}

/// The fixture's ids for this run's own.
struct Ids(Vec<(String, String)>);

impl Ids {
    fn here(&self, id: &str) -> String {
        self.0.iter().find(|i| i.0 == id).map_or(id.to_string(), |i| i.1.clone())
    }
    fn there(&self, text: &str) -> String {
        self.0.iter().fold(text.to_string(), |t, (theirs, ours)| t.replace(ours, theirs))
    }
}

fn desk(tag: &str, level: &Value) -> Desk {
    let d = Desk::new(tag, &fio_json::dumps_compact(level));
    let images = d.app.root.join("assets/textures");
    std::fs::create_dir_all(&images).unwrap();
    for f in ["title.png", "b.jpg"] {
        std::fs::write(images.join(f), b"x").unwrap();
    }
    let _ = std::fs::remove_dir_all(d.app.root.join("cutscenes"));
    d
}

fn check(at: &str, d: &mut Desk, want: &Value, stale: bool) {
    let unsaved = d.app.cutscene_unsaved();
    assert_eq!(Some(unsaved), want.get("unsaved").and_then(Value::as_bool), "{at}");
    let w = &d.app.ui.cutscene;
    let c = &w.data;
    let actors: Vec<String> = c.actors.iter().map(|a| c.actor_label(a)).collect();
    assert_eq!(actors, strings(want, "actors"), "{at}");
    let chosen = w.actor.as_ref().map(|id| c.waypoint_labels(id)).unwrap_or_default();
    assert_eq!(chosen, strings(want, "waypoints"), "{at}");
    assert_eq!(c.camera_labels(), strings(want, "camera"), "{at}");
    assert_eq!(c.event_labels(), strings(want, "events"), "{at}");
    if !stale {
        // Python's summary waits for the next change after a camera's.
        assert_eq!(c.summary(), text(want, "summary"), "{at}");
        assert_eq!((w.waypoint_time, w.camera_time), (num(want, "waypoint_time"), num(want, "camera_time")), "{at}");
    }
}

#[test]
fn a_session_makes_pythons_cutscene() {
    let f = fixture();
    let mut d = desk("cutscene", f.get("level").unwrap());
    d.app.ed.path = Some(d.app.root.join("maps/stage.json"));
    let before = saved(&d);
    d.app.cam.pos = [0.0, 64.0, 256.0];
    d.app.cam.yaw = -std::f32::consts::FRAC_PI_2;
    d.app.cam.pitch = 0.0;
    d.app.cam.fov_y = 90.0;
    let mut ids = Ids(Vec::new());
    let mut theirs = f.get("file").and_then(Value::as_str).and_then(|t| fio_json::parse(t).ok()).unwrap();
    let mut spawned = theirs.get("actors").unwrap().as_array().unwrap().iter().filter(|a| a.get("spawn").is_some());
    d.app.open_cutscene_wizard();
    for (n, s) in f.get("steps").unwrap().as_array().unwrap().iter().enumerate() {
        let what = text(s, "do");
        let at = format!("step {n} ({what})");
        let a = &mut d.app;
        match what {
            "open" => {}
            "save" => a.save_cutscene(),
            "actor" => {
                a.add_cutscene_actor();
                let ours = a.ui.cutscene.actor.clone().unwrap();
                ids.0.push((text(spawned.next().unwrap(), "id").into(), ours));
            }
            "waypoint" => {
                let w = &mut a.ui.cutscene;
                w.attack = s.get("attack").is_some();
                w.target = ids.here(text(s, "target"));
                a.add_cutscene_waypoint();
            }
            "move" => {
                let Some(ObjectRef::Thing(thing)) = a.ed.world.lookup_id(&ids.here(text(s, "id"))) else { panic!() };
                a.edit_now(Command::SetThingPos { thing, pos: floats(s.get("pos").unwrap()) });
            }
            "capture" | "exact" => {
                let chosen = strings(s, "select").iter().map(|id| a.ed.world.lookup_id(&ids.here(id)).unwrap()).collect::<Vec<_>>();
                a.edit_now(Command::Select(chosen));
                if what == "capture" {
                    a.capture_cutscene_actors();
                } else {
                    a.ui.cutscene.fill_exact(num(s, "time"));
                    a.add_cutscene_exact();
                }
            }
            "choose" => a.choose_cutscene_actor(Some(ids.here(text(s, "id"))), true),
            "look" => {
                a.cam.pos = floats(s.get("pos").unwrap()).map(|v| v as f32);
                a.cam.yaw = num(s, "yaw").to_radians() as f32;
                a.cam.pitch = num(s, "pitch").to_radians() as f32;
                continue;
            }
            "camera" => {
                let w = &mut a.ui.cutscene;
                w.look_at = ids.here(text(s, "look_at"));
                w.teleport = s.get("teleport").is_some();
                if s.get("time").is_some() {
                    w.camera_time = num(s, "time");
                }
                a.add_cutscene_shot();
            }
            "camera_time" => {
                a.ui.cutscene.data.set_shot_time(num(s, "row") as usize, num(s, "time"));
            }
            "message" => a.ui.cutscene.data.add_message(num(s, "time"), text(s, "line"), text(s, "text")),
            "io" => {
                let o = a.ed.world.lookup_id(text(s, "target")).unwrap();
                let mut names = fio_app::logic_graph::input_names(&a.ed.world, o);
                names.sort();
                assert_eq!(names, strings(s, "names"));
                a.ui.cutscene.fill_io(num(s, "time"), text(s, "target"), text(s, "input"), text(s, "parameter"));
                a.add_cutscene_io();
            }
            "image" => {
                a.ui.cutscene.fill_image(num(s, "time"), s.as_object().unwrap());
                a.add_cutscene_image();
            }
            "remove_waypoint" => {
                a.ui.cutscene.choose_waypoint(num(s, "row") as usize);
                a.remove_cutscene_waypoint();
            }
            "previewed" => {
                let camera = a.cam.pos;
                let level = fio_json::dumps_compact(&a.ed.world.to_level());
                a.preview_cutscene(1.0);
                for p in f.get("poses").unwrap().as_array().unwrap() {
                    a.seek_cutscene_preview(num(p, "time"));
                    let (now, end) = a.ui.cutscene.previewing().unwrap();
                    assert_eq!(format!("{now:.2}s / {end:.2}s"), text(p, "label"));
                    for (id, want) in p.get("actors").unwrap().as_object().unwrap().iter() {
                        let pose = fio_app::cutscene_wizard::pose_of(&a.ed.world, &ids.here(id.as_str())).unwrap();
                        let want = want.as_array().unwrap();
                        for (x, y) in pose.pos.iter().zip(floats(&want[0])) {
                            assert!((x - y).abs() < 1e-4, "{id:?} at {now}");
                        }
                        assert!((pose.yaw - want[1].as_f64().unwrap()).abs() < 1e-9);
                    }
                    let want = p.get("camera").unwrap().as_array().unwrap();
                    for (x, y) in a.cam.pos.iter().zip(floats(&want[0])) {
                        assert!((*x as f64 - y).abs() < 1e-3, "the camera at {now}");
                    }
                    let turned = [a.cam.yaw, a.cam.pitch].map(|v| (v as f64).to_degrees());
                    for (x, y) in turned.iter().zip(&want[1..3]) {
                        assert!((x - y.as_f64().unwrap()).abs() < 1e-3, "the camera at {now}");
                    }
                    assert_eq!(a.cam.fov_y as f64, want[3].as_f64().unwrap());
                }
                a.stop_cutscene_preview();
                assert_eq!(a.cam.pos, camera);
                assert_eq!(fio_json::dumps_compact(&a.ed.world.to_level()), level, "all of it put back");
            }
            "apply" => {
                let c = &mut a.ui.cutscene.data;
                (c.name, c.filename) = (text(s, "name").into(), text(s, "filename").into());
                (c.radius, c.trigger, c.once) = (num(s, "radius"), num(s, "trigger") as usize, false);
                a.apply_cutscene();
            }
            other => panic!("step '{other}'"),
        }
        let want: Vec<Vec<String>> = s
            .get("said")
            .and_then(Value::as_array)
            .map(|a| a.iter().map(|m| m.as_array().unwrap().iter().map(|t| t.as_str().unwrap().into()).collect()).collect())
            .unwrap_or_default();
        assert_eq!(d.app.ui.cutscene.said().iter().map(|m| m.to_vec()).collect::<Vec<_>>(), want, "{at}");
        check(&at, &mut d, s.get("view").unwrap(), matches!(what, "camera"));
        d.settle();
    }

    // The file, to the letter but for the cutscene's own new id.
    let ours = std::fs::read_to_string(d.app.root.join("cutscenes/meeting.json")).unwrap();
    let mut ours = fio_json::parse(&ids.there(&ours)).unwrap();
    for v in [&mut ours, &mut theirs] {
        let Value::Object(m) = v else { panic!() };
        assert_eq!(text(&Value::Object(m.clone()), "id").len(), 36);
        m.insert("id", Value::Null);
    }
    let lines = |v: &Value| fio_json::dumps_indent(v, 2);
    assert_eq!(lines(&ours), lines(&theirs));

    // The camera, and no actor in the map.
    let level = d.app.ed.level_data();
    let mut ours = level.get("things").unwrap().as_array().unwrap().last().unwrap().clone();
    let mut want = f.get("things").unwrap().as_array().unwrap().last().unwrap().clone();
    assert_eq!(level.get("things").unwrap().as_array().unwrap().len(), 3);
    for v in [&mut ours, &mut want] {
        let Some(Value::Object(p)) = v.as_object_mut().unwrap().get_mut("properties") else { panic!() };
        p.insert("id", Value::Null);
        p.sort_keys();
        v.as_object_mut().unwrap().sort_keys();
    }
    assert_eq!(lines(&ours), lines(&want));

    // Applied again it is the same camera.
    let file = d.app.root.join("cutscenes/meeting.json");
    let first = std::fs::read(&file).unwrap();
    d.app.ui.cutscene.data.radius = 100.0;
    d.app.apply_cutscene();
    std::fs::write(&file, first).unwrap();
    d.settle();
    assert_eq!(d.app.ed.level_data().get("things").unwrap().as_array().unwrap().len(), 3);
    d.app.edit_now(Command::Undo);
    // Closing takes the actors out, and undo goes back to the map as it was.
    d.app.close_cutscene_wizard();
    assert!(!d.app.ui.cutscene.open, "nothing was unsaved");
    let names: Vec<_> = d.app.ed.world.things.props.iter().map(|p| p.get("name").cloned()).collect();
    assert_eq!(names.len(), 3, "{names:?}");
    d.app.edit_now(Command::Undo);
    assert_eq!(saved(&d), before);
    d.app.edit_now(Command::Undo);
    assert_eq!(saved(&d), before);

    // Opened again, on the camera's file.
    d.app.edit_now(Command::Redo);
    d.app.open_cutscene_wizard();
    d.settle();
    let want = f.get("reloaded").unwrap();
    let c = &d.app.ui.cutscene.data;
    assert_eq!((c.name.as_str(), c.filename.as_str()), (text(want, "name"), text(want, "filename")));
    assert_eq!((c.trigger as f64, c.radius, c.once), (num(want, "trigger"), num(want, "radius"), false));
    check("reloaded", &mut d, want, false);
    let index = d.app.ui.assets.fresh_index(&d.app.root);
    let mut again = Value::Object(d.app.ui.cutscene.data.data(&index, "", "stage.json", &mut |w| panic!("{w}")));
    again.as_object_mut().unwrap().remove("id");
    let again = fio_json::parse(&ids.there(&fio_json::dumps_compact(&again))).unwrap();
    assert_eq!(lines(&again), lines(&fio_json::parse(text(want, "text")).unwrap()));

    let two = d.app.ui.cutscene.data.actors[2].id.clone();
    d.app.choose_cutscene_actor(Some(two), true);
    d.app.remove_cutscene_actor();
    check("removed", &mut d, f.get("removed").unwrap(), false);
    assert_eq!(d.app.ed.world.things.len(), 4, "the other actor stays");
    d.app.close_cutscene_wizard();
    assert_eq!(d.app.ui.cutscene.said(), [["close".to_string(), String::new()]]);
}

/// The window drawn on every tab, a preview running and ended by an edit.
#[test]
fn the_preview_ends_when_the_map_is_edited() {
    let f = fixture();
    let mut d = desk("cutscene-edit", f.get("level").unwrap());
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
    let f = fixture();
    let mut d = desk("cutscene-load", f.get("level").unwrap());
    d.app.ed.path = Some(d.app.root.join("maps/other.json"));
    let dir = d.app.root.join("cutscenes");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.json"), text(&f, "file")).unwrap();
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
