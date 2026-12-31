//! Ports of the headless parts of tests/engine/test_brush_kinds.py,
//! tests/engine/test_tool_textures_move.py and
//! tests/engine/test_clip_and_nodraw_brushes.py.

mod common;
use common::*;

use fio_geometry::faces::{self, MaterialEdit};
use fio_geometry::kinds::{self, Kind};
use fio_geometry::tool_textures as tt;
use fio_geometry::*;
use fio_json::{Map, Value};
use fio_math::DVec3;

fn b(props: &[(&str, Value)]) -> Map {
    box_brush_with("b", DVec3::ZERO, DVec3::splat(64.0), props)
}

fn tex(pairs: &[(&str, &str)]) -> Value {
    let mut m = Map::new();
    for (k, x) in pairs {
        m.insert(*k, Value::Str((*x).into()));
    }
    Value::Object(m)
}

fn volume() -> Map {
    let mut v = box_brush("vol", v(0.0, 128.0, 0.0), DVec3::splat(256.0));
    kinds::make_gravity_volume(&mut v);
    v
}

#[test]
fn refusals() {
    // test_a_logic_physics_water_or_fog_brush_cannot_be_a_gravity_volume
    for p in [
        ("is_trigger", Value::Bool(true)),
        ("is_mover", true.into()),
        ("is_door", true.into()),
        ("is_physics", true.into()),
        ("shader", "Water".into()),
        ("is_water", true.into()),
        ("shader", "Fog".into()),
        ("is_fog", true.into()),
        ("textures", tex(&[("top", "water_blue.png")])),
    ] {
        assert_eq!(kinds::refusal(&b(&[p.clone()]), Kind::Gravity), Some(kinds::NOT_GRAVITY), "{p:?}");
    }
    // test_a_plain_glass_or_coloured_brush_can_be_a_gravity_volume
    for p in [vec![], vec![("shader", Value::from("Glass"))], vec![("shader", "Glow".into())], vec![("colour", Value::Array(vec![1.into(), 0.into(), 0.into()]))]] {
        assert_eq!(kinds::refusal(&b(&p), Kind::Gravity), None);
    }
    // test_a_physics_brush_refuses_the_water_and_fog_shaders_only
    let crate_ = b(&[("is_physics", true.into())]);
    assert_eq!(kinds::refusal(&crate_, Kind::Shader(Some("Water"))), Some(kinds::NOT_WATER_FOG));
    assert_eq!(kinds::refusal(&crate_, Kind::Shader(Some("Fog"))), Some(kinds::NOT_WATER_FOG));
    assert_eq!(kinds::refusal(&crate_, Kind::Shader(Some("Glass"))), None);
    assert_eq!(kinds::refusal(&crate_, Kind::Trigger), Some(kinds::NOT_TRIGGER));
    assert_eq!(kinds::refusal(&crate_, Kind::Mover), Some(kinds::NOT_MOVER));
    // test_a_trigger_or_volume_has_no_shader_and_no_colour
    for brush in [b(&[("is_trigger", true.into())]), volume()] {
        for s in ["Glass", "Glow", "Water", "Fog"] {
            assert!(kinds::refusal(&brush, Kind::Shader(Some(s))).is_some());
        }
        assert_eq!(kinds::refusal(&brush, Kind::Shader(Some("<None>"))), None);
        assert_eq!(kinds::refusal(&brush, Kind::Colour), Some(kinds::NOT_COLOUR));
    }
    assert_eq!(kinds::refusal(&volume(), Kind::Mover), Some(kinds::NOT_MOVER));
    assert_eq!(kinds::refusal(&b(&[]), Kind::Colour), None);
}

