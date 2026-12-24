//! Tools > Custom Items... (`editor/item_editor.py`) as data: the two item
//! slots a map can redefine, and the one undo step that redefines them. The
//! window is `items_ui.rs`.

use fio_editor::Command;
use fio_json::{Map, Value};
use fio_sim::items::{self, CUSTOM_ITEM_IDS};
use fio_world::World;

/// `slot_title`: `Custom 1 — Cigarette`.
pub fn slot_title(page: usize, name: &str) -> String {
    let name = name.trim();
    format!("Custom {} — {}", page + 1, if name.is_empty() { "(unnamed)" } else { name })
}

/// The slot (an index into `ITEM_IDS`) of custom item `page`.
pub fn slot(page: usize) -> usize {
    items::slot_of(CUSTOM_ITEM_IDS[page]).expect("a custom slot")
}

/// Custom item `page` of the map, whole; if the map's own definition does
/// not compile, the shipped one and why.
pub fn definition(w: &World, page: usize) -> (Map, Option<String>) {
    let slot = slot(page);
    let own = w.level_value("items").and_then(|i| i.get(CUSTOM_ITEM_IDS[page])).and_then(Value::as_object);
    match own.map(|d| items::compile_definition(slot, d)) {
        None => (items::default_definition(slot), None),
        Some(Ok(item)) => (items::complete_definition(&item), None),
        Some(Err(why)) => (items::default_definition(slot), Some(why)),
    }
}

/// `set_item_definition` for each `(page, definition)`, and the sprite of
/// every Prop that gives one of them (`sync_item_props`), as one undo step.
/// `None` when nothing would change.
pub fn command(w: &World, changed: &[(usize, Map)]) -> Option<Command> {
    let was = w.level_value("items");
    let mut all = was.and_then(Value::as_object).cloned().unwrap_or_default();
    for (page, d) in changed {
        // The shipped definition is not saved with the map.
        if *d == items::default_definition(slot(*page)) {
            all.remove(CUSTOM_ITEM_IDS[*page]);
        } else {
            all.insert(CUSTOM_ITEM_IDS[*page], Value::Object(d.clone()));
        }
    }
    let now = (!all.is_empty()).then_some(Value::Object(all));
    let label = "Custom Items".to_string();
    let mut commands = Vec::new();
    if now.as_ref() != was {
        commands.push(Command::SetLevel { label: label.clone(), values: vec![("items".into(), now)], run: 0 });
    }
    for (r, p) in w.things.props.iter().enumerate() {
        let is = |k: &str, v: &str| p.get(k).and_then(Value::as_str) == Some(v);
        if !(is("type", "prop") || is("type", "prop_physics")) || !is("collect_type", "item") {
            continue;
        }
        let Some((_, d)) = changed.iter().find(|(page, _)| is("collect_item", CUSTOM_ITEM_IDS[*page])) else {
            continue;
        };
        let sprite = d.get("world_sprite").filter(|v| v.truthy());
        let Some(sprite) = sprite.filter(|s| p.get("collect_enabled").is_some_and(Value::truthy) && p.get("sprite_path") != Some(*s)) else {
            continue;
        };
        let mut props = p.clone();
        props.insert("sprite_path", sprite.clone());
        commands.push(Command::SetThingProps { thing: w.things.handle(r), label: label.clone(), props });
    }
    (!commands.is_empty()).then_some(Command::Together { label, commands })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slot_redefined_is_saved_with_its_props_and_undone_as_one() {
        let doc = r#"{"brushes": [], "things": [
            {"type": "prop", "pos": [0,0,0], "properties": {"type": "prop", "name": "A", "collect_enabled": true, "collect_type": "item", "collect_item": "custom1"}},
            {"type": "prop", "pos": [9,0,0], "properties": {"type": "prop", "name": "B", "collect_enabled": true, "collect_type": "item", "collect_item": "gun1"}}]}"#;
        let mut ed = fio_editor::Editor::load_doc(
            &fio_json::parse(doc).unwrap(),
            fio_editor::default_registry(None),
            fio_entities::EntityContext::deterministic(),
            String::new,
        )
        .unwrap();
        let sprites = |ed: &fio_editor::Editor| -> Vec<Option<Value>> { ed.world.things.props.iter().map(|p| p.get("sprite_path").cloned()).collect() };
        let before = sprites(&ed);
        let (mut d, why) = definition(&ed.world, 0);
        assert_eq!((d.get("name").unwrap().as_str(), why), (Some("Cigarette"), None));
        assert!(command(&ed.world, &[(0, d.clone())]).is_none() || before[0].is_none());
        d.insert("name", Value::Str("Medkit".into()));
        d.insert("world_sprite", Value::Str("assets/sprites/kit.png".into()));
        let c = command(&ed.world, &[(0, d.clone())]).unwrap();
        ed.apply(&c);
        assert_eq!(definition(&ed.world, 0).0, d);
        assert_eq!(sprites(&ed)[0], Some(Value::Str("assets/sprites/kit.png".into())));
        assert_eq!(sprites(&ed)[1], before[1]);
        ed.apply(&Command::Undo);
        assert_eq!(sprites(&ed), before);
        assert!(ed.world.level_value("items").is_none());
    }

    #[test]
    fn a_slot_that_does_not_compile_shows_the_shipped_one_and_why() {
        let doc = r#"{"brushes": [], "things": [], "items": {"custom2": {"name": "Bad", "weapon": {"mode": "laser"}}}}"#;
        let w = crate::mapview::load_doc(&fio_json::parse(doc).unwrap()).unwrap();
        let (d, why) = definition(&w, 1);
        assert_eq!(d, items::default_definition(slot(1)));
        assert!(why.unwrap().contains("weapon.mode"));
        assert_eq!(slot_title(1, " "), "Custom 2 — (unnamed)");
    }
}
