//! A Big World map streamed while it is edited, round the 3D view's camera.
//!
//! It is Play's streaming ([`Streaming`]): the same cells, radii and parking,
//! and so the same distance the view ends at ([`EditorStream::view_limit`]).
//! What is the editor's own is only that objects are edited under it: what
//! an edit moved, made or took away is filed again
//! ([`Streaming::edited`](super::Streaming::edited)), and the map's streaming
//! settings may change.
//!
//! Parking writes to no record ([`World::park_brushes`]), so what is saved,
//! exported, copied and undone is the map whether its objects are parked or
//! not, and nothing is taken out of the world the editor holds. What is
//! selected stays drawn wherever it is dragged ([`EditorStream::select`]).
//!
//! A map with no `BigWorldSettings` has none of it: a compare a frame.

use fio_geometry::Solver;
use fio_world::fasthash::FastSet;
use fio_world::journal::{Cursor, Drained, ALL, VISIBILITY};
use fio_world::store::Parked;
use fio_world::{Handle, ObjectRef, World};

use super::{switch_row, switch_rows, Config, Streaming};
use crate::writes::WriteLog;

/// What an edit may change of where an object is filed: parking is not one.
const WATCH: u8 = ALL & !VISIBILITY;

/// The editor's streaming, whichever map is open.
#[derive(Debug, Default)]
pub struct EditorStream {
    /// "Off (Whole world)" was chosen for the map that is open.
    whole: bool,
    /// The world, its epoch and whether streaming is switched off for it,
    /// when the switch entity was last looked for.
    looked: Option<(u64, u64, bool)>,
    /// The switch entities, and their revisions when `config` was read.
    switches: Vec<(Handle, u32)>,
    /// The map's streaming, when it has one and it is enabled.
    config: Option<Config>,
    run: Option<Run>,
    /// What is selected, in the world of this [`World::identity`].
    selected: (u64, Vec<ObjectRef>),
    /// Those of it that were drawn when they were selected: they stay so.
    held: FastSet<ObjectRef>,
}

/// While it streams.
#[derive(Debug)]
struct Run {
    /// Of [`World::identity`].
    world: u64,
    streaming: Streaming,
    brushes: Cursor,
    things: Cursor,
    log: WriteLog,
}

impl EditorStream {
    /// Whether the open map can be streamed: it has a `BigWorldSettings`
    /// that is enabled.
    pub fn available(&self) -> bool {
        self.config.is_some()
    }

    /// Whether it is streamed.
    pub fn on(&self) -> bool {
        self.available() && !self.whole
    }

    /// "On" or "Off (Whole world)", for as long as this map is open. The
    /// next [`EditorStream::frame`] acts on it.
    pub fn choose(&mut self, on: bool) {
        self.whole = !on;
    }

    /// How far the camera can see: as far as the world round it is live.
    pub fn view_limit(&self) -> Option<f64> {
        self.run.as_ref().map(|r| r.streaming.view_limit(0))
    }

    /// The streaming, while it runs.
    pub fn streaming(&self) -> Option<&Streaming> {
        self.run.as_ref().map(|r| &r.streaming)
    }

    /// What is selected now. An object that is drawn when it is selected is
    /// drawn until it no longer is, however far it is dragged.
    pub fn select(&mut self, world: &mut World, selected: &[ObjectRef]) {
        let id = world.identity();
        if self.selected.0 == id && self.selected.1 == selected {
            return;
        }
        let was = std::mem::take(&mut self.held);
        let was = if self.selected.0 == id {
            was
        } else {
            FastSet::default()
        };
        self.selected = (id, selected.to_vec());
        let held = selected
            .iter()
            .filter(|o| was.contains(o) || !is_parked(world, **o));
        self.held = held.copied().collect();
        if let Some(run) = self.run.as_ref().filter(|r| r.world == id) {
            for o in was.difference(&self.held) {
                run.streaming.park_as_filed(world, *o);
            }
        }
    }

    /// What is held is live, wherever the streaming has just put it.
    fn hold(&self, world: &mut World) {
        for &o in &self.held {
            match o {
                ObjectRef::Brush(h) => world.park_brushes(world.brushes.row(h), false),
                ObjectRef::Thing(h) => world.park_things(world.things.row(h), Parked::No),
            }
        }
    }

