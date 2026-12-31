//! The console's commands (`editor/console_commands.py`,
//! `ConsoleCommandHandler`): what a line typed into the Debug Console, or
//! queued by map logic (a `logic_command`), does. Messages are Python's.
//!
//! Edits while editing go through the editor's commands (undoable, as
//! Python's `save_state` makes them); in Play they write the running World,
//! which Play's end restores. A command Python has and this console does
//! not says so and why (`console::UNAVAILABLE`), rather than "Unknown command".

use crate::loading::Source;
use crate::savegame_ui::{Origin, QUICKSAVE_NAME};
use crate::App;
use fio_app::console::{self, find_object, help_text, parse, user_only, ACCEPTED};
use fio_editor::Command;
use fio_json::Value;
use fio_logic::pystr::py_str;
use fio_world::ObjectRef;
use std::time::Duration;

/// How long one frame runs what a map asked for before it shows itself.
const MAP_COMMANDS_LAST: Duration = Duration::from_millis(100);

/// Commands that read and write no object's record but through the session
/// (which brings in what it is told to act on): with the far objects on the
/// disk (`fio_sim::streaming::paging`) they need not come back for these,
/// which a map's own logic may run often.
/// What a map asks for that the host's machine does for all who play.
fn the_hosts(cmd: &str) -> bool {
    matches!(
        cmd,
        "map"
            | "save"
            | "savegame"
            | "quicksave"
            | "qs"
            | "load"
            | "loadgame"
            | "quickload"
            | "ql"
            | "quitgame"
            | "pause"
    )
}

/// What changes nothing of the world, only what is seen or told of it here:
/// the user may have it while others play in the same.
fn only_seen(cmd: &str) -> bool {
    matches!(
        cmd,
        "help"
            | "clear"
            | "condump"
            | "screenshot"
            | "ss"
            | "stop"
            | "quit"
            | "quitgame"
            | "list"
            | "ents"
            | "ls"
            | "entities"
            | "ent"
            | "info"
            | "get"
            | "getprop"
            | "connections"
            | "list_connections"
            | "outputs"
            | "inputs"
            | "portal_list"
            | "showcollision"
            | "collisionvis"
            | "collision"
            | "collisions"
            | "nav_show"
            | "phys_info"
            | "saves"
            | "listsaves"
            | "missing"
            | "achievements"
            | "pos"
            | "sg"
            | "hitboxes"
            | "monsterdebug"
            | "botbrains"
            | "botdebug"
            | "debugsounds"
            | "bind"
            | "tip"
            | "fps"
            | "message"
            | "message2"
            | "message3"
            | "sound"
            | "music"
            | "dice"
            | "diceroll"
            | "random"
    ) || matches!(cmd, c if (c.starts_with("r_") && !c.ends_with("skycycle")) || c.starts_with("hud"))
        || cmd.starts_with("fog")
        || cmd.starts_with("cullfog")
        || matches!(
            cmd,
            "viewdistance"
                | "culldistance"
                | "farplane"
                | "distancefog"
                | "ambient"
                | "brightness"
                | "contrast"
                | "exposure"
                | "shadows"
                | "wireframe"
                | "image_lodbias"
                | "antialiasing"
                | "aa"
                | "vsync"
                | "waterquality"
                | "reflections"
                | "playershadows"
                | "radiosity"
                | "decalfade"
        )
}

fn leaves_objects_alone(cmd: &str) -> bool {
    cmd.starts_with("phys_")
        || (cmd.starts_with("r_")
            && !matches!(cmd, "r_list" | "r_info" | "r_shadows" | "r_wireframe"))
        || matches!(
            cmd,
            "help"
                | "clear"
                | "condump"
                | "screenshot"
                | "ss"
                | "play"
                | "stop"
                | "quit"
                | "quitgame"
                | "map"
                | "fire"
                | "ent_fire"
                | "send"
                | "toggle"
                | "trigger"
                | "save"
                | "savegame"
                | "quicksave"
                | "qs"
                | "load"
                | "loadgame"
                | "quickload"
                | "ql"
                | "saves"
                | "listsaves"
                | "viewdistance"
                | "culldistance"
                | "cullfogdist"
                | "cullfogdistance"
                | "farplane"
                | "distancefog"
                | "fogdistance"
                | "fogdist"
                | "fogstart"
                | "fogend"
                | "fogdensity"
                | "fogcolor"
                | "fogcolour"
                | "fogvolumetric"
                | "ambient"
                | "brightness"
                | "contrast"
                | "exposure"
                | "noclip"
                | "cam"
                | "camera"
                | "phys"
                | "god"
                | "buddha"
                | "notarget"
                | "setpos"
                | "teleport"
                | "image_lodbias"
                | "tip"
                | "pick"
                | "hudstyle"
                | "hudtext"
                | "hudopacity"
                | "hudfade"
                | "fps"
                | "message"
                | "message2"
                | "message3"
                | "bind"
                | "pos"
                | "vsync"
                | "waterquality"
                | "reflections"
                | "antialiasing"
                | "aa"
                | "playershadows"
                | "radiosity"
                | "decalfade"
                | "debugsounds"
        )
}

impl App {
    /// Log to the Debug Console (`debug_log`).
    pub(crate) fn log(&mut self, category: &str, message: impl Into<String>) {
        if self.each.as_mut().is_some_and(|each| !each.tells(category)) {
            return;
        }
        self.ui.console.log(category, message);
    }

    /// A line typed into a console: echoed, kept in the history, run.
    pub(crate) fn console_submit(&mut self, line: &str) {
        let line = line.trim().to_string();
        if line.is_empty() {
            return;
        }
        self.ui.console.add_history(&line);
        self.ui.console.echo(&line);
        self.console_command(&line, false);
    }

    /// `handle_command(line, from_map)`.
    pub(crate) fn console_command(&mut self, line: &str, from_map: bool) {
        let mark = self.ui.console.mark();
        if from_map {
            self.hold_view(line, |a| a.run_console_command(line, true));
        } else {
            self.run_console_command(line, false);
        }
        // Its answer is there: what it did is not told again.
        if self.ui.console.mark() > mark {
            self.ui.last_status.clone_from(&self.ui.status);
        }
    }

