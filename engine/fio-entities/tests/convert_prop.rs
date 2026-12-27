//! Convert To > Prop Physics / Prop, and a mass that follows its size.

use fio_entities::prop::{convert_prop, is_physics_prop, scaled_mass};
use fio_json::{parse, Map, Value};

fn prop(model: &str, scale: &str) -> Map {
    let text = format!(
        r#"{{"model_path": "{model}", "render_mode": "model", "scale": {scale}, "name": "A",
            "type": "prop", "collision_shape": "mesh"}}"#
    );
    parse(&text).unwrap().as_object().unwrap().clone()
}

#[test]
fn a_prop_made_physics_takes_its_models_material_and_its_sizes_mass() {
    let mut p = prop("assets/models/none.obj", "[2.0, 1.0, 1.0]");
    let before = p.clone();
    assert!(!convert_prop(&mut p, false), "it is no prop_physics");
    assert_eq!(p, before);
    assert!(convert_prop(&mut p, true) && is_physics_prop(&p));
    assert!(!convert_prop(&mut p, true), "it is one now");
    // 20 kg, twice as big.
    assert_eq!(p.get("mass"), Some(&Value::Float(40.0)));
    assert_eq!(p.get("name"), before.get("name"));
    assert_eq!(p.get("scale"), before.get("scale"));
    // Made a prop again it keeps nothing of a body's.
    assert!(convert_prop(&mut p, false) && !is_physics_prop(&p));
    assert!(!p.contains_key("mass") && !p.contains_key("topples"));

    // A drum topples and a ball bounces, as their models have it.
    let mut drum = prop("assets/models/Oil_Drum.obj", "[1, 1, 1]");
    assert!(convert_prop(&mut drum, true));
    assert_eq!(drum.get("topples"), Some(&Value::Bool(true)));
    let mut ball = prop("assets/models/ball.obj", "[1, 1, 1]");
    assert!(convert_prop(&mut ball, true));
    let bounce = |m: &Map| {
        m.get("bounciness")
            .or(m.get("restitution"))
            .and_then(Value::as_f64)
    };
    assert!(
        bounce(&ball) > bounce(&drum),
        "{:?} {:?}",
        bounce(&ball),
        bounce(&drum)
    );
    // A picture has no model to take anything from.
    let mut p = prop("assets/models/Oil_Drum.obj", "\"bad\"");
    p.insert("render_mode", "billboard".into());
    assert!(convert_prop(&mut p, true));
    assert_eq!(p.get("topples"), Some(&Value::Bool(false)));
    assert_eq!(p.get("mass"), Some(&Value::Float(20.0)));
}

/// By the volume, to a tenth of a gram, and what is no number stays.
#[test]
fn a_mass_follows_the_size() {
    for (mass, old, new, want) in [
        ("20.0", "[1, 1, 1]", "[2, 2, 2]", "160.0"),
        ("20.0", "[1, 1, 1]", "[1.1, 1.3, 0.7]", "20.02"),
        ("7.77777", "[3, 1, 1]", "[1, 1, 1]", "2.5926"),
        ("\"12.5\"", "2", "3", "42.1875"),
        ("20.0", "[1, 1, 1]", "[-2, 1, 1]", "40.0"),
        // Never below 0.2 kg, nor made nothing by a size of nothing.
        ("0.3", "[1, 1, 1]", "[0.1, 0.1, 0.1]", "0.2"),
        ("20.0", "[1, 1, 1]", "[0, 1, 1]", "20.0"),
        ("\"heavy\"", "[1, 1, 1]", "[2, 2, 2]", "\"heavy\""),
    ] {
        let [mass, old, new, want] = [mass, old, new, want].map(|s| parse(s).unwrap());
        assert_eq!(
            scaled_mass(&mass, Some(&old), Some(&new)),
            want,
            "{mass:?} {old:?} {new:?}"
        );
    }
    let mass = Value::Float(20.0);
    assert_eq!(scaled_mass(&mass, None, Some(&Value::Float(2.0))), mass);
}