// test_making_a_volume_writes_its_defaults_and_strips_its_look
#[test]
fn making_a_volume_writes_defaults_and_strips_its_look() {
    let mut x = b(&[
        ("shader", "Glass".into()),
        ("glass_opacity", Value::Float(0.3)),
        ("colour", Value::Array(vec![1.into(), 0.into(), 0.into()])),
        ("tint", Value::Array(vec![0.into(), 1.into(), 0.into()])),
        ("glow_intensity", Value::Float(4.0)),
        ("textures", tex(&[("top", "water_a.png"), ("north", "bricks.png")])),
    ]);
    kinds::make_gravity_volume(&mut x);
    assert_eq!(x.get(kinds::GRAVITY_FLAG), Some(&Value::Bool(true)));
    for (k, val) in kinds::gravity_defaults() {
        assert_eq!(x.get(k), Some(&val));
    }
    for k in ["shader", "glass_opacity", "colour", "tint", "glow_intensity"] {
        assert!(!x.contains_key(k), "{k}");
    }
    let t = x.get("textures").unwrap().as_object().unwrap();
    assert!(t.values().all(|v| v == &Value::Str(kinds::GRAVITY_TEXTURE.into())));
    kinds::unmake_gravity_volume(&mut x);
    assert!(!x.contains_key(kinds::GRAVITY_FLAG));
    let t = x.get("textures").unwrap().as_object().unwrap();
    assert_eq!(t.get("north"), Some(&Value::Str("bricks.png".into())));
    assert_eq!(t.get("top"), Some(&Value::Str("water_a.png".into())));
}

#[test]
fn making_a_volume_keeps_settings_it_had() {
    let mut x = b(&[("gravity_direction", "up".into()), ("gravity_strength", Value::Float(0.0))]);
    kinds::make_gravity_volume(&mut x);
    assert_eq!(x.get("gravity_direction"), Some(&Value::Str("up".into())));
    assert_eq!(x.get("gravity_strength"), Some(&Value::Float(0.0)));
}

// test_sanitise_leaves_plain_and_valid_brushes_alone
#[test]
fn sanitise_leaves_valid_brushes_alone() {
    for mut x in [
        b(&[("colour", Value::Array(vec![1.into(), 0.into(), 0.into()])), ("shader", "Glass".into())]),
        b(&[("is_trigger", true.into()), ("is_mover", true.into())]),
        b(&[("is_physics", true.into()), ("shader", "Glass".into())]),
        volume(),
    ] {
        let before = x.clone();
        assert!(kinds::sanitise(&mut x).is_empty());
        assert_eq!(x, before);
    }
}

// test_sanitise_a_volume_drops_every_other_kind_and_its_look
#[test]
fn sanitise_a_volume() {
    let mut x = b(&[
        ("is_gravity_volume", true.into()),
        ("is_trigger", true.into()),
        ("is_mover", true.into()),
        ("is_door", true.into()),
        ("is_physics", true.into()),
        ("physics_density", Value::Float(2.0)),
        ("shader", "Fog".into()),
        ("is_fog", true.into()),
        ("fog_density", Value::Float(2.0)),
        ("colour", Value::Array(vec![1.into(), 0.into(), 0.into()])),
    ]);
    let dropped = kinds::sanitise(&mut x);
    for w in ["trigger", "mover", "door", "prop_physics", "fog", "colour"] {
        assert!(dropped.iter().any(|d| d == w), "{w}");
    }
    for k in ["is_trigger", "is_mover", "is_door", "is_physics", "physics_density", "shader", "is_fog", "fog_density", "colour"] {
        assert!(!x.contains_key(k), "{k}");
    }
    assert!(kinds::conflicts(&x).is_empty());
}

#[test]
fn sanitise_physics_and_triggers() {
    // test_sanitise_a_physics_brush_drops_logic_water_and_fog
    let mut c = b(&[("is_physics", true.into()), ("is_trigger", true.into()), ("is_door", true.into()), ("shader", "Water".into()), ("water_opacity", Value::Float(0.5))]);
    let mut d = kinds::sanitise(&mut c);
    d.sort();
    assert_eq!(d, vec!["door", "trigger", "water"]);
    assert!(kinds::is_physics(&c));
    for k in ["is_trigger", "is_door", "shader", "water_opacity"] {
        assert!(!c.contains_key(k));
    }
    // test_a_physics_brush_water_by_its_textures_stops_being_physics
    let mut w = b(&[("is_physics", true.into()), ("physics_density", Value::Float(1.0)), ("textures", tex(&[("top", "water_deep.png")]))]);
    assert_eq!(kinds::sanitise(&mut w), vec!["water"]);
    assert!(!kinds::is_physics(&w) && !w.contains_key("physics_density"));
    // test_sanitise_a_trigger_drops_water_fog_shader_and_colour
    let mut t = b(&[("is_trigger", true.into()), ("shader", "Glass".into()), ("glass_opacity", Value::Float(0.2)), ("colour", Value::Array(vec![])), ("tint", Value::Array(vec![]))]);
    let mut d = kinds::sanitise(&mut t);
    d.sort();
    assert_eq!(d, vec!["colour", "shader Glass"]);
    let mut water = b(&[("is_trigger", true.into()), ("is_water", true.into())]);
    assert_eq!(kinds::sanitise(&mut water), vec!["water"]);
    assert!(!water.contains_key("is_water"));
}