    fn run_console_command(&mut self, line: &str, from_map: bool) {
        let Some((cmd, args)) = parse(line) else {
            return;
        };
        // A load is under way: what comes after it acts on the session it
        // brings back.
        if self.saves.loading() {
            self.saves.hold(line, from_map);
            return;
        }
        if from_map && (self.follows_play() && the_hosts(&cmd) || self.shares_play() && cmd == "splitscreen") {
            return;
        }
        if !from_map && self.shares_play() && ACCEPTED.contains(&cmd.as_str()) && !only_seen(&cmd) && (cmd != "map" || self.follows_play()) {
            return self.log("Warning", format!("'{cmd}' is not possible while others play with you."));
        }
        if from_map && ACCEPTED.contains(&cmd.as_str()) && user_only(&cmd) {
            self.log("Error", format!("'{cmd}' cannot be run by map logic."));
            return;
        }
        // While `pick` has something selected, its words act on that (and
        // `kill` is not `delete`).
        if !from_map && args.is_empty() && self.queue_pick(&cmd) {
            return;
        }
        if !ACCEPTED.contains(&cmd.as_str()) {
            match console::unavailable(&cmd) {
                Some(why) => self.log(
                    "Warning",
                    format!("'{cmd}' is not in this version of Fio: {why}."),
                ),
                None => self.log(
                    "Error",
                    format!("Unknown command: {cmd}. Type 'help' for list."),
                ),
            }
            return;
        }
        // The World is read or changed below: bring it home, queued edits
        // applied; and all of it, for a command that may name anything.
        let moves_the_player = args.split_whitespace().count() == 3;
        if leaves_objects_alone(&cmd)
            && (moves_the_player || !matches!(cmd.as_str(), "setpos" | "teleport"))
        {
            self.sim_home();
        } else {
            self.whole_world();
        }
        let a = args.as_str();
        match cmd.as_str() {
            "help" => self.log("Info", help_text(ACCEPTED)),
            "clear" => self.ui.console.clear(),
            "condump" => self.cmd_condump(a),
            "play" => {
                if self.playing() {
                    self.log("Info", "Already playing ('stop' returns to the editor)");
                } else if self.net_lets(crate::net_same::Go::Alone).is_some() {
                    self.toggle_play();
                }
            }
            "stop" => {
                if !self.playing() {
                    self.log("Info", "Not playing ('play' starts a Play)");
                } else {
                    self.toggle_play();
                }
            }
            "quit" => self.ui.quit = true,
            "quitgame" => self.cmd_quit_game(from_map),
            "map" => self.cmd_map(a),
            "list" | "ents" | "ls" | "entities" => self.cmd_list(),
            "ent" | "info" => self.cmd_info(a),
            "get" | "getprop" => self.cmd_get(a),
            "set" | "setprop" => self.cmd_set(a, from_map),
            "fire" | "ent_fire" => self.cmd_fire(a),
            "send" => self.cmd_send(a),
            "toggle" => {
                if a.is_empty() {
                    self.log("Error", "Usage: toggle <entity>");
                } else {
                    self.cmd_send(&format!("{a} Toggle"));
                }
            }
            "trigger" => self.cmd_trigger(a),
            "hide" => self.cmd_hidden(a, true),
            "show" => self.cmd_hidden(a, false),
            "connections" | "list_connections" => self.cmd_all_connections(),
            "outputs" => self.cmd_io_names(a, true),
            "inputs" => self.cmd_io_names(a, false),
            "connect" => self.cmd_connect(a),
            "disconnect" => self.cmd_disconnect(a),
            "spawn" => self.cmd_spawn(a),
            "delete" | "kill" => self.cmd_delete(a),
            "tint" => self.cmd_tint(a),
            "portal_list" => self.cmd_portal_list(),
            "portal_create" => self.cmd_portal_create(a),
            "portal_link" => self.cmd_portal_link(a),
            "portal_color" => self.cmd_portal_color(a),
            "portal_enable" => self.cmd_portal_active(a, true),
            "portal_disable" => self.cmd_portal_active(a, false),
            "portal_delete" => self.cmd_portal_delete(a),
            "showcollision" | "collisionvis" | "collision" | "collisions" => {
                self.cmd_show_collision(a)
            }
            "cam" | "camera" => self.cmd_cam(a),
            "noclip" => self.cmd_noclip(),
            "nav_record" => self.cmd_nav_record(a),
            "nav_show" => self.cmd_nav_show(a),
            "physics" => self.cmd_physics(a),
            "phys_mode" => self.cmd_phys_mode(a),
            "phys_gravity" | "phys_timescale" | "phys_friction" | "phys_damping" | "phys_sleep"
            | "phys_info" | "phys" | "phys_reset" => self.cmd_phys(&cmd, a),
            "save" | "savegame" => {
                self.cmd_save(a, from_map, Origin::Console);
            }
            "quicksave" | "qs" => {
                self.cmd_save(QUICKSAVE_NAME, from_map, Origin::Console);
            }
            "load" | "loadgame" => {
                self.cmd_load(a, from_map, Origin::Console);
            }
            "quickload" | "ql" => {
                self.cmd_load(QUICKSAVE_NAME, from_map, Origin::Console);
            }
            "saves" | "listsaves" => self.cmd_list_saves(),
            "r_viewdistance" | "r_culldistance" | "r_cullfogdist" | "r_cullfogdistance"
            | "viewdistance" | "culldistance" | "cullfogdist" | "cullfogdistance" | "farplane" => {
                self.cmd_view_distance(a)
            }
            "r_distancefog" | "distancefog" => self.cmd_distance_fog(a),
            "r_fogdistance" | "fogdistance" | "fogdist" => self.cmd_fog_distance(a),
            "r_fogstart" | "fogstart" => self.cmd_fog_start(a),
            "r_fogend" | "fogend" => self.cmd_fog_end(a),
            "r_fogdensity" | "fogdensity" => self.cmd_fog_density(a),
            "r_fogcolor" | "r_fogcolour" | "fogcolor" | "fogcolour" | "r_clearcolor" => {
                self.cmd_fog_color(a)
            }
            "r_ambient" | "ambient" => self.cmd_ambient(a),
            "r_brightness" | "brightness" => self.cmd_picture("brightness", a),
            "r_contrast" | "contrast" => self.cmd_picture("contrast", a),
            "r_exposure" | "exposure" => self.cmd_picture("exposure", a),
            "monster_kill" | "kill_monster" => self.cmd_monster_kill(a),
            // Their old names, and where they brought one back: where it lay.
            "monster_revive" => self.cmd_respawn(&if a.is_empty() {
                String::new()
            } else {
                format!("{a} {a}")
            }),
            "monster_revive_all" => self.cmd_each("monster monster_revive", from_map),
            "god" | "buddha" | "notarget" => self.cmd_cheat(&cmd),
            "setpos" | "teleport" => self.cmd_setpos(a),
            "walkto" => self.cmd_walkto(a),
            "give" => self.cmd_give(a),
            "hurt" => self.cmd_hurt(a),
            "angle" => self.cmd_angle(a),
            "take" => self.cmd_take(a),
            "push" => self.cmd_push(a),
            "respawn" => self.cmd_respawn(a),
            "clone" => self.cmd_clone(a),
            "speed" => self.cmd_speed(a),
            "firing" => self.cmd_firing(a),
            "trail" => self.cmd_trail(a),
            "above" => self.cmd_above(a),
            "glow" => self.cmd_glow(a),
            "overlay" => self.cmd_overlay(a),
            "voice" => self.cmd_voice(a),
            "gib" => self.cmd_gib(a),
            "spectate" => self.cmd_spectate(a),
            "always_run" => self.cmd_always_run(a),
            "deathcam" => self.cmd_deathcam(a),
            "damage_numbers" | "alert_marks" => self.cmd_marks(&cmd, a),
            "sound" => self.cmd_sound(a),
            "music" => self.cmd_music(a),
            "pause" => self.cmd_pause(a),
            "each" => self.cmd_each(a, from_map),
            "r_quality" => self.cmd_quality(a),
            "r_renderer" => self.cmd_renderer(),
            "r_parallax" => self.cmd_parallax(a, from_map),
            "r_lodbias" | "image_lodbias" => self.cmd_lod_bias(&cmd, a, from_map),
            "antialiasing" | "aa" => self.cmd_antialiasing(&cmd, a, from_map),
            "skycycle" | "r_skycycle" => self.cmd_sky_cycle(a),
            "r_list" | "r_info" => self.cmd_render_list(),
            "r_shadows" | "shadows" => self.cmd_render_shadows(),
            "r_wireframe" | "wireframe" => self.cmd_wireframe(a),
            "tip" => self.cmd_tip(a),
            "pick" => self.cmd_pick(),
            "hudstyle" | "hudtext" => self.cmd_hudstyle(a),
            "hudopacity" => self.cmd_hudopacity(a, from_map),
            "hudfade" => self.cmd_hudfade(a, from_map),
            "fps" => self.cmd_fps(from_map),
            "message" => self.cmd_view_message(a, 1),
            "message2" => self.cmd_view_message(a, 2),
            "message3" => self.cmd_view_message(a, 3),
            "bind" => self.cmd_bind(a),
            "use" => self.cmd_use(),
            "missing" => self.cmd_missing(a),
            "achievements" => self.cmd_achievements(a),
            "dice" | "diceroll" => self.cmd_dice(a, from_map),
            "random" => self.cmd_random(a, from_map),
            "seed" => self.cmd_seed(a, from_map),
            "pos" => self.cmd_pos(),
            "r_presentation" => self.cmd_presentation(a),
            "r_vsync" | "vsync" => self.cmd_vsync(),
            "r_waterquality" | "waterquality" => self.cmd_water_quality(a),
            "reflections" => self.cmd_reflections(a),
            // (The user's own setting wins over a map's.)
            "playershadows" => self.cmd_player_shadows(a),
            "radiosity" if from_map && self.scene.radiosity_by_hand() => {}
            "radiosity" => self.cmd_radiosity(a),
            "decalfade" => self.cmd_decalfade(a),
            "sg" => self.cmd_spatial_grid(),
            "hitboxes" => self.cmd_hitboxes(a),
            "monsterdebug" => self.cmd_monster_debug(a),
            "botbrains" => self.toggle_bot_brains(),
            "botdebug" => self.cmd_bot_debug(a),
            "screenshot" | "ss" => self.cmd_screenshot(),
            "splitscreen" => {
                if self.require_play("splitscreen") {
                    self.toggle_split_screen();
                }
            }
            "debugsounds" => self.cmd_debug_sounds(a),
            _ => unreachable!("every accepted command is dispatched"),
        }
    }

