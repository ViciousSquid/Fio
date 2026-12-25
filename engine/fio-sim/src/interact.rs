//! Right-mouse use interaction local to the player: doors, LevelChangers, the HUD
//! line and its one-time hints.
//!
//! Python reference: `engine/logic_interaction.py` (`LogicInteraction.handle`,
//! `hint`, `_advance_hints`, `reset_hints`, `facing_levelchanger_row`) and
//! `engine/logic_world.py::refresh_levelchanger_table`.
//!
//! The door reach test reads each door's authored `pos` / `size` from the
//! mover table's rows (copied at Play start, refreshed by the journal), in
//! door order, first match winning, exactly as the Python loop does; the
//! brush record is read only for the one door found.

use fio_geometry::py::py_float;
use fio_json::Value;
use fio_logic::EntityRef;
use fio_math::det;
use fio_world::{Handle, World};

use crate::index::EntityIndex;
use crate::io_host::{level_change, Cx, LevelChange};
use crate::movers::{self, MoverCtx, CLOSED};

/// `reach_distance`.
pub const REACH_DISTANCE: f64 = 80.0;

/// The one-time how-to prompts (`LogicInteraction.HINTS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hint {
    Drop = 1,
    Door = 2,
    Trigger = 4,
    /// Shown until something has been picked up.
    PickUp = 8,
}

/// `level_complete_ui`.
#[derive(Clone, Debug, PartialEq)]
pub struct LevelCompleteUi {
    pub change: LevelChange,
    pub title: &'static str,
    pub button_text: &'static str,
}

/// A player's HUD line and hints (`LogicInteraction`'s state).
#[derive(Debug, Default)]
pub struct Interaction {
    /// `current_hud_message`.
    pub hud_message: String,
    /// `current_hud_key_name`.
    pub hud_key_name: Option<String>,
    /// The hints that have had their showing, those shown last tick and this.
    pub(crate) hints_done: u8,
    pub(crate) hints_before: u8,
    pub(crate) hints_now: u8,
}

/// The LevelChanger table (`levelchanger_centres` / `_radii` /
/// `_eligible`), float32 as NumPy packs it.
#[derive(Debug, Default)]
pub struct LevelChangers {
    /// The rows a player may be near, by cell.
    lc_near: crate::reach::Reach,
    lc_things: Vec<Handle>,
    lc_centres: Vec<[f32; 3]>,
    lc_radii: Vec<f32>,
    lc_eligible: Vec<bool>,
}

impl Interaction {
    /// `reset_hints()`.
    pub fn reset_hints(&mut self) {
        self.hints_done = 0;
        self.hints_before = 0;
        self.hints_now = 0;
    }

    /// `hint(kind, text, key_name)`: shown unless the hint has had its one
    /// showing this session.
    pub fn hint(&mut self, kind: Hint, text: &str, key_name: Option<&str>) -> bool {
        if self.hints_done & kind as u8 != 0 {
            return false;
        }
        self.hints_now |= kind as u8;
        self.set_message(text);
        if let Some(k) = key_name {
            self.hud_key_name = Some(k.to_string());
        }
        true
    }

    /// "[RMB] Pick up", where no other line stands.
    pub(crate) fn hint_pick_up(&mut self) {
        if self.hud_message.is_empty() {
            self.set_message("[RMB] Pick up");
        }
    }

    pub(crate) fn may_hint_pick_up(&self) -> bool {
        self.hints_done & Hint::PickUp as u8 == 0 && self.hud_message.is_empty()
    }

    /// `current_hud_message = text` (the buffer is reused).
    pub fn set_message(&mut self, text: &str) {
        self.hud_message.clear();
        self.hud_message.push_str(text);
    }

    fn advance_hints(&mut self) {
        self.hints_done |= self.hints_before & !self.hints_now;
        self.hints_before = self.hints_now;
        self.hints_now = 0;
    }
}

impl LevelChangers {
    /// `refresh_levelchanger_table()`.
    pub fn refresh_levelchangers(&mut self, world: &World, index: &EntityIndex) {
        self.lc_near = Default::default();
        self.lc_things.clear();
        self.lc_centres.clear();
        self.lc_radii.clear();
        self.lc_eligible.clear();
        for &e in &index.levelchangers {
            let Some(h) = index.thing_handle(e) else {
                continue;
            };
            let Some(r) = world.things.row(h) else {
                continue;
            };
            let p = &world.things.props[r];
            let c = world.things.pos[r].to_array();
            self.lc_things.push(h);
            self.lc_centres
                .push([c[0] as f32, c[1] as f32, c[2] as f32]);
            self.lc_radii
                .push(p.get("radius").and_then(py_float).unwrap_or(128.0) as f32);
            let disabled = world.things.disabled(r);
            let usable = p.get("usable").map(Value::truthy).unwrap_or(true);
            self.lc_eligible.push(!disabled && usable);
            self.file(self.lc_centres.len() - 1);
        }
    }