// test_sanitise_a_volume_dewaters_a_redundant_plane_too
#[test]
fn sanitise_a_volume_dewaters_a_redundant_plane() {
    let mut x = b(&[("is_gravity_volume", true.into())]);
    box_to_geometry(&mut x);
    {
        let ps = brush::planes_mut(&mut x).unwrap();
        let mut extra = Map::new();
        extra.insert("n", fl3(v(1.0, 0.0, 0.0)));
        extra.insert("d", Value::Float(64.0));
        extra.insert("texture", "water_deep.png".into());
        ps.push(Value::Object(extra));
        ps[2].as_object_mut().unwrap().insert("texture", "water_top.png".into());
    }
    assert_eq!(faces::face_keys(&x).len(), 6);
    assert_eq!(kinds::sanitise(&mut x), vec!["water"]);
    assert!(!kinds::is_water_brush(&x) && kinds::playable(&x));
    let ps = planes(&x);
    assert_eq!(ps.len(), 7);
    assert_eq!(planes::plane_d(&ps[6]), 64.0);
    assert_eq!(ps[6].get("texture"), Some(&Value::Str(kinds::VOLUME_TEXTURE.into())));
    assert_eq!(ps[2].get("texture"), ps[6].get("texture"));
    assert!(convex(&x).is_valid());
}

// test_playable_skips_conflicts_play_cannot_resolve
#[test]
fn playable() {
    assert!(kinds::playable(&volume()));
    assert!(kinds::playable(&b(&[("is_physics", true.into())])));
    let mut v1 = volume();
    v1.insert("is_trigger", true.into());
    assert!(!kinds::playable(&v1));
    assert!(!kinds::playable(&b(&[("is_physics", true.into()), ("is_door", true.into())])));
    assert!(!kinds::playable(&b(&[("is_physics", true.into()), ("shader", "Water".into())])));
    let mut v2 = volume();
    v2.insert("colour", Value::Array(vec![]));
    assert!(kinds::playable(&v2));
}

#[test]
fn triggers_stash_and_restore_their_faces() {
    let mut t = b(&[("textures", tex(&[("top", "a.png"), ("north", "b.png")]))]);
    kinds::make_trigger(&mut t);
    assert_eq!(t.get("trigger_type"), Some(&Value::Str("Once".into())));
    assert_eq!(faces::face_material(&t, "south").texture, kinds::VOLUME_TEXTURE);
    kinds::unmake_trigger(&mut t);
    assert_eq!(faces::face_material(&t, "top").texture, "a.png");
    assert!(!t.contains_key(kinds::STASH_KEY) && !t.contains_key("trigger_type"));
}

#[test]
fn clip_brushes_are_plain_solid_brushes() {
    let mut c = b(&[("is_trigger", true.into()), ("shader", "Glass".into()), ("operation", "subtract".into()), ("clip_filters", Value::Array(vec!["player".into()]))]);
    for t in faces::FACE_TAGS {
        faces::set_face_material(&mut c, t, &MaterialEdit::default().texture(tt::CLIP));
    }
    assert!(kinds::is_clip(&c));
    assert_eq!(kinds::refusal(&c, Kind::Trigger), Some(kinds::NOT_CLIP));
    let dropped = kinds::sanitise(&mut c);
    assert_eq!(dropped, vec!["trigger", "shader Glass", "subtract"]);
    assert_eq!(c.get("operation"), Some(&Value::Str("add".into())));
    assert!(kinds::blocks(&c, "player") && !kinds::blocks(&c, "monsters"));
    assert_eq!(kinds::passes_mask(&c), kinds::PASS_SHOTS | kinds::PASS_PROPS | kinds::PASS_MONSTERS);
    assert_eq!(kinds::mark_passes(&mut c), kinds::passes_mask(&c));
    assert_eq!(kinds::parse_actors(Some(&Value::Str("Monster, physics".into())), &[]), vec!["props", "monsters"]);
}

