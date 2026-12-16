//! The glass and water brushes the see-through passes draw, as Python's
//! render table classifies them (`CLASS_GLASS`, `CLASS_WATER`) with its
//! shader columns (`glass_color`, `glass_params`, `water_tint`,
//! `water_params`).

use fio_app::see_through::{back_to_front, SeeThrough};

fn root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn load(map: &str) -> fio_world::World {
    fio_app::mapview::load_world(root().join("maps").join(map).to_str().unwrap()).expect("map")
}

#[test]
fn conference_room_has_its_fourteen_panes() {
    let mut world = load("conference_room.json");
    let mut s = SeeThrough::default();
    assert!(s.sync(&mut world));
    assert_eq!((s.glass.len(), s.water.len()), (14, 0));
    // The first pane: its authored values, as `glass_params` holds them.
    let p = s.glass.values().next().unwrap();
    assert_eq!(p.colour, [0.92, 0.97, 1.0]);
    assert_eq!(&p.params[..5], &[0.05, 0.04, 1.05, 0.0, 0.25]);
    // A box: six faces, two triangles each.
    assert_eq!(p.tris.len(), 36);
    let c = [-433.66666666666663, 115.5, -962.5];
    for a in 0..3 {
        assert!((p.centre[a] - c[a]).abs() < 1e-3, "{:?}", p.centre);
    }
    // Nothing changed: nothing to take, the version stands.
    let v = s.version;
    assert!(!s.sync(&mut world));
    assert_eq!(s.version, v);
}

#[test]
fn showcase_has_glass_and_water() {
    let mut world = load("_SHOWCASE.json");
    let mut s = SeeThrough::default();
    s.sync(&mut world);
    assert_eq!((s.glass.len(), s.water.len()), (1, 1));
    let g = s.glass.values().next().unwrap();
    assert_eq!(g.colour, [0.9, 0.95, 1.0]);
    assert_eq!(&g.params[..5], &[0.61, 0.16, 2.33, 0.8, 0.39]);
}

#[test]
fn panes_go_back_to_front_across_the_ground() {
    let mut world = load("conference_room.json");
    let mut s = SeeThrough::default();
    s.sync(&mut world);
    let order = back_to_front(s.glass.values(), [0.0, 1.0e6, 0.0]);
    let d = |p: &fio_app::see_through::Pane| p.centre[0] * p.centre[0] + p.centre[2] * p.centre[2];
    assert!(order.windows(2).all(|w| d(w[0]) >= d(w[1])));
}