    /// The last map load's toasts (physics models given the standard mass),
    /// with the editor's World home.
    pub(crate) fn drain_load_notices(&mut self) {
        for line in std::mem::take(&mut self.ed.load_notices) {
            self.ui
                .console
                .toast(fio_app::console::ToastLevel::Warning, line, Some("Soma"));
        }
        for line in std::mem::take(&mut self.ed.load_errors) {
            self.ui
                .console
                .toast(fio_app::console::ToastLevel::Error, line, None);
        }
    }

    /// The console commands map logic and the game's code queued in Play
    /// (`RunCommand` on a `logic_command`), run between the tick that asked
    /// and the next. What they ask for themselves waits until that next one
    /// is over, whether this comes again before it or not: so a play is the
    /// same at any frame rate.
    pub(crate) fn run_map_commands(&mut self) {
        let Some(s) = self.session.as_mut() else {
            return;
        };
        // The logic's `debug_log` lines first: they came before.
        if let Some(lines) = s.gameplay.state.log.as_mut() {
            for (category, text) in lines.drain(..) {
                self.ui.console.log(&category, text);
            }
        }
        // What the game's own code said, and why it stopped if it did.
        for (category, text) in s.take_game_log() {
            self.ui.console.log(category, text);
        }
        // The physics world's toasts (a body given the standard mass).
        for line in s.take_notices() {
            self.ui
                .console
                .toast(fio_app::console::ToastLevel::Warning, line, Some("Soma"));
        }
        self.drain_load_notices();
        self.drain_missing();
        self.take_achievements();
        self.take_rolls();
        let Some(s) = self.session.as_mut() else {
            return;
        };
        let (ticks, state) = (s.ticks, &mut s.gameplay.state);
        let mut queued = std::mem::take(&mut state.console_commands);
        if state.commands_held.0 == ticks {
            let from = std::mem::take(&mut state.commands_due).min(queued.len());
            let to = (from + state.commands_held.1).min(queued.len());
            state.console_commands = queued.drain(from..to).collect();
        }
        let mut queued = queued.into_iter();
        self.map_command = true;
        let began = std::time::Instant::now();
        // (Every one, however long: only a flood of them waits for the next
        // frame, and the next tick for it, so that the user can still press
        // Stop.)
        // (On several machines none waits: it would be another tick's there.)
        let shared = self.shares_play();
        while shared || began.elapsed() < MAP_COMMANDS_LAST {
            // One of them may have ended Play (`load`, `map`): the rest were
            // for that Play, and would change the user's own map.
            if self.session.is_none() {
                break;
            }
            let Some(line) = queued.next() else { break };
            if let Some(s) = self.session.as_mut().filter(|s| s.together.is_some()) {
                s.players.act_as(0);
            }
            // (What a map says may meet a fault nobody has met: it ends the
            // Play, not Fio with the user's unsaved map.)
            let run = std::panic::AssertUnwindSafe(|| self.console_command(&line, true));
            if let Err(e) = std::panic::catch_unwind(run) {
                self.each = None;
                let shown: String = line.chars().take(60).collect();
                self.play_failed(&format!("the map's command '{shown}'"), e.as_ref());
                break;
            }
        }
        self.map_command = false;
        if let Some(s) = self.session.as_mut() {
            if s.together.is_some() {
                s.players.act_as(s.seat());
            }
            let state = &mut s.gameplay.state;
            state.commands_held = (s.ticks, state.console_commands.len());
            state.commands_due = queued.len();
            state.console_commands.splice(0..0, queued);
        }
        // A LevelChanger's ChangeLevel or Trigger input.
        let change = self
            .session
            .as_mut()
            .and_then(|s| s.gameplay.state.level_change.take());
        // (Where others lead, the host's machine says when.)
        if let Some(change) = change.filter(|_| !self.follows_play()) {
            self.follow_level_change(change);
        }
    }

    /// `pick`: pause Play and arm a viewport selection; a second invocation ends it.
    fn cmd_pick(&mut self) {
        if self.session.is_none() {
            self.log("Error", "pick works in Play: start Play first");
            return;
        }
        if self.console_pick.is_some() {
            self.end_pick();
            self.ui.status = "Pick ended; Play resumed".into();
            self.log("Info", "pick: selection ended; Play resumed");
        } else {
            self.console_pick = Some(Default::default());
            self.keys.clear();
            self.grab(false);
            self.want_grab = false;
            self.ui.status =
                "Pick: click a monster, door, mover or physics Prop (Esc cancels)".into();
            self.log(
                "Info",
                "pick: click a monster, door, mover or physics Prop (Esc cancels)",
            );
        }
        self.request_redraw();
    }

    /// `cmd_phys_mode`: the Physics setting, saved as the Settings window
    /// saves it and taken from the next Play.
    fn cmd_phys_mode(&mut self, a: &str) {
        let wanted = a.split_whitespace().next().unwrap_or("").to_lowercase();
        let label = |on: bool| if on { "Soma" } else { "Off" };
        let on = match wanted.as_str() {
            "" => {
                let now = label(self.ui.settings.prefs.physics);
                return self.log("Info", format!("Physics: {now} (phys_mode off | soma)"));
            }
            "off" => false,
            "soma" => true,
            _ => {
                return self.log(
                    "Warning",
                    format!("No physics setting '{wanted}': off or soma"),
                )
            }
        };
        match self.ui.settings.set_physics(on) {
            Ok(()) => self.log(
                "Info",
                format!("Physics: {} (from the next Play)", label(on)),
            ),
            Err(e) => self.log("Error", format!("Settings not saved: {e}")),
        }
    }

    /// `cmd_phys_*` (`phys` is `phys_info`): Soma's controls in Play.
    fn cmd_phys(&mut self, cmd: &str, a: &str) {
        let name = if cmd == "phys" { "phys_info" } else { cmd };
        if !self.require_play(name) {
            return;
        }
        let Some(s) = self.session.as_mut() else {
            return;
        };
        let Some(reply) = fio_sim::phys_console::run(&mut s.props.soma, cmd, a) else {
            return;
        };
        if let Some(toast) = reply.toast {
            self.ui.status = toast;
        }
        for (category, line) in reply.lines {
            self.log(category, line);
        }
    }