/// A map that is opened keeps the colour, and the settings of a shader it
/// does not have, of a brush with nodraw or clip on every face, whether or not
/// anything else of it is mended; the commands that make such a brush drop them.
#[test]
fn an_opened_clip_brush_keeps_its_colour() {
    let grey = || Value::Array(vec![0.9.into(), 0.8.into(), 0.7.into()]);
    for texture in [tt::NODRAW, tt::CLIP] {
        let mut c = b(&[("colour", grey()), ("tint", grey()), ("glow_color", grey()), ("glow_intensity", 0.9.into())]);
        for t in faces::FACE_TAGS {
            faces::set_face_material(&mut c, t, &MaterialEdit::default().texture(texture));
        }
        let before = c.clone();
        assert!(kinds::conflicts(&c).is_empty());
        assert!(kinds::sanitise(&mut c).is_empty());
        assert_eq!(c, before);

        let mut other = before.clone();
        other.insert("is_trigger", true.into());
        other.insert("operation", "subtract".into());
        assert_eq!(kinds::sanitise(&mut other), vec!["trigger", "subtract"]);
        for k in ["colour", "tint", "glow_color", "glow_intensity"] {
            assert_eq!(other.get(k), before.get(k), "{k}");
        }

        assert_eq!(kinds::make_clip(&mut c), vec!["colour"]);
        assert!(!c.contains_key("colour") && !c.contains_key("glow_color"));
    }
}

// --- tests/engine/test_tool_textures_move.py -------------------------------

#[test]
fn old_names_become_the_tools_ones() {
    for (old, new) in [
        ("nodraw.jpg", tt::NODRAW),
        ("clip.jpg", tt::CLIP),
        ("trigger.jpg", tt::TRIGGER),
        ("gravity.jpg", tt::GRAVITY),
        ("/assets/textures/nodraw.jpg", tt::NODRAW),
        ("assets/textures/clip.jpg", tt::CLIP),
        ("textures/trigger.jpg", tt::TRIGGER),
        ("Assets\\Textures\\NODRAW.JPG", tt::NODRAW),
        ("nodraw.png", tt::NODRAW),
        ("assets/textures/tools/clip.jpg", tt::CLIP),
        (tt::CLIP, tt::CLIP),
    ] {
        assert_eq!(tt::migrate_name(old), Some(new), "{old}");
    }
    for name in ["cobblestone.jpg", "walls/clip.jpg", "clipper.jpg", "nodraw", "Dev/128.jpg"] {
        assert_eq!(tt::migrate_name(name), None, "{name}");
    }
    assert_eq!(tt::migrate_value(&Value::Null), Value::Null);
    assert_eq!(tt::migrate_value(&Value::Int(3)), Value::Int(3));
}

fn tbox(extra: &[(&str, Value)]) -> Map {
    let mut m = Map::new();
    m.insert("id", "b".into());
    m.insert("pos", Value::Array(vec![0.into(), 0.into(), 0.into()]));
    m.insert("size", Value::Array(vec![64.into(), 64.into(), 64.into()]));
    let mut t = Map::new();
    for f in ["north", "south", "east", "west", "top", "down"] {
        t.insert(f, "nodraw.jpg".into());
    }
    m.insert("textures", Value::Object(t));
    for (k, x) in extra {
        m.insert(*k, x.clone());
    }
    m
}

#[test]
fn a_record_is_renamed_once() {
    let mut r = tbox(&[]);
    r.get_mut("textures").unwrap().as_object_mut().unwrap().insert("top", "cobblestone.jpg".into());
    assert!(tt::migrate_brush(&mut r));
    let t = r.get("textures").unwrap();
    assert_eq!(t.get("north"), Some(&Value::Str(tt::NODRAW.into())));
    assert_eq!(t.get("top"), Some(&Value::Str("cobblestone.jpg".into())));
    assert!(!tt::migrate_brush(&mut r));
}

