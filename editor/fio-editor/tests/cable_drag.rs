//! A cable's end taken hold of in the 3D view and moved about: the cable
//! stays as long as it was and its other end where it is.

use fio_editor::gizmo::Camera;
use fio_editor::{default_registry, Command, Editor};
use fio_entities::EntityContext;
use fio_geometry::cable;
use fio_json::Value;
use fio_math::DVec3;

const MAP: &str = r#"{"brushes":[],"things":[
 {"type":"path_node","pos":[-200,100,0],"properties":{"name":"a","id":"a","type":"path_node","next_node":"b","link":"cable","cable_tension":0.6}},
 {"type":"path_node","pos":[200,100,0],"properties":{"name":"b","id":"b","type":"path_node","next_node":""}}]}"#;

/// Looking along -z at the cable, square on.
fn camera() -> Camera {
    Camera {
        pos: DVec3::new(0.0, 100.0, 600.0),
        right: DVec3::new(1.0, 0.0, 0.0),
        up: DVec3::new(0.0, 1.0, 0.0),
        forward: DVec3::new(0.0, 0.0, -1.0),
        tan: 1.0,
        size: [800.0, 600.0],
    }
}

fn editor(level: &str) -> Editor {
    let doc = fio_json::parse(level).unwrap();
    Editor::load_doc(
        &doc,
        default_registry(None),
        EntityContext::deterministic(),
        || "x".into(),
    )
    .unwrap()
}

struct Rig(Editor);

impl Rig {
    fn row(&self, id: &str) -> usize {
        let t = &self.0.world.things;
        (0..t.len()).find(|&r| &*t.ids[r] == id).unwrap()
    }
    fn at(&self, id: &str) -> DVec3 {
        self.0.world.things.pos[self.row(id)]
    }
    fn said(&self, key: &str) -> Option<f64> {
        let p = &self.0.world.things.props[self.row("a")];
        p.get(key).and_then(Value::as_f64)
    }
    fn long(&self) -> f64 {
        cable::long(
            &self.0.world.things.props[self.row("a")],
            self.at("a"),
            self.at("b"),
        )
    }
    fn press(&mut self, id: &str) -> [f64; 2] {
        let node = self.0.world.things.handle(self.row(id));
        let at = camera().project(self.at(id)).unwrap();
        self.0.apply(&Command::PressCable {
            node,
            camera: camera(),
            at,
        });
        assert!(self.0.held().is_some());
        at
    }
    fn drag(&mut self, to: DVec3) {
        let at = camera().project(to).unwrap();
        self.0.apply(&Command::Drag3d {
            camera: camera(),
            at,
            ctrl: false,
        });
    }
}

fn rig() -> Rig {
    let mut ed = editor(MAP);
    ed.grid.snap = false;
    Rig(ed)
}

#[test]
fn an_end_dragged_about_leaves_the_cable_as_long_as_it_was() {
    for (end, other) in [("a", "b"), ("b", "a")] {
        let mut r = rig();
        let (long, still) = (r.long(), r.at(other));
        let home = r.at(end);
        r.press(end);
        let side = home.x.signum();
        // Nearer, lower, almost under the other end, and back.
        for to in [
            DVec3::new(side * 120.0, 100.0, 0.0),
            DVec3::new(side * 60.0, -20.0, 0.0),
            DVec3::new(side * -190.0, 40.0, 0.0),
        ] {
            r.drag(to);
            // (In the plane that faces the eye: under the cursor.)
            let (is, want) = (camera().project(r.at(end)).unwrap(), camera().project(to).unwrap());
            assert!((is[0] - want[0]).hypot(is[1] - want[1]) < 0.01, "{:?}", r.at(end));
            assert_eq!(r.at(other), still);
            assert!((r.long() - long).abs() < 0.5, "{} was {long}", r.long());
        }
        assert_eq!(r.said(cable::TENSION), Some(cable::LOOSEST));
        assert!(r.said(cable::LENGTH).is_some());
        // Further than it reaches: straight, and it comes along.
        r.drag(DVec3::new(side * 390.0, 100.0, 0.0));
        assert_eq!(
            (r.said(cable::TENSION), r.said(cable::LENGTH)),
            (Some(1.0), None)
        );
        // Back where it was, it says what it said.
        r.drag(home);
        assert_eq!(
            (r.said(cable::TENSION), r.said(cable::LENGTH)),
            (Some(0.6), None)
        );
        // Let go elsewhere: one step, that takes all of it back.
        r.drag(DVec3::new(side * 120.0, 160.0, 0.0));
        r.0.apply(&Command::Release3d);
        assert!(r.said(cable::TENSION).unwrap() < 0.6);
        r.0.apply(&Command::Undo);
        assert_eq!((r.at(end), r.at(other)), (home, still));
        assert_eq!(
            (r.said(cable::TENSION), r.said(cable::LENGTH)),
            (Some(0.6), None)
        );
    }
}

/// Both ends selected and moved, it hangs as it did.
#[test]
fn moved_whole_it_keeps_its_tension() {
    let mut r = rig();
    let nodes = ["a", "b"].map(|n| fio_world::ObjectRef::Thing(r.0.world.things.handle(r.row(n))));
    r.0.set_selection(nodes);
    let camera = camera();
    let at = camera.project(r.0.gizmo_centre().unwrap()).unwrap();
    assert!(r.0.press_gizmo(&camera, at));
    r.0.apply(&Command::Drag3d {
        camera,
        at: [at[0] + 50.0, at[1] + 30.0],
        ctrl: false,
    });
    r.0.apply(&Command::Release3d);
    assert!(r.at("a").x > -200.0);
    assert_eq!(
        (r.said(cable::TENSION), r.said(cable::LENGTH)),
        (Some(0.6), None)
    );
}
