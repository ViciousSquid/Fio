//! `MonsterAI.monster_states[id(monster)]`: each monster's AI state.
//!
//! The Python keeps a plain dict (savegames store it); a key that is absent
//! there is a `None`/empty field here. Field names follow the dict keys.

use crate::constants::{MONSTER_SIDESTEP_AFTER, MONSTER_SIDESTEP_TICKS};

/// What an investigation is about (`monster_alert` kinds).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Heard,
    Shout,
    Body,
    Hurt,
    Death,
    Shot,
    Lost,
    Seen,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Heard => "heard",
            Kind::Shout => "shout",
            Kind::Body => "body",
            Kind::Hurt => "hurt",
            Kind::Death => "death",
            Kind::Shot => "shot",
            Kind::Lost => "lost",
            Kind::Seen => "seen",
        }
    }
    /// `NOTICED_KINDS`: start with the 'alert' phase.
    pub fn noticed(self) -> bool {
        matches!(
            self,
            Kind::Heard | Kind::Shout | Kind::Body | Kind::Hurt | Kind::Death | Kind::Shot
        )
    }
    /// `AWAKE_KINDS`: a sleeping monster never notices these.
    pub fn awake_only(self) -> bool {
        matches!(self, Kind::Shout | Kind::Body | Kind::Death | Kind::Shot)
    }
    /// `BODY_KINDS`.
    pub fn about_body(self) -> bool {
        matches!(self, Kind::Body | Kind::Death)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Alert,
    Investigate,
    Look,
    Hunt,
    Return,
}

impl Phase {
    pub fn name(self) -> &'static str {
        match self {
            Phase::Alert => "alert",
            Phase::Investigate => "investigate",
            Phase::Look => "look",
            Phase::Hunt => "hunt",
            Phase::Return => "return",
        }
    }
}

/// `state['investigation']`.
#[derive(Clone, Debug, PartialEq)]
pub struct Investigation {
    pub kind: Kind,
    pub phase: Phase,
    pub target: [f64; 3],
    pub left: f64,
    pub tick: Option<u64>,
    pub elapsed: f64,
    pub stuck: f64,
    pub best: Option<f64>,
    pub look: f64,
    pub look_from: f64,
    pub patrol: bool,
    /// The stretch a return walks (`'home'` or a door leg), if named yet.
    pub leg: Option<String>,
    /// Where a hunt last saw the player.
    pub seen_at: Option<[f64; 3]>,
}

impl Investigation {
    pub fn bare(kind: Kind, phase: Phase, patrol: bool) -> Self {
        Investigation {
            kind,
            phase,
            target: [0.0; 3],
            left: 0.0,
            tick: None,
            elapsed: 0.0,
            stuck: 0.0,
            best: None,
            look: 0.0,
            look_from: 0.0,
            patrol,
            leg: None,
            seen_at: None,
        }
    }
}

/// One record of `state['door_trail']`.
#[derive(Clone, Debug, PartialEq)]
pub struct DoorRecord {
    pub door: String,
    pub side: i32,
    pub back: [f64; 3],
    pub past: [f64; 3],
    pub through: bool,
}

/// `state['_door_wait']`.
#[derive(Clone, Debug, PartialEq)]
pub struct DoorWait {
    pub door: String,
    pub waited: f64,
    pub refused: bool,
}

/// A spell of being stuck (`_stuck_step`'s record): ticks without
/// progress, sidestep ticks left, side, distance when the spell began.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StuckRec {
    pub ticks: i64,
    pub sidestep: i64,
    pub side: i64,
    pub dist: f64,
}

impl StuckRec {
    /// Held where it is for `turns` steps' time: long enough, and it goes
    /// round.
    pub fn blocked(&mut self, turns: i64) {
        self.ticks += turns;
        if self.ticks >= MONSTER_SIDESTEP_AFTER {
            self.ticks = 0;
            self.sidestep = MONSTER_SIDESTEP_TICKS;
        }
    }
}

/// `state['chasing']`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chasing {
    Player,
    Monster,
}

/// `_detour_miss`: (node, cell, blocked count).
pub type DetourMiss = (String, (i64, i64, i64), i64);

