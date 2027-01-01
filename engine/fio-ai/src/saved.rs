//! A monster's AI state in a save game (`engine/savegame.py`'s
//! `monster_states`): the Python dict's public keys, written and read back,
//! and the restore itself.
//!
//! What Python's dict keeps under `_` names is not saved there either (the
//! wait at a shut door, a missed detour, a portal goal): a monster works
//! those out again. An entry that makes no sense is left at its default: a
//! damaged state never stops the rest of the save.

use fio_json::{Map, Value};
use fio_world::{Handle, World};

use crate::ai::MonsterAi;
use crate::state::{Chasing, DoorRecord, Investigation, Kind, MonsterState, Phase, StuckRec};
use crate::supplies::Errand;

fn floats(v: [f64; 3]) -> Value {
    Value::Array(v.map(Value::Float).to_vec())
}

fn number(m: &Map, key: &str) -> Option<f64> {
    match m.get(key)? {
        Value::Int(i) => Some(*i as f64),
        Value::Float(f) if f.is_finite() => Some(*f),
        _ => None,
    }
}

fn whole(m: &Map, key: &str) -> Option<i64> {
    number(m, key).map(|v| v as i64)
}

fn point(m: &Map, key: &str) -> Option<[f64; 3]> {
    m.get(key)?
        .as_vec3()
        .filter(|v| v.iter().all(|c| c.is_finite()))
}

