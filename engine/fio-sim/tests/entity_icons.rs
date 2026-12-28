//! What the 2D views show an entity by, the 3D view does too: every class.

use fio_entities::{EntityEnv, Registry};
use fio_json::Value;
use fio_sim::entity_rows::{class_bits, render_kind, sprite_candidates, ClassFacts, KIND_SPRITE};

#[test]
fn every_entity_with_an_icon_in_2d_has_it_in_3d() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let registry = Registry::core(EntityEnv::from_project_root(&root));
    let mut assets = fio_sim::assets::Assets::new(&root);
    let mut cx = fio_entities::EntityContext::new(Box::new(fio_entities::RandomIds::new()));
    let pos = Value::vec3([0.0; 3]);
    let mut seen = 0;
    for info in registry.classes() {
        let name = info.name();
        let made = registry.construct(name, Some(&pos), None, &mut cx);
        let Ok(made) = made else { continue };
        let made = made.to_dict();
        let Some(props) = made.get("properties").and_then(Value::as_object) else {
            continue; // (The class of all of them.)
        };
        let Some(icon) = fio_entities::icon::icon_path(name, props) else {
            continue;
        };
        assert!(assets.bytes(&icon).is_some(), "{name}: no file {icon}");
        // Drawn as what they are: a decal, an effect's fire, a monster as it
        // looks, a Prop's model.
        let facts = ClassFacts::of(info);
        let kind = render_kind(class_bits(&facts, props), false, true);
        if matches!(name, "Decal" | "Effect" | "Monster") || kind & KIND_SPRITE == 0 {
            assert!(
                matches!(name, "Decal" | "Effect" | "Monster" | "prop_physics"),
                "{name} is not seen in the 3D view"
            );
            continue;
        }
        let all = sprite_candidates(&facts, props).unwrap_or_default();
        let first = all
            .first()
            .map(|(_, file, folder, _)| format!("assets/{folder}/{file}"));
        assert_eq!(first.as_deref(), Some(&*icon), "{name}");
        seen += 1;
    }
    assert!(seen >= 16, "{seen}");
}