#[test]
fn an_angled_brush_s_planes_are_renamed() {
    let mut r = Map::new();
    let p1 = fio_json::parse(r#"{"normal": [0, 0, 1], "dist": 8, "texture": "clip.jpg"}"#).unwrap();
    let p2 = fio_json::parse(r#"{"normal": [0, 0, -1], "dist": 8, "texture": "Stone.png"}"#).unwrap();
    let mut g = Map::new();
    g.insert("planes", Value::Array(vec![p1, p2]));
    r.insert("geometry", Value::Object(g));
    tt::migrate_brush(&mut r);
    let ts: Vec<_> = planes(&r).iter().map(|p| p.get("texture").cloned().unwrap()).collect();
    assert_eq!(ts, vec![Value::Str(tt::CLIP.into()), Value::Str("Stone.png".into())]);
}

#[test]
fn a_gravity_volume_takes_the_gravity_texture() {
    let mut t = Map::new();
    for f in ["north", "south", "east", "west", "top", "down"] {
        t.insert(f, "trigger.jpg".into());
    }
    let mut r = tbox(&[("is_gravity_volume", true.into()), ("textures", Value::Object(t))]);
    assert!(tt::migrate_brush(&mut r));
    for f in faces::FACE_TAGS {
        assert_eq!(faces::face_material(&r, f).texture, tt::GRAVITY);
    }
    // The old volume's trigger texture is not kept as its own look.
    assert_eq!(r.get(kinds::STASH_KEY), Some(&Value::Object(Map::new())));
}

#[test]
fn every_map_version_is_scanned() {
    for version in [None, Some(3), Some(4), Some(5)] {
        let mut level = Map::new();
        level.insert("brushes", Value::Array(vec![Value::Object(tbox(&[]))]));
        if let Some(v) = version {
            level.insert("version", Value::Int(v));
        }
        assert_eq!(tt::migrate_level(&mut level), 1);
        assert_eq!(brushes_of(&level)[0].get("textures").unwrap().get("top"), Some(&Value::Str(tt::NODRAW.into())));
    }
}

#[test]
fn no_shipped_map_names_an_old_tool_texture_that_load_misses() {
    for (name, mut level) in shipped_maps() {
        tt::migrate_level(&mut level);
        for brush in brushes_of(&level) {
            assert!(!tt::needs_migration(&brush) || brush.get("is_gravity_volume").is_some_and(Value::truthy), "{name}");
        }
    }
}

#[test]
fn tool_opacity_from_settings() {
    for (text, want) in [(None, 0.30), (Some("30"), 0.30), (Some("50"), 0.50), (Some("0"), 0.0), (Some("100"), 1.0), (Some("150"), 1.0), (Some("-5"), 0.0), (Some("abc"), 0.30), (Some("nan"), 0.30), (Some("42.5"), 0.425)] {
        assert!((tt::opacity(text) - want).abs() < 1e-12, "{text:?}");
    }
}

#[test]
fn a_section_is_a_box_and_nothing_else() {
    let mut s = b(&[
        ("shader", "Glass".into()),
        ("colour", Value::Array(vec![1.into(), 0.into(), 0.into()])),
        ("textures", tex(&[("top", "water_a.png"), ("north", "bricks.png")])),
    ]);
    kinds::make_section(&mut s);
    assert!(kinds::is_section(&s) && kinds::section_on(&s) && !kinds::section_auto(&s));
    assert!(!s.contains_key("shader") && !s.contains_key("colour"));
    for (k, val) in kinds::section_defaults() {
        assert_eq!(s.get(k), Some(&val));
    }
    for k in [Kind::Trigger, Kind::Mover, Kind::Gravity, Kind::Shader(Some("Fog")), Kind::Colour] {
        assert!(kinds::refusal(&s, k).is_some());
    }
    assert_eq!(kinds::refusal(&b(&[]), Kind::Section), None);
    for p in [("is_trigger", Value::Bool(true)), ("is_mover", true.into()), ("is_physics", true.into()), ("is_gravity_volume", true.into()), ("shader", "Water".into())] {
        assert_eq!(kinds::refusal(&b(&[p]), Kind::Section), Some(kinds::NOT_SECTION));
    }
    let before = s.clone();
    assert!(kinds::sanitise(&mut s).is_empty());
    assert_eq!(s, before);
    // One from a map that says it is more is a section alone.
    s.insert("is_trigger", Value::Bool(true));
    s.insert("is_gravity_volume", Value::Bool(true));
    assert!(!kinds::sanitise(&mut s).is_empty());
    assert!(kinds::is_section(&s) && !s.contains_key("is_trigger") && !s.contains_key("is_gravity_volume"));
    kinds::unmake_section(&mut s);
    assert!(!kinds::is_section(&s) && !s.contains_key(kinds::SECTION_ON) && !s.contains_key(kinds::SECTION_AUTO));
    assert_eq!(s.get("textures").unwrap().get("north"), Some(&Value::Str("bricks.png".into())));
}
