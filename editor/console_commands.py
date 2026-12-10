import contextlib
import html
import math
import os
import json

import glm
from PyQt5.QtWidgets import QMessageBox
from PyQt5.QtCore import QTimer

from editor.debug_console import debug_log, get_debug_logger, write_console_dump
from editor.portal_links import set_group_active, sync_group_to
from engine.change_journal import touch
from engine.items import ITEM_IDS
from engine.spatial import set_authored_flag
from engine.renderer import WATER_QUALITIES, available_renderers, canonical_name

# Try to import I/O system (available in both editor and play mode)
try:
    from .io_system import (
        get_connections, set_connections,
        OutputConnection, add_connection, get_output_names, get_input_names,
        get_entity_type_for_io
    )
    IO_AVAILABLE = True
except ImportError:
    IO_AVAILABLE = False
    # debug_log("Warning", "I/O system not fully loaded in console")

# For spawn command
from editor.things import Prop, Light, LevelChanger, Portal, PlayerStart


class ConsoleCommandHandler:
    """
    FULL console control with clear mode-specific messages + extensive render commands.
    """
    def __init__(self, main_window):
        self.main_window = main_window
        self.editor_state = main_window.state
        self._command_from_map = False
        #: The Display mode r_wireframe returns to when it is turned off.
        self._display_before_wireframe = None

        self.commands = {
            'bind': self.cmd_bind,
            'help': self.cmd_help,
            'play': self.cmd_play,
            'stop': self.cmd_stop,
            'list': self.cmd_list_entities,
            'entities': self.cmd_list_entities,
            'ents': self.cmd_list_entities,
            'ls': self.cmd_list_entities,
            'monster_kill': self.cmd_monster_kill,
            'kill_monster': self.cmd_monster_kill,
            'monster_revive':     self.cmd_monster_revive,
            'monster_revive_all': self.cmd_monster_revive_all,
            'botdebug': self.cmd_botdebug,
            'monsterdebug': self.cmd_monsterdebug,
            'debugsounds': self.cmd_debugsounds,
            'missing': self.cmd_missing,

            'ent': self.cmd_info,
            'info': self.cmd_info,

            'fire': self.cmd_fire,
            'ent_fire': self.cmd_fire,
            'trigger': self.cmd_trigger,
            'send': self.cmd_send_input,
            'toggle': self.cmd_toggle,

            'setprop': self.cmd_set_property,
            'set': self.cmd_set_property,
            'getprop': self.cmd_get_property,
            'get': self.cmd_get_property,

            'outputs': self.cmd_list_outputs,
            'inputs': self.cmd_list_inputs,

            'connect': self.cmd_connect_io,
            'disconnect': self.cmd_disconnect_io,

            'spawn': self.cmd_spawn,
            'pick': self.cmd_pick,
            'delete': self.cmd_delete,
            'kill': self.cmd_delete,
            'list_connections': self.cmd_list_connections,
            'connections': self.cmd_list_connections,

            # Play Mode only commands
            'physics': self.cmd_physics,
            'phys_gravity': self.cmd_phys_gravity,
            'phys_timescale': self.cmd_phys_timescale,
            'phys_friction': self.cmd_phys_friction,
            'phys_damping': self.cmd_phys_damping,
            'phys_sleep': self.cmd_phys_sleep,
            'phys_info': self.cmd_phys_info,
            'phys_reset': self.cmd_phys_reset,
            'phys_mode': self.cmd_phys_mode,
            'phys': self.cmd_phys_info,
            'setpos': self.cmd_setpos,
            'pos': self.cmd_pos,
            'teleport': self.cmd_setpos,
            'ss': self.cmd_split_screen,
            'showglasses': self.cmd_show_glasses,
            'hudstyle': self.cmd_hudstyle,
            'hudtext': self.cmd_hudstyle,
            'hudopacity': self.cmd_hudopacity,
            'hudfade': self.cmd_hudfade,
            'message': self.cmd_message,
            'tip': self.cmd_tip,
            'message2': self.cmd_message2,
            'message3': self.cmd_message3,

            'cam': self.cmd_cam,
            'camera': self.cmd_cam,

            'noclip': self.cmd_noclip,
            'god': self.cmd_god,
            'buddha': self.cmd_buddha,
            'clear': self.cmd_clear,
            'condump': self.cmd_condump,
            'quit': self.cmd_quit,
            'fps': self.cmd_fps,
            'map': self.cmd_map,

            # Save / load a play session
            'save': self.cmd_save,
            'savegame': self.cmd_save,
            'load': self.cmd_load,
            'loadgame': self.cmd_load,
            'quicksave': self.cmd_quicksave,
            'qs': self.cmd_quicksave,
            'quickload': self.cmd_quickload,
            'ql': self.cmd_quickload,
            'saves': self.cmd_list_saves,
            'listsaves': self.cmd_list_saves,

            'r_list': self.cmd_render_list,
            'r_renderer': self.cmd_renderer,
            'r_presentation': self.cmd_presentation,
            'r_nativekiosk': self.cmd_native_kiosk,
            'r_wireframe': self.cmd_render_wireframe,
            'r_shadows': self.cmd_render_shadows,
            'r_waterquality': self.cmd_water_quality,
            'r_vsync': self.cmd_render_vsync,
            'r_clearcolor': self.cmd_fog_color,
            'r_info': self.cmd_render_info,

            # View distance & far-plane fog. These are the commands the I/O
            # system drives: a logic_command entity firing RunCommand with
            # e.g. "r_fogcolor 40 30 60" is how a map changes the weather.
            'r_viewdistance': self.cmd_view_distance,
            'r_culldistance': self.cmd_view_distance,
            'r_cullfogdist': self.cmd_view_distance,
            'r_cullfogdistance': self.cmd_view_distance,
            'r_distancefog': self.cmd_distance_fog,
            'r_fogdistance': self.cmd_fog_distance,
            'r_fogstart': self.cmd_fog_start,
            'r_fogend': self.cmd_fog_end,
            'r_fogdensity': self.cmd_fog_density,
            'r_fogcolor': self.cmd_fog_color,
            'r_fogcolour': self.cmd_fog_color,
            'r_ambient': self.cmd_ambient,
            'skycycle': self.cmd_sky_cycle,
            'r_skycycle': self.cmd_sky_cycle,

            # Short aliases
            'wireframe': self.cmd_render_wireframe,
            'shadows': self.cmd_render_shadows,
            'waterquality': self.cmd_water_quality,
            'vsync': self.cmd_render_vsync,
            'viewdistance': self.cmd_view_distance,
            'culldistance': self.cmd_view_distance,
            'cullfogdist': self.cmd_view_distance,
            'cullfogdistance': self.cmd_view_distance,
            'farplane': self.cmd_view_distance,
            'distancefog': self.cmd_distance_fog,
            'fogdistance': self.cmd_fog_distance,
            'fogdist': self.cmd_fog_distance,
            'fogstart': self.cmd_fog_start,
            'fogend': self.cmd_fog_end,
            'fogdensity': self.cmd_fog_density,
            'fogcolor': self.cmd_fog_color,
            'fogcolour': self.cmd_fog_color,
            'ambient': self.cmd_ambient,

            # Visibility & Tint
            'hide': self.cmd_hide,
            'show': self.cmd_show,
            'tint': self.cmd_tint,

            # Debug
            'notarget': self.cmd_notarget,
            'sg': self.cmd_spatial_grid,
            'hitboxes': self.cmd_hitboxes,
            'reflections': self.cmd_reflections,
            'decalfade': self.cmd_decalfade,
            'showcollision': self.cmd_show_collision,
            'collisionvis': self.cmd_show_collision,
            'collision': self.cmd_show_collision,
            'collisions': self.cmd_show_collision,

            # Portal commands
            'portal_list': self.cmd_portal_list,
            'portal_create': self.cmd_portal_create,
            'portal_link': self.cmd_portal_link,
            'portal_color': self.cmd_portal_color,
            'portal_enable': self.cmd_portal_enable,
            'portal_disable': self.cmd_portal_disable,
            'portal_delete': self.cmd_portal_delete,
        }

    #: Commands a map may not run through a logic_command entity.  ``bind``
    #: writes a key -> command binding into settings.ini, so a played package
    #: could otherwise leave the user's editor with keys that run its commands
    #: long after the package is closed.
    #: Never from map logic: a renderer swap is the user's (and may start
    #: plugin code), like a key binding.  ``vsync`` / ``r_vsync`` do nothing
    #: but flip the stored preference in settings.ini.  ``quit`` closes Fio
    #: without asking, so a map could throw away the user's unsaved work.
    #: ``condump`` writes a new file under logs/ every time it runs (it never
    #: overwrites), so a map on a timer could fill the disk.
    USER_ONLY_COMMANDS = frozenset({'bind', 'r_renderer', 'phys_mode', 'vsync', 'r_vsync', 'quit', 'botdebug',
                                    'monsterdebug', 'condump', 'r_nativekiosk',
                                    'play', 'stop', 'pick'})

    def cmd_botdebug(self, args):
        if args.strip().lower() not in ('', 'on', 'off'):
            debug_log('Error', 'Usage: botdebug [on|off]')
            return
        if args.strip().lower() == 'off':
            window = getattr(self.main_window, '_bot_debug_window', None)
            if window is not None:
                window.close()
            return
        from editor.bot_debug import show_bot_debug
        show_bot_debug(self.main_window)

    def cmd_monsterdebug(self, args):
        """monsterdebug [on|off] — the floating Monster Debug window (F7 in play)."""
        arg = args.strip().lower()
        if arg not in ('', 'on', 'off', '1', '0'):
            debug_log('Error', 'Usage: monsterdebug [on|off]')
            return
        from editor.monster_debug import hide_monster_debug, show_monster_debug
        if arg in ('off', '0'):
            hide_monster_debug(self.main_window)
        else:
            show_monster_debug(self.main_window)

    def cmd_debugsounds(self, args):
        """debugsounds [on|off] — Draw each player noise's reach on the floor
        in play, cut by walls (engine.sound_debug); no argument switches it."""
        arg = args.strip().lower()
        if arg not in ('', 'on', 'off', '1', '0'):
            debug_log('Error', 'Usage: debugsounds [on|off]')
            return
        view_3d = self.main_window.view_3d
        on = (not view_3d.show_sound_debug) if arg == '' else arg in ('on', '1')
        view_3d.show_sound_debug = on
        if not on:
            view_3d.sound_debug = None
        state = "ON" if on else "OFF"
        self.main_window.show_toast(f"Debug Sounds: {state}")
        debug_log("Info", f"Sound reach display set to {state}")

    def cmd_missing(self, args):
        """missing [clear] — The files asked for and not found this session
        (engine.missing_files), sorted by kind and path, with a total;
        ``missing clear`` forgets them so each is reported again."""
        from engine.missing_files import clear_missing, missing_files
        arg = args.strip().lower()
        if arg == 'clear':
            count = clear_missing()
            debug_log("Info", f"Forgot {count} missing file(s): each is reported "
                              f"again the next time it is looked for.")
            return
        if arg:
            debug_log("Error", "Usage: missing [clear]")
            return
        records = missing_files()
        if not records:
            debug_log("Info", "No missing files.")
            return
        lines = []
        for record in records:
            wanted = ', '.join(record.wanted_by) or 'unknown'
            lines.append(f"{record.kind}: {record.path} -- wanted by {wanted} "
                         f"(asked for {record.count}x)")
        title = f"Missing files: {len(records)}"
        try:
            # One group in an outline in the Debug Console.
            from editor.debug_console import debug_log_group
        except ImportError:
            debug_log("Info", title)
            for line in lines:
                debug_log("Info", f"  {line}")
        else:
            debug_log_group("Info", title, lines)

    def handle_command(self, cmd_string, *, from_map=False):
        """Run one console command line.

        *from_map* marks a command queued by map logic (a ``logic_command``
        entity) rather than typed by the user; those may not run the
        :attr:`USER_ONLY_COMMANDS`.
        """
        parts = cmd_string.strip().split(maxsplit=1)
        if not parts:
            return
        cmd = parts[0].lower()
        args = parts[1].strip() if len(parts) > 1 else ""

        if from_map and cmd in self.USER_ONLY_COMMANDS:
            debug_log("Error", f"'{cmd}' cannot be run by map logic.")
            return

        # While `pick` has something selected, its words act on that (and
        # `kill` no longer means delete); typed by the user only.
        if not from_map and not args and cmd in self.PICK_VERBS and self._pick_state() is not None:
            self._queue_pick(cmd)
            return

        handler = self.commands.get(cmd)
        if handler:
            self._command_from_map = from_map
            try:
                handler(args)
            finally:
                self._command_from_map = False
        elif self._dispatch_plugin_command(cmd, args):
            return
        else:
            debug_log("Error", f"Unknown command: {cmd}. Type 'help' for list.")

    def _dispatch_plugin_command(self, cmd, args):
        """Offer an unknown command to a plugin that registered it.

        Uses the official plugin-API console-command surface (API 1.4.0): a
        plugin declares a command with ``EditorAPI.register_console_command`` and
        the manager dispatches it here. Fully guarded — with no play session, no
        plugin manager, or no owning plugin this returns False so the console
        shows its usual "unknown command". This is the single native integration
        point (like the engine's other plugin hooks); no plugin monkeypatching.
        """
        try:
            mgr = self._plugin_manager()
            if mgr is None or not mgr.has_console_command(cmd):
                return False
            view_3d = self.main_window.view_3d
            play = bool(view_3d.play_mode) if view_3d is not None else False
            lt = view_3d.logic_thread if view_3d is not None else None
            handled, reply = mgr.dispatch_console_command(
                cmd, args, lt, main_window=self.main_window, play_mode=play
            )
            if handled and reply:
                debug_log("Info", str(reply))
            return handled
        except Exception:
            return False

    def _plugin_manager(self):
        """The live plugin manager, or None if the plugin system isn't present."""
        try:
            from plugins.manager import get_manager
            return get_manager()
        except Exception:
            return None

    def cmd_bind(self, args):
        """bind <key> <command>   or   bind (opens dialog)"""
        if not args.strip():
            self._open_bind_dialog()
            return
        parts = args.split(maxsplit=1)
        if len(parts) < 2:
            debug_log("Error", "Usage: bind <key> <command>")
            return
        key_str, command = parts
        # A key press is looked up by Qt's own name for it ("F5", "Ctrl+K"):
        # a binding stored as typed ("f5") would never fire.
        from PyQt5.QtCore import Qt
        from PyQt5.QtGui import QKeySequence
        sequence = QKeySequence(key_str)
        if sequence.count() != 1 or sequence[0] == Qt.Key_unknown or not sequence.toString():
            debug_log("Error", f"bind: '{key_str}' is not a key (try F5, K or Ctrl+K)")
            return
        key_str = sequence.toString()
        if self.main_window.set_key_binding(key_str, command):
            debug_log("Info", f"Bound '{key_str}' to '{command}'")

    def _open_bind_dialog(self):
        from PyQt5.QtWidgets import QDialog, QVBoxLayout, QLabel, QKeySequenceEdit, QLineEdit, QDialogButtonBox

        dialog = QDialog(self.main_window)
        dialog.setWindowTitle("Bind Key")
        layout = QVBoxLayout(dialog)
        layout.addWidget(QLabel("Press the key combination to bind:"))
        # (No placeholder text: QKeySequenceEdit has none before Qt 6.5, and
        # the call raised, so `bind` never opened this dialog.)
        key_edit = QKeySequenceEdit()
        layout.addWidget(key_edit)
        layout.addWidget(QLabel("Enter the command to execute:"))
        cmd_edit = QLineEdit()
        layout.addWidget(cmd_edit)
        buttons = QDialogButtonBox(QDialogButtonBox.Ok | QDialogButtonBox.Cancel)
        buttons.accepted.connect(dialog.accept)
        buttons.rejected.connect(dialog.reject)
        layout.addWidget(buttons)

        if dialog.exec_() == QDialog.Accepted:
            key_seq = key_edit.keySequence()
            if key_seq.isEmpty():
                debug_log("Error", "No key selected")
                return
            key_str = key_seq.toString()
            command = cmd_edit.text().strip()
            if not command:
                debug_log("Error", "No command entered")
                return
            self.main_window.set_key_binding(key_str, command)
            debug_log("Info", f"Bound '{key_str}' to '{command}'")

    # ===================================================================
    # MONSTER COMMANDS
    # ===================================================================

    def cmd_monster_kill(self, args):
        """
        Usage: monster_kill <monster_name>
        Instantly kills the named monster (sets health to 0, marks dead, fires OnDeath).
        """
        if not args:
            debug_log("Error", "Usage: monster_kill <monster_name>")
            return

        name = args.strip()
        entity = self.editor_state.find_entity_by_name(name)
        if not entity:
            debug_log("Error", f"Entity '{name}' not found")
            return

        # Check if it's a monster
        from editor.things import Monster
        if not isinstance(entity, Monster):
            debug_log("Error", f"Entity '{name}' is not a Monster (type: {type(entity).__name__})")
            return

        self._kill_monster(entity)
        debug_log("Info", f"Monster '{name}' killed (health set to 0, dead=True)")
        self.main_window.update_all_ui()

    def _kill_monster(self, entity):
        """Kill *entity* (health 0, dead) and fire its OnDeath, between ticks:
        the logic tick (and its I/O) work on this entity, as with every other
        I/O command here."""
        with self._io_dispatch_lock():
            entity.properties['health'] = 0
            entity.properties['dead'] = True
            touch(entity)
            try:
                logic = self.main_window.view_3d.logic_thread
                io_manager = logic.io_manager if logic else None
                if io_manager:
                    io_manager.fire_output(entity, 'OnDeath')
            except Exception as e:
                debug_log("Warning", f"Could not fire OnDeath: {e}")

    def cmd_monster_revive(self, args):
        """
        Usage: monster_revive <monster_name>
        Restores a single named monster to full health and clears its dead/hidden state.
        Works in both editor and play mode.
        """
        if not args:
            debug_log("Error", "Usage: monster_revive <monster_name>")
            return

        name = args.strip()
        entity = self.editor_state.find_entity_by_name(name)
        if not entity:
            debug_log("Error", f"Entity '{name}' not found")
            return

        from editor.things import Monster
        if not isinstance(entity, Monster):
            debug_log("Error", f"Entity '{name}' is not a Monster (type: {type(entity).__name__})")
            return

        self._revive_monster(entity)

        # If in play mode, clear this monster's stale AI state so it doesn't
        # inherit a near-zero shoot timer from before it died.
        self._reset_monster_ai_states([entity])

        debug_log("Info", f"Monster '{name}' revived")
        self.main_window.update_all_ui()

    def cmd_monster_revive_all(self, args):
        """
        Usage: monster_revive_all
        Restores every monster in the level to full health and clears dead/hidden/awake state.
        Safe to run in editor or play mode.
        """
        from editor.things import Monster

        monsters = [t for t in self.editor_state.things if isinstance(t, Monster)]
        if not monsters:
            debug_log("Info", "No monsters found in the level")
            return

        for monster in monsters:
            self._revive_monster(monster)

        # If we're in play mode, clear the monster AI state so no monster
        # inherits a stale shoot timer or animation state from before death.
        self._reset_monster_ai_states(None)

        debug_log("Info", f"Revived {len(monsters)} monster(s)")
        self.main_window.update_all_ui()

    def _reset_monster_ai_states(self, monsters):
        """Drop the AI's per-monster state for *monsters* (``None``: all).

        The state lives on the MonsterAI, not the LogicThread, and the AI
        thread iterates it, so it is changed under the monster lock.
        """
        if not self._in_play_mode():
            return
        logic = self.main_window.view_3d.logic_thread
        ai = logic.monster_ai
        states = ai.monster_states
        with logic.session_runtime.monster_lock:
            if monsters is None:
                states.clear()
            else:
                for monster in monsters:
                    states.pop(id(monster), None)

    def _revive_monster(self, entity):
        """
        Shared helper — reset a Monster entity back to its full alive state.
        Respects the entity's configured health value if positive; falls back to 100.
        """
        # Restore health: use the entity's current health value if it's still positive
        # (meaning the designer set a custom value), otherwise default to 100.
        current_health = entity.properties.get('health', 0)
        try:
            current_health = int(current_health)
        except (ValueError, TypeError):
            current_health = 0

        restored_health = current_health if current_health > 0 else 100
        entity.properties['health']      = restored_health
        entity.properties['dead']        = False
        # Through the parking-aware writer, as `show` does: a direct write to
        # a Big World-parked monster would be undone when its cell returns.
        set_authored_flag(entity, 'hidden', False)
        # Reset awake so triggered/sight-gated monsters go dormant again —
        # wake logic will re-apply correctly on next play mode start.
        entity.properties['awake']       = False
        entity.properties.pop('is_shooting', None)
        touch(entity)

        # Clear the sprite cache so the editor 2D views and 3D billboard
        # switch back to idle.png immediately rather than staying on dead.png.
        try:
            from editor.things import Monster
            Monster.clear_sprite_cache()
        except Exception:
            pass

    # ===================================================================
    # VISIBILITY & TINT
    # ===================================================================

    def _set_hidden(self, entity, hidden):
        """Write *entity*'s authored ``hidden`` the way an I/O Hide/Show does.

        Through the parking-aware writer (which journals the render row), and
        for a brush in play the collision grid is rebuilt, since it files
        brushes by their authored visibility.
        """
        set_authored_flag(entity, 'hidden', hidden)
        if isinstance(entity, dict):
            view = self.main_window.view_3d
            if view is not None and view.logic_thread is not None:
                view.logic_thread.collision_runtime.mark_dirty()

    def cmd_hide(self, args):
        """hide <name> — Set hidden flag on a brush or entity."""
        if not args:
            debug_log("Error", "Usage: hide <entity_name>")
            return
        name = args.strip()
        entity = self.editor_state.find_entity_by_name(name)
        if not entity:
            debug_log("Error", f"Entity '{name}' not found")
            return
        self._set_hidden(entity, True)
        debug_log("Info", f"'{name}' is now hidden")

    def cmd_show(self, args):
        """show <name> — Clear hidden flag on a brush or entity."""
        if not args:
            debug_log("Error", "Usage: show <entity_name>")
            return
        name = args.strip()
        entity = self.editor_state.find_entity_by_name(name)
        if not entity:
            debug_log("Error", f"Entity '{name}' not found")
            return
        self._set_hidden(entity, False)
        debug_log("Info", f"'{name}' is now visible")

    def cmd_tint(self, args):
        """tint <name> <R G B> — Set tint on a brush, or 'tint <name> clear'."""
        if not args:
            debug_log("Error", "Usage: tint <name> <R> <G> <B>  or  tint <name> clear")
            return
        parts = args.split()
        if len(parts) < 2:
            debug_log("Error", "Usage: tint <name> <R> <G> <B>  or  tint <name> clear")
            return
        name = parts[0]
        entity = self.editor_state.find_entity_by_name(name)
        if not entity:
            debug_log("Error", f"Entity '{name}' not found")
            return

        if parts[1].lower() == 'clear':
            if isinstance(entity, dict):
                entity.pop('tint', None)
            else:
                entity.properties.pop('tint', None)
            touch(entity)
            debug_log("Info", f"Cleared tint on '{name}'")
            return

        if len(parts) < 4:
            debug_log("Error", "Usage: tint <name> <R> <G> <B>  (values 0-255)")
            return
        try:
            r = max(0, min(255, int(parts[1])))
            g = max(0, min(255, int(parts[2])))
            b = max(0, min(255, int(parts[3])))
        except ValueError:
            debug_log("Error", "R, G, B must be integers 0-255")
            return

        if isinstance(entity, dict):
            entity['tint'] = [r, g, b]
        else:
            entity.properties['tint'] = [r, g, b]
        touch(entity)
        debug_log("Info", f"Set tint on '{name}' to ({r}, {g}, {b})")

    # ===================================================================
    # HELP
    # ===================================================================

    # ===================================================================
    # PORTAL COMMANDS
    # ===================================================================

    def cmd_portal_list(self, args):
        """List all portals in the level with their link status."""
        from editor.things import Portal
        portals = [t for t in self.editor_state.things if isinstance(t, Portal)]
        if not portals:
            debug_log("Info", "No portals found in the level")
            return

        debug_log("Info", f"=== PORTALS ({len(portals)}) ===")
        for p in portals:
            name = p.properties.get('name', 'unnamed')
            target = p.properties.get('portal_target', '<none>')
            active = "ACTIVE" if p.is_active() else "inactive"
            color = p.properties.get('color', [255, 255, 255])
            pos = p.pos
            debug_log("Info", f"  '{name}' → '{target}' [{active}] at ({pos[0]:.0f}, {pos[1]:.0f}, {pos[2]:.0f}) color=({color[0]}, {color[1]}, {color[2]})")

    def cmd_portal_create(self, args):
        """Create a new portal pair: portal_create <name1> <name2> [x y z]"""
        from editor.things import Portal
        parts = args.split()
        if len(parts) < 2:
            debug_log("Error", "Usage: portal_create <name1> <name2> [x y z]")
            debug_log("Info", "  Creates two linked portals. Optional position defaults to camera/PlayerStart")
            return

        name1, name2 = parts[0], parts[1]

        # Determine spawn position
        if len(parts) >= 5:
            try:
                pos = [float(parts[2]), float(parts[3]), float(parts[4])]
            except ValueError:
                debug_log("Error", "Invalid position coordinates")
                return
        else:
            # Use camera position or player start
            pos = [0, 128, 0]
            cam = self.main_window.view_3d.camera
            pos = [cam.pos.x, cam.pos.y, cam.pos.z]

        # Checkpoint before the change: undo restores the state before it.
        self.main_window.save_state()

        # Create portal A
        portal_a = Portal(pos=[pos[0] - 64, pos[1], pos[2]])
        portal_a.properties['name'] = name1
        portal_a.properties['portal_target'] = name2
        portal_a.properties['active'] = True

        # Create portal B
        portal_b = Portal(pos=[pos[0] + 64, pos[1], pos[2]])
        portal_b.properties['name'] = name2
        portal_b.properties['portal_target'] = name1
        portal_b.properties['active'] = True

        self.editor_state.things.append(portal_a)
        self.editor_state.things.append(portal_b)
        self._rebuild_logic_entity_caches()

        debug_log("Info", f"Created portal pair: '{name1}' ↔ '{name2}' at ({pos[0]:.0f}, {pos[1]:.0f}, {pos[2]:.0f})")
        self.main_window.update_all_ui()

    def cmd_portal_link(self, args):
        """Link two existing portals: portal_link <name1> <name2>"""
        from editor.things import Portal
        parts = args.split()
        if len(parts) < 2:
            debug_log("Error", "Usage: portal_link <portal_name> <target_name>")
            return

        portal_name, target_name = parts[0], parts[1]

        # Find the portal
        portal = None
        for t in self.editor_state.things:
            if isinstance(t, Portal) and t.properties.get('name') == portal_name:
                portal = t
                break

        if not portal:
            debug_log("Error", f"Portal '{portal_name}' not found")
            return

        # Verify target exists (optional - can link to non-existent for later creation)
        target_exists = any(
            isinstance(t, Portal) and t.properties.get('name') == target_name
            for t in self.editor_state.things
        )

        self.main_window.save_state()
        portal.properties['portal_target'] = target_name
        touch(portal)
        sync_group_to(portal, self.editor_state.things)   # the linked end follows
        self._rebuild_logic_entity_caches()

        status = f"linked to '{target_name}'"
        if not target_exists:
            status += " (target does not exist yet)"
        debug_log("Info", f"Portal '{portal_name}' {status}")
        self.main_window.update_all_ui()

    def cmd_portal_color(self, args):
        """Set portal rim color: portal_color <name> <R> <G> <B>"""
        from editor.things import Portal
        parts = args.split()
        if len(parts) < 4:
            debug_log("Error", "Usage: portal_color <name> <R> <G> <B>  (values 0-255)")
            return

        name = parts[0]
        try:
            r = max(0, min(255, int(parts[1])))
            g = max(0, min(255, int(parts[2])))
            b = max(0, min(255, int(parts[3])))
        except ValueError:
            debug_log("Error", "R, G, B must be integers 0-255")
            return

        # Find and update all matching portals
        portals = [t for t in self.editor_state.things
                   if isinstance(t, Portal) and t.properties.get('name') == name]
        if portals:
            self.main_window.save_state()
        found = False
        for t in portals:
            t.properties['color'] = [r, g, b]
            touch(t)
            found = True
            debug_log("Info", f"Portal '{name}' color set to ({r}, {g}, {b})")

        if not found:
            debug_log("Error", f"Portal '{name}' not found")
            return

        self.main_window.update_all_ui()

    def cmd_portal_enable(self, args):
        """Enable a portal: portal_enable <name>"""
        from editor.things import Portal
        if not args:
            debug_log("Error", "Usage: portal_enable <name>")
            return

        name = args.strip()
        for t in self.editor_state.things:
            if isinstance(t, Portal) and t.properties.get('name') == name:
                self.main_window.save_state()
                # Fades in, with its linked portals, as the Enable input does.
                set_group_active(t, self.editor_state.things, True)
                debug_log("Info", f"Portal '{name}' enabled")
                self.main_window.update_all_ui()
                return
        debug_log("Error", f"Portal '{name}' not found")

    def cmd_portal_disable(self, args):
        """Disable a portal: portal_disable <name>"""
        from editor.things import Portal
        if not args:
            debug_log("Error", "Usage: portal_disable <name>")
            return

        name = args.strip()
        for t in self.editor_state.things:
            if isinstance(t, Portal) and t.properties.get('name') == name:
                self.main_window.save_state()
                # Fades out, with its linked portals, as the Disable input does.
                set_group_active(t, self.editor_state.things, False)
                debug_log("Info", f"Portal '{name}' disabled")
                self.main_window.update_all_ui()
                return
        debug_log("Error", f"Portal '{name}' not found")

    def cmd_show_collision(self, args):
        """
        Toggle collision visualization overlay.
        Usage: showcollision [on|off|mesh|aabb|all]
        
        Shows wireframe outlines of:
        - AABB collision boxes (yellow wireframes)
        - Mesh collision triangles (cyan wireframes)
        
        Works in both Editor mode and Play mode.
        """
        view_3d = self.main_window.view_3d
        
        arg = args.strip().lower() or 'toggle'
        current = getattr(view_3d, '_collision_vis_mode', 'off')

        if arg in ('on', 'all'):
            view_3d._collision_vis_mode = 'all'
        elif arg == 'off':
            view_3d._collision_vis_mode = 'off'
        elif arg == 'mesh':
            view_3d._collision_vis_mode = 'mesh'
        elif arg == 'aabb':
            view_3d._collision_vis_mode = 'aabb'
        elif arg == 'toggle':
            modes = ['off', 'all', 'mesh', 'aabb']
            current_idx = modes.index(current) if current in modes else 0
            view_3d._collision_vis_mode = modes[(current_idx + 1) % len(modes)]
        else:
            debug_log("Error", "Usage: showcollision [on|off|mesh|aabb|all|toggle]")
            return
        
        # Build collision brushes if enabling visualization and not already built
        # (needed for editor mode where they aren't auto-built on play start)
        if view_3d._collision_vis_mode != 'off' and view_3d.logic_thread:
            lt = view_3d.logic_thread
            if not lt.collision_runtime._model_collision_brushes:
                lt.collision_runtime.toggle_model_collision(True)
                debug_log("Info", f"Built {len(lt.collision_runtime._model_collision_brushes)} collision brushes for visualization")
        
        debug_log("Info", f"Collision visualization: {view_3d._collision_vis_mode}")
        self.main_window.show_toast(f"Collision Vis: {view_3d._collision_vis_mode}")
        view_3d.update()

    def cmd_portal_delete(self, args):
        """Delete a portal and optionally its pair: portal_delete <name> [and_pair]"""
        from editor.things import Portal
        if not args:
            debug_log("Error", "Usage: portal_delete <name> [and_pair]")
            return

        parts = args.split()
        name = parts[0]
        delete_pair = len(parts) > 1 and parts[1].lower() == 'and_pair'

        portal = None
        for t in self.editor_state.things:
            if isinstance(t, Portal) and t.properties.get('name') == name:
                portal = t
                break

        if not portal:
            debug_log("Error", f"Portal '{name}' not found")
            return

        target_name = portal.properties.get('portal_target', '')

        self.main_window.save_state()
        self.editor_state.things.remove(portal)
        deleted = [name]

        if delete_pair and target_name:
            for t in self.editor_state.things[:]:
                if isinstance(t, Portal) and t.properties.get('name') == target_name:
                    self.editor_state.things.remove(t)
                    deleted.append(target_name)
                    break

        self._rebuild_logic_entity_caches()
        debug_log("Info", f"Deleted portal(s): {', '.join(deleted)}")
        self.main_window.update_all_ui()

    # ===================================================================
    # HUD COMMANDS
    # ===================================================================

    def _hud_config(self):
        config = self.main_window.config
        if not config.has_section("Display"):
            config.add_section("Display")
        return config

    def _save_hud_config(self):
        if self._command_from_map:
            return
        self.main_window.save_config()

    def cmd_hudstyle(self, args):
        """hudstyle 0|1|2|3|4 [font] — select or hide the HUD."""
        parts = (args or "").strip().split(maxsplit=1)
        view = self.main_window.view_3d
        if not parts:
            style = view._hud_style
            debug_log("Info", f"HUD style: {style}")
            return

        try:
            style = int(parts[0])
        except ValueError:
            debug_log("Error", "Usage: hudstyle 0|1|2|3|4 [font]")
            return
        if style not in (0, 1, 2, 3, 4) or (len(parts) > 1 and style != 4):
            debug_log("Error", "Usage: hudstyle 0|1|2|3|4 [font]")
            return

        font_name = parts[1].strip().strip('"').strip("'") if len(parts) > 1 else None
        if not view.set_hud_style(style, font_name):
            debug_log("Error", f"HUD font/style {style} could not be loaded.")
            return


        label = {
            0: "hidden",
            1: "Rushford",
            2: "O.K. Retro",
            3: "HornetDisplay",
            4: "LCD/custom",
        }[style]
        debug_log("Info", f"HUD style set to {style} ({label})")

    def cmd_hudopacity(self, args):
        """hudopacity 0..100 — set the HUD opacity."""
        text = (args or "").strip()
        view = self.main_window.view_3d
        if not text:
            value = view._hud_opacity
            debug_log("Info", f"HUD opacity: {value:g}%")
            return

        try:
            opacity = float(text)
        except ValueError:
            debug_log("Error", "Usage: hudopacity 0..100")
            return
        if not view.set_hud_opacity(opacity):
            debug_log("Error", "HUD opacity must be a number between 0 and 100.")
            return

        config = self._hud_config()
        if config is not None and not self._command_from_map:
            config.set("Display", "hudopacity", f"{opacity:g}")
            self._save_hud_config()
        debug_log("Info", f"HUD opacity set to {opacity:g}%")

    def cmd_hudfade(self, args):
        """hudfade 0|1 — enable/disable damage-driven health HUD fading."""
        text = (args or "").strip()
        view = self.main_window.view_3d
        if not text:
            enabled = bool(view._hud_fade_enabled)
            debug_log("Info", f"HUD damage fade: {1 if enabled else 0}")
            return
        if text not in ("0", "1"):
            debug_log("Error", "Usage: hudfade 0|1")
            return
        enabled = text == "1"
        view.set_hud_fade_enabled(enabled)
        config = self._hud_config()
        if config is not None and not self._command_from_map:
            config.set("Display", "hudfade", str(enabled))
            self._save_hud_config()
        debug_log("Info", f"HUD damage fade {'enabled' if enabled else 'disabled'}")

    def _cmd_view_message(self, args, line):
        """Draw a transient message in one of the play-view message lines."""
        text = (args or "").strip()
        if len(text) >= 2 and text[0] in ('"', "'") and text[-1] == text[0]:
            text = text[1:-1].strip()
        if not text:
            debug_log("Error", f'Usage: message{line} "text"')
            return

        view_3d = self.main_window.view_3d
        if not view_3d.play_mode:
            debug_log("Error", f"message{line} is only available in Play Mode.")
            return

        show_message = getattr(
            view_3d,
            {
                "2": "show_view_message2",
                "3": "show_view_message3",
            }.get(line, "show_view_message"),
            None,
        )
        if not callable(show_message):
            debug_log("Error", "3D view message support is unavailable.")
            return

        show_message(text[:50])

    def _playing(self):
        return bool(getattr(self.main_window.view_3d, 'play_mode', False))

    def _request_play(self, playing):
        """Have Play be on (*playing*) or off once this command has returned:
        entering or leaving Play rebuilds the view the console is drawn in.

        The request is checked again when it runs, not only when the command
        was typed: two ``play`` commands queued before the first has taken
        effect would otherwise both press the button, and the second press
        would stop the Play the first had started.
        """
        window = self.main_window

        def apply():
            if self._playing() == playing:
                return
            if not playing and getattr(window, 'is_kiosk_mode', False):
                # Kiosk mode hides the editor's docks and menus for the
                # Play: leaving Play has to bring them back, as Esc does.
                window.exit_kiosk_mode(keep_play_mode=False, confirm=False)
                return
            window.enter_play_mode()

        QTimer.singleShot(0, apply)

    def cmd_play(self, args):
        """``play``: start Play, as the Play button does."""
        if self._playing():
            debug_log("Info", "Already playing ('stop' returns to the editor)")
            return
        self._request_play(True)

    def cmd_stop(self, args):
        """``stop``: leave Play for the editor, as the Stop button does."""
        if not self._playing():
            debug_log("Info", "Not playing ('play' starts a Play)")
            return
        self._request_play(False)

    def cmd_message(self, args):
        """Draw a transient message on the first play-view message line."""
        self._cmd_view_message(args, "")

    def cmd_tip(self, args):
        """``tip "[F11] Toggle Renderer"``: the key's keycap with the words
        beside it, where the use prompt goes, fading in and out."""
        text = (args or "").strip()
        if len(text) >= 2 and text[0] in ('"', "'") and text[-1] == text[0]:
            text = text[1:-1].strip()
        view_3d = self.main_window.view_3d
        if not view_3d.play_mode:
            debug_log("Error", "tip is only available in Play Mode.")
            return
        show = getattr(view_3d, 'show_key_tip', None)
        if not callable(show) or not show(text[:50]):
            debug_log("Error", 'Usage: tip "[KEY] words"')

    def cmd_message2(self, args):
        """Draw a transient message on the second play-view message line."""
        self._cmd_view_message(args, "2")

    def cmd_message3(self, args):
        """Draw a transient Rushford-font message on the third play-view message line."""
        self._cmd_view_message(args, "3")

    # ===================================================================
    # HELP
    # ===================================================================

    #: What ``help`` says about each built-in command, grouped by section:
    #: ``(title, intro, [(names, usage), ...])``.  *names* are keys of
    #: :attr:`commands` (the first is the main name, the rest its aliases) and
    #: *usage* is the inert console HTML after them.  This table only words
    #: the help: the list itself comes from :meth:`accepted_commands`, the
    #: same table the dispatcher reads, and a command missing here is still
    #: listed (under "Other Commands"), so help cannot leave one out.
    HELP_SECTIONS = (
        (None, None, [
            (('clear',), '— Clear console'),
            (('help',), '— Show this help'),
            (('play',), '— Start Play, as the Play button does'),
            (('stop',), '— Stop the Play that is running and return to the editor'),
            (('condump',), '[N] — Write the console history (or only its last N messages) '
                           'to logs/console.txt; an existing file is never overwritten'),
            (('fps',), '— Toggle FPS display'),
            (('bind',), '&lt;key&gt; &lt;command&gt; — Bind a key to a console command '
                        '(no arguments opens the bind dialog)'),
            (('pos',), '— Open the live camera-position window'),
            (('hudstyle', 'hudtext'), '0|1|2|3|4 [font] — Hide/select the HUD font '
                                      '(1 Rushford, 2 O.K. Retro, 3 HornetDisplay, 4 LCD/custom)'),
            (('hudopacity',), '0..100 — Set HUD opacity'),
            (('hudfade',), '0|1 — Enable/disable damage-driven HUD fading'),
            (('message',), '&quot;text&quot; — Show a timed message on the first play-view line'),
            (('tip',), '&quot;[KEY] words&quot; — Show a key tip: the keycap with the words beside it'),
            (('message2',), '&quot;text&quot; — Show a timed message on the second play-view line'),
            (('message3',), '&quot;text&quot; — Show a timed Rushford-font message on the third play-view line'),
            (('map',), '&lt;name&gt; — Load a different map'),
            (('quit',), '— Quit Fio at once (no confirmation; unsaved changes are lost)'),
        ]),
        ('Save / Load (Play Session)', None, [
            (('save', 'savegame'), '[name] — Save the current play session (Play Mode only)'),
            (('load', 'loadgame'), '[name] — Load a saved play session'),
            (('quicksave', 'qs'), '— Save to the quicksave slot'),
            (('quickload', 'ql'), '— Load the quicksave slot'),
            (('saves', 'listsaves'), '— List available save files'),
        ]),
        ('Entity / I/O Commands', None, [
            (('list', 'ents', 'ls', 'entities'), '— List all entities'),
            (('ent', 'info'), '&lt;name&gt; — Show entity details'),
            (('spawn',), '&lt;type&gt; — Spawn a new entity: prop, light, levelchanger or playerstart'),
            (('delete', 'kill'), '&lt;name&gt; — Remove an entity from the scene; '
                                 '<b style="color:orange;">delete all</b> &lt;type&gt; — '
                                 'Remove all entities of a type (with confirmation)'),
            (('set', 'setprop'), '&lt;ent&gt; &lt;prop&gt; &lt;val&gt; — Modify a property'),
            (('get', 'getprop'), '&lt;ent&gt; &lt;prop&gt; — Read a property value'),
            (('fire', 'ent_fire'), '&lt;ent&gt; &lt;output&gt; [param]'),
            (('send',), '&lt;ent&gt; &lt;input&gt; [param]'),
            (('trigger',), '— Smart toggle for doors/triggers'),
            (('toggle',), "— Flip an entity's state"),
        ]),
        ('Connection Management', None, [
            (('outputs',), '&lt;ent&gt; — List available outputs for type'),
            (('inputs',), '&lt;ent&gt; — List available inputs for type'),
            (('connections', 'list_connections'), '&lt;ent&gt; — Show active I/O links'),
            (('connect',), '&lt;src&gt; &lt;out&gt; &lt;tgt&gt; &lt;in&gt; [delay]'),
            (('disconnect',), '&lt;src&gt; &lt;out&gt; &lt;tgt&gt; &lt;in&gt;'),
        ]),
        ('Monsters', None, [
            (('botdebug',), '[on|off] — Floating live decisions: overview and one tab per bot'),
            (('monsterdebug',), '[on|off] — Floating Monster Debug window: overview, inspector, '
                                'perception, combat, patrol (F7 in play)'),
            (('debugsounds',), '[on|off] — Play: draw each noise (gunfire, explosion, splash, '
                               'portal) as a fading disc on the floor, as far as monsters '
                               'can hear it and cut by walls; no argument switches it'),
            (('monster_kill', 'kill_monster'), '&lt;name&gt; — Instantly kill a named monster'),
            (('monster_revive',), '&lt;name&gt; — Restore a named monster to full health'),
            (('monster_revive_all',), '— Restore every monster in the level'),
            (('pick',), '— Play: freeze and click a monster, Deathmatch bot, door, mover or physics '
                        'prop; then kill, unkill, clone, debug (monsters), open, close (doors), fire '
                        '(movers) or freeze, unfreeze, save (physics props: save makes where it is '
                        'its place in the map). They '
                        'happen when the console closes; pick again, Esc or a click on empty space resumes. A picked bot '
                        'shows its fuzzy-logic state, health, armour, ammo, desired item, target, '
                        'route, hearing and sidestep in a panel'),
        ]),
        ('Visibility &amp; Tint', None, [
            (('hide',), '&lt;name&gt; — Hide a brush or entity'),
            (('show',), '&lt;name&gt; — Show a hidden brush or entity'),
            (('tint',), "&lt;name&gt; &lt;R&gt; &lt;G&gt; &lt;B&gt; — Set tint colour (0-255) or 'clear'"),
        ]),
        ('Rendering', None, [
            (('ss',), '— Toggle split-screen mode (F9)'),
            (('showglasses',), '[on|off|toggle] — Show or hide the player glasses billboards (Play Mode only)'),
            (('r_list',), '— Show all current render settings'),
            (('r_info',), '— Detailed renderer status (same as r_list)'),
            (('r_renderer',), '[name] — List the registered renderers, or switch to one live'),
            (('r_presentation',), '[reset] — Frame timings of the 3D view and the native kiosk '
                                  'window, recorded alike, to compare the two'),
            (('r_nativekiosk',), '[on|off|toggle] — Kiosk mode on a native window of its own '
                                 '([Kiosk] native_surface; on by default)'),
            (('r_wireframe', 'wireframe'), '[on|off] — Wireframe display (the Display box); '
                                           'off returns to the previous mode'),
            (('r_shadows', 'shadows'), '— Toggle shadows'),
            (('r_waterquality', 'waterquality'), "[cheap|expensive] — Debug cap: cheap forces all water "
                                                 "cheap; expensive lets each brush's High quality decide"),
            (('r_vsync', 'vsync'), '— Toggle VSync (saved to settings)'),
            (('r_clearcolor',), 'r g b — Set background colour (the fog colour: r_fogcolor)'),
        ]),
        ('View Distance &amp; Far-Plane Fog',
         '<i>Fog always reaches full opacity before the clip, so pulling the view '
         'distance in never makes geometry pop. Fire these from a logic_command '
         'entity to drive them from the I/O system.</i>', [
            (('r_viewdistance', 'viewdistance', 'r_culldistance', 'culldistance',
              'r_cullfogdist', 'cullfogdist', 'r_cullfogdistance', 'cullfogdistance',
              'farplane'), '&lt;units&gt; — Max render/cull/fog distance'),
            (('r_distancefog', 'distancefog'), '[on|off] — Toggle far-plane fog'),
            (('r_fogdistance', 'fogdistance', 'fogdist'), '&lt;start&gt; &lt;end&gt; | auto — '
                                                          'Where fog ramps up and goes opaque'),
            (('r_fogstart', 'fogstart'), '&lt;units&gt; | auto — Where fog begins'),
            (('r_fogend', 'fogend'), '&lt;units&gt; | auto — Where fog is fully opaque'),
            (('r_fogdensity', 'fogdensity'), '&lt;value&gt; — 0 = linear ramp; higher thickens the near half'),
            (('r_fogcolor', 'r_fogcolour', 'fogcolor', 'fogcolour'), '&lt;R&gt; &lt;G&gt; &lt;B&gt; — '
                                                                     'Fog colour, and the sky behind it'),
            (('r_ambient', 'ambient'), '&lt;level&gt; | &lt;R&gt; &lt;G&gt; &lt;B&gt; | off — '
                                       'Global omnidirectional light (no entity added)'),
            (('skycycle', 'r_skycycle'), '[speed &lt;x&gt; | stage &lt;n&gt; | seek &lt;seconds&gt; | '
                                         'hold | go | restart] — Play: the map\'s sky cycle '
                                         '(time of day): where it is; speed it up, jump to a '
                                         'keyframe (2.5: half way from the third to the '
                                         'fourth), hold it or let it go on'),
        ]),
        ('Movement &amp; Physics', None, [
            (('physics',), 'on/off/toggle — Player movement physics'),
            (('phys_gravity',), '&lt;units/s²&gt; — Global dynamic-body gravity'),
            (('phys_timescale',), '&lt;multiplier&gt; — Dynamic-body simulation speed (0 pauses)'),
            (('phys_friction',), '&lt;multiplier&gt; — Global friction multiplier'),
            (('phys_damping',), '&lt;multiplier&gt; — Global damping multiplier'),
            (('phys_sleep',), 'on/off/toggle — Automatic body sleeping'),
            (('phys_info', 'phys'), '— Show global physics controls'),
            (('phys_reset',), '— Restore physics defaults'),
            (('phys_mode',), '[off|soma] — The Physics setting (saved): Off or Soma, from the next Play'),
            (('setpos', 'teleport'), 'x y z'),
            (('cam', 'camera'), "[overhead|fp] [seconds] — Tween between overhead &amp; first person "
                                "(e.g. 'cam 2')"),
        ]),
        ('Portals', None, [
            (('portal_list',), '— List all portals and their links'),
            (('portal_create',), '&lt;name1&gt; &lt;name2&gt; [x y z] — Create a linked portal pair'),
            (('portal_link',), '&lt;name&gt; &lt;target&gt; — Link an existing portal to another'),
            (('portal_color',), '&lt;name&gt; &lt;R&gt; &lt;G&gt; &lt;B&gt; — Set rim color (0-255)'),
            (('portal_enable',), '&lt;name&gt; — Activate a portal'),
            (('portal_disable',), '&lt;name&gt; — Deactivate a portal'),
            (('portal_delete',), '&lt;name&gt; [and_pair] — Remove portal(s)'),
        ]),
        ('Debug', None, [
            (('sg',), '— Toggle spatial grid visualisation'),
            (('hitboxes',), "[1|0] — Outline monsters' actual hit spheres (pink)"),
            (('reflections',), '[1|0] — All screen-space reflections (water, wet decals) on or off'),
            (('decalfade',), '[distance] — How far wet decals reflect (default 1536; 0 = never)'),
            (('showcollision', 'collisionvis', 'collision', 'collisions'), '[on|off|mesh|aabb|all] — Collision wireframes '
                                                             '(AABB boxes yellow, mesh triangles cyan)'),
            (('god',), '— Toggle invincibility'),
            (('buddha',), '— Toggle buddha mode (health cannot go below 2)'),
            (('noclip',), '— Toggle noclip'),
            (('notarget',), '— Toggle notarget (monsters ignore the player)'),
            (('missing',), '[clear] — List every file asked for this session and not found '
                           '(kind, path, who wanted it, how often); '
                           '<b style="color:orange;">missing clear</b> forgets them, '
                           'so each is reported again'),
        ]),
    )

    def plugin_commands(self):
        """``{name: help_text}`` for the plugin commands the console would run.

        The same test :meth:`_dispatch_plugin_command` makes: a command of an
        enabled plugin (API 1.4.0), and not one a built-in command of the same
        name shadows -- :meth:`handle_command` tries :attr:`commands` first.
        """
        try:
            mgr = self._plugin_manager()
            registered = mgr.console_commands() if mgr is not None else {}
        except Exception:
            registered = {}
        return {name: str(entry.get("help", "") or "")
                for name, entry in registered.items()
                if name not in self.commands}

    def accepted_commands(self):
        """Every command name :meth:`handle_command` would run, sorted.

        Built-in commands and their aliases (one table, :attr:`commands`,
        whether or not they need Play Mode) and the plugin commands.
        """
        return sorted(set(self.commands) | set(self.plugin_commands()))

    def help_sections(self):
        """``help``'s content: ``[(title, intro, [(names, usage), ...])]``.

        :attr:`HELP_SECTIONS` with every name the dispatcher does not accept
        dropped, then an "Other Commands" section for any built-in command
        the table does not word, then the plugin commands.
        """
        accepted = set(self.commands)
        sections, worded = [], set()
        for title, intro, entries in self.HELP_SECTIONS:
            kept = []
            for names, usage in entries:
                names = tuple(n for n in names if n in accepted)
                if names:
                    kept.append((names, usage))
                    worded.update(names)
            if kept:
                sections.append((title, intro, kept))
        others = sorted(accepted - worded)
        if others:
            sections.append(('Other Commands', None, [((name,), '') for name in others]))
        plugin = self.plugin_commands()
        if plugin:
            sections.append(('Plugin Commands', None, [
                ((name,), f'— {html.escape(text, quote=False)}' if text else '')
                for name, text in sorted(plugin.items())
            ]))
        return sections

    def cmd_help(self, args):
        """help — List every command the console accepts (see help_sections)."""
        sep = '<span style="color:white;"> / </span>'
        lines = ['<i>Here is a full list of all available commands:</i><br><br>']
        for title, intro, entries in self.help_sections():
            if title:
                lines.append(f'<b style="color:cyan;">=== {title} ===</b><br>')
            if intro:
                lines.append(f'{intro}<br>')
            for names, usage in entries:
                label = sep.join(f'<b style="color:orange;">{name}</b>' for name in names)
                lines.append(f'{label} {usage}<br>' if usage else f'{label}<br>')
        debug_log("Info", "\n".join(lines))

    # ===================================================================
    # HELPER: Get renderer safely
    # ===================================================================
    def _get_renderer(self):
        """Return the active renderer owned by the 3D view."""
        return self.main_window.view_3d.renderer

    def _get_io_manager(self):
        """Return the I/O manager owned by the active logic thread."""
        logic_thread = self.main_window.view_3d.logic_thread
        return logic_thread.io_manager if logic_thread is not None else None

    # ===================================================================
    # RENDER COMMANDS
    # ===================================================================

    def cmd_render_list(self, args):
        """Show all current render settings in a clean table."""
        renderer = self._get_renderer()
        if not renderer:
            return

        lines = ["<b>=== Current Render Settings ===</b><br>"]

        def add_line(name, value):
            lines.append(f"<b>{name}:</b> {value}")

        # Only the renderer-independent settings of the Renderer contract;
        # anything else is the active renderer's own business.
        add_line("Renderer", self.main_window.view_3d.renderer_mode)
        add_line("Display", self.main_window.display_mode_combobox.currentText())
        add_line("Shadows", "ON" if renderer.shadows_enabled else "OFF")
        add_line("Water quality cap",
                 "per brush" if renderer.water_quality == 'expensive'
                 else "cheap (all water)")

        # View distance and the far-plane fog that hides its clip.
        vd = self.main_window.view_3d.view_distance
        if vd is not None:
            lines.append("<b>--- View Distance &amp; Fog ---</b>")
            for name, value in vd.describe():
                add_line(name, value)

        debug_log("Info", "<br>".join(lines))

    def cmd_render_info(self, args):
        """Detailed renderer status"""
        self.cmd_render_list(args)

    def cmd_native_kiosk(self, args):
        """``r_nativekiosk [on|off|toggle]``: [Kiosk] native_surface -- kiosk
        mode presented on a native window of its own rather than through the
        3D view. Saved to settings.ini; in kiosk mode it switches now.
        Without an argument, says which is set and which is presenting."""
        window = self.main_window
        word = args.strip().lower()
        current = window.kiosk_native_surface_enabled()
        wanted = {'': None, 'on': True, '1': True, 'true': True, 'off': False, '0': False,
                  'false': False, 'toggle': not current}.get(word, 'bad')
        if wanted == 'bad':
            debug_log("Error", "Usage: r_nativekiosk [on|off|toggle]")
            return
        if wanted is not None:
            window.set_kiosk_native_surface(wanted)
        enabled = window.kiosk_native_surface_enabled()
        presenting = window.view_3d._native_surface is not None
        debug_log("Info", "Native kiosk presentation: %s%s" % (
            "on" if enabled else "off",
            "" if not getattr(window, 'is_kiosk_mode', False) else
            (" (presenting on the native window)" if presenting
             else " (presenting on the 3D view)")))

    def cmd_presentation(self, args):
        """``r_presentation [reset]``: per-frame interval, paintGL and
        presentation times of whichever path presented -- the 3D view (Qt
        composes its framebuffer into the window) or the native kiosk window
        ([Kiosk] native_surface) -- recorded the same way, to compare them."""
        stats = self.main_window.view_3d.presentation_stats
        if args.strip().lower() == 'reset':
            stats.clear()
            debug_log("Info", "Presentation timings cleared")
            return
        for line in stats.report().splitlines():
            debug_log("Info", line)

    def cmd_renderer(self, args):
        """List the registered renderers, or switch to one: ``r_renderer [name]``.

        Names match case-insensitively. The swap is live (editor or play) and
        keeps the current renderer if the new one fails to start.
        """
        view = self.main_window.view_3d
        names = available_renderers()
        wanted = args.split()[0] if args.split() else ""
        if not wanted:
            listing = ", ".join(
                f"<b>{name}</b> (active)" if name == view.renderer_mode else name
                for name in names)
            debug_log("Info", f"Renderers: {listing}")
            return
        # A renderer's other name counts too: Classic is Forward.
        from engine.renderer import renderer_aliases
        ALIASES = renderer_aliases()
        alias = next((name for name in ALIASES if name.lower() == wanted.lower()), None)
        if alias is not None:
            wanted = canonical_name(alias)
        match = next((name for name in names if name.lower() == wanted.lower()), None)
        if match is None:
            others = ", ".join(f"{a} ({n})" for a, n in ALIASES.items())
            debug_log("Warning", f"No renderer '{wanted}'. Registered: {', '.join(names)}"
                                 + (f"; also {others}" if others else ""))
            return
        if view.switch_renderer(match):
            debug_log("Info", f"Renderer: {view.renderer_mode}")
        else:
            debug_log("Error", f"Renderer '{match}' failed to start; still using "
                               f"{view.renderer_mode}.")

    def cmd_render_wireframe(self, args):
        """Wireframe display: ``r_wireframe [on|off]``; no argument toggles.

        Drives the editor's Display box, so the two always agree: on selects
        "Wireframe", off returns to the mode that was showing before it
        ("Textured" if wireframe was already on when the session started).
        """
        combo = self.main_window.display_mode_combobox
        current = combo.currentText()
        word = args.split()[0].lower() if args.split() else ""
        if word in ("1", "on", "true", "yes"):
            wanted = True
        elif word in ("0", "off", "false", "no"):
            wanted = False
        elif not word:
            wanted = current != "Wireframe"
        else:
            debug_log("Warning", "Usage: r_wireframe [on|off]")
            return
        if wanted:
            if current != "Wireframe":
                self._display_before_wireframe = current
            combo.setCurrentText("Wireframe")
        elif current == "Wireframe":
            combo.setCurrentText(self._display_before_wireframe or "Textured")
        debug_log("Info", f"Display: {combo.currentText()}")

    def cmd_render_shadows(self, args):
        renderer = self._get_renderer()
        if not renderer: return
        renderer.shadows_enabled = not renderer.shadows_enabled
        debug_log("Info", f"Shadows: {'ON' if renderer.shadows_enabled else 'OFF'}")

    def cmd_water_quality(self, args):
        """Debug cap on water quality: cheap / expensive (no argument toggles).

        Quality is a per-brush property ("High quality" on a water brush);
        ``cheap`` forces every brush cheap for this session, ``expensive``
        lets each brush choose. Never saved.
        """
        renderer = self._get_renderer()
        if not renderer: return
        current = renderer.water_quality
        if args:
            wanted = args.split()[0].lower()
            if wanted not in WATER_QUALITIES:
                debug_log("Warning", "Usage: waterquality [cheap|expensive]")
                return
        else:
            wanted = 'cheap' if current == 'expensive' else 'expensive'
        renderer.water_quality = wanted
        debug_log("Info", "Water quality: " + (
            "per brush" if wanted == 'expensive' else "cheap (all water)"))

    def cmd_render_vsync(self, args):
        config = self.main_window.config
        current = config.getboolean('Display', 'vsync', fallback=True)
        new_state = not current
        if not config.has_section('Display'):
            config.add_section('Display')
        config.set('Display', 'vsync', str(new_state))
        self.main_window.save_config()

        debug_log("Info", f"VSync: {'ON' if new_state else 'OFF'}")

    # ===================================================================
    # VIEW DISTANCE & FAR-PLANE FOG
    # -------------------------------------------------------------------
    # One camera setting (the view distance) and the fog that hides its far
    # plane. Everything here writes engine.view_distance.ViewDistance, which
    # the viewport, the renderer and the logic thread all hold by reference,
    # so a change is on screen on the next frame.
    #
    # These are renderer/camera controls, not world-streaming ones: they change
    # how much of the level is drawn and nothing about what is loaded, awake or
    # simulated.
    #
    # The I/O system reaches all of them through a logic_command entity
    # (RunCommand), so a trigger brush can raise the fog as the player enters a
    # valley without a line of Python.
    # ===================================================================

    def _get_view_distance(self):
        """The shared ViewDistance object, or None if the 3D view isn't up."""
        try:
            vd = self.main_window.view_3d.view_distance
        except AttributeError:
            vd = None
        if vd is None:
            debug_log("Error", "View distance not accessible (no 3D view).")
        return vd

    def _refresh_view(self):
        """Repaint the 3D view so a console change is visible immediately."""
        try:
            self.main_window.view_3d.update()
        except Exception:
            pass

    @staticmethod
    def _parse_color(parts):
        """Three numbers as an RGB triple in 0..1, or None if unparseable.

        Accepts either convention the rest of the console uses: 0-255 bytes
        (like ``tint`` and ``portal_color``) or 0.0-1.0 floats (like
        ``r_clearcolor``). Any component above 1.0 means the caller meant
        bytes — "200 180 140" is not a plausible float colour.
        """
        try:
            vals = [float(x) for x in parts]
        except ValueError:
            return None
        if len(vals) != 3:
            return None
        if max(vals) > 1.0:
            vals = [v / 255.0 for v in vals]
        return [max(0.0, min(1.0, v)) for v in vals]

    @staticmethod
    def _parse_switch(arg):
        """'on'/'off'/'toggle' (and the usual synonyms) -> True/False/None."""
        a = arg.strip().lower()
        if a in ('on', '1', 'true', 'yes', 'enable', 'enabled'):
            return True
        if a in ('off', '0', 'false', 'no', 'disable', 'disabled'):
            return False
        return None

    def _report_fog_band(self, vd):
        """Log the resolved fog band and where it sits against the far plane."""
        start, end = vd.resolve()
        debug_log("Info",
                  f"Fog: {start:.0f} \u2192 {end:.0f} (opaque), "
                  f"clip at {vd.far_plane:.0f}")

    def cmd_view_distance(self, args):
        """Set the camera cull/fog distance.

        The view-distance aliases all reach this same setter so console use,
        I/O-driven map logic and the editor spinner cannot diverge.
        """
        vd = self._get_view_distance()
        if vd is None:
            return
        arg = args.strip()
        if not arg:
            debug_log("Info", f"View distance: {vd.distance:.0f} units")
            self._report_fog_band(vd)
            return
        try:
            requested = float(arg)
        except ValueError:
            debug_log("Error", "Usage: r_viewdistance <units>")
            return
        # Go through MainWindow's authoritative setter. It refreshes the
        # renderer/logic state and keeps the bottom "Cull Dist" spinner aligned,
        # including when this command arrived from map I/O.
        self.main_window.set_cull_distance(requested)
        if abs(vd.distance - requested) > 0.5:
            debug_log("Warning",
                      f"View distance clamped to {vd.distance:.0f} units.")
        else:
            debug_log("Info", f"View distance: {vd.distance:.0f} units")
        self._report_fog_band(vd)

    def cmd_distance_fog(self, args):
        """r_distancefog [on|off] - far-plane fog (distinct from volumetric fog)."""
        vd = self._get_view_distance()
        if vd is None:
            return
        wanted = self._parse_switch(args) if args.strip() else None
        vd.fog_enabled = (not vd.fog_enabled) if wanted is None else wanted
        self._refresh_view()
        debug_log("Info", f"Distance fog: {'ON' if vd.fog_enabled else 'OFF'}")
        if not vd.fog_enabled:
            debug_log("Warning",
                      "With fog off, geometry will pop at the far plane "
                      f"({vd.far_plane:.0f} units).")

    def cmd_fog_distance(self, args):
        """r_fogdistance <start> <end> | <end> | auto - where fog ramps up."""
        vd = self._get_view_distance()
        if vd is None:
            return
        parts = args.split()
        if not parts:
            self._report_fog_band(vd)
            return
        if parts[0].lower() == 'auto':
            vd.fog_start = None
            vd.fog_end = None
            self._refresh_view()
            debug_log("Info", "Fog distance tracking the view distance again.")
            self._report_fog_band(vd)
            return
        try:
            values = [float(x) for x in parts[:2]]
        except ValueError:
            debug_log("Error", "Usage: r_fogdistance <start> <end> | <end> | auto")
            return
        if len(values) == 1:
            vd.fog_end = values[0]
        else:
            vd.fog_start, vd.fog_end = values[0], values[1]
        self._refresh_view()
        self._warn_if_clamped(vd, values)

    def _warn_if_clamped(self, vd, requested):
        """Say so when the fog band had to be moved to stay ahead of the clip."""
        start, end = vd.resolve()
        asked_end = requested[-1]
        if asked_end - end > 0.5:
            debug_log("Warning",
                      f"Fog end pulled back to {end:.0f}: it must go opaque "
                      f"before the {vd.far_plane:.0f} clip, or geometry pops.")
        self._report_fog_band(vd)

    def cmd_fog_start(self, args):
        """r_fogstart <units> | auto - where fog begins."""
        vd = self._get_view_distance()
        if vd is None:
            return
        arg = args.strip()
        if not arg:
            self._report_fog_band(vd)
            return
        if arg.lower() == 'auto':
            vd.fog_start = None
        else:
            try:
                vd.fog_start = float(arg)
            except ValueError:
                debug_log("Error", "Usage: r_fogstart <units> | auto")
                return
        self._refresh_view()
        self._report_fog_band(vd)

    def cmd_fog_end(self, args):
        """r_fogend <units> | auto - where fog becomes fully opaque."""
        vd = self._get_view_distance()
        if vd is None:
            return
        arg = args.strip()
        if not arg:
            self._report_fog_band(vd)
            return
        if arg.lower() == 'auto':
            vd.fog_end = None
            self._refresh_view()
            self._report_fog_band(vd)
            return
        try:
            asked = float(arg)
        except ValueError:
            debug_log("Error", "Usage: r_fogend <units> | auto")
            return
        vd.fog_end = asked
        self._refresh_view()
        self._warn_if_clamped(vd, [asked])

    def cmd_fog_density(self, args):
        """r_fogdensity <value> - 0 for a linear ramp, higher thickens the near half."""
        vd = self._get_view_distance()
        if vd is None:
            return
        arg = args.strip()
        if not arg:
            debug_log("Info", f"Fog density: {vd.fog_density:.4f}"
                              f"{'  (linear ramp)' if vd.fog_density <= 0.0 else ''}")
            return
        try:
            vd.fog_density = float(arg)
        except ValueError:
            debug_log("Error", "Usage: r_fogdensity <value>   (0 = linear ramp)")
            return
        self._refresh_view()
        debug_log("Info", f"Fog density: {vd.fog_density:.4f}")

    def cmd_fog_color(self, args):
        """r_fogcolor <r> <g> <b> - fog colour, and the colour of the sky behind it."""
        vd = self._get_view_distance()
        if vd is None:
            return
        parts = args.split()
        if not parts:
            r, g, b = vd.fog_color
            debug_log("Info", f"Fog color: [{r:.2f}, {g:.2f}, {b:.2f}]")
            return
        color = self._parse_color(parts)
        if color is None:
            debug_log("Error", "Usage: r_fogcolor <r> <g> <b>   (0-255 or 0.0-1.0)")
            return
        vd.fog_color = color
        self._refresh_view()
        r, g, b = vd.fog_color
        debug_log("Info", f"Fog color: [{r:.2f}, {g:.2f}, {b:.2f}] "
                          "(also the background past the far plane)")

    def cmd_ambient(self, args):
        """ambient <level> | <r> <g> <b> | off - global omnidirectional light.

        A level-wide Light entity in effect without one in the world: no
        position, no falloff, no shadows, nothing added to the map and nothing
        saved with it. Added on top of each shader's own baked ambient, so
        ``ambient 0`` restores exactly the stock look.
        """
        vd = self._get_view_distance()
        if vd is None:
            return
        parts = args.split()
        if not parts:
            r, g, b = vd.ambient
            debug_log("Info", f"Ambient light: [{r:.2f}, {g:.2f}, {b:.2f}]")
            return
        if parts[0].lower() in ('off', 'none'):
            vd.ambient = (0.0, 0.0, 0.0)
        elif len(parts) == 1:
            try:
                level = float(parts[0])
            except ValueError:
                debug_log("Error", "Usage: ambient <level> | <r> <g> <b> | off")
                return
            # A lone number above 1 is a 0-255 byte, matching _parse_color.
            vd.set_ambient_level(level / 255.0 if level > 1.0 else level)
        else:
            color = self._parse_color(parts[:3])
            if color is None:
                debug_log("Error", "Usage: ambient <level> | <r> <g> <b> | off")
                return
            vd.ambient = color
        self._refresh_view()
        r, g, b = vd.ambient
        debug_log("Info", f"Ambient light: [{r:.2f}, {g:.2f}, {b:.2f}]")

    def cmd_sky_cycle(self, args):
        """skycycle [speed <x> | stage <n> | seek <seconds> | hold | go | restart]

        The map's sky cycle (engine.sky_cycle), for previewing it: with no
        argument, where it is. ``speed 60`` runs an hour of it in a minute,
        ``stage 2.5`` jumps half way from the third keyframe to the fourth,
        ``hold`` freezes it and ``go`` lets it carry on. Play only."""
        if not self._require_play_mode('skycycle'):
            return
        logic = self.main_window.view_3d.logic_thread
        cycle = getattr(logic, 'sky_cycle_runtime', None)
        if cycle is None or not cycle.active:
            debug_log("Info", "This map has no sky cycle.")
            return
        parts = args.split()
        usage = "Usage: skycycle [speed <x> | stage <n> | seek <seconds> | hold | go | restart]"
        with logic._tick_lock:
            if parts:
                word = parts[0].lower()
                value = None
                if len(parts) > 1:
                    try:
                        value = float(parts[1])
                    except ValueError:
                        debug_log("Error", usage)
                        return
                    if not math.isfinite(value):
                        debug_log("Error", usage)
                        return
                if word == 'speed' and value is not None:
                    cycle.speed = max(0.0, min(10000.0, value))
                elif word == 'stage' and value is not None:
                    cycle.seek_stage(value)
                elif word == 'seek' and value is not None:
                    cycle.seek(value)
                elif word in ('hold', 'pause', 'freeze'):
                    cycle.held = True
                elif word in ('go', 'resume', 'run'):
                    cycle.held = False
                elif word == 'restart':
                    cycle.speed = 1.0
                    cycle.held = False
                    cycle.seek(0.0)
                else:
                    debug_log("Error", usage)
                    return
            debug_log("Info", cycle.status())

    # ===================================================================
    # EXISTING COMMANDS (unchanged)
    # ===================================================================

    def _require_play_mode(self, command_name):
        """Returns True if in Play Mode, else logs error and returns False."""
        if not self.main_window.view_3d.play_mode:
            debug_log("Error", f"Command '{command_name}' can only be used in Play Mode.")
            return False
        return True

    def cmd_list_entities(self, args):
        debug_log("Info", f"--- BRUSHES ({len(self.editor_state.brushes)}) ---")
        for i, b in enumerate(self.editor_state.brushes):
            name = b.get('name', f'unnamed_brush_{i}')
            typ = ("Gravity Volume" if b.get('is_gravity_volume') else "Trigger" if b.get('is_trigger')
                   else "Mover" if b.get('is_mover') else "Door" if b.get('is_door') else "Brush")
            debug_log("Info", f"  {name}  [{typ}]")

        debug_log("Info", f"--- THINGS ({len(self.editor_state.things)}) ---")
        for t in self.editor_state.things:
            name = t.properties.get('name', 'unnamed')
            typ = t.properties.get('type', 'unknown')
            debug_log("Info", f"  {name}  (type={typ})")

    def cmd_info(self, args):
        if not args:
            debug_log("Error", "Usage: ent <n>")
            return
        entity = self.editor_state.find_entity_by_name(args)
        if not entity:
            debug_log("Error", f"Entity '{args}' not found")
            return

        debug_log("Info", f"─── INFO: {args} ───")
        if isinstance(entity, dict):
            for k, v in list(entity.items())[:20]:
                if k != '_io_connections':
                    debug_log("Info", f"  {k}: {v}")
            conns = get_connections(entity) if IO_AVAILABLE else entity.get('_io_connections', [])
            if conns:
                debug_log("Info", "  I/O Connections:")
                for c in conns:
                    debug_log("Info", f"    {c.output_name} → {c.target_name}.{c.input_name}")
            else:
                debug_log("Info", "  No I/O connections")
        else:
            for k, v in entity.properties.items():
                debug_log("Info", f"  {k}: {v}")

    def cmd_fire(self, args):
        """ent_fire <entity_name> <input_name> [parameter]
        Fires an INPUT on an entity through the I/O system (runs the entity's
        registered input handler, exactly like a runtime connection would).
        Works in both Editor mode and Play Mode."""
        if not args:
            debug_log("Error", "Usage: ent_fire <entity_name> <input_name> [parameter]")
            return

        parts = args.split(maxsplit=2)
        if len(parts) < 2:
            debug_log("Error", "Usage: ent_fire <entity_name> <input_name> [parameter]")
            return

        entity_name = parts[0]
        input_name = parts[1]
        parameter = " ".join(parts[2:]) if len(parts) > 2 else ""

        entity = self.editor_state.find_entity_by_name(entity_name)
        if not entity:
            debug_log("Error", f"Entity '{entity_name}' not found.")
            return

        debug_log("Info", f"[ent_fire] {entity_name}.{input_name}({parameter})")

        # --- Primary path: dispatch through the play-mode IOManager, which runs
        #     the registered input handler (or the generic enable/disable/hide/…
        #     fallback) for this entity type — the same routing runtime
        #     connections use. ---
        io = None
        try:
            if (self.main_window.view_3d
                    and self.main_window.view_3d.logic_thread):
                io = self.main_window.view_3d.logic_thread.io_manager
        except Exception:
            io = None

        if io is not None:
            target_id = (entity.properties.get('id', '')
                         if hasattr(entity, 'properties')
                         else entity.get('id', ''))
            try:
                with self._io_dispatch_lock():
                    io._execute_input(entity_name, input_name, parameter,
                                      "console", target_id=target_id)
                debug_log("Info", f"✓ Fired input '{input_name}' on '{entity_name}'")
            except Exception as e:
                debug_log("Error", f"ent_fire failed: {e}")
            return

        # --- Editor mode (no active play session): entities implementing
        #     on_input() can still handle inputs directly (e.g. LevelChanger). ---
        if hasattr(entity, 'on_input') and callable(entity.on_input):
            try:
                success = entity.on_input(input_name, parameter)
                if success:
                    debug_log("Info", f"✓ Input '{input_name}' handled (editor mode)")
                else:
                    debug_log("Warning", f"Input '{input_name}' was not handled")
            except Exception as e:
                debug_log("Error", f"Exception in {entity.__class__.__name__}.on_input(): {e}")
        else:
            debug_log("Warning",
                      f"'{entity_name}' inputs require Play Mode "
                      f"(no active I/O manager in the editor).")

    def cmd_trigger(self, args):
        if not args:
            debug_log("Error", "Usage: trigger <entity>")
            return

        entity_name = args.strip()
        entity = self.editor_state.find_entity_by_name(entity_name)
        if not entity:
            debug_log("Error", f"Entity '{entity_name}' not found")
            return

        # Brush-based toggle
        if isinstance(entity, dict) and (entity.get('is_door') or entity.get('is_mover')):
            debug_log("Info", f"🔄 Toggling {entity_name}")
            io = self._get_io_manager()
            if io:
                with self._io_dispatch_lock():
                    io._execute_input(entity_name, "Toggle", "", "console")
            return

        # Generic entity fallback
        debug_log("Info", f"Triggering {entity_name}")
        self.cmd_fire(f"{entity_name} Trigger")

    def cmd_send_input(self, args):
        if not IO_AVAILABLE or len(args.split()) < 2:
            debug_log("Error", "Usage: send <entity> <input> [param]")
            return
        parts = args.split()
        entity_name = parts[0]
        input_name = parts[1]
        param = " ".join(parts[2:]) if len(parts) > 2 else ""
        entity = self.editor_state.find_entity_by_name(entity_name)
        if entity:
            io = self._get_io_manager()
            if io:
                with self._io_dispatch_lock():
                    io._execute_input(entity_name, input_name, param, "console")
            debug_log("Info", f"Sent input '{input_name}' to {entity_name}")
        else:
            debug_log("Error", f"Entity '{entity_name}' not found")

    def cmd_toggle(self, args):
        if not args:
            debug_log("Error", "Usage: toggle <entity>")
            return
        self.cmd_send_input(f"{args} Toggle")

    def cmd_set_property(self, args):
        parts = args.split(maxsplit=2)
        if len(parts) < 3:
            debug_log("Error", "Usage: setprop <entity> <key> <value>")
            return
        name, key, value = parts
        entity = self.editor_state.find_entity_by_name(name)
        if not entity:
            debug_log("Error", f"Entity '{name}' not found")
            return

        props = entity if isinstance(entity, dict) else entity.properties
        # The console hands over text, and every flag is read as bool(value):
        # stored as the string "false", `setprop door hidden false` hid it.
        current = props.get(key)
        if (current is None or isinstance(current, bool)) and \
                value.strip().lower() in ('true', 'false'):
            value = value.strip().lower() == 'true'

        self.main_window.save_state()
        if key == 'hidden' and isinstance(value, bool):
            # As hide/show: parking-aware, and a brush's collision follows.
            self._set_hidden(entity, value)
        elif key == 'disabled' and isinstance(value, bool):
            set_authored_flag(entity, 'disabled', value)
        else:
            props[key] = value
        touch(entity)
        if key in ('active', 'portal_target', 'name') and \
                isinstance(entity, Portal):
            # Linked portals share one active state: this portal's spreads
            # to every portal it is (now) linked to.
            sync_group_to(entity, self.editor_state.things)

        debug_log("Info", f"Set {name}.{key} = {value}")
        # A name, id or portal target is indexed by the running logic thread.
        self._rebuild_logic_entity_caches()

    def cmd_get_property(self, args):
        parts = args.split()
        if len(parts) != 2:
            debug_log("Error", "Usage: getprop <entity> <key>")
            return
        name, key = parts
        entity = self.editor_state.find_entity_by_name(name)
        if not entity:
            debug_log("Error", f"Entity '{name}' not found")
            return

        if isinstance(entity, dict):
            val = entity.get(key, "<not found>")
        else:
            val = entity.properties.get(key, "<not found>")
        debug_log("Info", f"{name}.{key} = {val}")

    def cmd_list_outputs(self, args):
        if not args:
            debug_log("Error", "Usage: outputs <entity>")
            return
        entity = self.editor_state.find_entity_by_name(args)
        if entity:
            typ = get_entity_type_for_io(entity) if IO_AVAILABLE else "unknown"
            outs = get_output_names(typ) if IO_AVAILABLE else ["(I/O not loaded)"]
            debug_log("Info", f"Outputs for {args}: {', '.join(outs)}")
        else:
            debug_log("Error", f"Entity '{args}' not found")

    def cmd_list_inputs(self, args):
        if not args:
            debug_log("Error", "Usage: inputs <entity>")
            return
        entity = self.editor_state.find_entity_by_name(args)
        if entity:
            typ = get_entity_type_for_io(entity) if IO_AVAILABLE else "unknown"
            ins = get_input_names(typ) if IO_AVAILABLE else ["(I/O not loaded)"]
            debug_log("Info", f"Inputs for {args}: {', '.join(ins)}")
        else:
            debug_log("Error", f"Entity '{args}' not found")

    def cmd_connect_io(self, args):
        parts = args.split()

        if len(parts) < 4:
            debug_log("Error", "Usage: connect <source> <o> <target> <input> [delay] [param]")
            return

        src, outp, tgt, inp = parts[:4]

        # --- Safe delay parsing ---
        delay = 0.0
        if len(parts) > 4:
            try:
                delay = float(parts[4])
            except ValueError:
                debug_log("Error", f"Invalid delay '{parts[4]}' (must be a number)")
                return

        # --- Parameter ---
        param = " ".join(parts[5:]) if len(parts) > 5 else ""

        # --- Resolve source ---
        source_ent = self.editor_state.find_entity_by_name(src)
        if not source_ent:
            debug_log("Error", f"Source '{src}' not found")
            return

        # --- Resolve target (prevents silent broken connections) ---
        target_ent = self.editor_state.find_entity_by_name(tgt)
        if not target_ent:
            debug_log("Warning", f"Target '{tgt}' not found (connection will still be created)")

        # --- Create connection ---
        # Aimed by UUID as well as by name when the target exists, as the
        # editor's I/O panel does, so a later rename does not break it.
        if target_ent is None:
            target_id = ""
        elif isinstance(target_ent, dict):
            target_id = target_ent.get('id', '') or ''
        else:
            target_id = getattr(target_ent, 'properties', {}).get('id', '') or ''
        try:
            conn = OutputConnection(outp, tgt, inp, param, delay,
                                    fire_once=False, target_id=target_id)
        except Exception as e:
            debug_log("Error", f"Failed to create connection: {e}")
            return

        # --- Attach connection safely ---
        # Thing.add_output_connection takes the connection's fields, not a
        # connection, so passing one failed for every entity; add_connection
        # stores it on a brush or a Thing alike and bumps the I/O revision.
        if not isinstance(source_ent, dict) and not hasattr(source_ent, 'properties'):
            debug_log("Error", f"Source '{src}' cannot store IO connections")
            return
        # --- Checkpoint first: undo restores the state before the change ---
        try:
            self.main_window.save_state()
        except Exception as e:
            debug_log("Warning", f"Could not checkpoint before connecting: {e}")
        try:
            add_connection(source_ent, conn)
        except Exception as e:
            self.editor_state.discard_last_checkpoint()
            debug_log("Error", f"Failed to attach connection: {e}")
            return

        # --- Final log ---
        debug_log(
            "Info",
            f"Connected {src}.{outp} → {tgt}.{inp}"
            + (f" (delay={delay})" if delay else "")
            + (f" param='{param}'" if param else "")
        )

    def cmd_disconnect_io(self, args):
        """disconnect <source> [output] [target] [input]
        Removes I/O connections from <source>. With no extra filters it removes
        every connection on the source; otherwise it removes only the ones that
        match each filter supplied (all comparisons are case-insensitive)."""
        if not IO_AVAILABLE:
            debug_log("Error", "I/O system not available")
            return

        parts = args.split()
        if not parts:
            debug_log("Error", "Usage: disconnect <source> [output] [target] [input]")
            return

        src = parts[0]
        f_out = parts[1] if len(parts) > 1 else None
        f_tgt = parts[2] if len(parts) > 2 else None
        f_inp = parts[3] if len(parts) > 3 else None

        source_ent = self.editor_state.find_entity_by_name(src)
        if not source_ent:
            debug_log("Error", f"Source '{src}' not found")
            return

        conns = get_connections(source_ent)
        if not conns:
            debug_log("Info", f"'{src}' has no I/O connections")
            return

        def matches(c):
            if f_out and c.output_name.lower() != f_out.lower():
                return False
            if f_tgt and c.target_name.lower() != f_tgt.lower():
                return False
            if f_inp and c.input_name.lower() != f_inp.lower():
                return False
            return True

        remaining = [c for c in conns if not matches(c)]
        removed = len(conns) - len(remaining)
        if removed == 0:
            debug_log("Warning", f"No matching connections on '{src}'")
            return

        try:
            self.main_window.save_state()
        except Exception as e:
            debug_log("Warning", f"Could not checkpoint before disconnecting: {e}")
        set_connections(source_ent, remaining)

        debug_log("Info", f"Removed {removed} connection(s) from '{src}'")

    # ===================================================================
    # PICK: freeze, click something in the world, act on it
    # ===================================================================

    #: The world-pause owner `pick` holds from the moment it starts until the
    #: console closes (or Esc, or `pick` again): no pause message is shown.
    PICK_PAUSE = "console_pick"
    #: What each kind of picked object takes.
    PICK_COMMANDS = {
        'monster': ('kill', 'unkill', 'clone', 'debug'),
        'door': ('open', 'close'),
        'mover': ('fire',),
        'physics': ('freeze', 'unfreeze', 'save', 'clone'),
        'thing': ('clone',),
    }
    PICK_VERBS = frozenset(v for verbs in PICK_COMMANDS.values() for v in verbs)
    #: How far from the original a `clone` is put, in world units.
    PICK_CLONE_OFFSET = 32.0

    def _pick_state(self):
        """The running pick (``{'target', 'queue'}``), or None; a pick left
        behind by a Play that ended is dropped here."""
        pick = getattr(self, '_pick', None)
        if pick is not None and not self._in_play_mode():
            self.reset_pick()
            return None
        return pick

    @property
    def pick_selected(self):
        """What `pick` has selected and is waiting to act on, or None."""
        pick = self._pick_state()
        return pick['target'] if pick is not None else None

    def pick_kind(self, target):
        """'monster', 'door', 'mover', 'physics' (a body) or 'thing'."""
        if isinstance(target, dict):
            return 'door' if target.get('is_door') else 'mover'
        from editor.things import Monster
        if isinstance(target, Monster):
            return 'monster'
        world = self._get_physics_world()
        if world is not None and world.get_body(target) is not None:
            return 'physics'
        return 'thing'

    @staticmethod
    def _pick_uuid(target):
        if isinstance(target, dict):
            return str(target.get('id') or '')
        return str((getattr(target, 'properties', {}) or {}).get('id') or '')

    def cmd_pick(self, args):
        """pick — freeze the world and click a monster, door, mover or physics prop; type
        what to do to it; it happens when the console closes."""
        if not self._in_play_mode():
            debug_log("Error", "pick works in Play: start Play first")
            return
        if self._pick_state() is not None:
            self.end_pick()             # `pick` again: resume
            return
        view = self.main_window.view_3d
        logic = view.logic_thread
        self._pick = {'target': None, 'queue': []}
        # Our own pause, held through the click and the typing: no pause menu.
        if logic is not None:
            logic.session_runtime.set_world_paused(self.PICK_PAUSE, True)
        armed = self.main_window.begin_actor_pick(
            on_pick=self._picked, brushes=True, verb="Pick",
            on_cancel=self.reset_pick, on_miss=self._pick_missed)
        if not armed:
            self.reset_pick()
            debug_log("Error", "pick: nothing to pick from")
            return
        debug_log("Info", "pick: click a monster, door, mover or physics prop (Esc cancels)")

    def _pick_missed(self):
        """A click on nothing: say so; the pick stays armed."""
        debug_log("Info", "pick: no bot there -- click a bot, monster, door, mover or physics prop (Esc cancels)")

    def pick_clicked(self, target):
        """A click in Play once something is selected: on empty space
        (*target* None) the pick closes and the world resumes, as `pick`
        again or Escape does; on another actor, door or mover, that is
        selected instead."""
        if self._pick_state() is None:
            return
        if target is None:
            self.end_pick()
        else:
            self._picked(target)

    def _picked(self, target):
        pick = self._pick_state()
        if pick is None:
            return
        pick['target'] = target
        kind = self.pick_kind(target)
        from engine.view_picking import pick_label
        name, uuid = pick_label(target), self._pick_uuid(target)
        commands = self.PICK_COMMANDS[kind]
        words = ", ".join(commands[:-1]) + (" or " if len(commands) > 1 else "") + commands[-1]
        view = self.main_window.view_3d
        view.console_pick_label = (name, uuid, words)
        view.io_links.show_links(target, self._pick_io_links(target))
        try:
            self.main_window.set_selected_objects([target])
        except Exception:
            pass
        view.update()
        debug_log("Info", f"pick: selected {kind} '{name}' (UUID {uuid or 'none'}): "
                          f"type {words}; it happens when the console closes")

    def _pick_io_links(self, target):
        """The I/O wires into and out of *target*, resolved once, when it is
        picked: its outputs' targets through the running I/O manager's own
        finders (as a wire firing now would find them), the wires into it from
        the scene's cached reverse index."""
        from editor.io_system import resolve_entity_links
        state = self.editor_state
        world = getattr(self.main_window.view_3d.logic_thread, 'world_runtime', None)
        try:
            return resolve_entity_links(
                target, state.brushes, state.things,
                find_by_id=world.find_entity_by_id if world else None,
                find_by_name=world.find_entity_by_name if world else None,
                find_group=world.find_group_members if world else None)
        except Exception as exc:
            debug_log("Error", f"pick: could not resolve I/O links: {exc}")
            return []

    def _queue_pick(self, verb):
        pick = self._pick_state()
        target = pick['target']
        if target is None:
            debug_log("Error", f"pick: click something first, then type '{verb}'")
            return
        kind = self.pick_kind(target)
        if verb not in self.PICK_COMMANDS[kind]:
            debug_log("Error", f"pick: a {kind} takes {', '.join(self.PICK_COMMANDS[kind])}, "
                               f"not '{verb}'")
            return
        pick['queue'].append(verb)
        from engine.view_picking import pick_label
        debug_log("Info", f"pick: '{verb}' {pick_label(target)} when the console closes")

    def play_console_closed(self):
        """The in-game console closed: once something is selected, that ends
        the pick -- the world resumes and what was typed happens."""
        pick = self._pick_state()
        if pick is not None and pick['target'] is not None:
            self.end_pick()

    def end_pick(self):
        """Resume the world and carry out what was typed, in order."""
        pick = self._pick_state()
        if pick is None:
            return
        self.reset_pick()
        for verb in pick['queue']:
            try:
                self._do_pick(verb, pick['target'])
            except Exception as exc:
                debug_log("Error", f"pick: '{verb}' failed: {exc}")
        if pick['queue']:
            self.main_window.update_all_ui()

    def reset_pick(self):
        """Drop the pick without doing anything: the label goes, the world's
        pause is released and an armed click is disarmed."""
        if getattr(self, '_pick', None) is None:
            return
        self._pick = None
        view = getattr(self.main_window, 'view_3d', None)
        if view is None:
            return
        view.console_pick_label = None
        view.io_links.clear()
        logic = view.logic_thread
        if logic is not None:
            logic.session_runtime.set_world_paused(self.PICK_PAUSE, False)
        if getattr(view, '_actor_pick', None) is not None:
            view.picking.cancel_actor_pick()        # its on_cancel finds no pick
        elif view.play_mode and not view.console_overlay_active:
            view._capture_play_cursor()
        view.update()

    def _do_pick(self, verb, target):
        from engine.view_picking import pick_label
        name = pick_label(target)
        if verb == 'kill':
            self._kill_monster(target)
        elif verb == 'unkill':
            self._revive_monster(target)
            self._reset_monster_ai_states([target])
        elif verb == 'clone':
            self._clone_picked(target)
            return
        elif verb in ('freeze', 'unfreeze', 'save'):
            self._pick_physics(verb, target, name)
            return
        elif verb == 'debug':
            from editor.monster_debug import show_monster_debug
            show_monster_debug(self.main_window, focus=target)
        elif verb in ('open', 'close', 'fire'):
            # A mover starts on its Open input (start_on, forward).
            io_input = 'open' if verb == 'fire' else verb
            io = self._get_io_manager()
            if io is None:
                debug_log("Error", f"pick: no I/O system to {verb} '{name}'")
                return
            with self._io_dispatch_lock():
                io._deliver_input(target, name, io_input, "", None, "", "")
        debug_log("Info", f"pick: {verb} '{name}'")

    def _pick_physics(self, verb, target, name):
        """freeze / unfreeze / save a picked physics Prop."""
        logic = self.main_window.view_3d.logic_thread
        props = logic.prop_runtime
        with self._io_dispatch_lock():
            if verb == 'freeze':
                done = props.freeze(target)
                said = (f"froze '{name}' where it is until Play stops" if done
                        else f"'{name}' has no physics body to freeze")
            elif verb == 'unfreeze':
                done = props.unfreeze(target)
                said = f"let '{name}' go" if done else f"'{name}' is not frozen"
            else:
                self.main_window.save_play_placement(target)
                x, y, z = (round(float(v)) for v in target.pos)
                said = (f"'{name}' saved at ({x}, {y}, {z}): the map has unsaved "
                        "changes")
        debug_log("Info", f"pick: {said}")

    def _clone_picked(self, target):
        """A copy of *target* PICK_CLONE_OFFSET units away, with its own UUID
        and name, in the running world for this Play session."""
        taken = set(self.editor_state.get_all_entity_names())
        clone = target.duplicate(existing_names=taken)
        clone.pos = [float(target.pos[0]) + self.PICK_CLONE_OFFSET,
                     float(target.pos[1]), float(target.pos[2])]
        logic = self.main_window.view_3d.logic_thread
        with self._io_dispatch_lock():
            if logic is not None:
                logic.session_runtime.add_session_thing(clone)
            else:
                self.editor_state.things.append(clone)
        props = clone.properties
        debug_log("Info", f"pick: cloned '{target.name}' as '{props.get('name')}' "
                          f"(UUID {props.get('id')})")

    def cmd_spawn(self, args):
        if not args:
            debug_log("Error", "Usage: spawn prop health 25   or   spawn light   or   spawn playerstart [name]")
            return
        parts = args.split()
        spawn_type = parts[0].lower()

        # Simple counter to guarantee unique names across spawns
        if not hasattr(self, '_spawn_counter'):
            self._spawn_counter = 0
        self._spawn_counter += 1

        if spawn_type == "prop":
            if len(parts) < 2:
                debug_log("Error", "Usage: spawn prop <health|ammo|gun1|gun2|gun3|custom1|custom2|key> [value]")
                return
            item = parts[1]
            value = parts[2] if len(parts) > 2 else "25"
            collect_type = "item" if item in ITEM_IDS else item

            # A collectible is a prop_physics: Prop() hands one back when
            # asked for collect_enabled (a plain Prop is scenery). Collision
            # off, it keeps still where it is spawned.
            new_prop = Prop(pos=[0, 0, 0], properties={
                'carry_enabled': False, 'collect_enabled': True,
                'no_collision': True})
            new_prop.properties['collect_type'] = collect_type
            new_prop.properties['collect_value'] = value
            new_prop.properties['name'] = f"Prop_{item}_{self._spawn_counter}"
            if collect_type == "item":
                new_prop.properties['collect_item'] = item
                new_prop.properties['sprite_path'] = (
                    self.editor_state.item_definitions.definition(item)['world_sprite'])
            elif collect_type == "health":
                new_prop.properties['sprite_path'] = "assets/sprites/health.png"
            elif collect_type == "key":
                new_prop.properties['sprite_path'] = new_prop.get_key_sprite_path(
                    new_prop.properties.get('collect_key_name', new_prop.DEFAULT_KEY_NAME))
            self.main_window.save_state()
            self.editor_state.things.append(new_prop)
            debug_log("Info", f"Spawned Prop collection: {item} (value={value}) named '{new_prop.properties['name']}'")
            self.main_window.update_all_ui()

        elif spawn_type == "light":
            new_light = Light(pos=[0, 100, 0])
            new_light.properties['name'] = f"Light_{self._spawn_counter}"
            self.main_window.save_state()
            self.editor_state.things.append(new_light)
            debug_log("Info", f"Spawned light at [0, 100, 0] named '{new_light.properties['name']}'")
            self.main_window.update_all_ui()

        elif spawn_type == "levelchanger":
            new_changer = LevelChanger(pos=[0, 40, 0])
            new_changer.properties['name'] = f"LevelChanger_{self._spawn_counter}"
            new_changer.properties['target_map'] = "Simple_Map_Test.json"
            self.main_window.save_state()
            self.editor_state.things.append(new_changer)
            debug_log("Info", f"Spawned LevelChanger at [0, 40, 0] named '{new_changer.properties['name']}'")
            self.main_window.update_all_ui()

        elif spawn_type in ("playerstart", "player_start", "start"):
            self._spawn_player_start(parts[1] if len(parts) > 1 else None)

        else:
            debug_log("Error", f"Unknown spawn type '{spawn_type}'. "
                               "Try: prop, light, levelchanger or playerstart")

    def _spawn_player_start(self, name=None):
        """``spawn playerstart [name]``: a PlayerStart on the floor just ahead
        of the editor camera, as other added objects go, and never in the
        ground (editor/placement.py standing_feet). The editor makes the first
        start in a map its primary one."""
        from engine.constants import PLAYER_HULL_SIZE
        from editor.placement import standing_feet
        window = self.main_window
        view = getattr(window, 'view_3d', None)
        if getattr(view, 'play_mode', False):
            debug_log("Error", "A PlayerStart is placed in the editor: stop Play first")
            return
        try:
            x, floor_y, z = window.placement_position()
        except Exception:
            x, floor_y, z = 0.0, 0.0, 0.0
        height = PLAYER_HULL_SIZE[1]
        feet = standing_feet(x, z, floor_y, height, self.editor_state.brushes,
                             terrain=getattr(window, 'terrain', None))
        start = PlayerStart(pos=[float(x), feet + height / 2.0, float(z)])
        if name:
            start.properties['name'] = name
        window.save_state()
        self.editor_state.things.append(start)
        if hasattr(window, 'set_selected_objects'):
            window.set_selected_objects([start])
        pos = [round(v, 1) for v in start.pos]
        debug_log("Info", f"Spawned PlayerStart '{start.properties.get('name', '')}' at {pos} "
                          f"(feet at {round(feet, 1)})")
        window.update_all_ui()

    @staticmethod
    def _normalise_delete_type(value):
        """Normalise an entity type for `delete all <type>` matching."""
        return "".join(ch for ch in str(value).lower() if ch.isalnum())

    def _entities_of_type(self, type_name):
        """Return every scene entity whose class or serialized type matches."""
        wanted = self._normalise_delete_type(type_name)
        if not wanted:
            return []

        matches = []
        for brush in self.editor_state.brushes:
            effective = (
                'gravityvolume' if brush.get('is_gravity_volume')
                else 'trigger' if brush.get('is_trigger')
                else 'mover' if brush.get('is_mover')
                else 'door' if brush.get('is_door')
                else brush.get('type', '')
            )
            if (
                self._normalise_delete_type(effective) == wanted
                or (wanted == 'gravity' and brush.get('is_gravity_volume'))
                or self._normalise_delete_type(brush.get('type', '')) == wanted
                or self._normalise_delete_type(brush.get('classname', '')) == wanted
            ):
                matches.append(brush)

        for thing in self.editor_state.things:
            properties = getattr(thing, 'properties', {}) or {}
            if (
                self._normalise_delete_type(type(thing).__name__) == wanted
                or self._normalise_delete_type(properties.get('type', '')) == wanted
            ):
                matches.append(thing)

        return matches

    def _remove_entities(self, entities):
        """Remove already-resolved entities using the normal console deletion path."""
        entities = [entity for entity in entities if (
            (isinstance(entity, dict) and entity in self.editor_state.brushes)
            or (not isinstance(entity, dict) and entity in self.editor_state.things)
        )]
        if not entities:
            return 0

        self.main_window.save_state()
        deleted_brush = False

        # The scene mutation and all derived runtime-cache updates must be
        # one atomic operation while Play Mode is running.
        view = self.main_window.view_3d
        logic = view.logic_thread if view is not None else None
        context = logic._tick_lock if logic is not None else contextlib.nullcontext()
        with context:
            for entity in entities:
                if isinstance(entity, dict):
                    self.editor_state.brushes.remove(entity)
                    deleted_brush = True
                else:
                    self.editor_state.things.remove(entity)

            if logic is not None:
                self._rebuild_logic_entity_caches()
                if deleted_brush:
                    logic.collision_runtime.mark_dirty()

        self.main_window.update_all_ui()
        return len(entities)

    def _confirm_bulk_delete(self, entities, type_name):
        """Ask before deleting a whole entity type."""
        display_names = {
            "trigger": "Trigger",
            "mover": "Mover",
            "door": "Door",
            "pathnode": "PathNode",
            "logiccamera": "LogicCamera",
            "logiccommand": "LogicCommand",
        }
        display_name = display_names.get(
            self._normalise_delete_type(type_name),
            type_name,
        )
        count = len(entities)
        noun = "entity" if count == 1 else "entities"
        try:
            reply = QMessageBox.question(
                self.main_window,
                "Delete all",
                f"{count} {display_name} {noun} will be deleted.\n\nAre you sure?",
                QMessageBox.Yes | QMessageBox.No,
                QMessageBox.No,
            )
            return reply == QMessageBox.Yes
        except Exception:
            return False

    def cmd_delete(self, args):
        """Delete one named entity, or every entity of a type.

        Usage:
            delete <entity_name>
            delete all <type>
        """
        if not args:
            debug_log("Error", "Usage: delete <entity_name>  or  delete all <type>")
            return

        parts = args.split()
        if len(parts) >= 2 and parts[0].lower() == "all":
            type_name = parts[1].strip()
            entities = self._entities_of_type(type_name)
            if not entities:
                debug_log("Info", f"No entities of type '{type_name}' found")
                return

            if not self._confirm_bulk_delete(entities, type_name):
                debug_log("Info", "Delete cancelled")
                return

            count = self._remove_entities(entities)
            debug_log("Info", f"Deleted {count} {type_name} entity(s)")
            return

        name = args.strip()
        entity = self.editor_state.find_entity_by_name(name)
        if not entity:
            debug_log("Error", f"Entity '{name}' not found")
            return

        if self._remove_entities([entity]):
            debug_log("Info", f"Deleted entity: {name}")

    def cmd_list_connections(self, args):
        debug_log("Info", "=== ALL I/O CONNECTIONS ===")
        count = 0
        for brush in self.editor_state.brushes:
            name = brush.get('name', 'unnamed_brush')
            conns = get_connections(brush) if IO_AVAILABLE else brush.get('_io_connections', [])
            for c in conns:
                debug_log("Info", f"{name}.{c.output_name} → {c.target_name}.{c.input_name}")
                count += 1

        for thing in self.editor_state.things:
            name = thing.properties.get('name', 'unnamed_thing')
            conns = get_connections(thing) if IO_AVAILABLE else []
            for c in conns:
                debug_log("Info", f"{name}.{c.output_name} → {c.target_name}.{c.input_name}")
                count += 1

        debug_log("Info", f"Total connections: {count}")

    def cmd_cam(self, args):
        """cam [mode] [seconds]

        Toggle the play-mode camera between top-down (overhead) and first person,
        blending smoothly with a fast tween instead of switching instantly.

          cam            → toggle, 1 second tween (default)
          cam 2          → toggle, 2 second tween
          cam overhead   → go to overhead (aliases: top, topdown, td)
          cam fp 0.5     → go to first person over 0.5s (aliases: first, fps)
          cam 0          → switch instantly (no tween)

        Also triggerable from the I/O system via a logic_command entity, so a
        trigger brush can run e.g. "cam 2".
        """
        if not self._require_play_mode("cam"):
            return

        lt = self.main_window.view_3d.logic_thread

        target_mode = None
        duration = 1.0
        for tok in (args or "").split():
            low = tok.strip().lower()
            if not low:
                continue
            try:
                duration = float(low)
                continue  # numeric token = tween duration in seconds
            except ValueError:
                pass
            if low in ("overhead", "top", "topdown", "top-down", "td", "down"):
                target_mode = "overhead"
            elif low in ("fp", "first", "firstperson", "first-person", "fps", "person"):
                target_mode = "First Person"
            else:
                debug_log("Warning", f"cam: ignoring unknown argument '{tok}'")

        duration = max(0.0, duration)
        new_mode = lt.camera.start_camera_transition(target_mode=target_mode, duration=duration)

        # Keep the view's cached camera_mode in step so its own _is_overhead()
        # (sprite/gameplay helpers) matches the target immediately, and show
        # the new mode in the editor's Camera dropdown.
        try:
            self.main_window.view_3d.camera_mode = new_mode
            self.main_window.sync_camera_mode_combo()
        except Exception:
            pass

        if duration > 0.0:
            self.main_window.show_toast(f"Camera → {new_mode} ({duration:g}s)")
            debug_log("Info", f"Camera tweening to {new_mode} over {duration:g}s")
        else:
            self.main_window.show_toast(f"Camera → {new_mode}")
            debug_log("Info", f"Camera switched to {new_mode}")

    def cmd_noclip(self, args):
        if not self._require_play_mode("noclip"):
            return
        view_3d = self.main_window.view_3d
        player = view_3d.player
        player.physics_enabled = not player.physics_enabled
        state = "OFF" if not player.physics_enabled else "ON"
        self.main_window.show_toast(f"Noclip: {state}")
        debug_log("Info", f"Noclip set to {state}")

    def cmd_god(self, args):
        if not self._require_play_mode("god"):
            return
        lt = self.main_window.view_3d.logic_thread
        lt.player_runtime.god_mode = not lt.player_runtime.god_mode
        state = "ON" if lt.player_runtime.god_mode else "OFF"
        if lt.player_runtime.god_mode:
            # Turning on god also disables buddha to avoid confusion
            lt.player_runtime.buddha_mode = False
        self.main_window.show_toast(f"God mode: {state}")
        debug_log("Info", f"God mode set to {state}")

    def cmd_buddha(self, args):
        if not self._require_play_mode("buddha"):
            return
        lt = self.main_window.view_3d.logic_thread
        lt.player_runtime.buddha_mode = not lt.player_runtime.buddha_mode
        state = "ON" if lt.player_runtime.buddha_mode else "OFF"
        if lt.player_runtime.buddha_mode:
            # Turning on buddha also disables god to avoid confusion
            lt.player_runtime.god_mode = False
        self.main_window.show_toast(f"Buddha mode: {state}")
        debug_log("Info", f"Buddha mode set to {state}")

    def cmd_notarget(self, args):
        """Toggle notarget mode — monsters ignore the player."""
        if not self._require_play_mode("notarget"):
            return
        lt = self.main_window.view_3d.logic_thread
        lt.player_runtime.notarget = not lt.player_runtime.notarget
        state = "ON" if lt.player_runtime.notarget else "OFF"
        self.main_window.show_toast(f"Notarget: {state}")
        debug_log("Info", f"Notarget set to {state}")

    def cmd_spatial_grid(self, args):
        """Toggle spatial grid debug visualisation in the 3D view."""
        if not self._require_play_mode("sg"):
            return
        view_3d = self.main_window.view_3d
        view_3d.show_spatial_grid = not view_3d.show_spatial_grid
        state = "ON" if view_3d.show_spatial_grid else "OFF"
        self.main_window.show_toast(f"Spatial Grid: {state}")
        debug_log("Info", f"Spatial grid display set to {state}")

    def cmd_hitboxes(self, args):
        """hitboxes [1|0|on|off|toggle] — Outline every shootable monster's
        actual hit sphere (what player shots and melee test) in bright pink."""
        if not self._require_play_mode("hitboxes"):
            return
        combat = self.main_window.view_3d.logic_thread.combat_runtime
        arg = args.strip().lower() if args else "toggle"
        if arg in ("on", "1", "true"):
            combat.show_hitboxes = True
        elif arg in ("off", "0", "false"):
            combat.show_hitboxes = False
        elif arg == "toggle":
            combat.show_hitboxes = not combat.show_hitboxes
        else:
            debug_log("Error", "Usage: hitboxes [1|0]")
            return
        state = "ON" if combat.show_hitboxes else "OFF"
        self.main_window.show_toast(f"Monster hitboxes: {state}")
        debug_log("Info", f"Monster hitboxes set to {state}")
        self.main_window.view_3d.update()

    def cmd_reflections(self, args):
        """reflections [1|0|on|off|toggle] — every screen-space reflection
        (water, wet decals) on or off. On, they still fade out with distance."""
        renderer = getattr(self.main_window.view_3d, 'renderer', None)
        if renderer is None:
            debug_log("Error", "reflections: no renderer yet")
            return
        arg = args.strip().lower() if args else "toggle"
        current = getattr(renderer, 'reflections_enabled', None)
        if current is None:             # optional (engine.renderer.RendererOptions)
            debug_log("Info", "reflections: this renderer draws none to switch")
            return
        if arg in ("on", "1", "true"):
            value = True
        elif arg in ("off", "0", "false"):
            value = False
        elif arg == "toggle":
            value = not current
        else:
            debug_log("Error", "Usage: reflections [1|0]")
            return
        renderer.reflections_enabled = value
        state = "ON" if value else "OFF"
        self.main_window.show_toast(f"Reflections: {state}")
        debug_log("Info", f"Screen-space reflections set to {state}")
        self.main_window.view_3d.update()

    def cmd_decalfade(self, args):
        """decalfade [distance] — how far from the camera wet decals reflect:
        full to two thirds of it, fading to none at it, not traced beyond.
        0 turns decal reflections off. No argument: says the current one."""
        renderer = getattr(self.main_window.view_3d, 'renderer', None)
        if renderer is None:
            debug_log("Error", "decalfade: no renderer yet")
            return
        fade = getattr(renderer, 'decal_reflection_fade', None)
        if fade is None:                # optional (engine.renderer.RendererOptions)
            debug_log("Info", "decalfade: this renderer draws no decal reflections")
            return
        arg = args.strip()
        if not arg:
            debug_log("Info", f"Decal reflection fade: {float(fade):g} units")
            return
        try:
            distance = float(arg)
        except ValueError:
            distance = float('nan')
        if not (distance >= 0.0) or distance == float('inf'):
            debug_log("Error", "Usage: decalfade <distance>  (0 = no decal reflections)")
            return
        renderer.decal_reflection_fade = distance
        text = "off" if distance == 0 else f"{distance:g} units"
        self.main_window.show_toast(f"Decal reflections fade: {text}")
        debug_log("Info", f"Decal reflection fade set to {text}")
        self.main_window.view_3d.update()

    def cmd_physics(self, args):
        if not self._require_play_mode("physics"):
            return

        player = self.main_window.view_3d.player
        arg = args.lower().strip() if args else "toggle"

        if arg in ("on", "1", "true"):
            player.physics_enabled = True
        elif arg in ("off", "0", "false"):
            player.physics_enabled = False
        else:
            player.physics_enabled = not player.physics_enabled

        state = "ON" if player.physics_enabled else "OFF"
        self.main_window.show_toast(f"Physics: {state}")
        debug_log("Info", f"Physics set to {state}")

    def _get_physics_world(self):
        """Return the live physics (engine.physics.Physics), or None when play mode is unavailable."""
        try:
            view_3d = self.main_window.view_3d
            world = view_3d.logic_thread.session_runtime.physics_world
            if world is None:
                debug_log("Error", "Physics world is not active. Enter play mode first.")
            return world
        except Exception:
            debug_log("Error", "Physics world is not active. Enter play mode first.")
            return None

    def _set_physics_float(self, args, command, attr, minimum, maximum, label):
        if not self._require_play_mode(command):
            return
        world = self._get_physics_world()
        if world is None:
            return
        try:
            value = float(args.strip())
        except (TypeError, ValueError):
            debug_log("Error", f"Usage: {command} <value>")
            return
        value = max(minimum, min(maximum, value))
        setattr(world, attr, value)
        world.wake_all()
        debug_log("Info", f"{label}: {value:g}")

    def cmd_phys_gravity(self, args):
        """phys_gravity <units/s^2> — Set global gravity; 0 disables it."""
        self._set_physics_float(args, "phys_gravity", "gravity", -5000.0, 5000.0, "Physics gravity")

    def cmd_phys_timescale(self, args):
        """phys_timescale <multiplier> — Scale dynamic-body simulation time."""
        self._set_physics_float(args, "phys_timescale", "time_scale", 0.0, 4.0, "Physics time scale")

    def cmd_phys_friction(self, args):
        """phys_friction <multiplier> — Scale authored body friction globally."""
        self._set_physics_float(args, "phys_friction", "friction_scale", 0.0, 4.0, "Physics friction scale")

    def cmd_phys_damping(self, args):
        """phys_damping <multiplier> — Scale authored body damping globally."""
        self._set_physics_float(args, "phys_damping", "damping_scale", 0.0, 4.0, "Physics damping scale")

    def cmd_phys_sleep(self, args):
        """phys_sleep on|off|toggle — Enable/disable automatic body sleeping."""
        if not self._require_play_mode("phys_sleep"):
            return
        world = self._get_physics_world()
        if world is None:
            return
        arg = args.lower().strip() if args else "toggle"
        if arg in ("on", "1", "true"):
            world.sleep_enabled = True
        elif arg in ("off", "0", "false"):
            world.sleep_enabled = False
        else:
            world.sleep_enabled = not bool(world.sleep_enabled)
        world.wake_all()
        state = "ON" if world.sleep_enabled else "OFF"
        self.main_window.show_toast(f"Physics sleep: {state}")
        debug_log("Info", f"Physics sleep set to {state}")

    def cmd_phys_info(self, args):
        """phys_info — Print current global dynamic-body physics controls."""
        if not self._require_play_mode("phys_info"):
            return
        world = self._get_physics_world()
        if world is None:
            return
        debug_log(
            "Info",
            "Physics: "
            f"gravity={world.gravity:g}, "
            f"timescale={world.time_scale:g}, "
            f"friction_scale={world.friction_scale:g}, "
            f"damping_scale={world.damping_scale:g}, "
            f"sleep={'ON' if world.sleep_enabled else 'OFF'}"
        )

    def cmd_phys_reset(self, args):
        """phys_reset — Restore default global physics controls."""
        if not self._require_play_mode("phys_reset"):
            return
        world = self._get_physics_world()
        if world is None:
            return
        world.reset_controls()
        self.main_window.show_toast("Physics controls reset")
        debug_log(
            "Info",
            "Physics controls reset to defaults "
            f"(gravity={world.gravity:g}, timescale={world.time_scale:g}, "
            f"friction_scale={world.friction_scale:g}, "
            f"damping_scale={world.damping_scale:g}, "
            f"sleep={'ON' if world.sleep_enabled else 'OFF'})"
        )

    def cmd_phys_mode(self, args):
        """The Physics setting: ``phys_mode [off|soma]``.

        Saved, as the Settings dropdown saves it, and taken from the next
        Play: Off is no physics at all -- nothing loaded, nothing costs --
        and Soma is Fio's physics.
        """
        from engine.physics import (PHYSICS_MODE_LABELS, normalise_physics_mode,
                                    physics_mode_from)
        config = self.main_window.config
        wanted = args.split()[0].lower() if args.split() else ""
        current = physics_mode_from(config)
        if not wanted:
            debug_log("Info", f"Physics: <b>{PHYSICS_MODE_LABELS[current]}</b> "
                              "(phys_mode off | soma)")
            return
        if wanted not in PHYSICS_MODE_LABELS and wanted not in (
                label.lower() for label in PHYSICS_MODE_LABELS.values()):
            debug_log("Warning", f"No physics setting '{wanted}': off or soma")
            return
        mode = normalise_physics_mode(wanted)
        if not config.has_section('Settings'):
            config.add_section('Settings')
        config.set('Settings', 'physics_mode', mode)
        config.set('Settings', 'physics', str(mode != 'off'))
        self.main_window.save_config()
        debug_log("Info", f"Physics: {PHYSICS_MODE_LABELS[mode]} (from the next Play)")

    def cmd_pos(self, args):
        """pos — Open the live camera-position floating window."""
        view_3d = self.main_window.view_3d
        view_3d.show_pos_window()
        debug_log("Info", "Camera position window opened")

    def cmd_setpos(self, args):
        if not self._require_play_mode("setpos"):
            return

        try:
            parts = args.split()
            if len(parts) != 3:
                raise ValueError
            x = float(parts[0])
            y = float(parts[1])
            z = float(parts[2])
            if not all(math.isfinite(c) for c in (x, y, z)):
                raise ValueError

            # As a Teleport trigger does. ``player.position`` is no attribute
            # of Player: the command reported a teleport and moved nothing.
            player = self.main_window.view_3d.player
            with self._io_dispatch_lock():
                player.pos = glm.vec3(x, y, z)
                player.velocity = glm.vec3(0, 0, 0)
                portal_runtime = self.main_window.view_3d.logic_thread.portal_runtime
                portal_runtime.note_player_teleported()
            debug_log("Info", f"Player teleported to [{x:.1f}, {y:.1f}, {z:.1f}]")
            self.main_window.show_toast(f"Teleported to {x:.1f}, {y:.1f}, {z:.1f}")
        except Exception:
            debug_log("Error", "Usage: setpos x y z   (example: setpos 0 50 100)")

    # NEW: Split-screen command
    def cmd_split_screen(self, args):
        """Toggle split-screen mode (mirrors F9)."""
        if not self._require_play_mode("ss"):
            return
        view_3d = self.main_window.view_3d
        view_3d._toggle_splitscreen()

    def cmd_show_glasses(self, args):
        """showglasses [on|off|1|0|toggle] — Toggle player glasses billboards."""
        if not self._require_play_mode("showglasses"):
            return
        view_3d = self.main_window.view_3d
        arg = args.strip().lower() if args else "toggle"
        if arg in ("on", "1", "true"):
            view_3d.show_glasses = True
        elif arg in ("off", "0", "false"):
            view_3d.show_glasses = False
        elif arg == "toggle":
            view_3d.show_glasses = not view_3d.show_glasses
        else:
            debug_log("Error", "Usage: showglasses [on|off|1|0|toggle]")
            return
        state = "ON" if view_3d.show_glasses else "OFF"
        self.main_window.show_toast(f"Player glasses: {state}")
        debug_log("Info", f"Player glasses display set to {state}")
        view_3d.update()

    def cmd_clear(self, args):
        self.main_window.debug_console.clear()

    #: Where ``condump`` writes, under the install folder (or the per-user
    #: data folder when the install is read-only; see editor/user_paths.py).
    LOGS_DIR_NAME = 'logs'

    def _logs_dir(self):
        """The folder ``condump`` writes to: ``logs`` beside settings.ini and
        the crash log -- the install folder while it is writable, else the
        same name under the per-user data folder (autosaves follow the same
        rule)."""
        from editor.user_paths import writable_dir
        return writable_dir(self.main_window.root_dir, self.LOGS_DIR_NAME)

    def cmd_condump(self, args):
        """condump [N] -- Write the console history, or its last N messages,
        to logs/console.txt; an existing file gets a new name, never replaced.

        The history is the debug logger's buffer, which keeps the newest
        :data:`editor.debug_console.HISTORY_LIMIT` messages (``clear`` empties
        it).  The echo of this ``condump`` line itself is left out.
        """
        usage = "Usage: condump [N]  (N: how many of the latest messages, a whole number above 0)"
        arg = args.strip()
        last = None
        if arg:
            try:
                last = int(arg)
            except ValueError:
                last = 0
            if last <= 0 or len(arg.split()) != 1:
                debug_log("Error", usage)
                return
        logger = get_debug_logger()
        entries = logger.get_buffer()
        if entries and logger.is_command_echo(entries[-1], 'condump'):
            entries = entries[:-1]
        if last is not None:
            entries = entries[-last:]
        if not entries:
            debug_log("Warning", "condump: the console history is empty; nothing written.")
            return
        try:
            path = write_console_dump(self._logs_dir(), entries)
        except OSError as exc:
            debug_log("Error", f"condump: could not write the console log: {exc}")
            return
        count = len(entries)
        noun = "message" if count == 1 else "messages"
        note = ""
        if last is not None and last > count:
            note = f" (asked for {last}; the history held only {count})"
        elif last is None and len(logger.get_buffer()) >= logger.history_limit():
            note = f" (the console keeps only its last {logger.history_limit()} messages)"
        debug_log("Info", f"Dumped {count} console {noun} to {path}{note}")

    def cmd_quit(self, args):
        """quit — Quit Fio immediately, without asking (unsaved work is lost)."""
        # After this command returns: it may be running inside a key event of
        # the console it was typed in.
        QTimer.singleShot(0, self.main_window.quit_immediately)

    def cmd_fps(self, args):
        config = self.main_window.config
        show = not config.getboolean('Display', 'show_fps', fallback=False)
        if not config.has_section('Display'):
            config.add_section('Display')
        config.set('Display', 'show_fps', str(show))
        if not self._command_from_map:
            self.main_window.save_config()
        self.main_window.view_3d.update()
        debug_log("Info", f"FPS display {'ON' if show else 'OFF'}")

    def cmd_map(self, args):
        if not args:
            debug_log("Warning", "Usage: map <mapname>")
            return
        map_name = args if isinstance(args, str) else args[0]
        if not map_name.endswith('.json'):
            map_name += '.json'
        maps_dir = os.path.realpath(os.path.join(self.main_window.root_dir, 'maps'))
        map_path = os.path.realpath(os.path.join(maps_dir, map_name))
        # Maps can queue console commands (logic_command), so the name is not
        # trusted: loading a file makes it the save target, and a name that
        # climbed out of maps/ would let the next Ctrl+S overwrite it.
        if not map_path.startswith(maps_dir + os.sep):
            debug_log("Error", f"map: '{map_name}' is outside the maps folder")
            return
        # While a played package is open its own maps/ comes first, as for a
        # LevelChanger (open_level_file resolves the relative name).
        relative = os.path.join('maps', os.path.relpath(map_path, maps_dir))
        if self.main_window._package_map_path(relative) is not None:
            target = relative
        elif os.path.exists(map_path):
            target = map_path
        else:
            target = None
        if target is not None:
            if self.main_window.open_level_file(
                    target, from_game=self._command_from_map):
                debug_log("Info", f"Loaded map {map_name}")
        else:
            debug_log("Error", f"Map not found: {map_name}")

    # ===================================================================
    # SAVE / LOAD  (play-session serialization)
    # ===================================================================

    QUICKSAVE_NAME = "quicksave"
    SAVE_EXT = ".fiosave"

    def _saves_dir(self):
        """Absolute path to the saves directory (created on demand)."""
        # The per-user data folder when the install is read-only (a
        # translocated macOS app), like settings.ini and autosaves.
        from editor.user_paths import writable_dir
        path = writable_dir(self.main_window.root_dir, 'saves')
        try:
            os.makedirs(path, exist_ok=True)
        except OSError:
            pass
        return path

    #: How many save files one map's logic may keep (see _map_save_name).
    MAX_MAP_SAVES = 16

    def _resolve_save_path(self, name, writing=False):
        """Turn a user-supplied save name into a safe absolute .fiosave path.

        Only the basename is honoured (no path traversal), and the .fiosave
        extension is added if missing. A ``save``/``load`` issued by map logic
        is confined to that map's own slots (:meth:`_map_save_name`); ``None``
        when the map already has as many as it may keep.
        """
        name = (name or "").strip() or self.QUICKSAVE_NAME
        name = os.path.basename(name)
        if self._command_from_map:
            if name.lower().endswith(self.SAVE_EXT):
                name = name[:-len(self.SAVE_EXT)]
            name = self._map_save_name(name, writing)
            if name is None:
                return None
        if not name.lower().endswith(self.SAVE_EXT):
            name += self.SAVE_EXT
        return os.path.join(self._saves_dir(), name)

    def _map_save_name(self, name, writing=False):
        """The slot a map's own ``save``/``quicksave`` writes: ``map-<map>-<name>``.

        A map's checkpoint saves used to land in the user's slots, so a map
        with a ``quicksave`` on a trigger overwrote the quicksave the user
        made in another game. Its saves now have names of their own, and its
        ``load`` reads only those. A map may keep at most
        :attr:`MAX_MAP_SAVES` (its names could come from a counter on a
        timer); past that, only an existing slot can be written.
        """
        stem = os.path.splitext(self._current_map_name())[0] or "untitled"
        stem = "".join(c if c.isalnum() or c in "-_" else "_" for c in stem)
        prefix = f"map-{stem}-"
        slot = prefix + name
        folder = self._saves_dir()
        if not writing or os.path.exists(os.path.join(folder, slot + self.SAVE_EXT)):
            return slot
        try:
            held = sum(1 for f in os.listdir(folder)
                       if f.startswith(prefix) and f.lower().endswith(self.SAVE_EXT))
        except OSError:
            held = 0
        if held >= self.MAX_MAP_SAVES:
            debug_log("Error", f"save: this map already keeps {held} saves; "
                               f"'{name}' was not written.")
            return None
        return slot

    def _io_dispatch_lock(self):
        """The running logic thread's tick lock, for I/O sent from the console.

        Console commands run on the UI thread; an input dispatched from here
        runs its handler against the world the logic tick is advancing, so it
        has to land between ticks, as play start/stop and save/load do.
        """
        if not self._in_play_mode():
            return contextlib.nullcontext()
        return self.main_window.view_3d.logic_thread._tick_lock

    def _rebuild_logic_entity_caches(self):
        """Tell a running logic thread that the thing list changed.

        The logic thread indexes entities once and then walks the index, not
        the level, every frame — so a console command that adds or removes an
        entity mid-play has to say so, exactly as LogicSpawner does. Without
        this, a portal created from the console is invisible to the portal
        system until play mode is toggled.
        """
        view = self.main_window.view_3d
        if view is None or view.logic_thread is None:
            return
        logic = view.logic_thread
        # Console commands run on the UI thread. The rebuild replaces caches a
        # tick walks (the Prop registry above all), so it must land between ticks.
        with logic._tick_lock:
            logic.world_runtime.build_entity_caches()

    def _in_play_mode(self):
        view = self.main_window.view_3d
        return bool(view.play_mode) if view is not None else False

    def _current_map_name(self):
        """Basename of the currently loaded map file, or '' if untitled."""
        fp = self.main_window.file_path
        return os.path.basename(fp) if fp else ""

    def _save_mode(self):
        """Configured default play-session save strategy (full/delta/both)."""
        try:
            from engine import savegame
            mode = self.main_window.config.get('Settings', 'save_mode',
                                               fallback=savegame.SAVE_MODE_FULL)
            mode = str(mode).strip().lower()
            if mode in savegame.VALID_SAVE_MODES:
                return mode
        except Exception:
            pass
        return 'full'

    def _base_level_for_save(self, path, data=None):
        """The base level a load of the save at *path* diffs against: None
        for a Big World save, which is restored from its own per-cell
        registry and never compared with the map
        (``savegame.restore_auto``) -- building it reads and normalises the
        whole map, over a second on the shipped overworld. *data* is the
        save when the caller has it already."""
        from engine import savegame
        if data is None:
            try:
                data = savegame.read(path)
            except Exception:
                data = None                 # the load reports it
        if isinstance(data, dict) and data.get('world_mode') == savegame.WORLD_MODE_BIGWORLD:
            return None
        return self._base_level()

    def _base_level(self):
        """The normalized *original* map document, for delta diffing.

        Reads the currently-loaded map file straight from disk and
        re-serializes it through the editor's own pipeline
        so it compares like-for-like with the live level. Returns ``None`` when
        the base map can't be resolved — the saver then degrades to a full save.
        """
        fp = self.main_window.file_path
        if not fp:
            return None
        try:
            if not os.path.exists(fp):
                return None
            with open(fp, 'r', encoding='utf-8') as f:
                raw_level = json.load(f)
            # The map's placed terrain stamps are kept beside it.
            from engine import terrain_stamp
            raw_level = terrain_stamp.join_level(raw_level, fp)
        except Exception as exc:
            debug_log("Warning", f"save: could not read base map for delta: {exc}")
            return None
        try:
            from engine import savegame
            return savegame.normalize_base_level(raw_level)
        except Exception:
            return raw_level

    def cmd_save(self, args):
        """save [name] — Serialize the current play session to saves/<name>.fiosave.

        Requires Play Mode (there is no live session to capture in the editor).
        Defaults to the quicksave slot when no name is given. Issued by map
        logic, it writes the map's own slot instead (:meth:`_map_save_name`).
        """
        if not self._in_play_mode():
            debug_log("Error", "save: enter Play Mode first (nothing to save in the editor).")
            return
        lt = self.main_window.view_3d.logic_thread
        if lt is None:
            debug_log("Error", "save: no active play session.")
            return
        path = self._resolve_save_path(args, writing=True)
        if path is None:
            return False
        save_mode = self._save_mode()
        base_level = self._base_level() if save_mode != 'full' else None
        ok, msg = lt.session_runtime.save_session(path, map_name=self._current_map_name(),
                                  save_mode=save_mode, base_level=base_level)
        debug_log("Info" if ok else "Error", msg)
        if ok:
            self.main_window.show_toast(f"Saved: {os.path.basename(path)}", level='success')
        return ok

    def cmd_quicksave(self, args):
        """quicksave — Save to the quicksave slot (saves/quicksave.fiosave)."""
        self.cmd_save(self.QUICKSAVE_NAME)

    def cmd_load(self, args):
        """load [name] — Restore a saved play session from saves/<name>.fiosave.

        In Play Mode the save is applied directly to the running session (a true
        quickload). From the editor it loads the save's map, enters Play Mode,
        then applies the saved state. Defaults to the quicksave slot.
        """
        path = self._resolve_save_path(args)
        if not os.path.exists(path):
            debug_log("Error", f"load: save not found: {os.path.basename(path)}")
            return

        # Already playing → overlay straight onto the live session.
        if self._in_play_mode():
            lt = self.main_window.view_3d.logic_thread
            if lt is None:
                debug_log("Error", "load: no active play session.")
                return
            ok, msg = lt.session_runtime.load_session(path, map_name=self._current_map_name(),
                                       base_level=self._base_level_for_save(path))
            debug_log("Info" if ok else "Error", msg)
            if ok:
                self.main_window.show_toast(f"Loaded: {os.path.basename(path)}", level='success')
                self.main_window.sync_camera_mode_combo()
                self.main_window.update_all_ui()
            return ok

        # In the editor → load the save's map, enter play, then apply.
        return self._load_from_editor(path)

    def _load_from_editor(self, path):
        """Load a save while in editor mode: reload map, enter play, overlay."""
        try:
            from engine import savegame
            data = savegame.read(path)
        except Exception as exc:
            debug_log("Error", f"load failed: {exc}")
            return

        map_name = data.get('map', '')
        if map_name:
            # Saves record the map's basename; it is looked up in maps/ only,
            # never followed as a path (a save file is shareable input, and
            # the map it loads becomes the editor's save target).
            map_path = os.path.join(self.main_window.root_dir, 'maps',
                                    os.path.basename(str(map_name)))
            if os.path.isfile(map_path):
                # Cancelled at the unsaved-changes prompt, or the map failed
                # to load: the save belongs to that map, so stop here.
                if not self.main_window.open_level_file(map_path):
                    return
            else:
                debug_log("Warning",
                          f"load: map '{map_name}' not found; applying to the "
                          f"currently loaded level instead.")
        else:
            debug_log("Warning", "load: save has no map reference; using the "
                                 "currently loaded level.")

        # Enter play mode (needs a PlayerStart in the scene).
        try:
            self.main_window.enter_play_mode()
        except Exception as exc:
            debug_log("Error", f"load: could not enter play mode: {exc}")
            return
        if not self._in_play_mode():
            debug_log("Error", "load: failed to enter play mode (is there a "
                               "Player Start in the level?).")
            return

        lt = self.main_window.view_3d.logic_thread
        if lt is None:
            debug_log("Error", "load: no active play session after entering play.")
            return
        ok, msg = lt.session_runtime.load_session(path, map_name=self._current_map_name(),
                                  base_level=self._base_level_for_save(path, data))
        if not ok and 'different base map' in (msg or ''):
            # Genuinely ambiguous: a delta whose base map we couldn't reconcile.
            # This is the one case where automatic recovery isn't safe — ask.
            if self._confirm_force_delta(path):
                from engine import savegame
                try:
                    data = savegame.read(path)
                    # Under the tick lock, as load_session applies a save: a
                    # tick must not run against a half-restored world.
                    with self._io_dispatch_lock():
                        savegame.restore_delta(lt, data)
                    ok, msg = True, (f"Loaded play session from "
                                     f"'{os.path.basename(path)}' — forced delta "
                                     f"onto the current map (missing entities skipped)")
                except Exception as exc:
                    ok, msg = False, f"Load failed: {exc}"
        debug_log("Info" if ok else "Error", msg)
        if ok:
            self.main_window.show_toast(f"Loaded: {os.path.basename(path)}", level='success')
            self.main_window.sync_camera_mode_combo()
            self.main_window.update_all_ui()
        return ok

    def _confirm_force_delta(self, path):
        """Ask whether to force-apply a delta whose base map doesn't match.

        The only place ordinary loading prompts: the automatic path has already
        decided it can't safely reconcile the base map, so we let the user choose
        to overlay by UUID anyway (skipping entities that don't exist) or cancel.
        """
        try:
            reply = QMessageBox.question(
                self.main_window,
                "Base map mismatch",
                (f"'{os.path.basename(path)}' is a delta save made on a different "
                 "base map.\n\nApply its changes to the current map anyway? "
                 "Entities that don't exist here will be skipped."),
                QMessageBox.Yes | QMessageBox.No,
                QMessageBox.No,
            )
            return reply == QMessageBox.Yes
        except Exception:
            return False

    def cmd_quickload(self, args):
        """quickload — Load from the quicksave slot (saves/quicksave.fiosave)."""
        self.cmd_load(self.QUICKSAVE_NAME)

    def cmd_list_saves(self, args):
        """saves — List available save files in the saves directory."""
        saves_dir = self._saves_dir()
        try:
            files = sorted(f for f in os.listdir(saves_dir)
                           if f.lower().endswith(self.SAVE_EXT))
        except OSError:
            files = []
        if not files:
            debug_log("Info", "No saved games found.")
            return
        debug_log("Info", f"=== SAVES ({len(files)}) ===")
        for f in files:
            full = os.path.join(saves_dir, f)
            info = ""
            try:
                with open(full, 'r', encoding='utf-8') as fh:
                    d = json.load(fh)
                info = f"  [map: {d.get('map', '?')}, saved: {d.get('saved_at', '?')}]"
            except Exception:
                pass
            debug_log("Info", f"  {f}{info}")
