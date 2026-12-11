//! Ports of the Python validation tests. Each test names its source.

use fio_format::pycompat::PyExc;
use fio_format::validation::{finite_number, validate_level, validate_map, validate_snapshot, MAX_BRUSH_PLANES, TERRAIN_SEED_MAX};
use fio_json::{parse, Map, Value};

fn j(s: &str) -> Value {
    parse(s).unwrap_or_else(|e| panic!("{s}: {e}"))
}

#[derive(Clone, Copy)]
enum P<'a> {
    K(&'a str),
    I(usize),
}
use P::{I, K};

fn node<'v>(v: &'v mut Value, p: P) -> &'v mut Value {
    match p {
        K(k) => v.as_object_mut().unwrap().get_mut(k).unwrap(),
        I(i) => &mut v.as_array_mut().unwrap()[i],
    }
}

/// `_with(document, path, value)`; `None` drops the key.
fn with(doc: &Value, path: &[P], value: Option<Value>) -> Value {
    let mut doc = doc.clone();
    let mut n = &mut doc;
    for p in &path[..path.len() - 1] {
        n = node(n, *p);
    }
    match (path[path.len() - 1], value) {
        (K(k), None) => {
            n.as_object_mut().unwrap().remove(k);
        }
        (K(k), Some(v)) => {
            n.as_object_mut().unwrap().insert(k, v);
        }
        (I(i), Some(v)) => n.as_array_mut().unwrap()[i] = v,
        (I(_), None) => unreachable!(),
    }
    doc
}

fn msg(r: Result<(), fio_format::ValidationError>) -> String {
    r.expect_err("expected a refusal").message
}

const BRUSH: &str = r#"{"id": "b1", "name": "wall", "pos": [0, 0, 0], "size": [64, 64, 64], "textures": {"north": "brick.png"}}"#;
const THING: &str = r#"{"type": "prop", "pos": [0, 40, 0], "properties": {"type": "prop", "name": "crate", "id": "p1", "_prop_home_pos": [0, 40, 0]}}"#;

fn save() -> Value {
    j(&format!(
        r#"{{"fio_savegame": true, "save_version": 3, "save_mode": "full", "map": "m.json",
            "level": {{"version": 3, "brushes": [{BRUSH}], "things": [{THING}]}},
            "player": {{"pos": [1.0, 2.0, 3.0], "angle": 0.5, "pitch": 0.0, "velocity": [0.0, 0.0, 0.0], "camera_height": 40.0}},
            "player2": null,
            "runtime": {{"player_health": 80, "player_ammo": 3, "active_weapon": "gun1",
                        "camera_mode": "First Person", "collected_keys": ["blue_key"],
                        "door_states": {{"0": {{"progress": 0.5, "state": "opening", "direction": [0, 1, 0]}}}},
                        "mover_path_states": {{"1": {{"lerp_t": 0.2, "wait_remaining": 0.0, "waiting": false, "current_node": "n0", "origin": [0, 0, 0]}}}}}}}}"#
    ))
}

fn level() -> Value {
    save().get("level").unwrap().clone()
}

fn snap(v: &Value) -> &Map {
    v.as_object().unwrap()
}

// tests/persistence/test_level_validation.py::test_the_well_formed_examples_pass
#[test]
fn well_formed_examples_pass() {
    validate_map(&level()).unwrap();
    validate_snapshot(snap(&save())).unwrap();
}

// ::test_odd_but_harmless_names_are_tolerated
#[test]
fn odd_names_tolerated() {
    validate_map(&with(&level(), &[K("brushes"), I(0), K("name")], Some(j("7")))).unwrap();
}

