//! The engine's plugin event stream in Play (`LogicThread._plugin_emit`,
//! `plugins.manager.PluginEvents`) for the events Soma and the portals
//! raise: the physics events Soma records only while somebody listens
//! (`engine/physics/rules.py::PHYSICS_EVENTS`), the bodies that crossed a
//! cell on a step (`CROSSED_CELL_EVENT`), a body's portal transit
//! (`portal_body_transit`), the player's (`portal_transit`) and a monster
//! pushed out of the player's way at an exit (`portal_exit_push`) or walked
//! through a pair (`portal_monster_transit`).
//!
//! A listener is a name: whoever hosts plugins in Play (the app, a test)
//! [`listen`](PluginEvents::listen)s to the events its plugins subscribe
//! to and [`drain`](PluginEvents::drain)s what the ticks emitted, in the
//! order Python emits them. An event nobody listens to is not queued (in
//! Python it goes to `PluginEvents.emit`, which finds no handler), and
//! Soma records its own (`events_wanted`) only while one of
//! [`PHYSICS_EVENTS`] is listened to, as `_tick_play_mode` sets it.
//!
//! World streaming (`BigWorld`) is core in Rust Fio: the session hands the
//! crossed bodies to it directly, whether or not a plugin listens.

use fio_world::{Handle, ObjectRef};

/// `PHYSICS_EVENTS`: the events Soma records while one is listened to.
pub const PHYSICS_EVENTS: [&str; 4] = [
    "physics.rest",
    "physics.landed",
    "physics.contact",
    "physics.toppled",
];
/// `CROSSED_CELL_EVENT`.
pub const CROSSED_CELL_EVENT: &str = "physics.crossed_cell";
/// `_transit_body`'s event.
pub const PORTAL_BODY_TRANSIT: &str = "portal_body_transit";
/// `_execute_player_transit`'s event.
pub const PORTAL_TRANSIT: &str = "portal_transit";
/// `_push_from_exit`'s event for a monster in the player's way.
pub const PORTAL_EXIT_PUSH: &str = "portal_exit_push";

/// `MonsterAI._carry_monster`'s event.
pub const PORTAL_MONSTER_TRANSIT: &str = "portal_monster_transit";

/// One emitted event and its data (a body's entity is a physics Prop's
/// thing, or a brush made `prop_physics`; any other entity its thing).
#[derive(Clone, Debug, PartialEq)]
pub enum PluginEvent {
    /// `physics.rest`: `entity` came to rest.
    Rest { entity: ObjectRef },
    /// `physics.landed`: `entity` came down onto the ground at `speed`.
    Landed { entity: ObjectRef, speed: f64 },
    /// `physics.contact`: `entity` ran into `other` (`None`: the world).
    Contact {
        entity: ObjectRef,
        other: Option<ObjectRef>,
        axis: usize,
        speed: f64,
        normal: [f64; 3],
    },
    /// `physics.toppled`: `entity` went over, leaning `sign` along `axis`.
    Toppled {
        entity: ObjectRef,
        axis: usize,
        sign: f64,
    },
    /// `physics.crossed_cell`: the bodies whose origin crossed a cell on
    /// the step just taken.
    CrossedCell { entities: Vec<ObjectRef> },
    /// `portal_body_transit`: `entity`'s body (a physics Prop's, or a
    /// physics brush's) went through `portal_from` and came out of
    /// `portal_to`.
    PortalBodyTransit {
        entity: ObjectRef,
        portal_from: Handle,
        portal_to: Handle,
    },
    /// `portal_transit`: the player went through `portal_from` and came
    /// out of `portal_to`.
    PortalTransit {
        portal_from: Handle,
        portal_to: Handle,
    },
    /// `portal_exit_push`: `monster` stood in the player's way at the exit
    /// `portal` and is pushed by `push`.
    PortalExitPush {
        monster: Handle,
        push: [f64; 3],
        portal: Handle,
    },
    /// `portal_monster_transit`: `monster` walked through `portal_from` and
    /// came out of `portal_to`.
    PortalMonsterTransit {
        monster: Handle,
        portal_from: Handle,
        portal_to: Handle,
    },
}