/// A monster's AI state.
#[derive(Clone, Debug, PartialEq)]
pub struct MonsterState {
    pub shoot_timer: f64,
    /// Until one that uses weapons and flies may bite again: it does that
    /// besides its shots, as a player who flies does.
    pub bite_timer: f64,
    pub anim_timer: f64,
    /// Of one that aims ahead: where its target was a step ago, and how fast
    /// it goes.
    pub aim_at: Option<[f64; 3]>,
    pub aim_vel: [f64; 3],
    pub in_sight: bool,
    pub vel_y: f64,
    /// Of one that jumps ([`crate::jump`]): which way, and where it was a
    /// step ago.
    pub hop: Option<[[f64; 3]; 2]>,
    /// `gravity_vel`: a saved game's velocity in a gravity volume, taken
    /// up as the monster comes under the volume's gravity again.
    pub gravity_vel: Option<[f64; 3]>,
    pub home: Option<[f64; 3]>,
    pub home_angle: f64,
    // -- alerts --
    pub heard_noise: Option<f64>,
    pub chasing: Option<Chasing>,
    pub seen_icon: Option<f64>,
    pub alertness: Option<f64>,
    pub awareness: Option<i64>,
    pub bodies_seen: Vec<String>,
    pub body_t: f64,
    pub investigation: Option<Investigation>,
    // -- doors --
    pub door_trail: Vec<DoorRecord>,
    pub door_wait: Option<DoorWait>,
    // -- patrol --
    pub patrol_chain: Vec<String>,
    pub patrol_chain_built_from: String,
    pub patrol_chain_idx: i64,
    pub patrol_chain_dir: i64,
    pub patrol_at_target: bool,
    pub patrol_waiting: bool,
    pub patrol_wait_remaining: f64,
    pub patrol_finished: bool,
    pub patrol_warn_missing: String,
    pub patrol_walking_to: String,
    pub detour_node: String,
    pub patrol_blocked_count: i64,
    pub detour_miss: Option<DetourMiss>,
    /// The patrol's own spell of being stuck (`state['sidestep']`).
    pub sidestep: Option<StuckRec>,
    // -- through a portal pair (`portal_aware`; never saved, as Python) --
    /// `_portal_goal`: the pair it walks through for its PathNode.
    pub portal_goal: Option<crate::portals::PortalGoal>,
    /// `_portal_checked`: what the last route search answered for.
    pub portal_checked: Option<crate::portals::PortalKey>,
    /// `_portal_stuck`: what a stuck monster last searched for.
    pub portal_stuck: Option<crate::portals::PortalKey>,
    // -- fetching a pickup (`crate::supplies`) --
    pub errand: Option<crate::supplies::Errand>,
    /// Seconds before it looks round for one again.
    pub errand_wait: f64,
    /// The one it gave up, left out of the next look.
    pub errand_shunned: Option<fio_world::Handle>,
    /// Of one that thinks ([`crate::mindful`]), once it has.
    pub mind: Option<Box<crate::mindful::Mindful>>,
}

impl MonsterState {
    /// What `_state_for` makes (before `_record_home`).
    pub fn new() -> Self {
        MonsterState {
            shoot_timer: crate::constants::MONSTER_SHOOT_INTERVAL,
            bite_timer: 0.0,
            anim_timer: 0.0,
            aim_at: None,
            aim_vel: [0.0; 3],
            in_sight: false,
            vel_y: 0.0,
            hop: None,
            gravity_vel: None,
            home: None,
            home_angle: 0.0,
            heard_noise: None,
            chasing: None,
            seen_icon: None,
            alertness: None,
            awareness: None,
            bodies_seen: Vec::new(),
            body_t: 0.0,
            investigation: None,
            door_trail: Vec::new(),
            door_wait: None,
            patrol_chain: Vec::new(),
            patrol_chain_built_from: String::new(),
            patrol_chain_idx: 0,
            patrol_chain_dir: 1,
            patrol_at_target: false,
            patrol_waiting: false,
            patrol_wait_remaining: 0.0,
            patrol_finished: false,
            patrol_warn_missing: String::new(),
            patrol_walking_to: String::new(),
            detour_node: String::new(),
            patrol_blocked_count: 0,
            detour_miss: None,
            sidestep: None,
            portal_goal: None,
            portal_checked: None,
            portal_stuck: None,
            errand: None,
            errand_wait: 0.0,
            errand_shunned: None,
            mind: None,
        }
    }

    /// `_certain(st)`: its target in sight, or hunting a glance.
    pub fn certain(&self) -> bool {
        self.in_sight
            || self
                .investigation
                .as_ref()
                .is_some_and(|i| i.phase == Phase::Hunt)
    }

    /// `seen_icon` truthy.
    pub fn seen_icon_on(&self) -> bool {
        self.seen_icon.is_some_and(|v| v != 0.0)
    }

    /// `alertness` truthy.
    pub fn alert_on(&self) -> bool {
        self.alertness.is_some_and(|v| v != 0.0)
    }
}

impl Default for MonsterState {
    fn default() -> Self {
        Self::new()
    }
}