    pub(crate) fn require_play(&mut self, name: &str) -> bool {
        if self.session.is_none() {
            self.log(
                "Error",
                format!("Command '{name}' can only be used in Play Mode."),
            );
            return false;
        }
        true
    }

    fn cmd_condump(&mut self, a: &str) {
        let usage =
            "Usage: condump [N]  (N: how many of the latest messages, a whole number above 0)";
        let last = if a.is_empty() {
            None
        } else {
            match a.parse::<usize>() {
                Ok(n) if n > 0 && a.split_whitespace().count() == 1 => Some(n),
                _ => return self.log("Error", usage),
            }
        };
        let entries = self.ui.console.dump_entries(last);
        if entries.is_empty() {
            return self.log(
                "Warning",
                "condump: the console history is empty; nothing written.",
            );
        }
        let dir = fio_app::user_paths::writable_dir(&self.root, "logs");
        match console::write_dump(&dir, &entries) {
            Err(e) => self.log(
                "Error",
                format!("condump: could not write the console log: {e}"),
            ),
            Ok(path) => {
                let count = entries.len();
                let noun = if count == 1 { "message" } else { "messages" };
                let note = match last {
                    Some(n) if n > count => {
                        format!(" (asked for {n}; the history held only {count})")
                    }
                    None if self.ui.console.entries().len() >= console::HISTORY_LIMIT => {
                        format!(
                            " (the console keeps only its last {} messages)",
                            console::HISTORY_LIMIT
                        )
                    }
                    _ => String::new(),
                };
                self.log(
                    "Info",
                    format!("Dumped {count} console {noun} to {}{note}", path.display()),
                );
            }
        }
    }

    fn cmd_map(&mut self, a: &str) {
        if a.is_empty() {
            return self.log(
                "Warning",
                "Usage: map <mapname>, or in a game: map <mapname> with <kit>",
            );
        }
        match self.guest(a) {
            Some(Ok(source)) => return self.map_found(source),
            Some(Err(why)) => return self.log("Error", format!("map: {why}")),
            None => {}
        }
        let mut name = a.to_string();
        if !name.ends_with(".json") {
            name.push_str(".json");
        }
        // A map or a game's code can ask, so the name is not trusted (a file
        // outside maps/ would become the next Save's target), and nothing
        // is looked for outside: `\\server\share` calls that server.
        if !fio_format::user_files::inside(&name) {
            return self.log("Error", format!("map: '{name}' is outside the maps folder"));
        }
        let maps = self.root.join("maps");
        let maps_real = std::fs::canonicalize(&maps).unwrap_or(maps.clone());
        let path = maps.join(&name);
        // The played package's maps come first, then the user's own.
        let source = match self.find_map(&format!("maps/{name}")) {
            Source::File(p) if p == path => Source::File(path.clone()),
            other => {
                let next = if self.map_command {
                    self.still_guest(other)
                } else {
                    other
                };
                return self.map_found(next);
            }
        };
        // (By a link in it, too.)
        let packed = || fio_format::pack_maps::pack_of(&path).is_some();
        let inside =
            std::fs::canonicalize(&path).map_or_else(|_| packed(), |p| p.starts_with(&maps_real));
        if !inside {
            return self.log("Error", format!("map: '{name}' not found"));
        }
        let next = if self.map_command {
            self.still_guest(source)
        } else {
            source
        };
        self.map_found(next);
    }

    fn map_found(&mut self, source: Source) {
        self.sim_home();
        if self.playing() {
            // Play goes on in it (`open_level_file`), a map's own command's
            // only where there is a PlayerStart.
            self.change_level(crate::level_change::To::Read(source), "", self.map_command);
        } else {
            self.guard_unsaved(crate::ui::Pending::Open(source));
        }
    }

    fn cmd_list(&mut self) {
        let w = &self.ed.world;
        let mut lines = vec![format!("--- BRUSHES ({}) ---", w.brushes.len())];
        for r in 0..w.brushes.len() {
            let b = &w.brushes.records[r];
            let name = b
                .get("name")
                .map(py_str)
                .unwrap_or_else(|| format!("unnamed_brush_{r}"));
            let flag = |k: &str| b.get(k).is_some_and(Value::truthy);
            let typ = if flag("is_gravity_volume") {
                "Gravity Volume"
            } else if flag("is_section") {
                "Section"
            } else if flag("is_trigger") {
                "Trigger"
            } else if flag("is_mover") {
                "Mover"
            } else if flag("is_door") {
                "Door"
            } else {
                "Brush"
            };
            lines.push(format!("  {name}  [{typ}]"));
        }
        lines.push(format!("--- THINGS ({}) ---", w.things.len()));
        for r in 0..w.things.len() {
            let p = &w.things.props[r];
            let name = p
                .get("name")
                .map(py_str)
                .unwrap_or_else(|| "unnamed".into());
            let typ = p
                .get("type")
                .map(py_str)
                .unwrap_or_else(|| "unknown".into());
            lines.push(format!("  {name}  (type={typ})"));
        }
        for l in lines {
            self.log("Info", l);
        }
    }

    /// The thing's or brush's record (its properties / its fields).
    pub(crate) fn record_of(&self, o: ObjectRef) -> Option<&fio_json::Map> {
        let w = &self.ed.world;
        match o {
            ObjectRef::Brush(h) => w.brushes.row(h).map(|r| &w.brushes.records[r]),
            ObjectRef::Thing(h) => w.things.row(h).map(|r| &w.things.props[r]),
        }
    }

    fn connection_lines(conns: &[Value]) -> Vec<String> {
        conns
            .iter()
            .map(|c| {
                let f = |k: &str| c.get(k).map(py_str).unwrap_or_default();
                format!("    {} → {}.{}", f("output"), f("target"), f("input"))
            })
            .collect()
    }

    fn cmd_info(&mut self, a: &str) {
        if a.is_empty() {
            return self.log("Error", "Usage: ent <n>");
        }
        let Some(o) = find_object(&self.ed.world, a) else {
            return self.log("Error", format!("Entity '{a}' not found"));
        };
        let mut lines = vec![format!("─── INFO: {a} ───")];
        let rec = self.record_of(o).cloned().unwrap_or_default();
        match o {
            ObjectRef::Brush(_) => {
                // The record's first 20 keys, without its links (Python
                // holds them as `_io_connections`, here `io_connections`).
                for (k, v) in rec
                    .iter()
                    .filter(|(k, _)| !matches!(k.as_str(), "_io_connections" | "io_connections"))
                    .take(20)
                {
                    lines.push(format!("  {k}: {}", py_str(v)));
                }
                let conns = self.connection_records(o);
                if conns.is_empty() {
                    lines.push("  No I/O connections".into());
                } else {
                    lines.push("  I/O Connections:".into());
                    lines.extend(Self::connection_lines(&conns));
                }
            }
            ObjectRef::Thing(_) => {
                for (k, v) in rec.iter() {
                    lines.push(format!("  {k}: {}", py_str(v)));
                }
            }
        }
        for l in lines {
            self.log("Info", l);
        }
    }

    fn cmd_get(&mut self, a: &str) {
        let parts: Vec<&str> = a.split_whitespace().collect();
        let [name, key] = parts[..] else {
            return self.log("Error", "Usage: getprop <entity> <key>");
        };
        let Some(o) = find_object(&self.ed.world, name) else {
            return self.log("Error", format!("Entity '{name}' not found"));
        };
        let val = self
            .record_of(o)
            .and_then(|r| r.get(key))
            .map(py_str)
            .unwrap_or_else(|| "<not found>".into());
        self.log("Info", format!("{name}.{key} = {val}"));
    }

