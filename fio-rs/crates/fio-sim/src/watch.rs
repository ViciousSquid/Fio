//! A system's ear on the World's journal of things: it learns there which of
//! the things it keeps something of were written to, moved or parked, and
//! looks at no others (ARCHITECTURE, "No reaching back").

use fio_world::fasthash::FastMap;
use fio_world::journal::{Cursor, Drained, MOVED};
use fio_world::{Handle, World};

use crate::movers::MoverTable;

/// What happened since a [`Watch`] was last asked.
#[derive(Debug, PartialEq)]
pub(crate) enum Heard {
    /// To these slots, each once, and what (`fio_world::journal`'s flags).
    Slots(Vec<(u32, u8)>),
    /// Nobody was listening yet, or too much: look at everything.
    All,
}

/// One system's place in the things' journal. It starts to listen when it is
/// first asked; [`Watch::detach`] when Play stops.
#[derive(Debug, Default)]
pub(crate) struct Watch {
    cursor: Option<Cursor>,
}

impl Watch {
    /// What happened to things since the last call, of the kinds in `flags`
    /// (the same at every call).
    pub fn hear(&mut self, world: &mut World, flags: u8) -> Heard {
        let Some(cursor) = self.cursor else {
            self.cursor = Some(world.subscribe_things(flags));
            return Heard::All;
        };
        match world.drain_things(cursor) {
            Drained::Rows(rows) => Heard::Slots(rows),
            Drained::Overflow => Heard::All,
        }
    }

    pub fn detach(&mut self, world: &mut World) {
        if let Some(c) = self.cursor.take() {
            world.unsubscribe_things(c);
        }
    }
}

/// Rows that ride movers (what is parented to one, a brush group): which of
/// them to place again is known from what the mover table published and, for
/// things, from what the journal says of the rows' own.
#[derive(Debug, Default)]
pub(crate) struct Riders {
    of_mover: FastMap<Handle, Vec<u32>>,
    of_thing: FastMap<u32, u32>,
    rows: u32,
    /// How far the mover table was read (`None`: not yet).
    moved_to: Option<u64>,
    watch: Watch,
    due: Vec<u32>,
}

impl Riders {
    /// The next row rides `mover`, and is the thing `own`, if it is one.
    pub fn add(&mut self, mover: Handle, own: Option<Handle>) {
        let row = self.rows;
        self.rows += 1;
        self.of_mover.entry(mover).or_default().push(row);
        if let Some(h) = own {
            self.of_thing.insert(h.slot, row);
        }
    }

    /// The rows whose mover moved, or whose own thing was moved by someone,
    /// since the last call, ascending. To be given back with
    /// [`Riders::done`].
    pub fn due(&mut self, world: &mut World, movers: &MoverTable) -> Vec<u32> {
        let mut due = std::mem::take(&mut self.due);
        due.clear();
        if self.rows == 0 {
            return due;
        }
        let heard = match self.of_thing.is_empty() {
            true => Heard::Slots(Vec::new()),
            false => self.watch.hear(world, MOVED),
        };
        match (movers.moved_since(self.moved_to), heard) {
            (Some(moved), Heard::Slots(slots)) => {
                fio_prof::tally::rows(moved.len());
                let ridden = moved.iter().filter_map(|h| self.of_mover.get(h));
                due.extend(ridden.flatten());
                due.extend(slots.iter().filter_map(|(slot, _)| self.of_thing.get(slot)));
                due.sort_unstable();
                due.dedup();
            }
            _ => due.extend(0..self.rows),
        }
        self.moved_to = Some(movers.moved_to());
        fio_prof::tally::rows(due.len());
        due
    }

    pub fn done(&mut self, due: Vec<u32>) {
        self.due = due;
    }

    pub fn detach(&mut self, world: &mut World) {
        self.watch.detach(world);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fio_json::{parse, Value};
    use fio_world::journal::STATE;

    #[test]
    fn it_hears_what_happened_since_it_was_asked() {
        let doc = r#"{"things":[{"type":"light","pos":[0,0,0],"properties":{"id":"a"}}]}"#;
        let mut w = World::from_level(&parse(doc).unwrap()).unwrap();
        let h = w.things.handle(0);
        let mut watch = Watch::default();
        assert_eq!(watch.hear(&mut w, STATE), Heard::All);
        assert_eq!(watch.hear(&mut w, STATE), Heard::Slots(vec![]));
        w.set_thing_property(h, "state", Value::Bool(true));
        w.set_thing_pos(h, fio_math::DVec3::new(1.0, 0.0, 0.0));
        let slot = vec![(h.slot, STATE)];
        assert_eq!(watch.hear(&mut w, STATE), Heard::Slots(slot));
        watch.detach(&mut w);
        assert_eq!(watch.hear(&mut w, STATE), Heard::All);
    }
}