impl PluginEvent {
    /// The event's name as plugins subscribe to it.
    pub fn name(&self) -> &'static str {
        match self {
            PluginEvent::Rest { .. } => PHYSICS_EVENTS[0],
            PluginEvent::Landed { .. } => PHYSICS_EVENTS[1],
            PluginEvent::Contact { .. } => PHYSICS_EVENTS[2],
            PluginEvent::Toppled { .. } => PHYSICS_EVENTS[3],
            PluginEvent::CrossedCell { .. } => CROSSED_CELL_EVENT,
            PluginEvent::PortalBodyTransit { .. } => PORTAL_BODY_TRANSIT,
            PluginEvent::PortalTransit { .. } => PORTAL_TRANSIT,
            PluginEvent::PortalExitPush { .. } => PORTAL_EXIT_PUSH,
            PluginEvent::PortalMonsterTransit { .. } => PORTAL_MONSTER_TRANSIT,
        }
    }
}

/// The names listened to and the events emitted since the last drain.
#[derive(Debug, Default)]
pub struct PluginEvents {
    listened: Vec<Box<str>>,
    queue: Vec<PluginEvent>,
}

impl PluginEvents {
    /// Subscribe to `name` (once).
    pub fn listen(&mut self, name: &str) {
        if !self.has_listeners(name) {
            self.listened.push(name.into());
        }
    }

    /// Unsubscribe from `name`.
    pub fn unlisten(&mut self, name: &str) {
        self.listened.retain(|n| &**n != name);
    }

    /// `has_listeners(event)`.
    pub fn has_listeners(&self, name: &str) -> bool {
        self.listened.iter().any(|n| &**n == name)
    }

    /// `any(plugins.has_listeners(e) for e in PHYSICS_EVENTS)`: Soma's
    /// `events_wanted` for the step.
    pub fn physics_wanted(&self) -> bool {
        !self.listened.is_empty() && PHYSICS_EVENTS.iter().any(|e| self.has_listeners(e))
    }

    /// `_plugin_emit(event, ...)`: queued for the host if listened to.
    pub fn emit(&mut self, event: PluginEvent) {
        if self.has_listeners(event.name()) {
            self.queue.push(event);
        }
    }

    /// Whether `emit` would keep an event of this name (so the caller can
    /// skip building it).
    pub fn wants(&self, name: &str) -> bool {
        !self.listened.is_empty() && self.has_listeners(name)
    }

    /// What was emitted since the last call, oldest first.
    pub fn drain(&mut self) -> std::vec::Drain<'_, PluginEvent> {
        self.queue.drain(..)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(slot: u32) -> Handle {
        Handle { slot, gen: 0 }
    }

    #[test]
    fn only_what_is_listened_to_is_queued_in_order() {
        let mut ev = PluginEvents::default();
        assert!(!ev.physics_wanted());
        ev.emit(PluginEvent::Rest {
            entity: ObjectRef::Thing(h(1)),
        });
        assert_eq!(ev.drain().count(), 0);
        ev.listen(CROSSED_CELL_EVENT);
        assert!(
            !ev.physics_wanted(),
            "the crossed-cell event costs Soma nothing"
        );
        ev.listen("physics.landed");
        ev.listen("physics.landed");
        assert!(ev.physics_wanted());
        ev.emit(PluginEvent::Landed {
            entity: ObjectRef::Thing(h(2)),
            speed: 3.0,
        });
        ev.emit(PluginEvent::Rest {
            entity: ObjectRef::Thing(h(2)),
        });
        ev.emit(PluginEvent::CrossedCell {
            entities: vec![ObjectRef::Brush(h(2))],
        });
        let names: Vec<_> = ev.drain().map(|e| e.name()).collect();
        assert_eq!(names, ["physics.landed", "physics.crossed_cell"]);
        ev.unlisten("physics.landed");
        assert!(!ev.physics_wanted());
    }
}