    /// Write `key` on `o`: while editing, an undoable edit; in Play, the
    /// running World through the session's write log, so Stop puts it back
    /// as it puts back every other play-time write.
    pub(crate) fn write_prop(&mut self, o: ObjectRef, key: &str, value: Value) {
        if let Some(s) = self.session.as_mut() {
            s.write_log_mut()
                .write_keys(&mut self.ed.world, o, &[key], false, |r| {
                    r.insert(key, value);
                });
            return;
        }
        let key = key.to_string();
        match o {
            ObjectRef::Brush(brush) => {
                self.edit_object(Command::SetBrushField { brush, key, value })
            }
            ObjectRef::Thing(thing) => {
                self.edit_object(Command::SetThingProperty { thing, key, value })
            }
        }
    }

    fn cmd_set(&mut self, a: &str, from_map: bool) {
        let mut it = a.splitn(3, char::is_whitespace).filter(|s| !s.is_empty());
        let (Some(name), Some(key), Some(value)) = (it.next(), it.next(), it.next()) else {
            return self.log("Error", "Usage: setprop <entity> <key> <value>");
        };
        let value = value.trim();
        let Some(o) = find_object(&self.ed.world, name) else {
            return self.log("Error", format!("Entity '{name}' not found"));
        };
        if key == "id" {
            return self.log(
                "Error",
                "An object's UUID never changes: connections go by it",
            );
        }
        if from_map && fio_sim::game_host::protected(key) {
            return self.log("Error", format!("setprop: '{key}' is not for a map to set"));
        }
        let current = self.record_of(o).and_then(|r| r.get(key)).cloned();
        let v = fio_sim::game_host::as_stored(current.as_ref(), value);
        let shown = if matches!(v, Value::Bool(_)) {
            py_str(&v)
        } else {
            value.to_string()
        };
        self.write_prop(o, key, v);
        self.log("Info", format!("Set {name}.{key} = {shown}"));
    }

    fn cmd_hidden(&mut self, a: &str, hidden: bool) {
        let usage = if hidden {
            "Usage: hide <entity_name>"
        } else {
            "Usage: show <entity_name>"
        };
        let name = a.trim();
        if name.is_empty() {
            return self.log("Error", usage);
        }
        let Some(o) = find_object(&self.ed.world, name) else {
            return self.log("Error", format!("Entity '{name}' not found"));
        };
        self.write_prop(o, "hidden", Value::Bool(hidden));
        let now = if hidden { "hidden" } else { "visible" };
        self.log("Info", format!("'{name}' is now {now}"));
    }

    fn cmd_fire(&mut self, a: &str) {
        let parts: Vec<&str> = a.split_whitespace().collect();
        if parts.len() < 2 {
            return self.log(
                "Error",
                "Usage: ent_fire <entity_name> <input_name> [parameter]",
            );
        }
        let (name, input, param) = (parts[0], parts[1], parts[2..].join(" "));
        let Some(o) = find_object(&self.ed.world, name) else {
            return self.log("Error", format!("Entity '{name}' not found."));
        };
        self.log("Info", format!("[ent_fire] {name}.{input}({param})"));
        // To exactly the object the name found, by its UUID.
        let id = self.uuid_of(o);
        match self.session.as_mut() {
            Some(s) => {
                s.fire_input_to(&mut self.ed.world, name, &id, input, &param);
                self.log("Info", format!("✓ Fired input '{input}' on '{name}'"));
            }
            None => self.log(
                "Warning",
                format!("'{name}' inputs require Play Mode (no active I/O manager in the editor)."),
            ),
        }
    }

    /// The object's UUID (`id`).
    pub(crate) fn uuid_of(&self, o: ObjectRef) -> String {
        let w = &self.ed.world;
        match o {
            ObjectRef::Brush(h) => w.brushes.row(h).map(|r| w.brushes.ids[r].to_string()),
            ObjectRef::Thing(h) => w.things.row(h).map(|r| w.things.ids[r].to_string()),
        }
        .unwrap_or_default()
    }

    /// An input to what `word` names, or to the one object whose UUID it is.
    pub(crate) fn input_to(&mut self, word: &str, input: &str, param: &str) {
        let named = console::find_by_name(&self.ed.world, word).is_some();
        let Some(s) = self.session.as_mut() else {
            return;
        };
        match named {
            true => s.fire_input(&mut self.ed.world, word, input, param),
            false => s.fire_input_to(&mut self.ed.world, word, word, input, param),
        }
    }

    fn cmd_send(&mut self, a: &str) {
        let parts: Vec<&str> = a.split_whitespace().collect();
        if parts.len() < 2 {
            return self.log("Error", "Usage: send <entity> <input> [param]");
        }
        let (name, input, param) = (parts[0], parts[1], parts[2..].join(" "));
        if find_object(&self.ed.world, name).is_none() {
            return self.log("Error", format!("Entity '{name}' not found"));
        }
        self.input_to(name, input, &param);
        self.log("Info", format!("Sent input '{input}' to {name}"));
    }

    fn cmd_trigger(&mut self, a: &str) {
        let name = a.trim();
        if name.is_empty() {
            return self.log("Error", "Usage: trigger <entity>");
        }
        let Some(o) = find_object(&self.ed.world, name) else {
            return self.log("Error", format!("Entity '{name}' not found"));
        };
        let door_or_mover = matches!(o, ObjectRef::Brush(_))
            && self.record_of(o).is_some_and(|r| {
                r.get("is_door").is_some_and(Value::truthy)
                    || r.get("is_mover").is_some_and(Value::truthy)
            });
        if door_or_mover {
            self.log("Info", format!("🔄 Toggling {name}"));
            self.input_to(name, "Toggle", "");
            return;
        }
        self.log("Info", format!("Triggering {name}"));
        self.cmd_fire(&format!("{name} Trigger"));
    }

    /// The named monster, or why not.
    pub(crate) fn monster(&mut self, a: &str, usage: &str) -> Option<(String, fio_world::Handle)> {
        let name = a.trim();
        if name.is_empty() {
            self.log("Error", usage.to_string());
            return None;
        }
        let Some(o) = find_object(&self.ed.world, name) else {
            self.log("Error", format!("Entity '{name}' not found"));
            return None;
        };
        let w = &self.ed.world;
        match o {
            ObjectRef::Thing(h)
                if w.things
                    .row(h)
                    .is_some_and(|r| &*w.things.kind[r] == "monster") =>
            {
                Some((name.to_string(), h))
            }
            ObjectRef::Thing(h) => {
                let kind = w
                    .things
                    .row(h)
                    .map(|r| w.things.kind[r].to_string())
                    .unwrap_or_default();
                self.log(
                    "Error",
                    format!(
                        "Entity '{name}' is not a Monster (type: {})",
                        fio_app::props::shown_kind(&kind)
                    ),
                );
                None
            }
            ObjectRef::Brush(_) => {
                self.log(
                    "Error",
                    format!("Entity '{name}' is not a Monster (type: dict)"),
                );
                None
            }
        }
    }

    fn cmd_monster_kill(&mut self, a: &str) {
        let Some((name, h)) = self.monster(a, "Usage: monster_kill <monster_name>") else {
            return;
        };
        self.kill_monster(h);
        self.log(
            "Info",
            format!("Monster '{name}' killed (health set to 0, dead=True)"),
        );
    }

    /// `_kill_monster`: health 0, dead, its OnDeath fired.
    pub(crate) fn kill_monster(&mut self, h: fio_world::Handle) {
        self.write_prop(ObjectRef::Thing(h), "health", Value::Int(0));
        self.write_prop(ObjectRef::Thing(h), "dead", Value::Bool(true));
        if let Some(s) = self.session.as_mut() {
            s.fire_thing_output(&mut self.ed.world, h, "OnDeath");
        }
    }

