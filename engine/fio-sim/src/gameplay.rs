//! The gameplay half of the Play tick: movers, doors, the Entity I/O
//! system, timers, light fades, use-key interaction and triggers, run at
//! the positions `engine/logic_thread.py::_tick_play_mode` has them.
//!
//! Python reference: `engine/logic_thread.py::_tick_play_mode` (order),
//! `engine/logic_session.py::_apply_play_mode_unlocked` (what Play start
//! initialises: `_init_movers`, `_init_doors`, the trigger state, the I/O
//! reset, `fire_player_spawn_outputs`, `init_logic_timers`).
//!
//! ```text
//! head (`head`):     _update_movers, _update_doors
//!                     (the session: `carried`, parented portals, decals)
//! then (`timers`):    io_manager.update, update_logic_timers,
//!                     update_light_fades
//!                     (the session: the cinematic, the freeze checks)
//! after the player:   (the session: gui_runtime.tick), `interact`
//!                     (the session: props, the physics step)
//!                     `triggers`: trigger_runtime._handle_triggers
//! ```
//!
//! Nothing here allocates on a tick in which nothing happens: the entity
//! lists the systems walk are resolved at Play start.

use fio_geometry::GeoCache;
use fio_json::Value;
use fio_logic::manager::{IoHost, IoManager};
use fio_logic::triggers::parse_actor_filters;
use fio_logic::{EntityRef, TriggerKey};
use fio_world::journal::{ALL, VISIBILITY};
use fio_world::store::brush_flags;
use fio_world::{Handle, ObjectRef, World};

use crate::index::EntityIndex;
use crate::io_host::{Cx, GameState, Host, Parts};
use crate::movers::{self, MoverCtx};
use crate::{interact, TICK_DT};

/// The I/O manager and the gameplay state of one session.
pub struct Gameplay {
    pub io: IoManager,
    pub state: GameState,
    /// `world_runtime.timer_things`, as of the index's epoch.
    timer_things: Vec<EntityRef>,
    index_epoch: u64,
}

impl std::fmt::Debug for Gameplay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Gameplay")
            .field("state", &self.state)
            .finish()
    }
}

/// The triggers among the brushes, in level order.
fn triggers_of<'w>(
    world: &'w World,
    index: &'w EntityIndex,
) -> impl Iterator<Item = (TriggerKey, EntityRef)> + 'w {
    let b = &world.brushes;
    let triggers = (0..b.len()).filter(|&r| b.flags[r] & brush_flags::TRIGGER != 0);
    triggers.filter_map(|r| {
        let e = index.lookup(ObjectRef::Brush(b.handle(r)))?;
        Some((TriggerKey::of(&b.records[r], r), e))
    })
}

impl Gameplay {
    /// Play starts: rows for the movers and doors, a fresh I/O manager with
    /// every handler, the trigger index. (`spawn` follows, once the session
    /// has built its physics world.)
    pub fn start(world: &mut World, index: &EntityIndex, solver: &GeoCache) -> Gameplay {
        let mut io = IoManager::new();
        fio_logic::register_all_input_handlers(&mut io);
        // The log lines cost a format per output: only for who reads them.
        io.debug_enabled = world.log_io;
        io.explain = world.log_io;
        let mut state = GameState {
            log: world.log_io.then(Vec::new),
            ..GameState::default()
        };
        state.monster_spawn_health = monster_spawn_health(world);
        state.movers.init(world, solver);
        state.brush_cursor = Some(world.subscribe_brushes(ALL & !VISIBILITY));
        state.watch = crate::watch::Watch::start(world);
        state.trigger_cursor = Some(world.subscribe_brushes(ALL & !VISIBILITY));
        state.trigger_epoch = world.brush_epoch();
        state.changers.refresh_levelchangers(world, index);
        io.triggers.reset_state();
        io.triggers.fired_once.clear();
        io.triggers.hurt_timers.clear();
        io.triggers.list_triggers(triggers_of(world, index));
        Gameplay {
            io,
            state,
            timer_things: index.timer_things.clone(),
            index_epoch: index.epoch,
        }
    }

