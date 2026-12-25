//! Sections in Play: who switches them, and what follows a switch.
//!
//! An input switches one at once ([`crate::io_host::Host::set_section`]); a
//! section that is on only while a player is inside is switched here, by the
//! same way, where the players' movement is over. Either way what came back
//! or went reaches the streaming, the grid and the physics as soon as the
//! phase is over, as when the streaming switches a cell.

use std::collections::HashMap;

use fio_json::{Map, Value};
use fio_physics::grid::scenery_handle;
use fio_world::store::brush_flags;
use fio_world::{Handle, ObjectRef, World};

use super::{Bounds, Sections};
use crate::players::MAX_PLAYERS;
use crate::session::{parts, PlaySession};

/// The number a cutscene's camera goes by among the players.
const CAMERA: u32 = u32::MAX;

/// A portal's `fade_distance`, unless it says: it shows nothing farther off.
const FADE_DISTANCE: f64 = 4096.0;

impl PlaySession {
    /// The map's sections, and which of them are on. `None`: it has none.
    pub fn sections(&self) -> Option<&Sections> {
        self.gameplay.state.sections.as_ref()
    }

    /// Switch the section whose brush is `h`, as an input to it does.
    pub fn set_section(&mut self, world: &mut World, h: Handle, on: bool) {
        self.gameplay.set_section(parts!(self, world), h, on);
        let now = self.clock;
        self.run_requests(world, now);
    }

    /// Play starts: what is off is parked, and nothing is told of it.
    pub(crate) fn start_sections(&mut self, world: &mut World) {
        let (at, n) = self.section_viewers();
        let seen = self.seen_through_portals(&at[..n]);
        let Some(sections) = self.gameplay.state.sections.as_mut() else {
            return;
        };
        for (h, on) in sections.wanted(&at[..n], &seen) {
            sections.set(world, h, on);
        }
        sections.apply(world);
    }

    /// What was written since the last look is in its sections, and those
    /// that are on only while a player is inside are as the players are.
    /// Costs what was written, and the players that moved.
    pub(crate) fn follow_sections(&mut self, world: &mut World) {
        if world.brushes.sections() == 0 && self.gameplay.state.sections.is_none() {
            return;
        }
        let (at, n) = self.section_viewers();
        let seen = self.seen_through_portals(&at[..n]);
        let sections = &mut self.gameplay.state.sections;
        if sections.is_none() {
            // The first was drawn while Play ran.
            *sections = Sections::start(world, &self.solver);
        }
        let Some(sections) = sections.as_mut() else {
            return;
        };
        sections.sync(world);
        let due = sections.wanted(&at[..n], &seen);
        if due.is_empty() {
            self.sections_switched(world);
            return;
        }
        for (h, on) in due {
            self.gameplay.set_section(parts!(self, world), h, on);
        }
        let now = self.clock;
        self.run_requests(world, now);
    }

    /// If a section was switched: what came back is made where nothing had
    /// come near it, and the grid and the physics know it.
    pub(crate) fn sections_switched(&mut self, world: &mut World) {
        if self.approach.is_some() && self.streaming.is_none() {
            // Play is about to start: once the streaming has begun.
            return;
        }
        let sections = self.gameplay.state.sections.as_mut();
        if !sections.is_some_and(Sections::take_switched) {
            return;
        }
        self.section_solids(world);
        self.come_near(world, true);
        self.grid
            .sync_in_tick(world, &self.gameplay.state.movers, &self.solver);
    }

    /// The solid models and curves of what was switched are there for no
    /// player and no shot, or are again, as the brushes are; and the brushes
    /// made `prop_physics` lie still and meet nothing (they have no `hidden`
    /// or tier of their own in Soma).
    fn section_solids(&mut self, world: &World) {
        let Some(sections) = self.gameplay.state.sections.as_mut() else {
            return;
        };
        if std::mem::replace(&mut sections.models_of, self.scenery.len()) != self.scenery.len() {
            sections.models = self.scenery.iter().copied().zip(0u32..).collect();
            sections.models.sort_unstable();
        }
        let (b, t) = (&world.brushes, &world.things);
        let mut bodies = Vec::new();
        let away = &mut self.meshes.away;
        let mut switch = |source: Handle, off: bool| match off {
            true => _ = away.insert(source),
            false => _ = away.remove(&source),
        };
        for o in sections.passed.drain(..) {
            match o {
                ObjectRef::Brush(h) => {
                    let Some(r) = b.row(h) else { continue };
                    if b.flags[r] & brush_flags::PATCH != 0 {
                        switch(h, b.is_section_off(r));
                    } else if self.grid.is_physics_body(h) {
                        bodies.push((h, b.is_section_off(r)));
                    }
                }
                ObjectRef::Thing(h) => {
                    let Some(r) = t.row(h) else { continue };
                    let from = sections.models.partition_point(|m| m.0 < h);
                    for m in sections.models[from..].iter().take_while(|m| m.0 == h) {
                        let proxy = scenery_handle(m.1 as usize);
                        switch(proxy, t.is_section_off(r));
                        self.grid.park_scenery(proxy, t.is_section_off(r));
                    }
                }
            }
        }
        self.props.section_brushes(&bodies);
    }

