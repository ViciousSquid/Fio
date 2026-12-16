//! What a saved game's entity overlay asks of the physics in Play
//! (`engine/savegame.py::_overlay_entities`, after the things' `pos` and
//! properties are written back by UUID): the Prop domain re-files the
//! things put somewhere (`prop_runtime.refile`), then Soma takes the
//! placements of their bodies, stopped (`physics_world.restore_placements`:
//! the live session's motion is not the save's; what rests on them wakes,
//! and of them only those with nothing under them).
//!
//! A save holds no Soma state of its own: a body is its thing's `pos` and
//! `rotation` in the saved level, and the masses are kilograms
//! (`fio_format::savegame::migrate_masses` brings an older save's up).
//! Rust Fio has no savegame runtime yet (capture of the live session,
//! `restore_snapshot` / `restore_delta`); this is the call its entity
//! overlay makes once the things are written.

use fio_world::{Handle, World};

use crate::PlaySession;

impl PlaySession {
    /// `_overlay_entities`' physics part for the things in `placed` (those
    /// whose saved record had a `pos`), in Python's order.
    pub fn restore_saved_placements(&mut self, world: &World, placed: &[Handle]) {
        if placed.is_empty() {
            return;
        }
        self.pickups.refile(world, placed);
        self.props.restore_placements(world, &self.grid, placed);
    }
}

#[cfg(test)]
mod tests {
    use crate::input::TickInput;
    use crate::PlaySession;
    use fio_math::DVec3;
    use fio_world::World;

    /// A falling body put back where the save had it is there, stopped.
    #[test]
    fn a_body_restored_from_a_save_is_where_its_thing_is_and_still() {
        let doc = fio_json::parse(
            r#"{"version":5,"mass_unit":"kg","brushes":[{"pos":[0,-8,0],"size":[2048,16,2048],"id":"floor"}],"things":[
            {"type":"playerstart","pos":[0,40,-600],"properties":{"primary":true,"angle":0}},
            {"type":"prop_physics","pos":[0,300,0],"properties":{"model_path":"m.obj","physics_enabled":true,"no_collision":false,"collision_size":[16,16,16],"id":"body"}}]}"#,
        )
        .unwrap();
        let mut world = World::from_level(&doc).unwrap();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let mut s = PlaySession::start_in(&mut world, &root).unwrap();
        for _ in 0..20 {
            s.step(&mut world, &TickInput::default());
        }
        let h = world.things.handle(1);
        assert!(s.props.soma.rows.velocity[0][1] < 0.0, "falling");
        // The overlay writes the saved pos.
        world.set_thing_pos(h, DVec3::new(50.0, 200.0, 10.0));
        s.restore_saved_placements(&world, &[h]);
        assert_eq!(s.props.soma.origin[0], [50.0, 200.0, 10.0]);
        assert_eq!(s.props.soma.rows.velocity[0], [0.0; 3]);
        assert_eq!(s.props.soma.rows.spin[0], [0.0; 3]);
        assert!(s.props.soma.rows.awake[0], "nothing under it: it falls from there");
    }
}