    /// The LogicSwaps say what the map began as; then
    /// `fire_player_spawn_outputs` (`start_speakers_on_spawn`: each Speaker
    /// with `play_on_start`, in the things' order, gets `PlaySound`; then
    /// the spawn start's `OnPlayerSpawn`), then `init_logic_timers`.
    pub fn spawn(&mut self, parts: Parts<'_>, spawn_start: Option<Handle>) {
        let Gameplay {
            io,
            state,
            timer_things,
            ..
        } = self;
        let mut host = Host::new(parts, state);
        crate::swaps::say_what_began(io, &mut host);
        let speakers: Vec<(String, String)> = {
            let t = &host.world.things;
            (0..t.len())
                .filter(|&r| {
                    &*t.kind[r] == "speaker"
                        && t.props[r].get("play_on_start").is_some_and(Value::truthy)
                })
                .map(|r| {
                    let p = &t.props[r];
                    let text = |k: &str| p.get(k).map(fio_geometry::py::py_str).unwrap_or_default();
                    (text("name"), text("id"))
                })
                .collect()
        };
        for (name, id) in &speakers {
            io.execute_input(
                &mut host,
                name,
                "PlaySound",
                "",
                "PlayerSpawn",
                id,
                None,
                "",
                "",
            );
        }
        if let Some(start) = spawn_start {
            let e = host.thing_ref(start);
            io.fire_output(&mut host, e, "OnPlayerSpawn", None, None);
        }
        io.init_logic_timers(&mut host, timer_things);
        host.flush();
    }

    /// The timers and triggers read again from a rebuilt index.
    pub(crate) fn relist(&mut self, world: &World, index: &EntityIndex) {
        self.state.watch.moved |= crate::watch::TIMER;
        self.list_timers(world, index);
        self.io.triggers.list_triggers(triggers_of(world, index));
    }

    fn list_timers(&mut self, world: &World, index: &EntityIndex) {
        self.index_epoch = index.epoch;
        // (What came or went is seldom a timer; and one that did may not be
        // in the index yet.)
        let watch = &mut self.state.watch;
        if watch.moved & crate::watch::TIMER != 0 {
            if index.epoch == world.epoch {
                watch.moved &= !crate::watch::TIMER;
            }
            self.timer_things.clear();
            self.timer_things.extend_from_slice(&index.timer_things);
            self.io.timing.relist_timers();
        }
    }

    /// The head of the tick: `_update_movers`, `_update_doors`.
    pub fn head(&mut self, parts: Parts<'_>) {
        self.state.watch.sync(parts.world);
        let relisted = self.index_epoch != parts.index.epoch;
        if relisted {
            self.list_timers(parts.world, parts.index);
        }
        let Gameplay { io, state, .. } = self;
        let mut host = Host::new(parts, state);
        // (Most often a thing came or went, and the triggers are the same.)
        if relisted && io.triggers.index_is_stale(&mut host) {
            let triggers = triggers_of(host.world, host.index);
            io.triggers.list_triggers(triggers);
            if host.index.epoch != host.world.epoch {
                // The index has yet to hear of a brush.
                io.triggers.mark_index_stale();
            }
        }
        for p in host.players.iter_mut() {
            p.teleported = false;
        }
        let mut cx = Cx {
            io,
            host: &mut host,
        };
        movers::tick_movers(&mut cx, TICK_DT);
        movers::tick_doors(&mut cx, TICK_DT);
        door_sounds(&mut host.state);
        // Movers and doors are where this tick put them: carry what is
        // grouped with them (`groups.update()`).
        if !host.state.groups.is_empty() {
            let GameState { groups, movers, .. } = &mut *host.state;
            groups.update(movers, host.world, host.writes, host.players);
        }
    }

    /// `_update_parented_lights`, `light_path_runtime.update`,
    /// `prop_runtime.update_rotations`: nothing to do, and next to nothing
    /// done, on a map without one.
    pub fn carried(&mut self, parts: Parts<'_>) {
        let Gameplay { io, state, .. } = self;
        state.watch.sync(parts.world);
        state.parenting.update_lights(
            parts.world,
            parts.writes,
            &state.movers,
            parts.solver,
            &mut state.watch,
        );
        state.parenting.tell_sounds(&mut state.sounds);
        let mut host = Host::new(parts, state);
        crate::light_paths::update(io, &mut host, TICK_DT);
        crate::model_rotate::update(io, &mut host, TICK_DT);
        host.flush();
    }

    /// `io_manager.update`, `update_logic_timers`, `update_light_fades`.
    /// Returns whether the level-complete screen leaves the player free.
    pub fn timers(&mut self, parts: Parts<'_>, grid: &fio_physics::SpatialGrid) -> bool {
        let Gameplay {
            io,
            state,
            timer_things,
            ..
        } = self;
        let mut host = Host::new(parts, state);
        io.update(&mut host, TICK_DT);
        // Gravity volumes' blends, after the I/O that changes them and
        // before anything that falls (one compare on a map without volumes).
        host.state
            .gravity
            .update(TICK_DT, grid, host.world, host.solver);
        io.update_logic_timers(&mut host, timer_things, TICK_DT);
        io.check_timers(&host, timer_things);
        io.update_light_fades(&mut host, TICK_DT);
        host.flush();
        host.sync_movers();
        host.state.level_complete_ui.is_none()
    }

