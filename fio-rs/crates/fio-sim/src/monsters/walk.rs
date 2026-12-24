//! A game's own code walks a monster (`PlaySession::walk_thing`): the glue
//! to `fio_ai`'s `walk_by`. Hundreds may be walked every tick, so each call
//! looks at its own monster only.

use super::*;

/// Who has been walked in the tick at hand.
#[derive(Debug, Default)]
pub(super) struct Walked {
    tick: u64,
    who: fio_world::fasthash::FastSet<Handle>,
}

impl Monsters {
    /// Walk monster `h` toward `(x, z)` at `speed` for the tick `tick`,
    /// `delta` long. A second call in the same tick moves nothing more.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn walk(
        &mut self,
        parts: Parts<'_>,
        gameplay: &mut Gameplay,
        now: f64,
        tick: u64,
        h: Handle,
        way: [f64; 2],
        speed: f64,
        delta: f64,
    ) -> bool {
        let Parts {
            world,
            index,
            writes: log,
            players,
            solver,
            cutscene,
            root,
            grid,
        } = parts;
        let finite = way.iter().chain([&speed]).all(|v| v.is_finite());
        if !finite || !MonsterAi::may_walk(world, h) {
            return false;
        }
        if self.walked.tick != tick {
            self.walked.tick = tick;
            self.walked.who.clear();
        }
        if self.walked.who.contains(&h) {
            return true;
        }
        if self.things_changed(world) || self.place(h).is_none() {
            self.refresh(world);
        }
        if self.place(h).is_none() {
            return false;
        }
        self.note_writes(world);
        let mut host = Host {
            combat: &mut self.combat,
            index,
            now,
            gameplay,
            log: &mut *log,
            players,
            solver,
            cutscene,
            root,
            grid,
            barrels: None,
            portal_transits: &mut self.portal_transits,
            pickups: None,
        };
        let player = view_of(host.players);
        let mut cx = Cx {
            world,
            grid,
            host: &mut host,
            player,
            players: Vec::new(),
            gravity: DEFAULT_GRAVITY,
        };
        let done = self.ai.walk_by(&mut cx, h, way[0], way[1], speed, delta);
        if done {
            self.walked.who.insert(h);
        }
        self.log_writes(world, log);
        done
    }
}