    /// A frame of the editor, its camera at `eye`: what was edited is filed,
    /// and what the camera nears or leaves switched on or off. Returns
    /// whether anything was.
    pub fn frame(&mut self, world: &mut World, solver: &dyn Solver, eye: [f64; 3]) -> bool {
        self.look(world);
        let Some(config) = self.config.filter(|_| !self.whole) else {
            return self.stop(world);
        };
        let at = &[eye];
        let same = |r: &Run| r.world == world.identity() && r.streaming.config == config;
        if self.run.as_ref().is_some_and(same) {
            let run = self.run.as_mut().expect("looked at above");
            if let Some(changed) = run.frame(world, solver, at) {
                if changed {
                    self.hold(world);
                }
                return changed;
            }
        }
        self.drop_run(world);
        let Some(streaming) = Streaming::start(world, solver, at) else {
            return false;
        };
        self.run = Some(Run {
            world: world.identity(),
            streaming,
            brushes: world.subscribe_brushes(WATCH),
            things: world.subscribe_things(WATCH),
            log: WriteLog::default(),
        });
        self.hold(world);
        true
    }

    /// Everything live again, as Play and "Off (Whole world)" want it.
    /// Returns whether anything was streamed.
    pub fn stop(&mut self, world: &mut World) -> bool {
        let ran = self.drop_run(world);
        if ran {
            world.unpark_streamed();
        }
        ran
    }

    /// Whether `world` was the one streamed.
    fn drop_run(&mut self, world: &mut World) -> bool {
        let Some(run) = self.run.take() else {
            return false;
        };
        if run.world != world.identity() {
            return false;
        }
        world.unsubscribe_brushes(run.brushes);
        world.unsubscribe_things(run.things);
        true
    }

    /// The map's streaming settings as they are now. A map that comes to
    /// have some, by being opened or by being given them, is streamed,
    /// whatever was chosen before.
    fn look(&mut self, world: &World) {
        let now = (world.identity(), world.epoch, world.streaming_off);
        let revised = |&(h, revision): &(Handle, u32)| {
            let row = world.things.row(h);
            row.is_none_or(|r| world.things.revision[r] != revision)
        };
        if self.looked == Some(now) && !self.switches.iter().any(revised) {
            return;
        }
        let another = self.looked.is_none_or(|l| l.0 != now.0);
        self.looked = Some(now);
        let had = !self.switches.is_empty() && !another;
        // The chosen one, and those before it that are switched off: what
        // comes after them says nothing while these stay as they are.
        let chosen = switch_row(world);
        self.switches.clear();
        if let Some(chosen) = chosen {
            let off = |r: usize| !Config::from_props(&world.things.props[r]).enabled;
            // (All of them when none is on: any may be the next.)
            let last = if off(chosen) { usize::MAX } else { chosen };
            for r in switch_rows(world, last) {
                let seen = (world.things.handle(r), world.things.revision[r]);
                self.switches.push(seen);
            }
        }
        self.config = chosen
            .map(|r| Config::from_props(&world.things.props[r]))
            .filter(|c| c.enabled && !world.streaming_off);
        if !had {
            self.whole = false;
        }
    }
}

fn is_parked(world: &World, o: ObjectRef) -> bool {
    match o {
        ObjectRef::Brush(h) => (world.brushes.row(h)).is_some_and(|r| world.brushes.is_streamed_away(r)),
        ObjectRef::Thing(h) => (world.things.row(h)).is_some_and(|r| world.things.is_streamed_away(r)),
    }
}

impl Run {
    /// `None`: too much has changed to follow, or not this world's.
    fn frame(
        &mut self,
        world: &mut World,
        solver: &dyn Solver,
        at: super::Players,
    ) -> Option<bool> {
        let slots = |drained: Drained| match drained {
            Drained::Rows(rows) => Some(rows.into_iter().map(|(slot, _)| slot).collect::<Vec<_>>()),
            Drained::Overflow => None,
        };
        let brushes = slots(world.drain_brushes(self.brushes));
        let things = slots(world.drain_things(self.things));
        let edited = self
            .streaming
            .edited(world, solver, &mut self.log, (&brushes?, &things?), at);
        Some(self.streaming.tick(world, &mut self.log, at) || edited)
    }
}

#[cfg(test)]
mod tests {
    //! Kept to one rule: after any edit and any flight, the world is parked
    //! as Play's streaming would park it were it started there.

    use super::*;
    use fio_geometry::GeoCache;
    use fio_json::{Map, Value};