    /// `timing_runtime.screen_timer()`: the logic_timer shown on screen,
    /// read between ticks.
    pub fn screen_timer(&self, world: &World, index: &EntityIndex) -> Option<(f64, f64, String)> {
        if self.timer_things.is_empty() {
            return None;
        }
        let props = |t| index.props(world, t);
        if self.state.watch.waits(world, crate::watch::TIMER) {
            return self.io.screen_timer_by(props, &self.timer_things);
        }
        self.io.screen_timer_shown(props, &self.timer_things)
    }

    /// The gravity volumes' player outputs (`player_gravity`): OnPlayerLeave
    /// on the volume the player went out of, then OnPlayerEnter.
    pub fn gravity_player_outputs(
        &mut self,
        parts: Parts<'_>,
        left: Option<Handle>,
        entered: Option<Handle>,
    ) {
        let Gameplay { io, state, .. } = self;
        let mut host = Host::new(parts, state);
        host.gravity_player_outputs(io, left, entered);
        host.flush();
    }

    /// `interaction_runtime.handle(use_key)`, after the player has moved.
    pub fn interact(&mut self, parts: Parts<'_>, use_key: bool) {
        let Gameplay { io, state, .. } = self;
        let mut host = Host::new(parts, state);
        let mut cx = Cx {
            io,
            host: &mut host,
        };
        interact::handle(&mut cx, use_key);
        // (`sync_table` is the walk's; an input fired by the use key
        // reaches the rows at the next tick's sync, as in Python.)
        let _ = cx.has_io();
        host.flush();
    }

    /// `trigger_runtime._handle_triggers(use_key, delta)` (each player's use
    /// key: `PlayerSlot::use_key`).
    pub fn triggers(&mut self, parts: Parts<'_>) {
        let Gameplay { io, state, .. } = self;
        let mut host = Host::new(parts, state);
        io.handle_triggers(&mut host, false, TICK_DT);
        host.flush();
        host.state.collision_dirty = false;
    }

    /// `io_manager._execute_input(target, input, parameter, ...)`: deliver
    /// an input now, as the console and the tests do.
    pub fn input(&mut self, parts: Parts<'_>, target: &str, input: &str, parameter: &str) {
        self.input_to(parts, target, "", input, parameter);
    }

    /// [`Gameplay::input`] to the object with UUID `target_id` (named
    /// `target`), as the console's `ent_fire` delivers it.
    pub fn input_to(
        &mut self,
        parts: Parts<'_>,
        target: &str,
        target_id: &str,
        input: &str,
        parameter: &str,
    ) {
        let Gameplay { io, state, .. } = self;
        let mut host = Host::new(parts, state);
        io.execute_input(
            &mut host, target, input, parameter, "console", target_id, None, "", "",
        );
        host.flush();
    }

    /// `monster` presses a button on a screen, or uses a trigger (walks into
    /// one that only players set off), as a player would.
    pub fn pressed_by(&mut self, parts: Parts<'_>, monster: Handle, press: &fio_nav::movers::Press) {
        use fio_nav::movers::How;
        let Gameplay { io, state, .. } = self;
        let mut host = Host::new(parts, state);
        let by = host.thing_ref(monster);
        if let How::Screen(button) = &press.how {
            io.execute_input(&mut host, &press.name, "PressElement", button, "monster", &press.object, Some(by), "", "");
            host.flush();
            return;
        }
        let Some(ObjectRef::Brush(h)) = host.world.lookup_id(&press.object) else {
            return;
        };
        let e = host.brush_ref(h);
        let Some(props) = host.props(e).cloned() else {
            return;
        };
        // (One that monsters set off has gone off as it walked in.)
        let by_itself = press.how == How::Touch && parse_actor_filters(props.get("trigger_filters")) & 4 != 0;
        if !by_itself && !props.get("disabled").is_some_and(Value::truthy) && io.triggers.claim_once(e, &props) {
            for output in ["OnStartTouch", "OnTrigger"] {
                io.fire_output(&mut host, e, output, None, Some(by));
            }
        }
        host.flush();
    }

    /// `io_manager.fire_output(thing, output)` from outside the tick's own
    /// phases (the monster AI's outputs).
    pub fn fire_thing_output(&mut self, parts: Parts<'_>, source: Handle, output: &str) {
        self.fire_thing_output_value(parts, source, output, None);
    }

    /// `io_manager.fire_output(thing, output, value=value)`.
    pub fn fire_thing_output_value(
        &mut self,
        parts: Parts<'_>,
        source: Handle,
        output: &str,
        value: Option<&str>,
    ) {
        self.fire_thing_output_by(parts, source, output, value, None);
    }

