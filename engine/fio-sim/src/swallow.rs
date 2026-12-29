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
use fio_world::{Handle, ObjectRef, World};

use crate::props::NO_THING;
use crate::session::PlaySession;
use fio_geometry::placement::world_box;

/// `monsters` among a trigger's Detection Filters.
const MONSTERS: u8 = 4;

/// The lowest and the highest corner.
pub type Pit = ([f64; 3], [f64; 3]);

fn on(p: &fio_json::Map, key: &str) -> bool {
    p.get(key).is_some_and(Value::truthy)
}

/// Which triggers delete or hurt: looked for again only when a brush comes or
/// goes, so that a map with many triggers costs no more than one with few.
#[derive(Default)]
pub(crate) struct Pits {
    /// [`World::brush_epoch`] when they were looked for.
    at: Option<u64>,
    delete: Vec<Handle>,
    hurt: Vec<Handle>,
}

impl PlaySession {
    /// The triggers that delete what falls in, where they are now.
    pub fn pits(&self, world: &World, out: &mut Vec<Pit>) {
        self.boxes(world, &self.pit_rows.delete, out);
    }

    /// The triggers that hurt monsters, where they are now.
    pub(crate) fn harmful(&self, world: &World, out: &mut Vec<Pit>) {
        self.boxes(world, &self.pit_rows.hurt, out);
    }

    /// Finds the triggers of the two, if there may be others.
    pub(crate) fn look_for_pits(&mut self, world: &World) {
        let epoch = world.brush_epoch();
        if self.pit_rows.at == Some(epoch) {
            return;
        }
        let hurts = |rec: &fio_json::Map| {
            let is = |key: &str, what: &str| rec.get(key).and_then(Value::as_str) == Some(what);
            let who = rec.get("trigger_filters");
            is("trigger_action", "hurt")
                && !is("trigger_activation", "use")
                && fio_logic::triggers::parse_actor_filters(who) & MONSTERS != 0
        };
        let b = &world.brushes;
        let found = |which: &dyn Fn(&fio_json::Map) -> bool| -> Vec<Handle> {
            (0..b.len())
                .filter(|&r| b.flags[r] & brush_flags::TRIGGER != 0 && which(&b.records[r]))
                .map(|r| b.handle(r))
                .collect()
        };
        self.pit_rows = Pits {
            at: Some(epoch),
            delete: found(&|rec| on(rec, "trigger_deletes")),
            hurt: found(&hurts),
        };
    }

