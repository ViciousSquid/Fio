//! What the Inspect window shows of an entity (`editor/entity_inspector.py`
//! `generic_document`): its place and its properties as text, read where
//! the World is home.

use fio_logic::pystr::py_str;
use fio_world::{Handle, ObjectRef, World};

/// Left out of the properties: the title shows them.
const SHOWN_ABOVE: [&str; 3] = ["name", "type", "id"];

/// One entity being looked at, as last read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Inspected {
    /// Its row's handle, and its id: Stop may bring it back as another row.
    pub thing: Option<Handle>,
    pub id: String,
    pub title: String,
    pub subtitle: String,
    /// Each heading's `(label, value)` rows.
    pub sections: Vec<(&'static str, Vec<(String, String)>)>,
    /// It is no longer in the scene: the rows are the last ones read.
    pub gone: bool,
}

impl Inspected {
    pub fn new(world: &World, thing: Handle) -> Option<Inspected> {
        let id = world.things.ids[world.things.row(thing)?].to_string();
        let mut out = Inspected { thing: Some(thing), id, ..Default::default() };
        out.refresh(world);
        Some(out)
    }

    /// Read again. A record that is on the disk stays as last read.
    pub fn refresh(&mut self, world: &World) {
        let things = &world.things;
        let row = self.thing.and_then(|h| things.row(h)).or_else(|| match world.lookup_id(&self.id)? {
            ObjectRef::Thing(h) => things.row(h),
            ObjectRef::Brush(_) => None,
        });
        self.gone = row.is_none();
        let Some(r) = row else { return };
        self.thing = Some(things.handle(r));
        if things.is_away(r) {
            return;
        }
        let props = &things.props[r];
        let text = |key: &str| props.get(key).filter(|v| v.truthy()).map(py_str);
        self.title = text("name").unwrap_or_else(|| "Entity".into());
        self.subtitle = {
            let kind = text("type").unwrap_or_else(|| things.kind[r].to_string());
            crate::props::shown_kind(&kind).to_string()
        };
        let place = ["x", "y", "z"].into_iter().zip(things.pos[r].to_array());
        let mut rows: Vec<(String, String)> = props
            .iter()
            .filter(|(k, _)| !k.starts_with('_') && !SHOWN_ABOVE.contains(&k.as_str()))
            .map(|(k, v)| (k.to_string(), if v.is_null() { String::new() } else { py_str(v) }))
            .collect();
        rows.sort();
        self.sections = vec![
            ("Position", place.map(|(axis, v)| (axis.to_string(), format!("{v:.1}"))).collect()),
            ("Properties", rows),
        ];
    }
}