    /// The same, set off by `activator` (`None`: as ever).
    pub fn fire_thing_output_by(
        &mut self,
        parts: Parts<'_>,
        source: Handle,
        output: &str,
        value: Option<&str>,
        activator: Option<Handle>,
    ) {
        let Gameplay { io, state, .. } = self;
        let mut host = Host::new(parts, state);
        let e = host.thing_ref(source);
        let by = activator.map(|h| host.thing_ref(h));
        io.fire_output(&mut host, e, output, value, by);
        host.flush();
    }

    /// Switch the section `h`, and fire what that sets off.
    pub(crate) fn set_section(&mut self, parts: Parts<'_>, h: Handle, on: bool) {
        let Gameplay { io, state, .. } = self;
        let mut host = Host::new(parts, state);
        host.set_section(io, h, on);
        host.flush();
    }

    /// Carry on with a chain of connections an explosions input held up
    /// (`IoManager::interrupt`).
    pub fn replay(&mut self, parts: Parts<'_>, rest: fio_logic::manager::Deferred) {
        let Gameplay { io, state, .. } = self;
        let mut host = Host::new(parts, state);
        io.replay(&mut host, rest);
        host.flush();
    }

    /// Play stops: the table's cursor is returned and every row is at rest.
    pub fn stop(&mut self, world: &mut World) {
        let state = &mut self.state;
        for c in [state.brush_cursor.take(), state.trigger_cursor.take()] {
            c.into_iter().for_each(|c| world.unsubscribe_brushes(c));
        }
        self.state.watch.stop(world);
        self.state.movers.reset();
    }
}

#[cfg(test)]
mod tests {
    //! Ported from `tests/logic/test_logic_movers.py`,
    //! `tests/logic/test_locked_door_hint.py`,
    //! `tests/logic/test_levelchanger_interaction.py` and the door / trigger
    //! cases of `tests/logic/test_logic_triggers.py`, driven through the
    //! whole Play tick.
    use crate::input::TickInput;
    use crate::movers::{CLOSED, OPEN, OPENING};
    use crate::session::PlaySession;
    use fio_world::World;

    const START: &str = r#"{"type":"playerstart","pos":[0,2,-40],"properties":{"name":"PlayerStart","primary":true,"creation_index":0,"angle":0}}"#;
    const FLOOR: &str = r#"{"name":"floor","pos":[0,-8,0],"size":[2048,16,2048]}"#;

    fn world(brushes: &[&str], things: &[&str]) -> World {
        let mut b = vec![FLOOR];
        b.extend_from_slice(brushes);
        let mut t = vec![START];
        t.extend_from_slice(things);
        let text = format!(
            r#"{{"version":5,"brushes":[{}],"things":[{}]}}"#,
            b.join(","),
            t.join(",")
        );
        World::from_level(&fio_json::parse(&text).unwrap()).unwrap()
    }