    /// `_revive_monster`: full health (its own if positive, else 100),
    /// alive, shown, asleep, not mid-shot.
    pub(crate) fn revive(&mut self, h: fio_world::Handle) {
        let o = ObjectRef::Thing(h);
        // `int(health)`, 0 when that fails.
        let current = match self.record_of(o).and_then(|r| r.get("health")) {
            Some(Value::Int(i)) => *i,
            Some(Value::Float(f)) if f.is_finite() => f.trunc() as i64,
            Some(Value::Bool(b)) => *b as i64,
            Some(Value::Str(s)) => s.trim().parse().unwrap_or(0),
            _ => 0,
        };
        let health = if current > 0 { current } else { 100 };
        self.write_prop(o, "health", Value::Int(health));
        self.write_prop(o, "dead", Value::Bool(false));
        self.write_prop(o, "hidden", Value::Bool(false));
        self.write_prop(o, "awake", Value::Bool(false));
        if let Some(s) = self.session.as_mut() {
            if let Some(p) = self.ed.world.thing_props_mut(h) {
                p.remove("is_shooting");
            }
            // No stale shoot timer or animation from before it died.
            s.monsters.ai.states.remove(&h);
        }
    }

    fn cmd_cheat(&mut self, cmd: &str) {
        if !self.require_play(cmd) {
            return;
        }
        // A cheat is everyone's.
        let players = &mut self.session.as_mut().unwrap().players;
        let c = &mut players.vitals;
        let (label, on) = match cmd {
            "god" => {
                c.god_mode = !c.god_mode;
                if c.god_mode {
                    c.buddha_mode = false; // god turns buddha off
                }
                ("God mode", c.god_mode)
            }
            "buddha" => {
                c.buddha_mode = !c.buddha_mode;
                if c.buddha_mode {
                    c.god_mode = false;
                }
                ("Buddha mode", c.buddha_mode)
            }
            _ => {
                c.notarget = !c.notarget;
                ("Notarget", c.notarget)
            }
        };
        let (god, buddha, notarget) = (c.god_mode, c.buddha_mode, c.notarget);
        for p in players.iter_mut() {
            (p.vitals.god_mode, p.vitals.buddha_mode, p.vitals.notarget) = (god, buddha, notarget);
        }
        let state = if on { "ON" } else { "OFF" };
        self.ui.status = format!("{label}: {state}");
        self.log("Info", format!("{label} set to {state}"));
    }

    fn cmd_setpos(&mut self, a: &str) {
        if !self.require_play("setpos") {
            return;
        }
        // (Rust only: `<entity> <place>` moves that.)
        if let Some((who, place)) = a
            .split_once(char::is_whitespace)
            .filter(|_| a.split_whitespace().count() != 3)
        {
            return self.put_at(who, place.trim());
        }
        let xyz: Vec<f64> = a
            .split_whitespace()
            .filter_map(|s| s.parse().ok())
            .collect();
        if a.split_whitespace().count() != 3 || xyz.len() != 3 || !xyz.iter().all(|c| c.is_finite())
        {
            return self.log("Error", "Usage: setpos x y z   (example: setpos 0 50 100)");
        }
        if !fio_world::reach::in_world([xyz[0], xyz[1], xyz[2]]) {
            return self.log("Error", format!("setpos: '{a}' is out of the world"));
        }
        let s = self.session.as_mut().unwrap();
        s.players.body.pos = fio_math::Vec3::new(xyz[0] as f32, xyz[1] as f32, xyz[2] as f32);
        s.players.body.velocity = fio_math::Vec3::ZERO;
        self.log(
            "Info",
            format!(
                "Player teleported to [{:.1}, {:.1}, {:.1}]",
                xyz[0], xyz[1], xyz[2]
            ),
        );
        self.ui.status = format!("Teleported to {:.1}, {:.1}, {:.1}", xyz[0], xyz[1], xyz[2]);
    }

    /// Where `word` is now: `x y z`, a player or an object.
    pub(crate) fn place(&mut self, word: &str) -> Option<[f64; 3]> {
        let s = self.session.as_ref();
        let found = match (fio_ai::patrol::place_of(word), fio_logic::player_word(word)) {
            (Some(at), _) => Some(at),
            (_, Some(id)) => s.and_then(|s| s.players.named(id).map(|p| p.pos())),
            _ => find_object(&self.ed.world, word).and_then(|o| match s {
                Some(s) => s.position_now(&self.ed.world, o),
                None => self.ed.position_of(o),
            }),
        };
        if found.is_none() {
            self.log(
                "Error",
                format!("'{word}' is no place in the world: an object, !player or x y z"),
            );
        }
        found
    }

    fn put_at(&mut self, who: &str, place: &str) {
        let Some(at) = self.place(place) else { return };
        let [x, y, z] = at;
        if let Some(id) = fio_logic::player_word(who) {
            let slot = self.session.as_mut().and_then(|s| {
                let n = if id == 0 { 0 } else { s.players.place(id)? };
                s.players.get_mut(n)
            });
            let Some(p) = slot else {
                return self.log("Error", format!("There is no player '{who}'"));
            };
            p.body.pos = fio_math::Vec3::new(x as f32, y as f32, z as f32);
            p.body.velocity = fio_math::Vec3::ZERO;
            return self.log(
                "Info",
                format!("Player teleported to [{x:.1}, {y:.1}, {z:.1}]"),
            );
        }
        match find_object(&self.ed.world, who) {
            Some(ObjectRef::Thing(h)) => {
                self.session
                    .as_mut()
                    .unwrap()
                    .place_thing(&mut self.ed.world, h, at);
                self.log(
                    "Info",
                    format!("'{who}' is now at [{x:.1}, {y:.1}, {z:.1}]"),
                );
            }
            Some(ObjectRef::Brush(_)) => self.log(
                "Error",
                format!("'{who}' is a brush: make it a mover to move it"),
            ),
            None => self.log("Error", format!("Entity '{who}' not found")),
        }
    }

    /// `walkto <monster> <place>` (Rust only): where it is to walk, kept on
    /// it as [`WALK_TO`](fio_ai::patrol::WALK_TO); with no place, stay.
    fn cmd_walkto(&mut self, a: &str) {
        use fio_ai::patrol::WALK_TO;
        const USAGE: &str = "Usage: walkto <monster> <object, !player or x y z>";
        if !self.require_play("walkto") {
            return;
        }
        let (who, place) = a.split_once(char::is_whitespace).unwrap_or((a, ""));
        let place = place.trim();
        let Some((name, h)) = self.monster(who, USAGE) else {
            return;
        };
        let o = ObjectRef::Thing(h);
        if place.is_empty() {
            self.session.as_mut().unwrap().write_log_mut().write_keys(
                &mut self.ed.world,
                o,
                &[WALK_TO],
                false,
                |r| {
                    r.remove(WALK_TO);
                },
            );
            return self.log("Info", format!("'{name}' stays where it is"));
        }
        let Some([x, y, z]) = self.place(place) else {
            return;
        };
        let to = match find_object(&self.ed.world, place) {
            // (Another player than the first: where they are now.)
            _ if fio_logic::player_word(place) == Some(0) => fio_logic::PLAYER_TOKEN.to_string(),
            Some(o @ ObjectRef::Thing(_)) => self.uuid_of(o),
            _ => format!("{x} {y} {z}"),
        };
        self.write_prop(o, WALK_TO, Value::Str(to));
        // Sent somewhere, it is awake.
        if !self
            .record_of(o)
            .is_some_and(|r| r.get("awake").is_some_and(Value::truthy))
        {
            self.write_prop(o, "awake", Value::Bool(true));
        }
        self.log("Info", format!("'{name}' walks to {place}"));
    }

