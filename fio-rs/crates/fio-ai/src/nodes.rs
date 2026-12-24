//! What a patrol asks of a PathNode, in rows: read again only when the node's
//! record has another revision than it was read at, whoever wrote to it and
//! whenever in the tick.

use fio_json::Map;
use fio_world::{Handle, World};

use crate::ai::props;
use crate::patrol::{node_accepts, node_radius, node_speed, node_wait_time};
use crate::props::get_str;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Node {
    pub radius: f64,
    pub wait: f64,
    pub speed: f64,
    /// Whether it is for walkers, and for flyers.
    takes: [bool; 2],
    pub name: String,
    pub next: String,
}

impl Node {
    fn of(p: &Map) -> Node {
        Node {
            radius: node_radius(p),
            wait: node_wait_time(p),
            speed: node_speed(p),
            takes: [false, true].map(|flying| node_accepts(p, flying)),
            name: get_str(p, "name").into(),
            next: get_str(p, "next_node").trim().into(),
        }
    }

    pub fn accepts(&self, flying: bool) -> bool {
        self.takes[usize::from(flying)]
    }
}

/// The nodes that were asked about, by the World's slot.
#[derive(Debug, Default)]
pub(crate) struct Nodes {
    rows: Vec<Option<(Handle, u32, Node)>>,
    /// Records read (a work count).
    pub reads: u64,
}

impl Nodes {
    /// `h`, as its record is now.
    pub fn get(&mut self, world: &World, h: Handle) -> &Node {
        let slot = h.slot as usize;
        if self.rows.len() <= slot {
            self.rows.resize(slot + 1, None);
        }
        let row = &mut self.rows[slot];
        // (One that is gone says nothing, as an empty record.)
        let t = &world.things;
        let now = t.row(h).map_or(u32::MAX, |r| t.revision[r]);
        if row.as_ref().is_none_or(|r| (r.0, r.1) != (h, now)) {
            self.reads += 1;
            *row = Some((h, now, Node::of(props(world, h))));
        }
        let node = &row.as_ref().expect("read").2;
        #[cfg(debug_assertions)]
        fio_prof::tally::aside(|| {
            assert_eq!(*node, Node::of(props(world, h)), "a node changed untold")
        });
        node
    }
}