    fn boxes(&self, world: &World, of: &[Handle], out: &mut Vec<Pit>) {
        out.clear();
        let b = &world.brushes;
        for &h in of {
            let Some(rec) = b.row(h).map(|r| &b.records[r]) else { continue };
            if on(rec, "disabled") || on(rec, "hidden") {
                continue;
            }
            let rt = self.gameplay.state.movers.runtime(h);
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
        self.look_for_pits(world);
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
        let own = self.only_of_this_play(&mut fallen);
        if !own.is_empty() {
            self.drop_own(world, &own);
        }
        if !fallen.is_empty() {
            self.remove_objects(world, &fallen);
        }
    }

    /// Takes out of `fallen` what this Play made itself and nothing else
    /// tells of (what a dead monster carried, a blast's debris): the map does
    /// not change when one of those goes.
    fn only_of_this_play(&self, fallen: &mut Vec<ObjectRef>) -> Vec<Handle> {
        let paged = |s: &crate::streaming::Streaming| s.paging.is_some();
        if fallen.is_empty() || self.streaming.as_ref().is_some_and(paged) {
            return Vec::new();
        }
        let made = &self.gameplay.state.session_things;
        let mut own = Vec::new();
        fallen.retain(|&o| match o {
            ObjectRef::Thing(h) if made.contains(&h) && !self.scenery.contains(&h) => {
                own.push(h);
                false
            }
            _ => true,
        });
        own
    }

    /// [`PlaySession::remove_objects`] for things of this Play alone: they go
    /// from the world, the index and the bodies. No brush went, so the index
    /// and the collision grid are not made again (in a match a dead fighter's
    /// kit falls into a pit every few seconds).
    fn drop_own(&mut self, world: &mut World, own: &[Handle]) {
        self.write_log.flush(world);
        for p in self.players.iter_mut() {
            if matches!(p.hands.held, Some(ObjectRef::Thing(h)) if own.contains(&h)) {
                self.pickups.forget_held(&mut p.hands);
            }
        }
        self.remove_session_things(world, own);
        // What stood on it falls.
        let field = Some(&self.gameplay.state.gravity);
        self.props.soma.wake_floating(&self.grid, field, None);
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
    fn what_a_play_made_itself_goes_without_the_world_being_filed_again() {
        let text = format!(
            r#"{{"version":5,"brushes":[{FLOOR},{PIT}],"things":[{START},{}]}}"#,
            crate_at("stays", 100.0, "")
        );
        let mut w = World::from_level(&fio_json::parse(&text).unwrap()).unwrap();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let before = w.to_level();
        let mut s = PlaySession::start_in(&mut w, &root).unwrap();
        for _ in 0..30 {
            s.step(&mut w, &TickInput::default());
        }
        let stays = w.things.handle(1);
        let (name, _) = s.clone_thing(&mut w, stays, 500.0).unwrap();
        assert!(named(&w, &name));
        let (filed, things) = (s.grid.populations, w.things.len());
        for _ in 0..180 {
            s.step(&mut w, &TickInput::default());
        }
        assert!(!named(&w, &name) && named(&w, "stays"));
        assert_eq!(w.things.len(), things - 1);
        assert!(s.gameplay.state.session_things.is_empty());
        assert_eq!(s.grid.populations, filed, "no brush went");
        s.stop(&mut w);
        assert_eq!(w.to_level(), before, "Stop puts everything back");
    }

    #[test]
    fn an_ordinary_trigger_deletes_nothing() {
        let (w, _) = play(&PIT.replace(r#","trigger_deletes":true"#, ""));
        assert!(named(&w, "falls") && named(&w, "stays") && named(&w, "barrel"));
    }

    /// Where a walker hunting the player across a gap is after four seconds.
    fn hunts_across(gap: &str) -> [f64; 3] {
        let text = format!(
            r#"{{"version":5,"brushes":[{{"name":"west","pos":[-300,-8,0],"size":[400,16,400]}},{{"name":"east","pos":[600,-8,0],"size":[400,16,400]}},{{"name":"deep","pos":[150,-608,0],"size":[2000,16,2000]}},{gap}],"things":[{{"type":"playerstart","pos":[600,64,0],"properties":{{"angle":180}}}},{{"type":"monster","pos":[-300,55,0],"properties":{{"id":"m","name":"m","monster_type":"human","sprite_width":64,"sprite_height":110,"health":100,"damage":0,"start_awake":true,"wake_on_sight":true,"sight_range":4000}}}}]}}"#
        );
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut w = World::from_level(&fio_json::parse(&text).unwrap()).unwrap();
        let mut s = PlaySession::start_in(&mut w, &root).unwrap();
        s.players.vitals.god_mode = true;
        for _ in 0..360 {
            s.step(&mut w, &TickInput::default());
            s.step_monster_ai(&mut w);
        }
        w.things.pos[1].to_array()
    }

    #[test]
    fn nobody_runs_into_a_pit_after_an_enemy_across_it() {
        const HARM: &str = r#"{"name":"pit","pos":[150,-500,0],"size":[2000,200,2000],"is_trigger":true,"trigger_type":"Multiple","trigger_action":"hurt","trigger_filters":["player","monsters"],"hurt_amount":1000}"#;
        let [x, y, _] = hunts_across(HARM);
        assert!(y > 0.0 && x > -290.0 && x < -90.0, "at the edge: {x} {y}");
        // Where nothing hurts them they jump down, as ever.
        let [_, y, _] = hunts_across(&HARM.replace(r#","monsters""#, ""));
        assert!(y < -300.0, "{y}");
    }

    #[test]
    fn a_turning_mover_reversed_turns_the_other_way_until_stop() {
        let text = format!(
            r#"{{"version":5,"brushes":[{FLOOR},{{"name":"fan","pos":[0,300,0],"size":[200,20,20],"brush_group":"rotor","is_mover":true,"start_on":true,"rotate":true,"rot_axis":[0,0,1],"speed":10.0,"distance":0.0}},{{"name":"blade","pos":[200,300,0],"size":[200,20,20],"brush_group":"rotor"}}],"things":[{START},{{"type":"logic_swap","pos":[0,0,0],"properties":{{"name":"Way","id":"way","targets":[],"looks":[{{"name":"As built","chance":0}},{{"name":"The other way","chance":1}}]}},"io_connections":[{{"output":"OnSwapped_2","target":"fan","input":"Reverse","parameter":"","delay":0.0,"fire_once":false}}]}}]}}"#
        );
        let turned = |text: &str| {
            let mut w = World::from_level(&fio_json::parse(text).unwrap()).unwrap();
            let before = w.to_level();
            let mut s = PlaySession::start(&mut w).unwrap();
            for _ in 0..60 {
                s.step(&mut w, &TickInput::default());
            }
            let rows = &s.gameplay.state.movers.movers;
            let by: Vec<f64> = rows.iter().map(|m| m.rot_axis[2] * m.rot_angle).collect();
            // What is in its group turns as it does.
            assert_eq!(by.len(), 2);
            assert!((by[0] - by[1]).abs() < 0.2, "{by:?}");
            let by = by[0];
            s.stop(&mut w);
            assert_eq!(w.to_level(), before);
            by
        };
        let there = turned(&text.replace(r#""chance":0"#, r#""chance":1"#).replace(
            r#""The other way","chance":1"#,
            r#""The other way","chance":0"#,
        ));
        let back = turned(&text);
        assert!(there > 1.0, "{there}");
        assert!((there + back).abs() < 0.5, "{there} {back}");
    }
}