// ::test_a_malformed_map_is_refused (BAD_LEVELS), with the exact messages.
#[test]
fn bad_levels() {
    let l = level();
    let cases: Vec<(Vec<P>, Option<Value>, &str)> = vec![
        (vec![K("brushes"), I(0), K("size")], None, "brushes[0] has no 'size'"),
        (vec![K("brushes"), I(0), K("pos")], Some(j("[0, NaN, 0]")), "brushes[0]['pos'] must be a 3-element vector"),
        (vec![K("brushes"), I(0), K("textures")], Some(j(r#""brick.png""#)), "brushes[0]['textures'] must be an object"),
        (vec![K("brushes"), I(0), K("uv_scale")], Some(j("[1, 1]")), "brushes[0]['uv_scale'] must be an object"),
        (vec![K("brushes"), I(0), K("door_distance")], Some(j("[128]")), "brushes[0]['door_distance'] must be a number"),
        (vec![K("brushes"), I(0), K("direction")], Some(j("[]")), "brushes[0]['direction'] must be a 3-element vector"),
        (vec![K("brushes"), I(0), K("original_pos")], Some(j("[0, 0]")), "brushes[0]['original_pos'] must be a 3-element vector"),
        (vec![K("brushes"), I(0), K("name")], Some(j(r#"["wall"]"#)), "brushes[0]['name'] must be a name, not a list"),
        (vec![K("things"), I(0), K("pos")], Some(j(r#""0,0,0""#)), "things[0]['pos'] must be a 3-element vector"),
        (vec![K("things"), I(0), K("properties"), K("_prop_home_pos")], Some(j("3.0")), "things[0]['_prop_home_pos'] must be a 3-element vector"),
        (vec![K("things"), I(0), K("properties"), K("id")], Some(j(r#"{"id": "p1"}"#)), "things[0]['id'] must be a name, not a dict"),
        (vec![K("things"), I(0), K("io_connections")], Some(j(r#"["OnUse"]"#)), "things[0]['io_connections'] must be a list of objects"),
    ];
    for (path, value, expected) in cases {
        let m = msg(validate_map(&with(&l, &path, value)));
        assert_eq!(m, expected);
    }
}

// ::test_a_save_delta_need_not_repeat_unchanged_fields
#[test]
fn delta_records_need_nothing() {
    validate_level(&j(r#"{"brushes": [{"id": "b1", "hidden": true}], "things": []}"#), true, "map").unwrap();
}

// ::test_a_malformed_save_is_refused_on_read (BAD_SAVES): validate_snapshot's text.
#[test]
fn bad_saves() {
    let s = save();
    let cases: Vec<(Vec<P>, Option<Value>, &str)> = vec![
        (vec![K("player"), K("pos")], Some(j(r#""here""#)), "save player['pos'] must be a 3-element vector"),
        (vec![K("player"), K("angle")], Some(j("[0.5]")), "save player['angle'] must be a number"),
        (vec![K("runtime"), K("player_health")], Some(j(r#""full""#)), "save runtime['player_health'] must be a number"),
        (vec![K("runtime"), K("active_weapon")], Some(j("1")), "save runtime['active_weapon'] must be a string"),
        (vec![K("runtime"), K("collected_keys")], Some(j("[1, 2]")), "save runtime['collected_keys'] must be a list of names"),
        (vec![K("runtime"), K("door_states"), K("0")], Some(j("0.5")), "save runtime['door_states']['0'] must be an object"),
        (vec![K("runtime"), K("door_states"), K("0"), K("progress")], Some(j(r#""x""#)), "save runtime['door_states']['0']['progress'] has the wrong type"),
        (vec![K("runtime"), K("mover_path_states"), K("1"), K("current_node")], None, "save runtime['mover_path_states']['1'] is missing current_node"),
        (vec![K("runtime"), K("mover_path_states"), K("1"), K("lerp_t")], Some(j(r#""x""#)), "save runtime['mover_path_states']['1']['lerp_t'] has the wrong type"),
        (vec![K("level"), K("brushes"), I(0), K("pos")], Some(Value::Null), "brushes[0] has no 'pos'"),
    ];
    for (path, value, expected) in cases {
        let doc = with(&s, &path, value);
        assert_eq!(msg(validate_snapshot(snap(&doc))), expected);
        // And through savegame.read, prefixed with the file name.
        let text = fio_json::dumps_indent(&doc, 2);
        let err = fio_format::savegame::read_text("/saves/bad.fiosave", &text).unwrap_err();
        assert_eq!(err.to_string(), format!("'bad.fiosave' is not a valid save: {expected}"));
    }
}

// tests/persistence/test_malformed_map_refusal.py (MALFORMED; the editor
// refuses each through validate_level_data).
#[test]
fn malformed_maps_refused() {
    let brush = j(BRUSH);
    let light = j(r#"{"type": "light", "pos": [0, 64, 0], "properties": {"type": "light", "name": "lamp", "id": "l1", "colour": [255, 200, 150]}}"#);
    let lvl = |b: &Value, t: &Value| j(&format!(r#"{{"version": 3, "brushes": [{}], "things": [{}]}}"#, fio_json::dumps_compact(b), fio_json::dumps_compact(t)));
    let b = |k: &str, v: Option<Value>| with(&brush, &[K(k)], v);
    let l = |k: &str, v: Value| with(&light, &[K("properties"), K(k)], Some(v));
    let cases = vec![
        (lvl(&b("size", None), &light), "brushes[0] has no 'size'"),
        (lvl(&b("pos", Some(Value::Null)), &light), "brushes[0] has no 'pos'"),
        (lvl(&b("pos", Some(j("[0, NaN, 0]"))), &light), "brushes[0]['pos'] must be a 3-element vector"),
        (lvl(&b("size", Some(j(r#"[64, "64", 64]"#))), &light), "brushes[0]['size'] must be a 3-element vector"),
        (lvl(&b("textures", Some(j(r#""brick.png""#))), &light), "brushes[0]['textures'] must be an object"),
        (lvl(&b("uv_scale", Some(j("[1, 1]"))), &light), "brushes[0]['uv_scale'] must be an object"),
        (lvl(&b("geometry", Some(j("3"))), &light), "brushes[0]['geometry'] must be an object"),
        (lvl(&b("door_distance", Some(j("[128]"))), &light), "brushes[0]['door_distance'] must be a number"),
        (lvl(&b("speed", Some(j("true"))), &light), "brushes[0]['speed'] must be a number"),
        (lvl(&b("name", Some(j(r#"["wall"]"#))), &light), "brushes[0]['name'] must be a name, not a list"),
        (lvl(&b("io_connections", Some(j(r#"["OnTrigger"]"#))), &light), "brushes[0]['io_connections'] must be a list of objects"),
        (lvl(&brush, &j(r#"{"type": "light", "pos": [0, 0, 0], "properties": []}"#)), "things[0]['properties'] must be an object"),
        (lvl(&brush, &l("id", j(r#"["l1"]"#))), "things[0]['id'] must be a name, not a list"),
        (lvl(&brush, &l("colour", j(r#"{"r": 255}"#))), "things[0]['colour'] must be an RGB list"),
        (lvl(&brush, &l("colour", j("[255, 0]"))), "things[0]['colour'] must be an RGB list"),
    ];
    for (doc, expected) in cases {
        assert_eq!(msg(fio_format::validate_level_data(&doc)), expected);
    }
    // ::test_a_well_formed_map_still_loads
    fio_format::validate_level_data(&lvl(&brush, &light)).unwrap();
}

// tests/persistence/test_finite_number_fast_path.py
#[test]
fn finite_number_answers() {
    for (v, want) in [
        ("true", false), ("false", false), ("0", true), ("-3", true), ("1180591620717411303424", true),
        ("1.5", true), ("-0.0", true), ("NaN", false), ("Infinity", false), ("-Infinity", false),
        (r#""1""#, false), ("null", false), ("[1]", false),
    ] {
        assert_eq!(finite_number(&j(v)).unwrap(), want, "{v}");
    }
    // ::test_an_int_no_float_can_hold_fails_as_it_did: OverflowError.
    let huge = Value::BigInt(format!("1{}", "0".repeat(400)).into());
    assert_eq!(finite_number(&huge).unwrap_err().kind, PyExc::OverflowError);
}

// ::test_every_value_of_every_stock_map_gets_the_same_answer (the reference
// rule: not bool, a real number, finite) over every shipped map value.
#[test]
fn finite_number_over_the_stock_maps() {
    fn walk(v: &Value, n: &mut usize) {
        match v {
            Value::Object(m) => m.values().for_each(|x| walk(x, n)),
            Value::Array(a) => a.iter().for_each(|x| walk(x, n)),
            other => {
                let reference = match other {
                    Value::Int(_) => true,
                    Value::Float(f) => f.is_finite(),
                    _ => false,
                };
                assert_eq!(finite_number(other).unwrap(), reference);
                *n += 1;
            }
        }
    }
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../maps");
    let Ok(rd) = std::fs::read_dir(&dir) else { return };
    let mut seen = 0;
    for e in rd.flatten() {
        if e.path().extension().is_some_and(|x| x == "json") {
            walk(&fio_json::parse_bytes(&std::fs::read(e.path()).unwrap()).unwrap(), &mut seen);
        }
    }
    assert!(seen > 10000);
}

fn terrain() -> Value {
    j(r#"{"enabled": true, "seed": 42, "biome": "Desert Canyon", "chunk_size": 256,
        "mesh_scale": 1.0, "base_resolution": 48, "offset_x": 0, "offset_y": 0.0,
        "offset_z": 0, "min_chunk_x": -2, "max_chunk_x": 2, "min_chunk_z": -2,
        "max_chunk_z": 2, "grass_density": 0.02, "grass_height": 6.0,
        "grass_color": [0.2, 0.5, 0.1], "grass_tip_color": null,
        "grass_height_range": null, "appearance": {}, "custom_biome": {
            "name": "Desert Canyon", "height_scale": 200.0, "hills_scale": 0.002,
            "mountains_enabled": false, "color_gradient": [[0.0, [0.6, 0.4, 0.25]]],
            "blend_weights": [1.0, 0.3, 0.0, 0.0]},
        "sculpt_offsets": [[0, 0, 1.5], [-3, 7, -2]], "sculpt_grid_resolution": 4.0,
        "texture_paint_resolution": 512, "texture_paint": []}"#)
}

fn terrain_map(changes: &[(&str, &str)]) -> Value {
    let mut t = terrain();
    for (k, v) in changes {
        t.as_object_mut().unwrap().insert(*k, j(v));
    }
    let mut m = j(r#"{"version": 5, "brushes": [], "things": []}"#);
    m.as_object_mut().unwrap().insert("terrain_data", t);
    m
}

// tests/persistence/test_terrain_data_validation.py::test_a_well_formed_terrain_passes
#[test]
fn well_formed_terrain_passes() {
    validate_map(&terrain_map(&[])).unwrap();
    validate_map(&j(r#"{"brushes": [], "things": [], "terrain_data": {}}"#)).unwrap();
    validate_map(&j(r#"{"brushes": [], "things": [], "terrain_data": null}"#)).unwrap();
}

// ::test_a_malformed_terrain_is_refused_naming_the_field
#[test]
fn malformed_terrain_names_the_field() {
    let seed_msg = format!("terrain_data['seed'] must be a whole number from 0 to {TERRAIN_SEED_MAX}");
    let max_plus = (TERRAIN_SEED_MAX + 1).to_string();
    let cases: Vec<(&str, &str, String)> = vec![
        ("seed", r#""abc""#, seed_msg.clone()),
        ("seed", "1.5", seed_msg.clone()),
        ("seed", "1000000000000000000000000000000", seed_msg.clone()),
        ("seed", "-1", seed_msg.clone()),
        ("seed", &max_plus, seed_msg.clone()),
        ("seed", "true", seed_msg.clone()),
        ("seed", "NaN", seed_msg.clone()),
        ("grass_density", r#""x""#, "terrain_data['grass_density'] must be a number".into()),
        ("grass_density", "NaN", "terrain_data['grass_density'] must be a number".into()),
        ("grass_height", r#""tall""#, "terrain_data['grass_height'] must be a number".into()),
        ("heightmap_strength", r#""x""#, "terrain_data['heightmap_strength'] must be a number".into()),
        ("chunk_size", "Infinity", "terrain_data['chunk_size'] must be a number".into()),
        ("offset_y", "null", "terrain_data['offset_y'] must be a number".into()),
        ("biome", "[1]", "terrain_data['biome'] must be a string".into()),
        ("heightmap_blob", "5", "terrain_data['heightmap_blob'] must be a string".into()),
        ("appearance", r#""x""#, "terrain_data['appearance'] must be an object".into()),
        ("custom_biome", "[1, 2]", "terrain_data['custom_biome'] must be an object".into()),
        ("custom_biome", r#"{"height_scale": "x"}"#, "terrain_data['custom_biome']['height_scale'] must be a number".into()),
        ("custom_biome", r#"{"hills_scale": Infinity}"#, "terrain_data['custom_biome']['hills_scale'] must be a number".into()),
        ("sculpt_offsets", r#"{"0,0": 1}"#, "terrain_data['sculpt_offsets'] must be a list".into()),
        ("sculpt_offsets", "[[0, 0, NaN]]", "terrain_data['sculpt_offsets'][0] must be [gx, gz, offset], three finite numbers".into()),
        ("sculpt_offsets", "[[0, 0, 1.0], [1, 1, Infinity]]", "terrain_data['sculpt_offsets'][1] must be [gx, gz, offset], three finite numbers".into()),
        ("sculpt_offsets", "[[0, 0]]", "terrain_data['sculpt_offsets'][0] must be [gx, gz, offset], three finite numbers".into()),
        ("sculpt_offsets", r#"[[0, 0, "1"]]"#, "terrain_data['sculpt_offsets'][0] must be [gx, gz, offset], three finite numbers".into()),
        ("sculpt_offsets", "[[true, false, true]]", "terrain_data['sculpt_offsets'][0] must be [gx, gz, offset], three finite numbers".into()),
        ("csg_subtractions", "[[0, 0, 0, Infinity, 1, 1]]", "terrain_data['csg_subtractions'][0] must be six numbers within the world".into()),
        ("paint_stamps", r#""x""#, "terrain_data['paint_stamps'] must be a list".into()),
    ];
    for (field, value, expected) in cases {
        assert_eq!(msg(validate_map(&terrain_map(&[(field, value)]))), expected, "{field}={value}");
    }
}

/// NumPy's fast path lets a bool through when numbers share the array.
#[test]
fn sculpt_fast_path_promotes_bools() {
    validate_map(&terrain_map(&[("sculpt_offsets", "[[1, true, 2.5]]")])).unwrap();
}

// ::test_terrain_data_must_be_an_object
#[test]
fn terrain_data_must_be_an_object() {
    for t in ["[1]", r#""terrain""#, "7"] {
        let doc = j(&format!(r#"{{"brushes": [], "things": [], "terrain_data": {t}}}"#));
        assert_eq!(msg(validate_map(&doc)), "a map's 'terrain_data' must be an object");
    }
}

// ::test_a_save_carrying_a_bad_terrain_is_refused
#[test]
fn save_with_bad_terrain() {
    let mut s = Map::new();
    s.insert("level", terrain_map(&[("seed", r#""abc""#)]));
    assert!(msg(validate_snapshot(&s)).contains("seed"));
}

fn sphere_planes(count: usize) -> Value {
    let golden = std::f64::consts::PI * (3.0 - 5f64.sqrt());
    let planes: Vec<Value> = (0..count)
        .map(|i| {
            let y = 1.0 - 2.0 * (i as f64 + 0.5) / count as f64;
            let r = (1.0 - y * y).sqrt();
            let g = golden * i as f64;
            let mut p = Map::new();
            p.insert("n", Value::vec3([r * g.cos(), y, r * g.sin()]));
            p.insert("d", Value::Float(64.0));
            Value::Object(p)
        })
        .collect();
    let mut geo = Map::new();
    geo.insert("planes", Value::Array(planes));
    let mut b = Map::new();
    b.insert("pos", j("[0, 0, 0]"));
    b.insert("geometry", Value::Object(geo));
    let mut m = Map::new();
    m.insert("brushes", Value::Array(vec![Value::Object(b)]));
    m.insert("things", j("[]"));
    Value::Object(m)
}

// ::test_a_brush_at_the_plane_cap_passes / ::test_a_brush_past_the_plane_cap_is_refused
#[test]
fn plane_cap() {
    validate_map(&sphere_planes(MAX_BRUSH_PLANES)).unwrap();
    assert_eq!(
        msg(validate_map(&sphere_planes(MAX_BRUSH_PLANES + 1))),
        "brushes[0]['geometry']['planes'] has 257 planes (a brush may have at most 256)"
    );
}

// tests/engine/test_terrain_set_data.py::test_additional_terrains_are_validated
#[test]
fn additional_terrains() {
    let base = r#""version": 5, "brushes": [], "things": [], "terrain_data": {"id": "a", "seed": 1}"#;
    validate_map(&j(&format!(r#"{{{base}, "additional_terrains": [{{"id": "b", "seed": 2}}]}}"#))).unwrap();
    assert_eq!(
        msg(validate_map(&j(&format!(r#"{{{base}, "additional_terrains": {{"a": 1}}}}"#)))),
        "a map's 'additional_terrains' must be a list"
    );
    assert!(msg(validate_map(&j(&format!(r#"{{{base}, "additional_terrains": [{{"seed": "abc"}}]}}"#)))).contains("seed"));
    let many = vec!["{}"; 64].join(", ");
    assert_eq!(
        msg(validate_map(&j(&format!(r#"{{{base}, "additional_terrains": [{many}]}}"#)))),
        "a map may have at most 64 terrains"
    );
    assert_eq!(
        msg(validate_map(&j(&format!(r#"{{{base}, "additional_terrains": [{{"id": 7}}]}}"#)))),
        "additional_terrains[]['id'] must be a string"
    );
}

// tests/regression/test_release_hardening_3_5_1.py (world limits) and
// player/tests/test_world_validation.py (names in the messages).
#[test]
fn world_limits() {
    assert_eq!(
        msg(validate_map(&j(r#"{"brushes": [{"pos": [1e308, 0, 0], "size": [1, 1, 1]}]}"#))),
        "brushes[0]['pos'] lies beyond the world (more than 1e+07 units out)"
    );
    assert!(validate_map(&j(r#"{"things": [{"pos": [0, -1e9, 0]}]}"#)).is_err());
    let floor = r#"{"pos": [0, -16, 0], "size": [1024, 32, 1024]}"#;
    let start = r#"{"type": "PlayerStart", "pos": [0, 128, 0]}"#;
    let cases = [
        (format!(r#"{{"brushes": [{floor}, {{"pos": [0, 0, 0], "size": [1e308, 64, 64]}}], "things": [{start}]}}"#), "brushes[1]['size']"),
        (format!(r#"{{"brushes": [{floor}, {{"pos": "abc", "size": [64, 64, 64]}}], "things": [{start}]}}"#), "brushes[1]['pos']"),
        (format!(r#"{{"brushes": [{floor}], "things": [{start}, 5]}}"#), "things[1]"),
        (format!(r#"{{"brushes": [{floor}], "things": [{start}, {{"type": "Light", "pos": [0, 64, 0], "properties": {{"radius": Infinity}}}}]}}"#), "radius"),
        (format!(r#"{{"brushes": [{floor}], "things": [{start}, {{"type": "prop", "pos": [0, 64, 0], "properties": {{"collision_size": [1e308, 1, 1]}}}}]}}"#), "collision_size"),
    ];
    for (doc, name) in cases {
        assert!(msg(validate_map(&j(&doc))).contains(name), "{name}");
    }
    let footprint = j(r#"{"brushes": [{"pos": [0, 0, 0], "size": [400000, 1, 400000]}]}"#);
    assert_eq!(
        msg(validate_map(&footprint)),
        "brushes[0]['size'] covers too much ground to be played (more than 262144 cells of 512 units)"
    );
}

#[test]
fn python_truthiness_and_type_rules() {
    // `level_data.get(kind) or []`: falsy non-lists pass, truthy ones do not.
    validate_map(&j(r#"{"brushes": {}, "things": 0}"#)).unwrap();
    validate_map(&j(r#"{"brushes": "", "things": false}"#)).unwrap();
    assert_eq!(msg(validate_map(&j(r#"{"brushes": "x"}"#))), "a map's 'brushes' must be a list");
    assert_eq!(msg(validate_map(&j("[]"))), "a map must be a JSON object");
    assert_eq!(msg(validate_level(&j("5"), true, "save's delta")), "a save's delta must be a JSON object");
    // A thing needs no pos; a brush with planes needs no size.
    validate_map(&j(r#"{"things": [{"type": "light"}]}"#)).unwrap();
    validate_map(&j(r#"{"brushes": [{"pos": [0, 0, 0], "geometry": {"planes": [{"n": [0, 1, 0], "d": 8}]}}]}"#)).unwrap();
    // A model_path / destination_spawn that is present but null is refused.
    assert_eq!(
        msg(validate_map(&j(r#"{"things": [{"type": "Prop", "properties": {"model_path": null}}]}"#))),
        "things[0]['model_path'] must be a path"
    );
    assert_eq!(
        msg(validate_map(&j(r#"{"things": [{"type": "LevelChanger", "properties": {"destination_spawn": 3}}]}"#))),
        "things[0]['destination_spawn'] must be a PlayerStart name"
    );
    assert_eq!(
        msg(validate_map(&j(r#"{"things": [{"type": "PlayerStart", "properties": {"primary": 1}}]}"#))),
        "things[0]['primary'] must be true or false"
    );
    assert_eq!(
        msg(validate_map(&j(r#"{"things": [{"type": "PlayerStart", "properties": {"creation_index": 1.0}}]}"#))),
        "things[0]['creation_index'] must be a whole number"
    );
    // An int no float can hold is "not finite"; a bool scale is not a number.
    let big = format!("1{}", "0".repeat(400));
    assert_eq!(
        msg(validate_map(&j(&format!(r#"{{"things": [{{"type": "light", "properties": {{"radius": {big}}}}}]}}"#)))),
        "things[0]['radius'] holds a number that is not finite"
    );
    assert_eq!(
        msg(validate_map(&j(r#"{"things": [{"type": "prop", "properties": {"scale": true}}]}"#))),
        "things[0]['scale'] must be a number or a 3-element vector"
    );
    // ...but a vector holding one raises OverflowError, as math.isfinite does.
    let doc = j(&format!(r#"{{"brushes": [{{"pos": [0, {big}, 0], "size": [1, 1, 1]}}]}}"#));
    assert_eq!(validate_map(&doc).unwrap_err().kind, PyExc::OverflowError);
    // items
    assert_eq!(
        msg(validate_map(&j(r#"{"items": {"gun1": {}}}"#))),
        "items['gun1'] is a built-in item and cannot be redefined"
    );
    assert_eq!(
        msg(validate_map(&j(r#"{"items": {"knife": {}}}"#))),
        "items['knife'] is not an item slot (custom slots: custom1, custom2)"
    );
    assert_eq!(msg(validate_map(&j(r#"{"items": {"custom1": 3}}"#))), "items['custom1'] must be an object");
    assert_eq!(msg(validate_map(&j(r#"{"items": []}"#))), "a map's 'items' must be an object");
    // Save runtime keys are quoted with repr().
    let mut s = Map::new();
    s.insert("runtime", j(r#"{"timer_states": {"it's": []}}"#));
    assert_eq!(msg(validate_snapshot(&s)), "save runtime['timer_states'][\"it's\"] must be an object");
    let mut s = Map::new();
    s.insert("cell_deltas", j(r#"{"3_4": {"brushes": [5]}}"#));
    assert_eq!(msg(validate_snapshot(&s)), "brushes[0] is not an object");
    let mut s = Map::new();
    s.insert("cell_deltas", j(r#"{"3_4": 5}"#));
    assert_eq!(msg(validate_snapshot(&s)), "a save's cell 3_4 must be a JSON object");
}

// tests/persistence/test_terrain_data_validation.py::test_every_shipped_map_passes
#[test]
fn every_shipped_map_passes() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../maps");
    let Ok(rd) = std::fs::read_dir(&dir) else { return };
    let mut n = 0;
    for e in rd.flatten() {
        if e.path().extension().is_some_and(|x| x == "json") {
            let v = fio_json::parse_bytes(&std::fs::read(e.path()).unwrap()).unwrap();
            validate_map(&v).unwrap_or_else(|err| panic!("{}: {err}", e.path().display()));
            n += 1;
        }
    }
    assert!(n > 30);
}