    /// `cmd_render_wireframe`: View > Display to Wireframe, and back to
    /// what it showed before; no argument turns it over.
    pub(crate) fn cmd_wireframe(&mut self, a: &str) {
        use fio_app::brush_shapes::Display::Wireframe;
        let on = self.ui.display == Wireframe;
        let wanted = match a
            .split_whitespace()
            .next()
            .map(str::to_lowercase)
            .as_deref()
        {
            Some("1" | "on" | "true" | "yes") => true,
            Some("0" | "off" | "false" | "no") => false,
            None => !on,
            Some(_) => return self.log("Warning", "Usage: r_wireframe [on|off]"),
        };
        if wanted && !on {
            self.ui.display_before = self.ui.display;
            self.ui.display = Wireframe;
        } else if !wanted && on {
            self.ui.display = self.ui.display_before;
        }
        let shown = self.ui.display.name();
        self.log("Info", format!("Display: {shown}"));
    }

    /// `cmd_sky_cycle`: `skycycle [speed <x> | stage <n> | seek <seconds> |
    /// hold | go | restart]`, the map's sky cycle for previewing it; with no
    /// argument, where it is. Play only.
    fn cmd_sky_cycle(&mut self, a: &str) {
        if !self.require_play("skycycle") {
            return;
        }
        if !self.session.as_ref().is_some_and(|s| s.sky_cycle.active()) {
            return self.log("Info", "This map has no sky cycle.");
        }
        let usage =
            "Usage: skycycle [speed <x> | stage <n> | seek <seconds> | hold | go | restart]";
        let parts: Vec<&str> = a.split_whitespace().collect();
        let world = &mut self.ed.world;
        let s = self.session.as_mut().unwrap();
        if let Some(word) = parts.first() {
            let word = word.to_lowercase();
            let value = match parts.get(1) {
                None => None,
                Some(p) => match fio_geometry::py::py_float_str(p) {
                    Some(v) if v.is_finite() => Some(v),
                    _ => return self.log("Error", usage),
                },
            };
            let (cycle, log) = s.sky_cycle_mut();
            match (word.as_str(), value) {
                ("speed", Some(v)) => cycle.speed = v.clamp(0.0, 10000.0),
                ("stage", Some(v)) => cycle.seek_stage(world, log, v),
                ("seek", Some(v)) => cycle.seek(world, log, v),
                ("hold" | "pause" | "freeze", _) => cycle.held = true,
                ("go" | "resume" | "run", _) => cycle.held = false,
                ("restart", _) => {
                    cycle.speed = 1.0;
                    cycle.held = false;
                    cycle.seek(world, log, 0.0);
                }
                _ => return self.log("Error", usage),
            }
        }
        let line = self.session.as_ref().unwrap().sky_cycle.status();
        self.log("Info", line);
    }

    /// `tip "[F11] Toggle Renderer"`: the key's keycap with the words
    /// beside it, where the use prompt goes, fading in and out
    /// (`cmd_tip`; at most 50 characters). Play only.
    fn cmd_tip(&mut self, a: &str) {
        let mut text = a.trim();
        if text.len() >= 2 {
            let first = text.as_bytes()[0];
            if (first == b'"' || first == b'\'') && text.as_bytes()[text.len() - 1] == first {
                text = text[1..text.len() - 1].trim();
            }
        }
        if self.session.is_none() {
            return self.log("Error", "tip is only available in Play Mode.");
        }
        let text: String = text.chars().take(50).collect();
        if !self.key_hud.show_tip(&text) {
            self.log("Error", "Usage: tip \"[KEY] words\"");
        }
    }

    /// `hudstyle 0|1|2|3|4 [font]`: hide the HUD or set it in a style's
    /// font (4 may name one of the bundled fonts), for this Play only.
    fn cmd_hudstyle(&mut self, a: &str) {
        let parts: Vec<&str> = a
            .trim()
            .splitn(2, char::is_whitespace)
            .filter(|p| !p.is_empty())
            .collect();
        let Some(first) = parts.first() else {
            let style = self.play_hud.look.style;
            return self.log("Info", format!("HUD style: {style}"));
        };
        let usage = "Usage: hudstyle 0|1|2|3|4 [font]";
        let Ok(style) = first.parse::<i64>() else {
            return self.log("Error", usage);
        };
        if !(0..=4).contains(&style) || (parts.len() > 1 && style != 4) {
            return self.log("Error", usage);
        }
        let font = parts
            .get(1)
            .map(|f| f.trim().trim_matches(|c| c == '"' || c == '\''));
        if !self.play_hud.set_style(style as u8, font) {
            return self.log(
                "Error",
                format!("HUD font/style {style} could not be loaded."),
            );
        }
        let label = [
            "hidden",
            "Rushford",
            "O.K. Retro",
            "HornetDisplay",
            "LCD/custom",
        ][style as usize];
        self.log("Info", format!("HUD style set to {style} ({label})"));
    }

    /// Python's `f"{value:g}"` for the opacities the HUD takes.
    pub(crate) fn g(v: f64) -> String {
        if v == v.trunc() && v.abs() < 1e16 {
            format!("{}", v as i64)
        } else {
            format!("{v}")
        }
    }

    /// `hudopacity 0..100`: saved as `[Display] hudopacity` (not when map
    /// logic asked).
    fn cmd_hudopacity(&mut self, a: &str, from_map: bool) {
        let text = a.trim();
        if text.is_empty() {
            let v = Self::g(self.play_hud.look.opacity);
            return self.log("Info", format!("HUD opacity: {v}%"));
        }
        let Ok(v) = text.parse::<f64>() else {
            return self.log("Error", "Usage: hudopacity 0..100");
        };
        if !v.is_finite() || !(0.0..=100.0).contains(&v) {
            return self.log("Error", "HUD opacity must be a number between 0 and 100.");
        }
        self.play_hud.look.opacity = v;
        if !from_map {
            if let Err(e) = self
                .ui
                .settings
                .save_key("Display", "hudopacity", &Self::g(v))
            {
                self.ui.status = format!("Could not save the HUD opacity: {e}");
            }
        }
        self.log("Info", format!("HUD opacity set to {}%", Self::g(v)));
    }

    /// `hudfade 0|1`: the health count's damage fade.
    fn cmd_hudfade(&mut self, a: &str, from_map: bool) {
        let text = a.trim();
        if text.is_empty() {
            let on = self.play_hud.look.fade as u8;
            return self.log("Info", format!("HUD damage fade: {on}"));
        }
        if text != "0" && text != "1" {
            return self.log("Error", "Usage: hudfade 0|1");
        }
        let on = text == "1";
        self.play_hud.set_fade(on);
        if !from_map {
            let _ =
                self.ui
                    .settings
                    .save_key("Display", "hudfade", if on { "True" } else { "False" });
        }
        self.log(
            "Info",
            format!(
                "HUD damage fade {}",
                if on { "enabled" } else { "disabled" }
            ),
        );
    }

    /// `fps`: the FPS counter on or off (`[Display] show_fps`).
    fn cmd_fps(&mut self, from_map: bool) {
        let show = !self.play_hud.look.show_fps;
        self.play_hud.look.show_fps = show;
        if !from_map {
            let _ = self.ui.settings.save_key(
                "Display",
                "show_fps",
                if show { "True" } else { "False" },
            );
        }
        self.log(
            "Info",
            format!("FPS display {}", if show { "ON" } else { "OFF" }),
        );
    }