    fn gate(extra: &str) -> String {
        format!(r#"{{"name":"gate","pos":[0,88,0],"size":[128,176,8],"is_door":true{extra}}}"#)
    }

    fn step(s: &mut PlaySession, w: &mut World, use_key: bool) {
        s.step(
            w,
            &TickInput {
                use_key,
                ..TickInput::default()
            },
        );
    }

    #[test]
    fn the_use_key_opens_a_door_which_closes_again_and_stop_restores_the_map() {
        let mut w = world(&[&gate(r#","door_speed":256,"open_time":0.5"#)], &[]);
        let authored = w.to_level();
        let mut s = PlaySession::start(&mut w).unwrap();
        assert_eq!(s.gameplay.state.movers.doors.len(), 1);
        assert!(s.gameplay.state.movers.live_door_rows().is_empty());
        step(&mut s, &mut w, false);
        assert_eq!(s.gameplay.state.movers.doors[0].code, CLOSED);
        step(&mut s, &mut w, true);
        assert_eq!(s.gameplay.state.movers.doors[0].code, OPENING);
        assert_eq!(s.gameplay.state.movers.live_door_rows(), &[0]);
        let generation = fio_physics::MoverRuntime::generation(&s.gameplay.state.movers);
        let mut seen_open = false;
        let mut closed_again = false;
        for _ in 0..2000 {
            step(&mut s, &mut w, false);
            let d = &s.gameplay.state.movers.doors[0];
            if d.code == OPEN {
                seen_open = true;
                assert_eq!(d.progress, 1.0);
                assert!(d.pos[1] > d.original[1]);
            }
            if seen_open && d.code == CLOSED {
                closed_again = true;
                break;
            }
        }
        assert!(seen_open && closed_again);
        let d = &s.gameplay.state.movers.doors[0];
        assert_eq!(d.pos, d.original);
        // At rest again: the row leaves the live list on the walk after it
        // shut; the pose stamp moved on, and there is no transform.
        let h = d.handle;
        step(&mut s, &mut w, false);
        assert!(s.gameplay.state.movers.live_door_rows().is_empty());
        assert_ne!(
            fio_physics::MoverRuntime::generation(&s.gameplay.state.movers),
            generation
        );
        assert!(fio_physics::MoverRuntime::runtime(&s.gameplay.state.movers, h).is_none());
        // Play wrote nothing the map keeps.
        s.stop(&mut w);
        assert_eq!(w.to_level(), authored);
    }

    #[test]
    fn a_locked_door_shows_nothing_and_stays_shut() {
        for use_key in [false, true] {
            let mut w = world(&[&gate(r#","door_locked":true"#)], &[]);
            let mut s = PlaySession::start(&mut w).unwrap();
            step(&mut s, &mut w, use_key);
            assert_eq!(s.players.hud.hud_message, "");
            assert_eq!(s.gameplay.state.movers.doors[0].code, CLOSED);
        }
    }

    #[test]
    fn a_locked_door_that_takes_a_key_says_it_is_locked() {
        let mut w = world(
            &[&gate(
                r#","door_locked":true,"door_needs_key":true,"door_key_name":"red""#,
            )],
            &[],
        );
        let mut s = PlaySession::start(&mut w).unwrap();
        step(&mut s, &mut w, false);
        assert_eq!(s.players.hud.hud_message, "Locked");
    }

    #[test]
    fn a_door_that_needs_a_key_says_so_and_opens_once_the_key_is_held() {
        let mut w = world(
            &[&gate(r#","door_needs_key":true,"door_key_name":"red""#)],
            &[],
        );
        let mut s = PlaySession::start(&mut w).unwrap();
        step(&mut s, &mut w, true);
        assert_eq!(s.players.hud.hud_message, "Need");
        assert_eq!(s.players.hud.hud_key_name.as_deref(), Some("red"));
        assert_eq!(s.gameplay.state.movers.doors[0].code, CLOSED);
        s.players.keys.insert("red".into());
        step(&mut s, &mut w, true);
        assert_eq!(s.gameplay.state.movers.doors[0].code, OPENING);
    }

    #[test]
    fn a_door_out_of_reach_ignores_the_use_key() {
        let far = r#"{"name":"gate","pos":[600,88,0],"size":[128,176,8],"is_door":true}"#;
        let mut w = world(&[far], &[]);
        let mut s = PlaySession::start(&mut w).unwrap();
        step(&mut s, &mut w, true);
        assert_eq!(s.gameplay.state.movers.doors[0].code, CLOSED);
    }

    #[test]
    fn a_trigger_the_player_stands_in_opens_a_door_through_its_connection() {
        let far = r#"{"name":"gate","pos":[600,88,0],"size":[128,176,8],"is_door":true}"#;
        let trigger = r#"{"name":"pad","pos":[0,64,-40],"size":[256,256,256],"is_trigger":true,"trigger_type":"Once","io_connections":[{"output":"OnTrigger","target":"gate","input":"Open","parameter":"","delay":0.0,"fire_once":false}]}"#;
        let mut w = world(&[far, trigger], &[]);
        let mut s = PlaySession::start(&mut w).unwrap();
        // A trigger is polled on its interval (a second, by default).
        for _ in 0..70 {
            step(&mut s, &mut w, false);
        }
        let d = &s.gameplay.state.movers.doors[0];
        assert_ne!(d.code, CLOSED);
        assert!(d.progress > 0.0);
    }

    #[test]
    fn a_started_mover_runs_and_one_not_started_costs_nothing() {
        let on = r#"{"name":"lift","pos":[400,40,0],"size":[64,16,64],"is_mover":true,"start_on":true,"speed":60,"distance":120}"#;
        let off = r#"{"name":"idle","pos":[-400,40,0],"size":[64,16,64],"is_mover":true,"speed":60,"distance":120}"#;
        let mut w = world(&[on, off], &[]);
        let authored = w.to_level();
        let mut s = PlaySession::start(&mut w).unwrap();
        assert_eq!(s.gameplay.state.movers.movers.len(), 2);
        step(&mut s, &mut w, false);
        step(&mut s, &mut w, false);
        let t = &s.gameplay.state.movers;
        assert_eq!(t.active_mover_rows(), &[0]);
        assert!(t.movers[0].progress > 0.0);
        assert_ne!(t.movers[0].pos, t.movers[0].original);
        assert_eq!(t.movers[1].pos, t.movers[1].original);
        // The brush itself is never written: its place is the runtime's.
        let h = t.movers[0].handle;
        let rt = fio_physics::MoverRuntime::runtime(t, h).unwrap();
        assert_eq!(rt.centre, t.movers[0].pos);
        assert_eq!(t.position_of(h), Some(t.movers[0].pos));
        s.stop(&mut w);
        assert_eq!(w.to_level(), authored);
    }

    #[test]
    fn a_levelchanger_faced_within_its_radius_completes_the_level_on_use() {
        let lc = r#"{"type":"levelchanger","pos":[0,2,-136],"properties":{"name":"First","target_map":"NextMap","radius":128.0,"usable":true,"disabled":false}}"#;
        let mut w = world(&[], &[lc]);
        let mut s = PlaySession::start(&mut w).unwrap();
        // Face it whichever way the start looks: turn until the prompt shows.
        let mut shown = false;
        for _ in 0..400 {
            s.step(
                &mut w,
                &TickInput {
                    mouse: (8.0, 0.0),
                    ..TickInput::default()
                },
            );
            if s.players.hud.hud_message == "[RMB] Complete World" {
                shown = true;
                break;
            }
        }
        assert!(shown);
        step(&mut s, &mut w, true);
        let ui = s.gameplay.state.level_complete_ui.clone().unwrap();
        assert_eq!(ui.change.target_map.as_deref(), Some("maps/NextMap.json"));
        assert_eq!(ui.change.destination_spawn, "");
        // The screen freezes the player.
        let before = s.players.body.pos;
        s.step(
            &mut w,
            &TickInput {
                keys: crate::input::Keys::W,
                ..TickInput::default()
            },
        );
        assert_eq!(s.players.body.pos, before);
    }

    // -- tests/logic/test_door_gives_way.py, test_swing_doors.py ------------
    // (Elevator_Test's Door_F1_W: 128 wide, x -128..0; 8 deep, z 204..212.)

    fn leaf(extra: &str) -> String {
        format!(
            r#"{{"name":"leaf","pos":[-64,88,208],"size":[128,176,8],"is_door":true,"door_speed":200,"open_time":1000{extra}}}"#
        )
    }

    fn place(s: &mut PlaySession, w: &mut World, x: f32, z: f32, ticks: usize) {
        s.players.body.pos.x = x;
        s.players.body.pos.y = (s.players.body.height / 2.0 + 0.5) as f32;
        s.players.body.pos.z = z;
        s.players.body.velocity.x = 0.0;
        s.players.body.velocity.y = 0.0;
        s.players.body.velocity.z = 0.0;
        for _ in 0..ticks {
            step(s, w, false);
        }
    }

    fn code(s: &PlaySession) -> u8 {
        s.gameplay.state.movers.doors[0].code
    }

    #[test]
    fn a_door_closing_on_a_player_in_its_doorway_opens_again() {
        let mut w = world(
            &[&leaf(r#","door_direction":"west","door_distance":128"#)],
            &[],
        );
        let mut s = PlaySession::start(&mut w).unwrap();
        place(&mut s, &mut w, 300.0, 0.0, 5);
        s.fire_input(&mut w, "leaf", "Open", "");
        place(&mut s, &mut w, 300.0, 0.0, 120);
        assert_eq!(code(&s), OPEN);
        place(&mut s, &mut w, -64.0, 208.0, 20);
        s.fire_input(&mut w, "leaf", "Close", "");
        for _ in 0..180 {
            step(&mut s, &mut w, false);
            assert!(
                (s.players.body.pos.x + 64.0).abs() < 0.5
                    && (s.players.body.pos.z - 208.0).abs() < 0.5
            );
        }
        assert_eq!(code(&s), OPEN);
        // Out of the doorway, it closes.
        place(&mut s, &mut w, 0.0, 300.0, 20);
        s.fire_input(&mut w, "leaf", "Close", "");
        place(&mut s, &mut w, 0.0, 300.0, 120);
        assert_eq!(code(&s), CLOSED);
    }

    #[test]
    fn a_door_opening_into_a_player_waits_for_them() {
        // Sliding south, to z 84..92.
        let mut w = world(
            &[&leaf(r#","door_direction":"south","door_distance":120"#)],
            &[],
        );
        let mut s = PlaySession::start(&mut w).unwrap();
        place(&mut s, &mut w, 0.0, 120.0, 20);
        s.fire_input(&mut w, "leaf", "Open", "");
        for _ in 0..120 {
            step(&mut s, &mut w, false);
        }
        assert!((s.players.body.pos.z - 120.0).abs() < 0.5);
        assert_eq!(code(&s), crate::movers::STOPPED);
        place(&mut s, &mut w, 300.0, 0.0, 120);
        assert_eq!(code(&s), OPEN);
    }

    fn turned(brush: &str, pivot: [f64; 3]) -> String {
        let mut rec = fio_json::parse(brush).unwrap().as_object().unwrap().clone();
        let (up, pivot) = (fio_math::DVec3::Y, fio_math::DVec3::from_array(pivot));
        assert!(fio_geometry::brush::rotate_brush(
            &mut rec,
            35.0,
            up,
            Some(pivot)
        ));
        fio_json::dumps_compact(&fio_json::Value::Object(rec))
    }

    #[test]
    fn a_door_that_slides_at_an_angle_waits_only_for_who_is_in_its_way() {
        let (sn, cs) = fio_math::det::sin_cos(35f64.to_radians());
        let way = format!(r#","door_direction":[{cs},0,{}],"door_distance":120"#, -sn);
        let leaf = turned(&leaf(&way), [-64.0, 88.0, 208.0]);
        // Beside its way, in the box round it; then in it. (Along it, off it.)
        for (along, off, stops) in [(60.0, 34.0, false), (110.0, 0.0, true)] {
            let mut w = world(&[&leaf], &[]);
            let mut s = PlaySession::start(&mut w).unwrap();
            let x = -64.0 + along * cs + off * sn;
            let z = 208.0 - along * sn + off * cs;
            place(&mut s, &mut w, x as f32, z as f32, 20);
            s.fire_input(&mut w, "leaf", "Open", "");
            for _ in 0..120 {
                step(&mut s, &mut w, false);
            }
            let d = &s.gameplay.state.movers.doors[0];
            if stops {
                assert_eq!(d.code, crate::movers::STOPPED);
                continue;
            }
            assert_eq!(d.code, OPEN);
            assert!((d.pos[0] - (-64.0 + 120.0 * cs)).abs() < 1e-6);
            assert!((d.pos[2] - (208.0 - 120.0 * sn)).abs() < 1e-6);
        }
    }

    #[test]
    fn a_trigger_at_an_angle_is_its_own_shape() {
        let far = r#"{"name":"gate","pos":[600,88,0],"size":[128,176,8],"is_door":true}"#;
        let pad = r#"{"name":"pad","pos":[0,64,0],"size":[300,128,40],"is_trigger":true,"trigger_type":"Once","trigger_poll_interval":0.25,"io_connections":[{"output":"OnTrigger","target":"gate","input":"Open","parameter":"","delay":0.0,"fire_once":false}]}"#;
        let pad = turned(pad, [0.0; 3]);
        let mut w = world(&[far, &pad], &[]);
        let mut s = PlaySession::start(&mut w).unwrap();
        // In the box round it, not in it; then in it, by its end.
        place(&mut s, &mut w, 100.0, 60.0, 40);
        assert_eq!(code(&s), CLOSED);
        place(&mut s, &mut w, 110.0, -77.0, 40);
        assert_ne!(code(&s), CLOSED);
    }

    #[test]
    fn a_swinging_door_turns_about_its_hinge_away_from_the_player() {
        for (stand_z, want_z) in [(300.0f32, 204.0 - 64.0), (120.0, 212.0 + 64.0)] {
            let mut w = world(&[&leaf(r#","door_mode":"swing","door_hinge":"min""#)], &[]);
            let mut s = PlaySession::start(&mut w).unwrap();
            place(&mut s, &mut w, -64.0, stand_z, 10);
            s.fire_input(&mut w, "leaf", "Open", "");
            for _ in 0..120 {
                step(&mut s, &mut w, false);
            }
            assert_eq!(code(&s), OPEN);
            let t = &s.gameplay.state.movers;
            // A quarter turn about the hinge at x -128: the leaf now runs
            // along z from there, 8 wide in x.
            let half = t.door_turned_half(0);
            assert!((half[0] - 4.0).abs() < 1e-6 && (half[2] - 64.0).abs() < 1e-6);
            let c = t.doors[0].pos;
            assert!((c[0] - (-128.0 + 4.0)).abs() < 1e-6, "{c:?}");
            assert!((c[2] - want_z).abs() < 1e-6, "{c:?}");
            let rt = fio_physics::MoverRuntime::runtime(t, t.doors[0].handle).unwrap();
            assert_eq!(rt.axis, [0.0, 1.0, 0.0]);
            assert_eq!(rt.angle.abs(), 90.0);
        }
    }

    #[test]
    fn a_swinging_door_waits_for_a_player_in_its_sweep() {
        let mut w = world(
            &[&leaf(
                r#","door_mode":"swing","door_hinge":"min","door_swing_side":"positive""#,
            )],
            &[],
        );
        let mut s = PlaySession::start(&mut w).unwrap();
        place(&mut s, &mut w, -64.0, 300.0, 10);
        s.fire_input(&mut w, "leaf", "Open", "");
        for _ in 0..120 {
            step(&mut s, &mut w, false);
        }
        assert_eq!(code(&s), crate::movers::STOPPED);
        place(&mut s, &mut w, -64.0, 420.0, 130);
        assert_eq!(code(&s), OPEN);
        assert!((s.gameplay.state.movers.doors[0].pos[2] - (212.0 + 64.0)).abs() < 1e-6);
    }

    // -- tests/logic/test_mover_move_to_path_node.py -------------------------

    #[test]
    fn move_to_path_node_sends_a_lift_there_and_it_stops() {
        let lift =
            r#"{"name":"lift","pos":[400,40,0],"size":[64,16,64],"is_mover":true,"speed":120}"#;
        let node = |name: &str, y: f64, next: &str| {
            format!(
                r#"{{"type":"pathnode","pos":[400,{y},0],"properties":{{"name":"{name}","next_node":"{next}","speed":120,"wait_time":0}}}}"#
            )
        };
        let (a, b) = (
            node("floor1", 40.0, "floor2"),
            node("floor2", 160.0, "floor1"),
        );
        let mut w = world(&[lift], &[&a, &b]);
        let mut s = PlaySession::start(&mut w).unwrap();
        step(&mut s, &mut w, false);
        s.fire_input(&mut w, "lift", "MoveToPathNode", "floor2");
        let h = s.gameplay.state.movers.movers[0].handle;
        assert!(s.gameplay.state.movers.path_state(h).is_some());
        for _ in 0..200 {
            step(&mut s, &mut w, false);
        }
        let t = &s.gameplay.state.movers;
        assert_eq!(t.movers[0].pos, [400.0, 160.0, 0.0]);
        assert!(
            t.path_state(h).is_none(),
            "it stops at the node it was sent to"
        );
        // An unknown node leaves it where it is.
        s.fire_input(&mut w, "lift", "MoveToPathNode", "nowhere");
        for _ in 0..30 {
            step(&mut s, &mut w, false);
        }
        assert_eq!(s.gameplay.state.movers.movers[0].pos, [400.0, 160.0, 0.0]);
    }
}

/// `reset_all_monsters(clear_dead=True)`'s capture:
/// `monster_spawn_health[thing.properties.get("id")] =
/// int(thing.properties.get("health", 100))`, skipping a health `int()`
/// refuses.
pub fn monster_spawn_health(world: &World) -> std::collections::HashMap<String, i64> {
    let t = &world.things;
    let mut out = std::collections::HashMap::new();
    for r in 0..t.len() {
        if &*t.kind[r] != fio_ai::host::MONSTER_KIND {
            continue;
        }
        let props = &t.props[r];
        let health = match props.get("health") {
            None => Some(100),
            Some(Value::Int(i)) => Some(*i),
            Some(Value::Bool(b)) => Some(*b as i64),
            Some(Value::Float(f)) if f.is_finite() => Some(f.trunc() as i64),
            Some(Value::Str(s)) => s.trim().parse::<i64>().ok(),
            Some(_) => None,
        };
        if let Some(h) = health {
            out.insert(t.ids[r].to_string(), h);
        }
    }
    out
}

/// `_door_sounds()`: a door that has just started to move makes its sound,
/// where it is -- a swinging door as it starts to open, a sliding door each
/// time it starts to open or to close -- seen by the state codes changing
/// since the last tick, whatever started the move.
fn door_sounds(state: &mut GameState) {
    use crate::movers::{CLOSED, CLOSING, OPEN, OPENING};
    use crate::sounds::*;
    let GameState {
        movers,
        door_codes,
        sounds,
        recoded,
        ..
    } = state;
    movers.take_recoded(recoded);
    let doors = &movers.doors;
    let codes = match door_codes {
        Some(codes) if codes.len() == doors.len() => codes,
        _ => {
            *door_codes = Some(doors.iter().map(|d| d.code).collect());
            return;
        }
    };
    for &row in &*recoded {
        let row = row as usize;
        let d = &doors[row];
        let (was, now) = (codes[row], d.code);
        if was == now {
            continue;
        }
        codes[row] = now;
        let opens = (was == CLOSED || was == CLOSING) && (now == OPENING || now == OPEN);
        let closes = (was == OPEN || was == OPENING) && (now == CLOSING || now == CLOSED);
        let sound = if movers.is_swing(row) {
            opens.then_some(DOOR_SWING_SOUND)
        } else {
            (opens || closes).then_some(DOOR_SLIDE_SOUND)
        };
        if let Some(file) = sound {
            sounds.push(SoundRequest::Play(
                Play::new(file, DOOR_SOUND_VOLUME).at(d.pos, Some(DOOR_SOUND_RADIUS)),
            ));
        }
    }
    debug_assert!(
        codes.iter().zip(doors).all(|(c, d)| *c == d.code),
        "a door's state was written and not told of"
    );
}