fn text(m: &Map, key: &str) -> String {
    m.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn flag(m: &Map, key: &str) -> bool {
    m.get(key).is_some_and(Value::truthy)
}

fn names(m: &Map, key: &str) -> Vec<String> {
    let list = m
        .get(key)
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    list.iter()
        .filter_map(|v| v.as_str().map(String::from))
        .collect()
}

const KINDS: [Kind; 8] = [
    Kind::Heard,
    Kind::Shout,
    Kind::Body,
    Kind::Hurt,
    Kind::Death,
    Kind::Shot,
    Kind::Lost,
    Kind::Seen,
];
const PHASES: [Phase; 5] = [
    Phase::Alert,
    Phase::Investigate,
    Phase::Look,
    Phase::Hunt,
    Phase::Return,
];

impl Investigation {
    fn to_map(&self) -> Map {
        let mut m = Map::new();
        let best = self.best.map_or(Value::Null, Value::Float);
        m.insert("kind", Value::Str(self.kind.name().into()));
        m.insert("phase", Value::Str(self.phase.name().into()));
        if matches!(self.phase, Phase::Hunt | Phase::Return) {
            m.insert("patrol", Value::Bool(self.patrol));
            m.insert("stuck", Value::Float(self.stuck));
            m.insert("best", best);
        } else {
            m.insert("target", floats(self.target));
            m.insert("left", Value::Float(self.left));
            m.insert(
                "tick",
                self.tick.map_or(Value::Null, |t| Value::Int(t as i64)),
            );
            m.insert("elapsed", Value::Float(self.elapsed));
            m.insert("stuck", Value::Float(self.stuck));
            m.insert("best", best);
            m.insert("look", Value::Float(self.look));
            m.insert("look_from", Value::Float(self.look_from));
            m.insert("patrol", Value::Bool(self.patrol));
        }
        if let Some(leg) = &self.leg {
            m.insert("leg", Value::Str(leg.clone()));
        }
        if let Some(at) = self.seen_at {
            m.insert("seen_at", floats(at));
        }
        m
    }

    fn from_map(m: &Map) -> Option<Self> {
        let kind = KINDS.into_iter().find(|k| k.name() == text(m, "kind"))?;
        let phase = PHASES.into_iter().find(|p| p.name() == text(m, "phase"))?;
        if phase == Phase::Hunt {
            point(m, "seen_at")?;
        } else if phase != Phase::Return {
            point(m, "target")?;
        }
        Some(Investigation {
            target: point(m, "target").unwrap_or([0.0; 3]),
            left: number(m, "left").unwrap_or(0.0),
            // The tick it was noticed on: only ever compared with the tick
            // running now, which a saved one never is.
            tick: None,
            elapsed: number(m, "elapsed").unwrap_or(0.0),
            stuck: number(m, "stuck").unwrap_or(0.0),
            best: number(m, "best"),
            look: number(m, "look").unwrap_or(0.0),
            look_from: number(m, "look_from").unwrap_or(0.0),
            leg: m.get("leg").and_then(Value::as_str).map(String::from),
            seen_at: point(m, "seen_at"),
            ..Investigation::bare(kind, phase, flag(m, "patrol"))
        })
    }
}

impl DoorRecord {
    fn to_map(&self) -> Map {
        let mut m = Map::new();
        m.insert("door", Value::Str(self.door.clone()));
        m.insert("side", Value::Int(i64::from(self.side)));
        m.insert("back", floats(self.back));
        m.insert("past", floats(self.past));
        if self.through {
            m.insert("through", Value::Bool(true));
        }
        m
    }

    fn from_value(v: &Value) -> Option<Self> {
        let m = v.as_object()?;
        Some(DoorRecord {
            door: m.get("door")?.as_str()?.to_string(),
            side: if number(m, "side")? < 0.0 { -1 } else { 1 },
            back: point(m, "back")?,
            past: point(m, "past")?,
            through: flag(m, "through"),
        })
    }
}

impl MonsterState {
    /// The state's dict as a save keeps it: a key is there when Python's
    /// has it.
    pub fn to_map(&self) -> Map {
        let mut m = Map::new();
        m.insert("shoot_timer", Value::Float(self.shoot_timer));
        m.insert("anim_timer", Value::Float(self.anim_timer));
        if let Some(at) = self.aim_at {
            m.insert("aim_at", floats(at));
            m.insert("aim_vel", floats(self.aim_vel));
        }
        if self.bite_timer > 0.0 {
            m.insert("bite_timer", Value::Float(self.bite_timer));
        }
        m.insert("in_sight", Value::Bool(self.in_sight));
        m.insert("vel_y", Value::Float(self.vel_y));
        if let Some([way, at]) = self.hop {
            m.insert("hop", floats(way));
            m.insert("hop_at", floats(at));
        }
        if let Some(home) = self.home {
            m.insert("home", floats(home));
            m.insert("home_angle", Value::Float(self.home_angle));
        }
        if let Some(t) = self.heard_noise {
            m.insert("heard_noise", Value::Float(t));
        }
        if let Some(chasing) = self.chasing {
            let who = match chasing {
                Chasing::Player => "player",
                Chasing::Monster => "monster",
            };
            m.insert("chasing", Value::Str(who.into()));
        }
        for (key, v) in [("seen_icon", self.seen_icon), ("alertness", self.alertness)] {
            if let Some(v) = v {
                m.insert(key, Value::Float(v));
            }
        }
        if let Some(a) = self.awareness {
            m.insert("awareness", Value::Int(a));
        }
        let list = |v: &[String]| Value::Array(v.iter().map(|s| Value::Str(s.clone())).collect());
        if !self.bodies_seen.is_empty() {
            m.insert("bodies_seen", list(&self.bodies_seen));
        }
        if self.body_t != 0.0 {
            m.insert("body_t", Value::Float(self.body_t));
        }
        if let Some(inv) = &self.investigation {
            m.insert("investigation", Value::Object(inv.to_map()));
        }
        if !self.door_trail.is_empty() {
            let trail = self
                .door_trail
                .iter()
                .map(|d| Value::Object(d.to_map()))
                .collect();
            m.insert("door_trail", Value::Array(trail));
        }
        // `_update_patrol` writes these together with the route.
        if !self.patrol_chain_built_from.is_empty() || !self.patrol_chain.is_empty() {
            m.insert("patrol_chain", list(&self.patrol_chain));
            m.insert(
                "patrol_chain_built_from",
                Value::Str(self.patrol_chain_built_from.clone()),
            );
            m.insert("patrol_chain_idx", Value::Int(self.patrol_chain_idx));
            m.insert("patrol_chain_dir", Value::Int(self.patrol_chain_dir));
            m.insert("patrol_at_target", Value::Bool(self.patrol_at_target));
            m.insert("patrol_waiting", Value::Bool(self.patrol_waiting));
            m.insert(
                "patrol_wait_remaining",
                Value::Float(self.patrol_wait_remaining),
            );
            m.insert("patrol_finished", Value::Bool(self.patrol_finished));
            m.insert(
                "patrol_walking_to",
                Value::Str(self.patrol_walking_to.clone()),
            );
            m.insert("detour_node", Value::Str(self.detour_node.clone()));
            m.insert(
                "patrol_blocked_count",
                Value::Int(self.patrol_blocked_count),
            );
        }
        if !self.patrol_warn_missing.is_empty() {
            m.insert(
                "patrol_warn_missing",
                Value::Str(self.patrol_warn_missing.clone()),
            );
        }
        if let Some(s) = self.sidestep {
            m.insert("sidestep", stuck_to_json(&s));
        }
        if let Some(mind) = &self.mind {
            m.insert("mind", Value::Object(mind.to_map()));
        }
        m
    }

    /// A state from a save's dict. `heard_noise` is the session's clock:
    /// `rebase` brings a saved time to this session's (`None`: forgotten).
    pub fn from_map(m: &Map, rebase: impl Fn(f64) -> Option<f64>) -> Self {
        let fresh = MonsterState::new();
        MonsterState {
            shoot_timer: number(m, "shoot_timer").unwrap_or(fresh.shoot_timer),
            anim_timer: number(m, "anim_timer").unwrap_or(0.0),
            aim_at: point(m, "aim_at"),
            aim_vel: point(m, "aim_vel").unwrap_or_default(),
            bite_timer: number(m, "bite_timer").unwrap_or(0.0),
            in_sight: flag(m, "in_sight"),
            vel_y: number(m, "vel_y").unwrap_or(0.0),
            hop: point(m, "hop")
                .zip(point(m, "hop_at"))
                .map(|(way, at)| [way, at]),
            gravity_vel: point(m, "gravity_vel"),
            home: point(m, "home"),
            home_angle: number(m, "home_angle").unwrap_or(0.0),
            heard_noise: number(m, "heard_noise").and_then(rebase),
            chasing: match m.get("chasing").and_then(Value::as_str) {
                Some("player") => Some(Chasing::Player),
                Some("monster") => Some(Chasing::Monster),
                _ => None,
            },
            seen_icon: number(m, "seen_icon"),
            alertness: number(m, "alertness"),
            awareness: whole(m, "awareness"),
            bodies_seen: names(m, "bodies_seen"),
            body_t: number(m, "body_t").unwrap_or(0.0),
            investigation: m
                .get("investigation")
                .and_then(Value::as_object)
                .and_then(Investigation::from_map),
            door_trail: m
                .get("door_trail")
                .and_then(Value::as_array)
                .map(|t| t.iter().filter_map(DoorRecord::from_value).collect())
                .unwrap_or_default(),
            patrol_chain: names(m, "patrol_chain"),
            patrol_chain_built_from: text(m, "patrol_chain_built_from"),
            patrol_chain_idx: whole(m, "patrol_chain_idx").unwrap_or(0).max(0),
            patrol_chain_dir: if number(m, "patrol_chain_dir").is_some_and(|v| v < 0.0) {
                -1
            } else {
                1
            },
            patrol_at_target: flag(m, "patrol_at_target"),
            patrol_waiting: flag(m, "patrol_waiting"),
            patrol_wait_remaining: number(m, "patrol_wait_remaining").unwrap_or(0.0),
            patrol_finished: flag(m, "patrol_finished"),
            patrol_warn_missing: text(m, "patrol_warn_missing"),
            patrol_walking_to: text(m, "patrol_walking_to"),
            detour_node: text(m, "detour_node"),
            patrol_blocked_count: whole(m, "patrol_blocked_count").unwrap_or(0),
            sidestep: m.get("sidestep").and_then(stuck_from_json),
            mind: (m.get("mind").and_then(Value::as_object))
                .map(|m| Box::new(crate::mindful::Mindful::from_map(m))),
            ..fresh
        }
    }
}

impl MonsterAi {
    /// `gravity.saved_velocity(monster)`: a gravity row's velocity.
    pub fn saved_gravity_velocity(&self, monster: Handle) -> Option<[f64; 3]> {
        let row = *self.table.row_of.get(&monster)?;
        (row < self.table.count && self.table.g[row].active).then(|| self.table.g[row].vel)
    }

    /// `monster_states = {...}` from a save, with `gravity.reset()`. What
    /// belonged to the moment before the load goes too (Rust-only: Python
    /// leaves a shove still pushing, and a chase's record of being stuck);
    /// [`Self::restore_moves`] brings back the save's.
    pub fn restore_states(&mut self, world: &mut World, states: Vec<(Handle, MonsterState)>) {
        self.states = states.into_iter().collect();
        self.stir_all();
        self.alerts.rebuild = true;
        self.chase_stuck.clear();
        self.is_stuck.clear();
        self.knockback.clear();
        // (Whose turn it is and what time is owed, from the start: a save
        // loaded twice goes on alike both times.)
        self.pace.restart();
        self.gravity_reset(world);
    }

    /// How many steps its hearing has counted, which the pauses between
    /// shots go by (Rust-only), and that of a save.
    pub fn steps_taken(&self) -> u64 {
        self.alerts.tick
    }
    pub fn restore_steps(&mut self, steps: u64) {
        self.alerts.tick = steps;
    }

    /// What a monster was doing beside its state, for a save: `_chase_stuck`
    /// (its way round what stands between it and whom it chases) and
    /// `_knockback`, each in order (Rust-only: Python forgets both).
    pub fn saved_moves(&self) -> (Vec<(Handle, Value)>, Vec<(Handle, Value)>) {
        let stuck = self.chase_stuck.iter().map(|(h, r)| (*h, stuck_to_json(r)));
        let shoved = self
            .knockback
            .iter()
            .map(|(h, x, z)| (*h, Value::Array(vec![Value::Float(*x), Value::Float(*z)])));
        (stuck.collect(), shoved.collect())
    }

    /// What each monster is off to fetch, for how long it has got no nearer,
    /// when it looks for something again and what it leaves out then, and
    /// which monster it is after of those it sees (Rust-only). `id`: an
    /// object's id, empty for one that is not there.
    pub fn saved_errands(&self, id: impl Fn(Handle) -> String) -> Vec<(Handle, Value)> {
        let foe = |s: &MonsterState| s.mind.as_ref().and_then(|m| m.foe);
        let mut all: Vec<_> = self
            .states
            .iter()
            .filter(|(_, s)| {
                s.errand.is_some()
                    || s.errand_wait > 0.0
                    || s.errand_shunned.is_some()
                    || foe(s).is_some()
            })
            .map(|(h, s)| {
                let mut m = Map::new();
                if let Some(e) = &s.errand {
                    m.insert("pickup", Value::Str(id(e.pickup)));
                    m.insert("best", Value::Float(e.best));
                    m.insert("stuck", Value::Float(e.stuck));
                }
                m.insert("wait", Value::Float(s.errand_wait));
                if let Some(shunned) = s.errand_shunned {
                    m.insert("shunned", Value::Str(id(shunned)));
                }
                if let Some(foe) = foe(s) {
                    m.insert("foe", Value::Str(id(foe)));
                }
                (*h, Value::Object(m))
            })
            .collect();
        all.sort_by_key(|e| e.0);
        all
    }

    /// The errands of [`Self::saved_errands`], after [`Self::restore_states`].
    pub fn restore_errands<'a>(
        &mut self,
        errands: impl Iterator<Item = (Handle, &'a Value)>,
        find: impl Fn(&str) -> Option<Handle>,
    ) {
        for (h, v) in errands {
            let (Some(st), Some(m)) = (self.states.get_mut(&h), v.as_object()) else {
                continue;
            };
            let named = |key| find(m.get(key)?.as_str()?);
            st.errand = named("pickup").and_then(|pickup| {
                Some(Errand {
                    pickup,
                    best: number(m, "best")?,
                    stuck: number(m, "stuck")?,
                })
            });
            st.errand_wait = number(m, "wait").unwrap_or(0.0);
            st.errand_shunned = named("shunned");
            if let Some(mind) = &mut st.mind {
                mind.foe = named("foe");
            }
        }
    }

    /// The moves of [`Self::saved_moves`], after [`Self::restore_states`].
    pub fn restore_moves<'a>(
        &mut self,
        stuck: impl Iterator<Item = (Handle, &'a Value)>,
        shoved: impl Iterator<Item = (Handle, &'a Value)>,
    ) {
        self.chase_stuck = stuck
            .filter_map(|(h, v)| Some((h, stuck_from_json(v)?)))
            .collect();
        self.is_stuck = self.chase_stuck.iter().map(|e| e.0).collect();
        self.knockback = shoved
            .filter_map(|(h, v)| {
                let at = |i: usize| v.as_array()?.get(i)?.as_f64().filter(|v| v.is_finite());
                Some((h, at(0)?, at(1)?))
            })
            .collect();
    }
}

fn stuck_to_json(s: &StuckRec) -> Value {
    Value::Array(vec![
        Value::Int(s.ticks),
        Value::Int(s.sidestep),
        Value::Int(s.side),
        Value::Float(s.dist),
    ])
}

fn stuck_from_json(v: &Value) -> Option<StuckRec> {
    let at = |i: usize| v.as_array()?.get(i)?.as_f64().filter(|v| v.is_finite());
    Some(StuckRec {
        ticks: at(0)? as i64,
        sidestep: at(1)? as i64,
        side: at(2)? as i64,
        dist: at(3)?,
    })
}