    /// Each player's box, and where the camera of the cutscene that plays is.
    fn section_viewers(&self) -> ([(u32, Bounds); MAX_PLAYERS + 1], usize) {
        let mut out = [(0, [0.0; 6]); MAX_PLAYERS + 1];
        let mut n = 0;
        for p in self.players.iter() {
            let (at, half) = (p.body.pos, p.body.half);
            let (lo, hi) = (at - half, at + half);
            out[n] = (p.id, [lo.x, lo.y, lo.z, hi.x, hi.y, hi.z].map(f64::from));
            n += 1;
        }
        if let Some([x, y, z]) = self.cutscene.state.as_ref().and_then(|s| s.cam_pos) {
            out[n] = (CAMERA, [x, y, z, x, y, z]);
            n += 1;
        }
        (out, n)
    }

    /// Where the open portals near the `viewers` lead: who looks through one
    /// sees the sections there before being in them.
    fn seen_through_portals(&self, viewers: &[(u32, Bounds)]) -> Vec<[f64; 3]> {
        let Some(sections) = self.sections() else {
            return Vec::new();
        };
        let away = |p: [f64; 3], b: &Bounds| {
            let gap = |k: usize| (b[k] - p[k]).max(p[k] - b[k + 3]).max(0.0);
            (0..3).map(|k| fio_math::det::powi(gap(k), 2)).sum::<f64>()
        };
        // As far as a Big World is live, else as portals are drawn at all.
        let cells = self.streaming.as_ref().map(|s| &s.cells);
        let reach = cells.map_or(FADE_DISTANCE, |c| c.activation_radius);
        let near = |a: [f64; 3], b| {
            let shows = |(_, v): &(u32, Bounds)| sections.shows(b, away(a, v), reach);
            viewers.iter().any(shows)
        };
        let pairs = self.portals.open_pairs().map(|(a, b)| (a.pos, b.pos));
        pairs.filter(|&(a, b)| near(a, b)).map(|p| p.1).collect()
    }

    /// Which are on, by the UUID of their brushes, for a saved game.
    pub(crate) fn capture_sections(&self, world: &World) -> Option<Value> {
        let ids = &world.brushes.ids;
        let on = self.sections()?.iter().filter_map(|s| {
            let r = world.brushes.row(s.brush)?;
            Some((ids[r].to_string(), Value::Bool(s.on)))
        });
        let mut out = Map::new();
        on.for_each(|(id, on)| _ = out.insert(id, on));
        Some(Value::Object(out))
    }

    /// The sections as a save had them (one it does not name: as it is when
    /// Play starts), then as the players it put back want them. Nothing is
    /// told of it. The players and things are where they were saved.
    pub(crate) fn restore_sections(&mut self, world: &mut World, saved: Option<&Map>) {
        let (at, n) = self.section_viewers();
        let seen = self.seen_through_portals(&at[..n]);
        let Some(sections) = self.gameplay.state.sections.as_mut() else {
            return;
        };
        sections.sync(world);
        sections.forget_players();
        let all: Vec<Handle> = sections.iter().map(|s| s.brush).collect();
        for h in all {
            let Some(r) = world.brushes.row(h) else {
                continue;
            };
            let kept = saved.and_then(|m| m.get(&world.brushes.ids[r]));
            let on = match kept {
                Some(on) => on.truthy(),
                None => fio_geometry::kinds::section_on(&world.brushes.records[r]),
            };
            sections.set(world, h, on);
        }
        for (h, on) in sections.wanted(&at[..n], &seen) {
            sections.set(world, h, on);
        }
    }
}

impl crate::props::PropPhysics {
    fn section_brushes(&mut self, bodies: &[(Handle, bool)]) {
        if bodies.is_empty() {
            return;
        }
        let of: HashMap<Handle, bool> = bodies.iter().copied().collect();
        let rows = self.brushes.iter().enumerate();
        let changed: Vec<(usize, bool, i8)> = rows
            .filter_map(|(r, h)| of.get(&(*h)?).map(|&off| (r, off, self.soma.tier[r])))
            .collect();
        self.soma.refresh_flags(&changed, &mut Vec::new());
    }
}