    fn world(switch: bool) -> World {
        let mut brushes = Vec::new();
        let mut things = Vec::new();
        for i in 0..24 {
            let x = i as f64 * 700.0;
            brushes.push(format!(
                r#"{{"id":"b{i}","pos":[{x},0,0],"size":[{},64,64]}}"#,
                64 + (i % 5) * 400
            ));
            let kind = ["monster", "light", "prop", "playerstart"][i % 4];
            things.push(format!(
                r#"{{"type":"{kind}","pos":[{x},8,40],"properties":{{"id":"t{i}","name":"t{i}","radius":900}}}}"#
            ));
        }
        if switch {
            things.push(SWITCH.into());
        }
        let doc = format!(
            r#"{{"version":5,"brushes":[{}],"things":[{}]}}"#,
            brushes.join(","),
            things.join(",")
        );
        World::from_level(&fio_json::parse(&doc).unwrap()).unwrap()
    }

    const SWITCH: &str = r#"{"type":"BigWorldSettings","pos":[0,0,0],"properties":{"id":"s","name":"s","activation_radius":2048,"deactivation_radius":2048,"sim_near_radius":1024}}"#;

    fn parked(w: &World) -> (Vec<bool>, Vec<((bool, bool), u8)>) {
        let things = &w.things;
        (
            (0..w.brushes.len())
                .map(|r| w.brushes.is_parked(r))
                .collect(),
            (0..things.len())
                .map(|r| (things.parked(r), things.tier[r]))
                .collect(),
        )
    }

    /// What Play makes of the same records, started at `eye`.
    fn as_play(w: &World, eye: [f64; 3]) -> (Vec<bool>, Vec<((bool, bool), u8)>) {
        let mut fresh = World::from_level(&w.to_level()).unwrap();
        Streaming::start(&mut fresh, &GeoCache::new(), &[eye]).expect("it streams");
        parked(&fresh)
    }

    #[test]
    fn it_parks_what_play_would_whatever_is_edited() {
        let (mut w, solver) = (world(true), GeoCache::new());
        let before = w.to_level();
        let mut s = EditorStream::default();
        let mut eye = [0.0, 100.0, 0.0];
        assert!(s.frame(&mut w, &solver, eye));
        assert_eq!(parked(&w), as_play(&w, eye));
        assert!(w.brushes.is_parked(23) && !w.brushes.is_parked(0));
        assert_eq!(s.view_limit(), Some(2048.0));
        assert!(!s.frame(&mut w, &solver, eye), "nothing moved");
        assert_eq!(w.to_level(), before, "no record is written");

        let v3 = |p: [f64; 3]| Value::Array(p.map(Value::Float).to_vec());
        for step in 0..40u32 {
            let r = (step * 7 % 24) as usize;
            let to = f64::from(step * 911 % 16_000);
            match step % 6 {
                0 => eye[0] = to,
                1 => {
                    let h = w.brushes.handle(r.min(w.brushes.len() - 1));
                    w.set_brush_field(h, "pos", v3([to, 0.0, 0.0]));
                }
                2 => {
                    let h = w.brushes.handle(r.min(w.brushes.len() - 1));
                    w.set_brush_field(h, "size", v3([to / 4.0 + 8.0, 64.0, 64.0]));
                }
                3 => {
                    let h = w.things.handle(r.min(w.things.len() - 2));
                    w.set_thing_pos(h, fio_math::DVec3::new(to, 8.0, 40.0));
                }
                4 => {
                    let mut b = Map::new();
                    b.insert("id", Value::Str(format!("new{step}")));
                    b.insert("pos", v3([to, 0.0, 0.0]));
                    b.insert("size", v3([64.0, 64.0, 900.0]));
                    w.add_brush(b);
                }
                _ => {
                    let h = w.brushes.handle(r.min(w.brushes.len() - 1));
                    w.remove_brush(h);
                    let t = w.things.handle(r % (w.things.len() - 1));
                    w.remove_thing(t);
                }
            }
            s.frame(&mut w, &solver, eye);
            assert_eq!(parked(&w), as_play(&w, eye), "step {step}");
        }
    }

    #[test]
    fn a_map_without_the_entity_is_never_streamed() {
        let (mut w, solver) = (world(false), GeoCache::new());
        let mut s = EditorStream::default();
        for x in [0.0, 9000.0] {
            assert!(!s.frame(&mut w, &solver, [x, 0.0, 0.0]));
        }
        s.choose(true);
        assert!(!s.frame(&mut w, &solver, [0.0; 3]));
        assert!(!s.available() && !s.on() && s.run.is_none());
        assert_eq!(s.view_limit(), None);
        assert!((0..w.brushes.len()).all(|r| !w.brushes.is_parked(r)));
    }

