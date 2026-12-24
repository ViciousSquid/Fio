//! The Terrain Editor's edits against Python's own
//! (`diff/python/emit_terrain_edit_fixtures.py`): the record after every
//! control, the sculpt after every dab, the paint after every stamp.

use std::collections::BTreeSet;
use std::sync::Arc;

use fio_diff::workspace_root;
use fio_json::{Map, Value};
use fio_sim::terrain::edit::{self, GrassEdit};
use fio_sim::terrain::paint::Paint;
use fio_sim::terrain::sculpt::{self, Cells, Tool};
use fio_sim::terrain::stamps::{Image, Images, PaintEdit, Stamp};
use fio_sim::terrain::Terrain;

/// `Terrain.sculpt_grid_resolution` of a new terrain.
const SCULPT_RESOLUTION: f64 = 4.0;

fn fixture() -> Value {
    let path = workspace_root().join("tests/diff/fixtures/terrain/edit.json");
    fio_json::parse_bytes(&std::fs::read(path).unwrap()).unwrap()
}

fn list<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v.get(key).and_then(Value::as_array).unwrap()
}

fn f(v: &Value) -> f64 {
    v.as_f64().unwrap()
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap()
}

fn rgb(v: &Value) -> [f64; 3] {
    let a = v.as_array().unwrap();
    [f(&a[0]), f(&a[1]), f(&a[2])]
}

/// The first place two values differ (`200` and `200.0` are one number).
fn differ(at: &str, a: &Value, b: &Value) -> Option<String> {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            let (kx, ky): (Vec<_>, Vec<_>) = (
                x.iter().map(|e| e.0.as_str().to_string()).collect(),
                y.iter().map(|e| e.0.as_str().to_string()).collect(),
            );
            if kx != ky {
                return Some(format!("{at}: keys {kx:?} != {ky:?}"));
            }
            x.iter()
                .find_map(|(k, v)| differ(&format!("{at}.{}", k.as_str()), v, y.get(k.as_str())?))
        }
        (Value::Array(x), Value::Array(y)) => {
            if x.len() != y.len() {
                return Some(format!("{at}: {} != {} items", x.len(), y.len()));
            }
            (x.iter().zip(y).enumerate())
                .find_map(|(i, (p, q))| differ(&format!("{at}[{i}]"), p, q))
        }
        _ => {
            let same = match (a.as_f64(), b.as_f64()) {
                (Some(p), Some(q)) => p == q,
                _ => a == b,
            };
            (!same).then(|| format!("{at}: {a:?} != {b:?}"))
        }
    }
}

const ID: &str = "0123456789abcdef0123456789abcdef";

#[test]
fn every_control_leaves_the_record_python_does() {
    let doc = fixture();
    let mut rec = edit::new_terrain(ID);
    for (i, e) in list(&doc, "edits").iter().enumerate() {
        let op = text(e, "op");
        let args = list(e, "args");
        match op {
            "biome" => edit::set_biome(&mut rec, args[0].as_str().unwrap()),
            "look" => edit::apply_look(&mut rec, args[0].as_str().unwrap()),
            "palette_color" => {
                edit::set_palette_color(&mut rec, args[0].as_i64().unwrap() as usize, rgb(&args[1]))
            }
            "resize_palette" => edit::resize_palette(&mut rec, args[0].as_i64().unwrap() as usize),
            "mesh_scale" => edit::set_mesh_scale(&mut rec, f(&args[0])),
            "biome_value" => {
                edit::set_biome_value(&mut rec, args[0].as_str().unwrap(), args[1].clone())
            }
            "appearance" => {
                let m = args[0].as_object().unwrap();
                let options = m.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
                edit::set_appearance(&mut rec, options);
            }
            "grass" => {
                for (k, v) in args[0].as_object().unwrap().iter() {
                    let auto = v.as_str().is_some();
                    edit::set_grass(
                        &mut rec,
                        match k.as_str() {
                            "density" => GrassEdit::Density(f(v)),
                            "height" => GrassEdit::Height(f(v)),
                            "color" => GrassEdit::Color((!auto).then(|| rgb(v))),
                            "tip_color" => GrassEdit::Tip((!auto).then(|| rgb(v))),
                            _ => GrassEdit::Range((!auto).then(|| {
                                let a = v.as_array().unwrap();
                                [f(&a[0]), f(&a[1])]
                            })),
                        },
                    );
                }
            }
            other => panic!("{other}"),
        }
        let want = e.get("record").unwrap();
        if let Some(d) = differ("", &Value::Object(rec.clone()), want) {
            panic!("edit {i} ({op} {args:?}): {d}");
        }
    }
}

