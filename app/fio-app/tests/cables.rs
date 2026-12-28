//! Cables between path nodes (`cables`), as the scene draws them: each made
//! again only when one of its nodes changed, whatever else does.

use fio_app::scene::{Scene, CABLE_CASTER};
use fio_editor::Editor;
use fio_entities::EntityContext;
use fio_json::Value;
use fio_math::DVec3;
use fio_sim::PlaySession;
use fio_world::store::Parked;
use fio_world::World;

/// A pole's three wires to a roof, two of them to the same node, and a path
/// that is no cable.
const MAP: &str = r#"{"version":5,"brushes":[{"id":"f","pos":[0,-8,0],"size":[64,16,64]}],"things":[
  {"type":"playerstart","pos":[0,40,0],"properties":{"type":"playerstart","name":"start","id":"start","primary":true}},
  {"type":"path_node","pos":[0,300,0],"properties":{"type":"path_node","id":"p0","name":"pole 0","next_node":"roof","link":"cable"}},
  {"type":"path_node","pos":[20,300,0],"properties":{"type":"path_node","id":"p1","name":"pole 1","next_node":"roof","link":"cable","cable_tension":1.0}},
  {"type":"path_node","pos":[40,300,0],"properties":{"type":"path_node","id":"p2","name":"pole 2","next_node":"gable","link":"cable","cable_tension":0.1}},
  {"type":"path_node","pos":[800,260,0],"properties":{"type":"path_node","id":"r","name":"roof","next_node":"gable"}},
  {"type":"path_node","pos":[840,260,0],"properties":{"type":"path_node","id":"g","name":"gable"}},
  {"type":"prop","pos":[0,0,90],"properties":{"type":"prop","id":"crate","name":"crate"}}]}"#;

fn editor(text: &str) -> Editor {
    Editor::load_doc(
        &fio_json::parse(text).unwrap(),
        fio_editor::default_registry(None),
        EntityContext::deterministic(),
        || "2026-01-01T00:00:00".into(),
    )
    .unwrap()
}

fn handle(w: &World, id: &str) -> fio_world::Handle {
    let row = w.things.ids.iter().position(|i| &**i == id);
    w.things.handle(row.unwrap_or_else(|| panic!("no {id}")))
}

/// What is drawn: each cable's node and its ends.
fn drawn(s: &Scene, w: &World) -> Vec<(String, DVec3, DVec3)> {
    let of = |(slot, h, n): (u32, &fio_app::cables::Hung, usize)| {
        assert!(n > 0);
        let row = w.things.slot_row(slot).unwrap();
        (w.things.ids[row].to_string(), h.from, h.to)
    };
    s.cables_drawn().map(of).collect()
}

fn names(s: &Scene, w: &World) -> Vec<String> {
    drawn(s, w).into_iter().map(|c| c.0).collect()
}

fn set(ed: &mut Editor, id: &str, key: &str, v: Value) {
    let h = handle(&ed.world, id);
    assert!(ed.set_thing_property(h, key, v));
}

fn text(s: &str) -> Value {
    Value::Str(s.into())
}

/// A scene drawn from scratch draws the same triangles.
fn as_afresh(s: &Scene, ed: &mut Editor) {
    let all = |s: &Scene| {
        let key = |t: &[fio_app::mapview::Vertex; 3]| -> Vec<u32> {
            t.iter().flatten().map(|f| f.to_bits()).collect()
        };
        let mut t: Vec<_> = s.triangles().iter().map(key).collect();
        t.sort();
        t
    };
    let mut f = Scene::new();
    f.sync(&mut ed.world, &ed.selection);
    assert!(all(s) == all(&f), "not what a fresh build draws");
}

