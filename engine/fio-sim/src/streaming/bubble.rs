//! What of the live world one machine of a match shows (Rust only).
//!
//! In a match on several machines the world is live round every player and
//! every bot, on every machine: it is one world. What is live for the others
//! alone need not be drawn here. [`Bubble`] is this machine's own part of
//! what is live: the same cells, round its own player and its own eye. It
//! only looks at the streaming's index, and no simulation looks at it, so
//! where it is can differ from machine to machine.

use fio_world::fasthash::FastSet;
use fio_world::spatial::{cell_of_point, cells_within, Cell};

use super::{Cells, Streaming};
use crate::portals::MOST_FAR_SIDES;
use crate::session::PlaySession;

/// One machine's own part of what is live, and what is outside of it.
#[derive(Debug, Default)]
pub struct Bubble {
    /// The live cells inside.
    inside: FastSet<Cell>,
    /// By slot: what is live, and in no cell inside.
    brushes: FastSet<u32>,
    things: FastSet<u32>,
    /// The cells it was worked out round, and the index's count then.
    at: Vec<(Cell, u64)>,
    filed: Option<u64>,
}

/// The slots of what went in or out of the bubble.
#[derive(Debug, Default)]
pub struct Flipped {
    pub brushes: Vec<u32>,
    pub things: Vec<u32>,
}

impl Bubble {
    /// Whether the brush in `slot` is live for others alone.
    pub fn brush_is_out(&self, slot: u32) -> bool {
        self.brushes.contains(&slot)
    }

    /// Whether the thing in `slot` is live for others alone.
    pub fn thing_is_out(&self, slot: u32) -> bool {
        self.things.contains(&slot)
    }

    /// The slots of the brushes and of the things live for others alone.
    pub fn out(&self) -> (&FastSet<u32>, &FastSet<u32>) {
        (&self.brushes, &self.things)
    }

    /// Nothing is out of it from now on (nothing at all while no match runs).
    pub fn all(&mut self) -> Flipped {
        self.filed = None;
        self.at.clear();
        self.inside.clear();
        Flipped {
            brushes: self.brushes.drain().collect(),
            things: self.things.drain().collect(),
        }
    }

    /// Round `places`, each with how far things come in and go out. A few
    /// compares while nobody goes into another cell and nothing live is
    /// filed anew; else it costs what is live.
    fn update(&mut self, cells: &Cells, places: &[([f64; 3], (f64, f64))]) -> Flipped {
        let cs = cells.cell_size;
        let at = places
            .iter()
            .map(|(p, r)| (cell_of_point(p[0], p[2], cs), r.0.to_bits()));
        let filed = Some(cells.filed);
        if self.filed == filed && at.clone().eq(self.at.iter().copied()) {
            return Flipped::default();
        }
        self.filed = filed;
        self.at.clear();
        self.at.extend(at);
        let mut inside = FastSet::default();
        for (p, (comes, goes)) in places {
            let live = |c: &Cell| cells.active.contains(c);
            let near = cells_within(&cells.ids, p[0], p[2], *comes, cs);
            inside.extend(near.into_iter().filter(live));
            let kept = cells_within(&cells.ids, p[0], p[2], *goes, cs);
            inside.extend(
                kept.into_iter()
                    .filter(|c| live(c) && self.inside.contains(c)),
            );
        }
        let (mut brushes, mut things) = (FastSet::default(), FastSet::default());
        for c in cells.active.iter().filter(|c| !inside.contains(*c)) {
            let id = cells.ids[c] as usize;
            brushes.extend(&cells.cell_brushes[id]);
            things.extend(cells.cell_things[id].iter().chain(&cells.cell_lights[id]));
        }
        // (What reaches in from outside is in.)
        for c in &inside {
            let id = cells.ids[c] as usize;
            for s in &cells.cell_brushes[id] {
                brushes.remove(s);
            }
            for s in &cells.cell_lights[id] {
                things.remove(s);
            }
        }
        self.inside = inside;
        let flips = |was: &FastSet<u32>, now: &FastSet<u32>| {
            let mut all: Vec<u32> = was.symmetric_difference(now).copied().collect();
            all.sort_unstable();
            all
        };
        let flipped = Flipped {
            brushes: flips(&self.brushes, &brushes),
            things: flips(&self.things, &things),
        };
        (self.brushes, self.things) = (brushes, things);
        flipped
    }
}

impl PlaySession {
    /// Bring `bubble` to where this machine's player is, and `eye`, which
    /// the view is drawn from; and to the far sides of the open portals near
    /// either. What went in or out. Everything is in it but in a match on
    /// several machines in a Big World.
    pub fn own_bubble(&self, eye: [f64; 3], bubble: &mut Bubble) -> Flipped {
        let streaming: Option<&Streaming> = self.streaming.as_ref();
        let shared = self.together.is_some() && !self.cutscene.takes_view();
        let Some(cells) = streaming.map(|s| &s.cells).filter(|_| shared) else {
            return bubble.all();
        };
        let (seat, own) = (self.seat(), cells.map_radii());
        let me = self.players[seat].pos();
        let mut places = vec![(me, cells.radii(seat))];
        if cell_of_point(eye[0], eye[2], cells.cell_size)
            != cell_of_point(me[0], me[2], cells.cell_size)
        {
            places.push((eye, own));
        }
        for i in 0..places.len() {
            let mut far = [[0.0; 3]; MOST_FAR_SIDES];
            let found = super::play::seen_through(&self.portals, cells, places[i].0, &mut far);
            places.extend(far[..found].iter().map(|p| (*p, own)));
        }
        places.retain(|(p, _)| fio_world::reach::in_world(*p));
        bubble.update(cells, &places)
    }
}
