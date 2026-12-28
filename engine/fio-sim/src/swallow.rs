//! Triggers that delete what falls in (`trigger_deletes`): the bottomless
//! pit. A loose object that moves inside one is gone for the rest of Play; an
//! explosive prop that respawns is only away until then, as if it had blown
//! up, and a pickup that respawns is back in its place at once. What stands
//! there from the start and never moves stays. The dead are not touched here,
//! since a game may bring them back to life: the renderer draws no body that
//! lies in one of [`pits`].

use fio_json::Value;
use fio_physics::MoverRuntime;
use fio_world::store::brush_flags;
use fio_world::{ObjectRef, World};

use crate::props::NO_THING;
use crate::session::PlaySession;
use fio_geometry::placement::world_box;

/// The lowest and the highest corner.
pub type Pit = ([f64; 3], [f64; 3]);

fn on(p: &fio_json::Map, key: &str) -> bool {
    p.get(key).is_some_and(Value::truthy)
}

impl PlaySession {
    /// The triggers that delete what falls in, where they are now.
    pub fn pits(&self, world: &World, out: &mut Vec<Pit>) {
        out.clear();
        let b = &world.brushes;
        for r in (0..b.len()).filter(|&r| b.flags[r] & brush_flags::TRIGGER != 0) {
            let rec = &b.records[r];
            if !on(rec, "trigger_deletes") || on(rec, "disabled") || on(rec, "hidden") {
                continue;
            }
            let rt = self.gameplay.state.movers.runtime(b.handle(r));
            let a = fio_physics::grid::aabb_of(&world_box(rec, &self.solver, rt.as_ref()));
            out.push(([a[0], a[1], a[2]], [a[3], a[4], a[5]]));
        }
    }

    /// Whatever moves in a pit goes.
    pub(crate) fn swallow(&mut self, world: &mut World, now: f64) {
        // (Nothing moves in most ticks, and then this costs nothing.)
        let moving = |s: &Self| (0..s.props.things.len()).any(|i| s.props.soma.rows.awake[i]);
        if !moving(self) {
            return;
        }
        let mut pits = std::mem::take(&mut self.pits);
        self.pits(world, &mut pits);
        let mut fallen: Vec<ObjectRef> = Vec::new();
        for i in 0..self.props.things.len() {
            if pits.is_empty() {
                break;
            }
            if !self.props.soma.rows.awake[i] {
                continue;
            }
            let (lo, hi) = self.props.soma.world_box_np(i);
            let c: [f64; 3] = std::array::from_fn(|k| (lo[k] + hi[k]) / 2.0);
            if !pits
                .iter()
                .any(|(a, b)| (0..3).all(|k| a[k] <= c[k] && c[k] <= b[k]))
            {
                continue;
            }
            let h = self.props.things[i];
            match self.props.brushes.get(i).copied().flatten() {
                Some(brush) => fallen.push(ObjectRef::Brush(brush)),
                None if h != NO_THING => fallen.push(ObjectRef::Thing(h)),
                None => {}
            }
        }
        self.pits = pits;
        fallen.retain(|&o| !self.comes_back(world, o, now));
        if !fallen.is_empty() {
            self.remove_objects(world, &fallen);
        }
    }

    /// Whether `o` is not deleted, but away or back in its place.
    fn comes_back(&mut self, world: &mut World, o: ObjectRef, now: f64) -> bool {
        let ObjectRef::Thing(h) = o else { return false };
        let Some(p) = fio_ai::host::props_of(world, h) else {
            return false;
        };
        if on(p, "explosive") && on(p, "explosive_respawn") {
            self.explosion_lost(world, h, now);
            return true;
        }
        if !on(p, "collect_respawns") {
            return false;
        }
        let Some(home) = self.write_log.authored_pos(world, h) else {
            return false;
        };
        self.write_log.set_thing_pos(world, h, home, false);
        self.motion.placed(h);
        self.props.sync_entity_position(world, h, true);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::TickInput;

    const PIT: &str = r#"{"name":"pit","pos":[600,-300,0],"size":[400,200,400],"is_trigger":true,"trigger_type":"Multiple","trigger_action":"hurt","trigger_filters":["player","monsters"],"hurt_amount":1000,"trigger_poll_interval":0.1,"trigger_deletes":true}"#;
    const FLOOR: &str = r#"{"name":"floor","pos":[0,-8,0],"size":[512,16,512]}"#;
    const START: &str = r#"{"type":"playerstart","pos":[0,64,0],"properties":{"angle":0}}"#;

    fn crate_at(name: &str, x: f64, more: &str) -> String {
        format!(
            r#"{{"type":"prop_physics","id":"{name}","pos":[{x},100,0],"properties":{{"name":"{name}","render_mode":"model","model_path":"assets/models/Oil_Drum.obj","physics_enabled":true,"no_collision":false,"gravity":true,"mass":190.0{more}}}}}"#
        )
    }

    fn named(w: &World, name: &str) -> bool {
        w.things
            .props
            .iter()
            .any(|p| p.get("name").and_then(Value::as_str) == Some(name))
    }

    fn play(pit: &str) -> (World, World) {
        let things = [
            START.to_string(),
            crate_at("falls", 600.0, ""),
            crate_at("stays", 100.0, ""),
            crate_at(
                "barrel",
                700.0,
                r#","explosive":true,"explosive_respawn":30.0"#,
            ),
        ];
        let text = format!(
            r#"{{"version":5,"brushes":[{FLOOR},{pit},{{"name":"slab","pos":[500,100,0],"size":[40,40,40],"is_physics":true}}],"things":[{}]}}"#,
            things.join(",")
        );
        let mut w = World::from_level(&fio_json::parse(&text).unwrap()).unwrap();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let before = w.to_level();
        let mut s = PlaySession::start_in(&mut w, &root).unwrap();
        for _ in 0..180 {
            s.step(&mut w, &TickInput::default());
        }
        let then = World::from_level(&w.to_level()).unwrap();
        s.stop(&mut w);
        assert_eq!(w.to_level(), before, "Stop puts everything back");
        (then, w)
    }

    #[test]
    fn what_falls_into_a_deleting_trigger_is_gone_until_stop() {
        let (w, _) = play(PIT);
        assert!(!named(&w, "falls"));
        let slab = |r: &fio_json::Map| r.get("name").and_then(Value::as_str) == Some("slab");
        assert!(!w.brushes.records.iter().any(slab));
        assert!(named(&w, "stays"));
        // It blows up no more, but it will be back.
        assert!(named(&w, "barrel"));
        let row = w
            .things
            .props
            .iter()
            .position(|p| p.get("name").and_then(Value::as_str) == Some("barrel"));
        assert!(on(&w.things.props[row.unwrap()], "hidden"));
    }

    #[test]
    fn an_ordinary_trigger_deletes_nothing() {
        let (w, _) = play(&PIT.replace(r#","trigger_deletes":true"#, ""));
        assert!(named(&w, "falls") && named(&w, "stays") && named(&w, "barrel"));
    }
}