    #[test]
    fn a_map_that_comes_to_have_the_entity_is_streamed() {
        let (mut w, solver) = (world(true), GeoCache::new());
        let mut s = EditorStream::default();
        s.frame(&mut w, &solver, [0.0; 3]);
        assert!(s.on());
        // Off: the whole world, until it is chosen or the entity comes anew.
        s.choose(false);
        assert!(s.frame(&mut w, &solver, [0.0; 3]));
        assert!(s.available() && !s.on() && s.view_limit().is_none());
        assert!((0..w.brushes.len()).all(|r| !w.brushes.is_parked(r)));
        let switch = w.things.handle(w.things.len() - 1);
        w.set_thing_property(switch, "sim_near_radius", Value::Float(512.0));
        s.frame(&mut w, &solver, [0.0; 3]);
        assert!(!s.on(), "a change of its settings is no new entity");
        w.remove_thing(switch);
        s.frame(&mut w, &solver, [0.0; 3]);
        assert!(!s.available() && !s.on());
        w.add_thing_record(fio_json::parse(SWITCH).unwrap().as_object().unwrap());
        s.frame(&mut w, &solver, [0.0; 3]);
        assert!(s.on() && w.brushes.is_parked(23));
        // Another map, the last one's choice being Off.
        s.choose(false);
        let mut other = world(true);
        s.frame(&mut other, &solver, [0.0; 3]);
        assert!(s.on() && other.brushes.is_parked(23));
        // Its settings switched off: the map streams nowhere.
        let switch = other.things.handle(other.things.len() - 1);
        other.set_thing_property(switch, "enabled", Value::Bool(false));
        s.frame(&mut other, &solver, [0.0; 3]);
        assert!(!s.available() && !other.brushes.is_parked(23));
        // A second one that is on, switched off, and on again.
        let on = SWITCH.replace(r#""s""#, r#""s2""#);
        let on = other.add_thing_record(fio_json::parse(&on).unwrap().as_object().unwrap());
        s.frame(&mut other, &solver, [0.0; 3]);
        assert!(s.on() && other.brushes.is_parked(23));
        for enabled in [false, true] {
            other.set_thing_property(on, "enabled", Value::Bool(enabled));
            s.frame(&mut other, &solver, [0.0; 3]);
            assert_eq!(s.available() && other.brushes.is_parked(23), enabled);
        }
    }

    #[test]
    fn what_is_selected_stays_drawn_while_it_is_dragged_away() {
        let (mut w, solver, eye) = (world(true), GeoCache::new(), [0.0; 3]);
        let mut s = EditorStream::default();
        s.frame(&mut w, &solver, eye);
        let (b, t) = (w.brushes.handle(0), w.things.handle(0));
        let far = (w.brushes.handle(23), w.things.handle(23));
        let of = |w: &World| {
            let (b, t) = (
                |h| w.brushes.is_parked(w.brushes.row(h).unwrap()),
                |h| w.things.is_parked(w.things.row(h).unwrap()),
            );
            [b(far.0), t(far.1)]
        };
        let picked = [
            ObjectRef::Brush(b),
            ObjectRef::Thing(t),
            ObjectRef::Brush(far.0),
            ObjectRef::Thing(far.1),
        ];
        for step in 1..20 {
            s.select(&mut w, &picked);
            let x = f64::from(step) * 900.0;
            w.set_brush_field(b, "pos", Value::vec3([x, 0.0, 0.0]));
            w.set_thing_pos(t, fio_math::DVec3::new(x, 8.0, 40.0));
            s.frame(&mut w, &solver, eye);
            assert!(!w.brushes.is_parked(0) && !w.things.is_parked(0), "{x}");
            assert_eq!(of(&w), [true; 2], "one that was not drawn is not now");
        }
        s.select(&mut w, &picked[..1]);
        s.frame(&mut w, &solver, eye);
        assert!(!w.brushes.is_parked(0) && w.things.is_parked(0));
        s.select(&mut w, &[]);
        s.frame(&mut w, &solver, eye);
        assert_eq!(parked(&w), as_play(&w, eye));
    }
}