#[test]
fn a_cable_is_made_again_only_when_a_node_of_it_changed() {
    let mut ed = editor(MAP);
    let mut s = Scene::new();
    s.sync(&mut ed.world, &ed.selection);
    let at = |x: f64, y: f64| DVec3::new(x, y, 0.0);
    let was = drawn(&s, &ed.world);
    let of = |id: &str, a, b| (id.to_string(), a, b);
    assert_eq!(
        was,
        [
            of("p0", at(0.0, 300.0), at(800.0, 260.0)),
            of("p1", at(20.0, 300.0), at(800.0, 260.0)),
            of("p2", at(40.0, 300.0), at(840.0, 260.0)),
        ]
    );
    // The straight one is three sides and its two ends; the loose one hangs.
    let n: Vec<usize> = s.cables_drawn().map(|c| c.2).collect();
    assert_eq!(n[1], 3 * 2 + 2);
    assert!(n[2] > n[0] && n[0] > n[1], "{n:?}");
    assert_eq!(s.cables_made, 3);
    let casters = |s: &Scene| {
        s.shadow_casters()
            .filter(|c| c.0 & CABLE_CASTER != 0)
            .count()
    };
    assert_eq!(casters(&s), 3);

    // Nothing happened, something else did, or the path alone: none.
    s.sync(&mut ed.world, &ed.selection);
    let crated = handle(&ed.world, "crate");
    ed.world.set_thing_pos(crated, at(5.0, 5.0));
    set(&mut ed, "p0", "wait_time", Value::Float(2.0));
    s.sync(&mut ed.world, &ed.selection);
    assert_eq!(s.cables_made, 3);
    // One node, one cable; the roof's, both that end there.
    let p2 = handle(&ed.world, "p2");
    ed.world.set_thing_pos(p2, at(40.0, 320.0));
    s.sync(&mut ed.world, &ed.selection);
    assert_eq!(s.cables_made, 4);
    let roof = handle(&ed.world, "r");
    ed.world.set_thing_pos(roof, at(790.0, 250.0));
    s.sync(&mut ed.world, &ed.selection);
    assert_eq!(s.cables_made, 6);
    assert_eq!(drawn(&s, &ed.world)[0].2, at(790.0, 250.0));
    as_afresh(&s, &mut ed);

    // Selecting its node tints it and makes nothing.
    let made = s.cables_made;
    ed.selection = vec![fio_world::ObjectRef::Thing(p2)];
    s.sync(&mut ed.world, &ed.selection);
    assert_eq!(s.cables_made, made);
    as_afresh(&s, &mut ed);
}

#[test]
fn what_a_node_is_called_and_whether_it_is_there_undone_and_saved() {
    let mut ed = editor(MAP);
    let mut s = Scene::new();
    let sync = |s: &mut Scene, ed: &mut Editor| {
        s.sync(&mut ed.world, &ed.selection);
        as_afresh(s, ed);
        names(s, &ed.world)
    };
    assert_eq!(sync(&mut s, &mut ed), ["p0", "p1", "p2"]);
    // The end goes by another name: they lead nowhere, until one has it.
    set(&mut ed, "r", "name", text("shed"));
    assert_eq!(sync(&mut s, &mut ed), ["p2"]);
    set(&mut ed, "g", "name", text("roof"));
    assert_eq!(sync(&mut s, &mut ed), ["p0", "p1"]);
    assert!(ed.undo() && ed.undo());
    assert_eq!(sync(&mut s, &mut ed), ["p0", "p1", "p2"]);
    // A path again, and undone.
    set(&mut ed, "p0", "link", text("path"));
    assert_eq!(sync(&mut s, &mut ed), ["p1", "p2"]);
    assert!(ed.undo());
    assert_eq!(sync(&mut s, &mut ed), ["p0", "p1", "p2"]);
    // An end that is gone.
    let g = handle(&ed.world, "g");
    assert!(ed.world.remove_thing(g).is_some());
    assert_eq!(sync(&mut s, &mut ed), ["p0", "p1"]);

    // Written to a file and read again.
    let mut ed = editor(MAP);
    set(&mut ed, "p0", "cable_tension", Value::Float(0.35));
    let path = std::env::temp_dir().join(format!("fio_cables_{}.json", std::process::id()));
    ed.save_as(&path).unwrap();
    let mut back = editor(&std::fs::read_to_string(&path).unwrap());
    let _ = std::fs::remove_file(&path);
    let (mut a, mut b) = (Scene::new(), Scene::new());
    a.sync(&mut ed.world, &[]);
    b.sync(&mut back.world, &[]);
    let hung = |s: &Scene| s.cables_drawn().map(|c| c.1.clone()).collect::<Vec<_>>();
    assert_eq!(hung(&a).len(), 3);
    assert_eq!(hung(&a), hung(&b));
    assert_eq!(hung(&b)[0].cable.tension, 0.35);
}

