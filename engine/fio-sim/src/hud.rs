//! What the HUD reads from a Play session: the player's counts, the weapon
//! in hand and the one drawn, collected keys, the screens that take over
//! the view (death, level complete), the shown logic_timer and the hits to
//! point at.
//!
//! Python reference: `engine/logic_render.py::prepare_render_state` (the
//! fields `qt_game_view._draw_frame` caches as `_cached_*`: `player_health`,
//! `player_max_health`, `player_ammo`, `player_armor`, `active_weapon`,
//! `hud_weapon` / `weapon_offset` (`shown_weapon()`),
//! `weapon_switch_serial`, `muzzle_flash_active`, `collected_keys`,
//! `player_dead`, `level_complete_ui`, `cinematic_camera_active`,
//! `screen_timer`, `damage_marks`, `sky_cycle`).
//!
//! The app reads it at each hand-off with [`Hud::read`], which writes only
//! the fields that changed and says whether any did: an unchanged session
//! costs comparisons and no allocation. Two of Python's one-shot fields
//! are counters here instead, so a frame can never miss them however many
//! ticks ran between two hand-offs: the muzzle flash is the shot count
//! (`Arms::shots`) and a damage mark carries its hit number.

use fio_world::World;

use crate::interact::LevelCompleteUi;
use crate::pickups::PLAYER_MAX_HEALTH;
use crate::session::PlaySession;

/// The screen a dead player is shown, as the primary Player Start sets it
/// (Rust only): `death_title` and `death_line`, empty for Fio's own words.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DeathScreen {
    pub title: String,
    pub line: String,
}

/// The Player Start's properties for it. [`DEATH_SCREEN`] off: there is
/// none, and a GUI on the screen may take a dead player's pointer.
pub const DEATH_SCREEN: &str = "death_screen";
pub const DEATH_TITLE: &str = "death_title";
pub const DEATH_LINE: &str = "death_line";
/// As much of either as is shown.
const DEATH_WORDS: usize = 200;

/// A property that is on unless it is turned off, in the editor or by the
/// console's `set`, which may write it as a word.
pub(crate) fn switched_on(p: &fio_json::Map, key: &str) -> bool {
    match p.get(key) {
        None | Some(fio_json::Value::Null) => true,
        Some(fio_json::Value::Str(s)) => !matches!(s.trim().to_lowercase().as_str(), "false" | "0" | "no" | "off"),
        Some(v) => v.truthy(),
    }
}

impl DeathScreen {
    /// As `start` sets it; `None` when it is off.
    pub fn of(start: &fio_json::Map) -> Option<DeathScreen> {
        let words = |key: &str| {
            let text = start.get(key).and_then(fio_json::Value::as_str).unwrap_or("");
            text.trim().chars().map(|c| if c.is_control() { ' ' } else { c }).take(DEATH_WORDS).collect()
        };
        switched_on(start, DEATH_SCREEN).then(|| DeathScreen { title: words(DEATH_TITLE), line: words(DEATH_LINE) })
    }
}

/// The HUD's view of a Play session (see the module).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hud {
    pub health: f64,
    pub max_health: f64,
    pub armor: f64,
    /// What is left for the weapon in hand: `max(0, int(player_ammo))`, or
    /// the rockets.
    pub ammo: i64,
    pub dead: bool,
    /// The screen that says so, while [`Self::dead`] and the map has one.
    pub death: Option<DeathScreen>,
    /// `active_weapon`: a slot of `items::ITEM_IDS`.
    pub active: Option<usize>,
    /// `shown_weapon()`: the slot drawn and how far down (0 up, 1 gone).
    pub shown: Option<usize>,
    pub offset: f64,
    /// `weapon_switch_serial`: a slot key took a weapon in hand.
    pub switch_serial: u64,
    /// Shots fired (`muzzle_flash_active` as a count).
    pub shots: u64,
    /// `sorted(collected_keys)`.
    pub keys: Vec<String>,
    /// `cinematic_camera_active`.
    pub cinematic: bool,
    /// `level_complete_ui`.
    pub level_complete: Option<LevelCompleteUi>,
    /// `screen_timer`: elapsed, last fire, its line (`{time_of_day}` put in).
    pub timer: Option<(f64, f64, String)>,
    /// `damage_marks` (where, hit number), oldest first.
    pub marks: Vec<([f64; 3], u64)>,
    /// Bumped by [`Hud::read`] when anything changed.
    pub version: u64,
}