#[test]
fn a_saved_look_reads_back_whole() {
    // An edit of one option must not lose another: every preset's record
    // survives being read.
    for look in &edit::presets().looks {
        let mut rec = Map::new();
        rec.insert("appearance", Value::Object(look.record.clone()));
        let back = Value::Object(edit::appearance(&rec));
        let d = differ(&look.key, &back, &Value::Object(look.record.clone()));
        assert_eq!(d, None);
    }
}

#[test]
fn dabs_sculpt_as_python_and_save_as_it_reads() {
    let doc = fixture();
    let s = doc.get("sculpt").unwrap();
    let mut cells = Cells::new();
    let mut rec = edit::new_terrain(ID);
    for (i, d) in list(s, "dabs").iter().enumerate() {
        let at = list(d, "at");
        let tool = match text(d, "tool") {
            "raise" => Tool::Raise,
            "lower" => Tool::Lower,
            "smooth" => Tool::Smooth,
            _ => Tool::Flatten,
        };
        let (radius, strength) = (f(d.get("radius").unwrap()), f(d.get("strength").unwrap()));
        let reached = sculpt::dab(
            &mut cells,
            SCULPT_RESOLUTION,
            tool,
            [f(&at[0]), f(&at[1])],
            radius,
            strength,
        );
        // Each dab saved by itself: the tiles it reached, no others.
        let touched: BTreeSet<_> = sculpt::tiles_of(reached).collect();
        sculpt::write(&mut rec, &cells, SCULPT_RESOLUTION, &touched);
        assert_eq!(cells.len() as f64, f(d.get("cells").unwrap()), "dab {i}");
        for c in list(d, "some") {
            let c = c.as_array().unwrap();
            let key = (c[0].as_i64().unwrap(), c[1].as_i64().unwrap());
            assert_eq!(cells.get(&key), Some(&f(&c[2])), "dab {i} {key:?}");
        }
    }
    // What was written reads back as the cells, and as Python's file does.
    let back = Terrain::from_dict(&rec).unwrap();
    assert!(**back.sculpt_cells() == cells);
    let mut theirs = edit::new_terrain(ID);
    theirs.insert("sculpt_tiles", s.get("tiles").unwrap().clone());
    let theirs = Terrain::from_dict(&theirs).unwrap();
    assert!(**theirs.sculpt_cells() == cells);
    // Tiles in Python's order.
    let order =
        |v: &[Value]| -> Vec<Value> { v.iter().map(|t| t.get("tile").unwrap().clone()).collect() };
    assert_eq!(
        order(rec.get("sculpt_tiles").and_then(Value::as_array).unwrap()),
        order(list(s, "tiles"))
    );
}

fn images(doc: &Value) -> Images {
    list(doc, "images")
        .iter()
        .map(|i| {
            let i = i.as_array().unwrap();
            let bytes = i[3].as_array().unwrap();
            let image = Image {
                w: i[1].as_i64().unwrap() as usize,
                h: i[2].as_i64().unwrap() as usize,
                rgba: bytes.iter().map(|b| b.as_i64().unwrap() as u8).collect(),
            };
            (i[0].as_str().unwrap().to_string(), Some(Arc::new(image)))
        })
        .collect()
}

/// Python's saved paint, decoded.
fn theirs(entries: &Value) -> Paint {
    let mut m = Map::new();
    m.insert("texture_paint_resolution", Value::Int(256));
    let entries = entries.as_array().unwrap().iter().map(|e| {
        let e = e.as_array().unwrap();
        let mut o = Map::new();
        o.insert("coord", e[0].clone());
        o.insert("data", e[1].clone());
        Value::Object(o)
    });
    m.insert("texture_paint", Value::Array(entries.collect()));
    Paint::from_dict(&m, None)
}

fn same_paint(what: &str, ours: &Paint, theirs: &Paint) {
    let keys = |p: &Paint| p.tiles.keys().copied().collect::<BTreeSet<_>>();
    assert_eq!(keys(ours), keys(theirs), "{what}");
    for (key, t) in &theirs.tiles {
        let o = &ours.tiles[key];
        let off = (o.rgba.iter().zip(&t.rgba)).filter(|(a, b)| a != b).count();
        let far = (o.rgba.iter().zip(&t.rgba))
            .map(|(a, b)| a.abs_diff(*b))
            .max();
        assert_eq!((off, far), (0, Some(0)), "{what}: tile {key:?}");
    }
}