#[test]
fn a_hidden_node_hides_it_and_a_parked_one_does_not() {
    let mut ed = editor(MAP);
    let mut s = Scene::new();
    s.set_editing(false);
    let mut play = PlaySession::start(&mut ed.world).unwrap();
    let mut told = |s: &mut Scene, ed: &mut Editor, target: &str, input: &str| {
        if !target.is_empty() {
            play.fire_input(&mut ed.world, target, input, "");
        }
        play.tick_on(&mut ed.world);
        s.sync(&mut ed.world, &[]);
        names(s, &ed.world)
    };
    assert_eq!(told(&mut s, &mut ed, "", ""), ["p0", "p1", "p2"]);
    assert_eq!(told(&mut s, &mut ed, "pole 0", "Hide"), ["p1", "p2"]);
    assert_eq!(told(&mut s, &mut ed, "roof", "Hide"), ["p2"]);
    assert_eq!(told(&mut s, &mut ed, "pole 0", "Show"), ["p2"]);
    assert_eq!(
        told(&mut s, &mut ed, "roof", "ToggleVisibility"),
        ["p0", "p1", "p2"]
    );
    // Ticks in which nothing happens to it make nothing.
    let made = s.cables_made;
    for _ in 0..30 {
        told(&mut s, &mut ed, "", "");
    }
    assert_eq!(s.cables_made, made);

    // Streamed away: gone when both its ends are.
    let row = |ed: &Editor, id| ed.world.things.row(handle(&ed.world, id)).unwrap();
    let (a, b) = (row(&ed, "p2"), row(&ed, "g"));
    ed.world.park_things([a], Parked::Thing);
    s.sync(&mut ed.world, &[]);
    assert_eq!(names(&s, &ed.world), ["p0", "p1", "p2"]);
    ed.world.park_things([b], Parked::Thing);
    s.sync(&mut ed.world, &[]);
    assert_eq!(names(&s, &ed.world), ["p0", "p1"]);
    ed.world.park_things([b], Parked::No);
    s.sync(&mut ed.world, &[]);
    assert_eq!(names(&s, &ed.world), ["p0", "p1", "p2"]);
}

#[test]
fn a_hidden_visgroup_of_either_node_hides_it_and_the_nodes_filter_does_not() {
    use fio_app::filters::{group, ViewFilters};
    let mut ed = editor(MAP);
    let mut s = Scene::new();
    s.sync(&mut ed.world, &[]);
    s.set_filter_mask(1 << group::PATHNODES);
    assert_eq!(names(&s, &ed.world), ["p0", "p1", "p2"]);
    let mut f = ViewFilters::default();
    let g = f.add_visgroup("Roof", ["r".to_string()]);
    f.set_visgroup_visible(g, false);
    let made = s.cables_made;
    s.set_filters(Some(&f));
    let shown = s
        .shadow_casters()
        .filter(|c| c.0 & CABLE_CASTER != 0)
        .count();
    assert_eq!((shown, s.cables_made), (1, made));
    f.set_visgroup_visible(g, true);
    s.set_filters(Some(&f));
    assert_eq!(names(&s, &ed.world), ["p0", "p1", "p2"]);
}

