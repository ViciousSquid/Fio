//! The glass and water brushes the see-through passes draw, as Python's
//! render table classifies them (`CLASS_GLASS`, `CLASS_WATER`) with its
//! shader columns (`glass_color`, `glass_params`, `water_tint`,
//! `water_params`).

use fio_app::see_through::{back_to_front, SeeThrough};

fn root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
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

/// Curved glass (Rust only): a curve that is shader Glass keeps its shader
/// when the map is read, and its pane is the curve's own surface, both
/// sides of the one sheet, with the normals the curve is drawn with.
#[test]
fn a_curve_of_glass_is_a_pane_of_its_surface() {
    // A quarter of a barrel 64 across and 128 long, in one section each way.
    let map = r#"{"version": 5, "things": [], "brushes": [{
        "name": "bent", "id": "00000000-0000-5000-8000-000000000001",
        "pos": [32.0, 32.0, 64.0], "size": [64.0, 64.0, 128.0], "operation": "add",
        "shader": "Glass", "glass_color": [0.5, 1.0, 0.5], "glass_opacity": 0.25,
        "geometry": {"planes": [
            {"n": [1.0, 0.0, 0.0], "d": 32.0, "texture": "default.png", "uv_natural": true},
            {"n": [-1.0, 0.0, 0.0], "d": 32.0, "texture": "default.png", "uv_natural": true},
            {"n": [0.0, 1.0, 0.0], "d": 32.0, "texture": "default.png", "uv_natural": true},
            {"n": [0.0, -1.0, 0.0], "d": 32.0, "texture": "default.png", "uv_natural": true},
            {"n": [0.0, 0.0, 1.0], "d": 64.0, "texture": "default.png", "uv_natural": true},
            {"n": [0.0, 0.0, -1.0], "d": 64.0, "texture": "default.png", "uv_natural": true}]},
        "patch": {"width": 3, "height": 3, "subdivisions": [4, 1], "solid": true,
            "inverted": false, "preset": "custom", "cap_texture": false,
            "points": [[32, -32, -64], [32, 32, -64], [-32, 32, -64],
                       [32, -32, 0], [32, 32, 0], [-32, 32, 0],
                       [32, -32, 64], [32, 32, 64], [-32, 32, 64]]}}]}"#;
    let path = std::env::temp_dir().join(format!("fio-curved-glass-{}.json", std::process::id()));
    std::fs::write(&path, map).unwrap();
    let mut world = fio_app::mapview::load_world(path.to_str().unwrap()).expect("map");
    let _ = std::fs::remove_file(&path);
    let rec = world.brushes.records[0].clone();
    assert_eq!(rec.get("shader").and_then(|v| v.as_str()), Some("Glass"));
    assert!(fio_geometry::patch::is_curve(&rec) && fio_geometry::patch::collides(&rec));
    let mut s = SeeThrough::default();
    assert!(s.sync(&mut world));
    assert_eq!((s.glass.len(), s.water.len()), (1, 0));
    let p = s.glass.values().next().unwrap();
    assert_eq!((p.colour, p.params[0]), ([0.5, 1.0, 0.5], 0.25));
    // Four quads round and one along, two triangles each, from both sides.
    assert_eq!(p.tris.len(), 4 * 2 * 3 * 2);
    for pair in p.tris.chunks_exact(6) {
        let (front, back) = pair.split_at(3);
        for k in 0..3 {
            // The same corners the other way round, their normals turned.
            let (f, b) = (front[k], back[2 - k]);
            assert_eq!(f[..3], b[..3]);
            assert_eq!([f[3], f[4], f[5]], [-b[3], -b[4], -b[5]]);
            // In the world: the brush's place added to the curve's own.
            assert!((0.0..=64.0).contains(&f[0]) && (0.0..=128.0).contains(&f[2]));
            // The normal is the surface's there, not one face's: it has no
            // part along the barrel and turns as the glass does.
            assert!(f[5].abs() < 1e-5 && (f[3] * f[3] + f[4] * f[4] - 1.0).abs() < 1e-4);
        }
    }
    let turns: std::collections::BTreeSet<i32> = (p.tris.iter())
        .map(|v| (v[3] * 100.0).round() as i32)
        .collect();
    assert!(turns.len() > 6, "{turns:?}");
    // Water and fog are volumes: a curve is neither.
    let mut wet = rec;
    wet.insert("shader", fio_json::Value::Str("Water".into()));
    let h = world.brushes.handle(0);
    assert!(fio_app::see_through::pane(&wet, 0, h).is_none());
}