    fn file(&mut self, row: usize) {
        let c = self.lc_centres[row];
        let half = f64::from(self.lc_radii[row]).abs();
        self.lc_near
            .file(row as u32, [c[0].into(), c[2].into()], [half; 2]);
    }

    /// `facing_levelchanger_row(centres, radii, eligible, pos, angle)`.
    pub fn facing_levelchanger_row(&mut self, pos: [f64; 3], angle: f64) -> Option<usize> {
        if self.lc_centres.is_empty() {
            return None;
        }
        let (fx, fz) = (det::sin(angle), det::cos(angle));
        for &row in self.lc_near.at(pos[0], pos[2]) {
            let row = row as usize;
            if !self.lc_eligible[row] {
                continue;
            }
            let c = self.lc_centres[row];
            let (ox, oy, oz) = (
                c[0] as f64 - pos[0],
                c[1] as f64 - pos[1],
                c[2] as f64 - pos[2],
            );
            let distance_sq = ox * ox + oy * oy + oz * oz;
            let r = self.lc_radii[row] as f64;
            if distance_sq >= r * r {
                continue;
            }
            let forward_dot = ox * fx + oz * fz;
            if forward_dot > 0.0 && forward_dot * forward_dot > 0.25 * distance_sq {
                return Some(row);
            }
        }
        None
    }
}

/// `LogicInteraction.handle(use_key_pressed)`.
pub fn handle(cx: &mut Cx<'_, '_>, use_key_pressed: bool) {
    {
        let it = &mut cx.host.players.hud;
        it.hud_message.clear();
        it.hud_key_name = None;
        it.advance_hints();
    }
    let p = cx.host.players.body.pos;
    let (px, py, pz) = (p.x as f64, p.y as f64, p.z as f64);

    // The first door in reach, in door order.
    let mut found: Option<(usize, Handle)> = None;
    for (row, d) in cx.host.state.movers.doors_near(px, pz) {
        fio_prof::tally::rows(1);
        let (pos, size) = (d.reach_pos, d.reach_size);
        let dx = (pos[0] - px).abs();
        let dy = (pos[1] - py).abs();
        let dz = (pos[2] - pz).abs();
        if dx < size[0] / 2.0 + REACH_DISTANCE
            && dz < size[2] / 2.0 + REACH_DISTANCE
            && dy < size[1] / 2.0 + 64.0
        {
            found = Some((row, d.handle));
            break;
        }
    }

    let mut door_consumed_use = false;
    if let Some((row, brush)) = found {
        let d = &cx.host.state.movers.doors[row];
        let closed = !d.has_state || d.code == CLOSED;
        if closed {
            // (The row is the brush as of the last walk: what has written it
            // since counts already.)
            let read;
            let d = match cx.host.brushes_told() {
                true => d,
                false => {
                    let rec = cx.host.world.brushes.record(brush);
                    read = rec.map_or_else(|| d.clone(), |r| d.as_used(r));
                    &read
                }
            };
            let (auto_open, is_locked, needs_key) = (d.auto_open, d.locked, d.needs_key);
            let key_name = if needs_key {
                d.key_name.to_string()
            } else {
                String::new()
            };
            if auto_open {
                if !is_locked && !needs_key {
                    movers::trigger_door_open(cx, brush, None);
                }
            } else if is_locked {
                // A locked door says nothing to a player beside it; one
                // that also takes a key says it is locked.
                if needs_key {
                    cx.host.players.hud.set_message("Locked");
                }
                if use_key_pressed {
                    cx.fire_brush(brush, "OnLockedUse", None);
                }
                door_consumed_use = use_key_pressed;
            } else if needs_key {
                let key = (!key_name.is_empty()).then_some(key_name.as_str());
                if cx.host.players.keys.contains(&key_name) {
                    cx.host.players.hud.hint(Hint::Door, "[RMB] Use", key);
                    if use_key_pressed {
                        movers::trigger_door_open(cx, brush, None);
                        door_consumed_use = true;
                    }
                } else {
                    let it = &mut cx.host.players.hud;
                    it.set_message("Need");
                    it.hud_key_name = key.map(str::to_string);
                }
            } else {
                cx.host.players.hud.hint(Hint::Door, "[RMB] Open", None);
                if use_key_pressed {
                    movers::trigger_door_open(cx, brush, None);
                    door_consumed_use = true;
                }
            }
        }
    }

    if door_consumed_use || cx.host.index.levelchangers.is_empty() {
        return;
    }
    if cx.host.state.changers.lc_centres.len() != cx.host.index.levelchangers.len() {
        let (world, index) = (&*cx.host.world, &*cx.host.index);
        cx.host.state.changers.refresh_levelchangers(world, index);
    }
    let angle = cx.host.players.body.angle;
    let Some(row) = cx
        .host
        .state
        .changers
        .facing_levelchanger_row([px, py, pz], angle)
    else {
        return;
    };
    let thing = cx.host.state.changers.lc_things[row];
    cx.host.players.hud.set_message("[RMB] Complete World");
    if use_key_pressed {
        let change = match cx.host.world.things.row(thing) {
            Some(r) => {
                let mut c = level_change(&cx.host.world.things.props[r], "");
                if c.target_map.is_none() {
                    c.target_map = Some(String::new());
                }
                if c.generate {
                    c.target_map = Some(String::new());
                    c.destination_spawn.clear();
                }
                c
            }
            None => return,
        };
        cx.host.state.level_complete_ui = Some(LevelCompleteUi {
            change,
            title: "Complete",
            button_text: "Continue",
        });
        cx.fire_thing(thing, "OnUse", None);
    }
}