impl Hud {
    /// Bring the fields up to date from `s`; true when any changed.
    pub fn read(&mut self, world: &World, s: &PlaySession) -> bool {
        self.read_of(world, s, 0)
    }

    /// [`Self::read`] for the player at `place`.
    pub fn read_of(&mut self, world: &World, s: &PlaySession, place: usize) -> bool {
        let player = &s.players[place];
        let (combat, arms) = (&player.vitals, &player.arms);
        let (shown, offset) = arms.shown_weapon();
        let mut changed = false;
        macro_rules! set {
            ($field:ident, $value:expr) => {{
                let v = $value;
                if self.$field != v {
                    self.$field = v;
                    changed = true;
                }
            }};
        }
        set!(health, combat.health);
        set!(max_health, PLAYER_MAX_HEALTH);
        set!(armor, combat.armor);
        set!(ammo, arms.shots_left());
        set!(dead, combat.dead);
        set!(death, if combat.dead { s.death_screen(world) } else { None });
        set!(active, arms.active);
        set!(shown, shown);
        set!(offset, offset);
        set!(switch_serial, arms.weapon_switch_serial);
        set!(shots, s.shots_seen(place));
        set!(cinematic, s.cutscene.takes_view());
        let keys = &player.keys;
        if !self.keys.iter().eq(keys.iter()) {
            self.keys.clear();
            self.keys.extend(keys.iter().cloned());
            changed = true;
        }
        let lc = &s.gameplay.state.level_complete_ui;
        if self.level_complete != *lc {
            self.level_complete = lc.clone();
            changed = true;
        }
        let marks = &combat.damage_marks;
        if !self.marks.iter().eq(marks.iter()) {
            self.marks.clear();
            self.marks.extend(marks.iter().copied());
            changed = true;
        }
        match s.gameplay.screen_timer(world, s.entity_index()) {
            Some((elapsed, last, text)) => {
                let same = self.timer.as_ref().is_some_and(|t| t.0 == elapsed && t.1 == last && t.2 == text);
                if !same {
                    let stage = s.sky_cycle.frame().map(|f| f.label.as_str());
                    let line = screen_timer_text(&text, stage);
                    self.timer = Some((elapsed, last, line));
                    changed = true;
                }
            }
            None => {
                if self.timer.is_some() {
                    self.timer = None;
                    changed = true;
                }
            }
        }
        if changed {
            self.version += 1;
        }
        changed
    }
}

/// `ViewHud.cycle_stage(frame)`: the stage the sky cycle is in (while
/// passing to the next, the one it is leaving).
pub fn cycle_stage(label: &str) -> &str {
    label.split_once(" -> ").map_or(label, |(a, _)| a).trim()
}

/// `ViewHud.screen_timer_text(text, frame)`: one line, with
/// `{time_of_day}` the sky cycle's current stage (empty without one).
pub fn screen_timer_text(text: &str, stage_label: Option<&str>) -> String {
    let line = text.lines().next().unwrap_or("");
    let line = if line.contains("{time_of_day}") {
        line.replace("{time_of_day}", stage_label.map_or("", cycle_stage))
    } else {
        line.to_string()
    };
    line.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_timer_line_names_the_sky_stage() {
        assert_eq!(screen_timer_text("Day {time_of_day}\nsecond", Some("Dusk -> Night")), "Day Dusk");
        assert_eq!(screen_timer_text("  {time_of_day} ", None), "");
        assert_eq!(screen_timer_text("", Some("Noon")), "");
        assert_eq!(cycle_stage(" Noon "), "Noon");
    }
}