fn stamped(doc: &Value, case: &Value) -> (Map, Terrain, Vec<Stamp>, Images) {
    let mut rec = edit::new_terrain(ID);
    edit::set_mesh_scale(&mut rec, f(case.get("chunk_size").unwrap()) / 256.0);
    let o = list(case, "offset");
    rec.insert("offset_x", o[0].clone());
    rec.insert("offset_z", o[1].clone());
    let t = Terrain::from_dict(&rec).unwrap();
    let stamps = list(case, "stamps")
        .iter()
        .map(|s| Stamp::from_value(s, || unreachable!()).unwrap())
        .collect();
    (rec, t, stamps, images(doc))
}

#[test]
fn stamps_paint_what_python_paints() {
    let doc = fixture();
    for case in list(&doc, "stamps") {
        let name = text(case, "name");
        let (mut rec, t, stamps, images) = stamped(&doc, case);
        let first = (
            stamps[0].id.clone(),
            [stamps[0].x + 7.0, stamps[0].z - 12.5],
        );
        for s in stamps {
            // Each its own edit of the record, as clicks are.
            let mut p = PaintEdit::open(&rec, &t, None, &mut || unreachable!());
            assert!(p.add(&rec, s, &images), "{name}");
            p.write(&mut rec);
        }
        let ours = Paint::from_dict(&rec, None);
        same_paint(name, &ours, &theirs(case.get("paint").unwrap()));
        let mut p = PaintEdit::open(&rec, &t, Some(&ours), &mut || unreachable!());
        p.place(&rec, &[first], &images);
        same_paint(name, &p.paint, &theirs(case.get("moved").unwrap()));
        p.write(&mut rec);
        // The tiles the view holds are the ones the record is read as.
        let back = Paint::from_dict(&rec, Some(&p.paint));
        for (key, t) in &back.tiles {
            assert!(Arc::ptr_eq(t, &p.paint.tiles[key]), "{name}: {key:?}");
        }
    }
}

#[test]
fn paint_from_before_the_stamps_stays_under_them() {
    let doc = fixture();
    let case = &list(&doc, "stamps")[2];
    let (mut rec, t, stamps, images) = stamped(&doc, case);
    // A map whose paint no stamp made.
    let mut p = PaintEdit::open(&rec, &t, None, &mut || unreachable!());
    assert!(p.add(&rec, stamps[0].clone(), &images));
    p.write(&mut rec);
    rec.remove("paint_stamps");
    rec.remove("texture_paint_base");
    let plain = Paint::from_dict(&rec, None);
    let before = rec.clone();
    let mut p = PaintEdit::open(&rec, &t, None, &mut || unreachable!());
    assert!(p.add(&rec, stamps[1].clone(), &images));
    p.write(&mut rec);
    assert!(rec.contains_key("texture_paint_base"));
    // Merging what is there changes nothing; taking it away uncovers it.
    let mut p = PaintEdit::open(&rec, &t, None, &mut || unreachable!());
    assert_eq!(p.merge(&rec, vec![stamps[1].clone()], &images), 0);
    assert!(!p.is_changed());
    p.remove(&rec, &[stamps[1].id.clone()], &images);
    p.write(&mut rec);
    same_paint("uncovered", &Paint::from_dict(&rec, None), &plain);
    assert_eq!(
        differ("", &Value::Object(rec), &Value::Object(before)),
        None
    );
}

#[test]
fn painting_is_the_same_on_any_number_of_cores() {
    let doc = fixture();
    let case = &list(&doc, "stamps")[2];
    let run = |n: usize| {
        fio_par::with_threads(n, || {
            let (mut rec, t, stamps, images) = stamped(&doc, case);
            let mut p = PaintEdit::open(&rec, &t, None, &mut || unreachable!());
            assert_eq!(p.merge(&rec, stamps, &images), 2);
            p.write(&mut rec);
            let mut cells = Cells::new();
            let r = sculpt::dab(&mut cells, 4.0, Tool::Raise, [3.0, 5.0], 256.0, 20.0);
            sculpt::write(&mut rec, &cells, 4.0, &sculpt::tiles_of(r).collect());
            rec
        })
    };
    assert!(run(1) == run(4));
}