/// The entity ref of a LevelChanger row (for callers that hold only the
/// table).
pub fn levelchanger_entity(index: &EntityIndex, row: usize) -> Option<EntityRef> {
    index.levelchangers.get(row).copied()
}

#[cfg(test)]
mod tests {
    //! The hint bookkeeping of `LogicInteraction` and the LevelChanger facing
    //! test (`tests/logic/test_levelchanger_interaction.py`).
    use super::*;

    #[test]
    fn a_hint_shows_while_it_is_asked_for_and_never_again_after_it_lapses() {
        let mut it = Interaction::default();
        it.reset_hints();
        for _ in 0..3 {
            it.hud_message.clear();
            it.advance_hints();
            assert!(it.hint(Hint::Door, "[RMB] Use", Some("red")));
            assert_eq!(it.hud_message, "[RMB] Use");
            assert_eq!(it.hud_key_name.as_deref(), Some("red"));
        }
        // A tick without it: its one showing is over.
        it.advance_hints();
        it.advance_hints();
        assert!(!it.hint(Hint::Door, "[RMB] Use", None));
        // Another kind is counted on its own; a new session starts over.
        assert!(it.hint(Hint::Trigger, "[RMB] Use", None));
        it.reset_hints();
        assert!(it.hint(Hint::Door, "[RMB] Use", None));
    }

    fn one(radius: f32, eligible: bool) -> LevelChangers {
        let mut it = LevelChangers::default();
        it.lc_centres.push([0.0, 0.0, 0.0]);
        it.lc_radii.push(radius);
        it.lc_eligible.push(eligible);
        it.file(0);
        it
    }

    #[test]
    fn the_levelchanger_radius_boundary_is_squared() {
        use std::f64::consts::PI;
        let mut it = one(100.0, true);
        let angle = PI + PI / 4.0;
        // 80, 80: 12800 >= 10000, outside. 60, 60: 7200, inside and faced.
        assert_eq!(it.facing_levelchanger_row([80.0, 0.0, 80.0], angle), None);
        assert_eq!(
            it.facing_levelchanger_row([60.0, 0.0, 60.0], angle),
            Some(0)
        );
        // Looking away from it, or at one that is not usable: nothing.
        assert_eq!(
            it.facing_levelchanger_row([60.0, 0.0, 60.0], PI / 4.0),
            None
        );
        assert_eq!(
            one(100.0, false).facing_levelchanger_row([60.0, 0.0, 60.0], angle),
            None
        );
        assert_eq!(
            LevelChangers::default().facing_levelchanger_row([0.0; 3], 0.0),
            None
        );
    }

    #[test]
    fn the_first_eligible_row_wins() {
        let mut it = one(128.0, false);
        it.lc_centres.push([0.0, 0.0, 0.0]);
        it.lc_radii.push(128.0);
        it.lc_eligible.push(true);
        it.file(1);
        it.lc_centres.push([0.0, 0.0, 0.0]);
        it.lc_radii.push(128.0);
        it.lc_eligible.push(true);
        it.file(2);
        assert_eq!(
            it.facing_levelchanger_row([0.0, 0.0, 96.0], std::f64::consts::PI),
            Some(1)
        );
    }
}