    /// `message "text"`, `message2`, `message3` (`_cmd_view_message`): a
    /// timed line over the Play view. Play only.
    fn cmd_view_message(&mut self, a: &str, line: usize) {
        let mut text = a.trim();
        if text.len() >= 2 {
            let first = text.as_bytes()[0];
            if (first == b'"' || first == b'\'') && text.as_bytes()[text.len() - 1] == first {
                text = text[1..text.len() - 1].trim();
            }
        }
        let name = if line == 1 {
            String::new()
        } else {
            line.to_string()
        };
        if text.is_empty() {
            return self.log("Error", format!("Usage: message{name} \"text\""));
        }
        if self.session.is_none() {
            return self.log(
                "Error",
                format!("message{name} is only available in Play Mode."),
            );
        }
        let now = self.play_hud.now();
        let text: String = text.chars().take(50).collect();
        self.play_hud.messages.show(line, &text, now);
    }

    /// `r_parallax [scale]` (owner addition; Python's scale is the fixed
    /// `HD_HIGH["parallax"]`): Advanced's global parallax scale, which
    /// multiplies each texture's own relief depth; 0 turns parallax off.
    /// Live (one uniform write) and saved as `[Renderer] parallax`; asked by a
    /// map, for its Play alone.
    fn cmd_parallax(&mut self, a: &str, from_map: bool) {
        use fio_app::hd_material::{show, PARALLAX_MAX};
        let advanced = if self.lighting == fio_app::quality::Lighting::Full {
            ""
        } else {
            " (shows with full lighting only; the view is lit simply)"
        };
        let Some(word) = a.split_whitespace().next() else {
            let now = self.ui.settings.parallax;
            return self.log("Info", format!("Parallax scale: {}{advanced}", show(now)));
        };
        let Some(v) = word.parse::<f32>().ok().filter(|v| v.is_finite()) else {
            return self.log(
                "Error",
                "Usage: r_parallax <scale>   (0 = off, 1 = default, at most 4)",
            );
        };
        if v < 0.0 {
            return self.log(
                "Error",
                "Parallax scale cannot be negative (0 turns it off).",
            );
        }
        if v > PARALLAX_MAX {
            self.log(
                "Warning",
                format!("Parallax scale clamped to {}.", show(PARALLAX_MAX)),
            );
        }
        let v = v.min(PARALLAX_MAX);
        if !from_map {
            self.ui.settings.parallax = v;
        }
        if let Some(g) = self.gfx_home() {
            g.set_parallax(v);
        }
        if let Some(e) = (!from_map)
            .then(|| {
                self.ui
                    .settings
                    .save_key("Renderer", "parallax", &show(v))
                    .err()
            })
            .flatten()
        {
            self.log("Warning", format!("Parallax scale not saved: {e}"));
        }
        let what = if v == 0.0 { "off".to_string() } else { show(v) };
        self.log("Info", format!("Parallax scale: {what}{advanced}"));
    }

    /// `r_lodbias [bias]` / `image_lodbias` (owner addition, after Doom 3's
    /// `image_lodBias`): Advanced's texture LOD bias, negative sharper,
    /// positive blurrier; the surface shader scales its texture gradients
    /// by 2^bias (wgpu samplers have no bias), diffuse and maps alike.
    /// Live and saved as `[Renderer] lodbias`; asked by a map, for its Play
    /// alone.
    fn cmd_lod_bias(&mut self, cmd: &str, a: &str, from_map: bool) {
        use fio_app::hd_material::{show, LOD_BIAS_MAX};
        let advanced = if self.lighting == fio_app::quality::Lighting::Full {
            ""
        } else {
            " (shows with full lighting only; the view is lit simply)"
        };
        let Some(word) = a.split_whitespace().next() else {
            let now = self.ui.settings.lod_bias;
            return self.log("Info", format!("Texture LOD bias: {}{advanced}", show(now)));
        };
        let Some(v) = word.parse::<f32>().ok().filter(|v| v.is_finite()) else {
            return self.log(
                "Error",
                format!("Usage: {cmd} <bias>   (negative sharper, positive blurrier, -16..16)"),
            );
        };
        let clamped = v.clamp(-LOD_BIAS_MAX, LOD_BIAS_MAX);
        if clamped != v {
            self.log(
                "Warning",
                format!("Texture LOD bias clamped to {}.", show(clamped)),
            );
        }
        if !from_map {
            self.ui.settings.lod_bias = clamped;
        }
        if let Some(g) = self.gfx_home() {
            g.set_lod_bias(clamped);
        }
        if let Some(e) = (!from_map)
            .then(|| {
                self.ui
                    .settings
                    .save_key("Renderer", "lodbias", &show(clamped))
                    .err()
            })
            .flatten()
        {
            self.log("Warning", format!("Texture LOD bias not saved: {e}"));
        }
        self.log(
            "Info",
            format!("Texture LOD bias: {}{advanced}", show(clamped)),
        );
    }

    /// `antialiasing [0|1|2|4|8|default]` / `aa` (owner addition): how both
    /// renderers smooth edges ([`fio_app::antialias`]); no number is 1. A
    /// count the graphics card cannot draw becomes the next lower one. Live
    /// and saved as `[Renderer] antialiasing`; asked by a map, for its Play
    /// alone.
    fn cmd_antialiasing(&mut self, cmd: &str, a: &str, from_map: bool) {
        use fio_app::antialias::Antialias;
        let a = a.trim();
        let Some(wanted) = Antialias::parse(if a.is_empty() { "1" } else { a }) else {
            return self.log(
                "Error",
                format!("Usage: {cmd} [0|1|2|4|8|default]   (0 or off = none, 1 = edge filter, 2, 4, 8 = samples a pixel)"),
            );
        };
        let row = self
            .ui
            .settings
            .graphics
            .get(fio_app::graphics::Knob::Antialiasing);
        let own = wanted == Antialias::Default;
        let drawn = wanted.or_row(if own { row } else { 0.0 });
        let now = self.gfx_home().map_or(drawn, |g| g.set_antialias(drawn));
        // (What the level has is chosen by nobody.)
        let now = if own { wanted } else { now };
        if !from_map {
            self.ui.settings.antialias = now;
            if let Err(e) = self
                .ui
                .settings
                .save_key("Renderer", "antialiasing", &now.word())
            {
                self.log("Warning", format!("Antialiasing not saved: {e}"));
            }
        }
        self.request_redraw();
        let said = if now == wanted {
            format!("Antialiasing: {}", now.describe())
        } else {
            now.instead_of(wanted)
        };
        self.log("Info", said);
    }

    /// `r_quality [auto|low|medium|high|ultra]`: how much is drawn
    /// ([`fio_app::quality`]). Live and saved; alone it says what is.
    fn cmd_quality(&mut self, a: &str) {
        use fio_app::quality::{Quality, LEVELS};
        let words = LEVELS.map(Quality::stored).join("|");
        if let Some(word) = a.split_whitespace().next() {
            let asked = Quality::parse(word);
            if asked.is_none() && !word.eq_ignore_ascii_case(fio_app::graphics::AUTO) {
                return self.log("Error", format!("Usage: r_quality [auto|{words}]"));
            }
            self.choose_quality(asked);
        }
        let now = self.quality_name();
        let lighting = self.lighting.name().to_lowercase();
        self.log("Info", format!("Quality: {now}, {lighting} lighting"));
    }

    /// `r_renderer`: there were two to choose from.
    fn cmd_renderer(&mut self) {
        let now = self.quality_name();
        self.log(
            "Info",
            format!("Fio has one renderer. How much it draws is r_quality (now {now})."),
        );
    }
}