/// The flags of one that is bunting hang along it as it hangs now: looser,
/// further apart or in other colours, they are laid out again with it.
#[test]
fn the_flags_of_a_bunting_follow_its_sag() {
    use fio_app::cables::{self, Flags};
    let mut ed = editor(MAP);
    let mut s = Scene::new();
    s.sync(&mut ed.world, &[]);
    let lowest = |s: &Scene| {
        let of = s.shadow_casters().filter(|c| c.0 & CABLE_CASTER != 0);
        of.map(|c| c.1.lo[1]).fold(f32::MAX, f32::min)
    };
    for id in ["p1", "p2"] {
        set(&mut ed, id, cables::LINK, text("path"));
    }
    set(&mut ed, "p0", cables::LOOK, text(cables::BUNTING));
    for (tension, z) in [(1.0, 0.0), (0.8, 0.0), (0.4, 0.0), (0.45, 300.0)] {
        set(&mut ed, "p0", cables::TENSION, Value::Float(tension));
        let h = handle(&ed.world, "p0");
        ed.world.set_thing_pos(h, DVec3::new(0.0, 300.0, z));
        s.sync(&mut ed.world, &[]);
        let (_, hung, n) = s.cables_drawn().next().unwrap();
        assert_eq!(hung.cable.flags, Some(Flags::OrangeGreen));
        let deep = hung.cable.deep(hung.from, hung.to);
        let long = fio_geometry::cable::length(hung.from, hung.to, deep);
        // A whole number of flags, 39 units of string each, from both sides.
        assert_eq!(n % (4 * (long / 39.0).round() as usize), 0);
        let string = cables::line(hung.from, hung.to, deep);
        let low = string.iter().map(|p| p.y).fold(f64::MAX, f64::min);
        assert!(
            (f64::from(lowest(&s)) - (low - 42.5)).abs() < 1.0,
            "{tension}"
        );
        as_afresh(&s, &mut ed);
    }
    let made = s.cables_made;
    set(&mut ed, "p0", cables::FLAGS, text(cables::VINTAGE));
    s.sync(&mut ed.world, &[]);
    assert_eq!(s.cables_made, made + 1);
    let (_, hung, _) = s.cables_drawn().next().unwrap();
    assert_eq!(hung.cable.flags, Some(Flags::Vintage));
}

/// Both pictures of flags are Fio's own, there without any pack.
#[test]
fn the_flags_pictures_ship() {
    use fio_app::cables::Flags;
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for f in [Flags::OrangeGreen, Flags::Vintage] {
        let file = root.join("assets/textures").join(f.picture());
        let size = image::image_dimensions(&file);
        assert_eq!(size.ok(), Some((2048, 512)), "{file:?}");
    }
}

/// Laid out again and again, longer and shorter: the tables are swept, and
/// what they hold is what a fresh build draws.
#[test]
fn the_tables_do_not_grow_with_it() {
    let mut ed = editor(MAP);
    let mut s = Scene::new();
    s.sync(&mut ed.world, &[]);
    for i in 0..600 {
        let id = ["p0", "p1", "p2"][i % 3];
        let h = handle(&ed.world, id);
        let tension = 0.1 + 0.3 * f64::from((i as u32).wrapping_mul(7) % 4);
        ed.world
            .set_thing_property(h, "cable_tension", Value::Float(tension));
        s.sync(&mut ed.world, &[]);
        if i % 50 == 0 {
            as_afresh(&s, &mut ed);
        }
    }
    as_afresh(&s, &mut ed);
    assert!(
        s.pools.tris.data.len() < 20_000,
        "{}",
        s.pools.tris.data.len()
    );
}

/// A cable that sways turns in Play about its two ends, and no other does;
/// nothing is made again for it, and with Play over all hang as they did.
#[test]
fn a_cable_sways_in_play_and_is_never_made_again() {
    let mut ed = editor(MAP);
    set(&mut ed, "p0", "cable_tension", Value::Float(0.4));
    set(&mut ed, "p0", "cable_sway", Value::Float(0.5));
    let mut s = Scene::new();
    s.sync(&mut ed.world, &ed.selection);
    let made = s.cables_made;
    assert!(!s.sway_cables(None), "it hangs still while editing");
    let at = |s: &Scene| -> Vec<[u32; 3]> {
        let t = s.triangles();
        t.iter().flatten().map(|v| [v[0], v[1], v[2]].map(f32::to_bits)).collect()
    };
    let still = at(&s);
    let was = s.generation;
    assert!(s.sway_cables(Some(1.0)));
    assert!(s.generation > was);
    let one = at(&s);
    assert!(s.sway_cables(Some(1.4)));
    let two = at(&s);
    let moved = |a: &[[u32; 3]], b: &[[u32; 3]]| a.iter().zip(b).filter(|(a, b)| a != b).count();
    let of = |id: &str| {
        let h = handle(&ed.world, id);
        3 * s.cables_drawn().find(|c| c.0 == h.slot).unwrap().2
    };
    for (a, b) in [(&still, &one), (&one, &two)] {
        let n = moved(a, b);
        assert!(n > of("p0") / 2 && n <= of("p0"), "{n} of {}", of("p0"));
    }
    assert_eq!(s.cables_made, made);
    assert!(s.sway_cables(None));
    assert!(at(&s) == still && !s.sway_cables(None));
}