#[test]
fn a_terrain_fits_a_box_and_meets_its_neighbour() {
    let doc = fixture();
    for (i, c) in list(&doc, "fits").iter().enumerate() {
        let mut rec = edit::new_terrain(ID);
        let (lo, hi) = (c.get("lo").unwrap(), c.get("hi").unwrap());
        let size = edit::fit_to_box(&mut rec, rgb(lo), rgb(hi)).unwrap();
        let want = list(c, "size");
        assert_eq!(size, [f(&want[0]), f(&want[1])], "fit {i}");
        let d = differ("", &Value::Object(rec), c.get("record").unwrap());
        assert_eq!(d, None, "fit {i}");
    }
    let fixed = Terrain::from_dict(&edit::new_terrain(ID)).unwrap();
    for c in list(&doc, "snaps") {
        let o = list(c, "offset");
        let mut rec = edit::new_terrain(ID);
        rec.insert("offset_x", o[0].clone());
        rec.insert("offset_z", o[1].clone());
        let by = edit::snap_offset(
            &Terrain::from_dict(&rec).unwrap(),
            std::slice::from_ref(&fixed),
        );
        let want = list(c, "by");
        assert_eq!(by, [f(&want[0]), f(&want[1])], "{o:?}");
    }
}

/// The 2D views' handles: whole chunks on a side, the sculpt carried out
/// over what grows, heights scaled and raised.
#[test]
fn a_resized_terrain_is_the_one_python_resizes() {
    let doc = fixture();
    let steps = list(&doc, "resizes");
    let mut rec = steps[0].get("record").unwrap().as_object().unwrap().clone();
    for (i, s) in steps[1..].iter().enumerate() {
        let a: Vec<f64> = list(s, "args").iter().map(f).collect();
        let did = match text(s, "op") {
            "chunks" => edit::resize_chunks(&mut rec, std::array::from_fn(|k| a[k] as i64)),
            "scale" => edit::scale_heights(&mut rec, a[0], a[1]),
            _ => edit::raise_heights(&mut rec, a[0]),
        };
        assert_eq!(Some(did), s.get("did").and_then(Value::as_bool), "step {i}");
        let t = Terrain::from_dict(&rec).unwrap();
        let cells = t.sculpt_cells();
        assert_eq!(cells.len() as f64, f(s.get("cells").unwrap()), "step {i}");
        for c in list(s, "some") {
            let c = c.as_array().unwrap();
            let key = (c[0].as_i64().unwrap(), c[1].as_i64().unwrap());
            assert_eq!(cells.get(&key), Some(&f(&c[2])), "step {i} {key:?}");
        }
        let mut plain = rec.clone();
        plain.remove("sculpt_tiles");
        let d = differ("", &Value::Object(plain), s.get("record").unwrap());
        assert_eq!(d, None, "step {i}");
    }
}

/// A drag over and back leaves the ground as it was, and an edge stops at
/// a neighbour's.
#[test]
fn a_terrains_edge_stops_at_its_neighbours() {
    let doc = fixture();
    let one = list(&doc, "resizes")[0].get("record").unwrap().as_object().unwrap().clone();
    let own = Terrain::from_dict(&one).unwrap();
    let mut two = edit::new_terrain("b");
    edit::set_bounds(&mut two, [0, 0, -1, 0]);
    two.insert("offset_x", Value::Float(own.rect()[1] + 2.0 * own.chunk_size));
    let mut level = Map::new();
    level.insert("brushes", Value::Array(vec![]));
    level.insert("things", Value::Array(vec![]));
    level.insert("terrain_data", Value::Object(one.clone()));
    level.insert("additional_terrains", Value::Array(vec![Value::Object(two)]));
    let world = fio_world::World::from_level(&Value::Object(level)).unwrap();
    let r = edit::Resizing::begin(&world, 0).unwrap();
    let pull = |x: f64| r.aim([(0, 1, x), (2, 0, 0.0)], None);
    assert_eq!(pull(1e5), ([0, 2, 0, 0], None));
    let small = pull(-1e5);
    assert_eq!(small.0, [0, -2, 0, 0]);
    assert!(r.record(small.0, None) != one);
    let back = pull(own.rect()[1]);
    assert_eq!(back.0, [0; 4]);
    assert!(r.record(back.0, None) == one);
}
