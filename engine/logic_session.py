"""Play-session lifecycle delegated from LogicThread.

Owns play-mode enter/exit, native save/load, session cache teardown, monster
thread lifetime/reset, and player-spawn I/O initialisation.
"""

from __future__ import annotations

import os
import threading
import time

from .change_journal import JOURNAL, STATE
from .monster_ai import MonsterAIThread
from .effect_table import EffectStore
from . import player_starts as start_rules

try:
    from editor.things import (
        Speaker,
        Prop as PropThing,
        Light,
        Monster as MonsterThing,
        PlayerStart,
    )
except ImportError:
    Speaker = None
    PropThing = None
    Light = None
    MonsterThing = None
    PlayerStart = None


def _thread_alive(logic) -> bool:
    """Whether *logic* is a started, running thread (a test may tick it by hand)."""
    is_alive = getattr(logic, 'is_alive', None)
    return bool(is_alive is not None and is_alive())


class LogicSession:
    """Runtime lifecycle for a LogicThread play session."""

    def __init__(self, logic):
        self.logic = logic
        self.play_mode = False
        self._world_pause_owners = frozenset()
        self.physics_world = None
        #: The Physics setting (Settings > Play Modes > Physics): 'off' or
        #: 'soma'. Off, a session has no physics world at all -- no Soma is
        #: created -- and a physics Prop is ordinary scenery.
        from .physics import DEFAULT_PHYSICS_MODE
        self.physics_mode = DEFAULT_PHYSICS_MODE
        self.spatial_grid = None
        self._world_pause_lock = threading.Lock()
        self.monster_lock = threading.RLock()
        self.monster_ai_thread = None
        self.effect_store = EffectStore()
        #: Things added to the world during Play (add_session_thing).
        self.session_things = []
        #: The PlayerStart this play session began at (its OnPlayerSpawn and
        #: OnPlayerDeath outputs fire); None outside Play.
        self.spawn_start = None

    #: The world-pause owner the Play Mode pause menu holds while it is open.
    PAUSE_MENU = "pause_menu"

    @property
    def pause_menu_open(self) -> bool:
        """True while the pause menu is open (it holds a world pause)."""
        return self.PAUSE_MENU in self.world_pause_owners()

    def set_world_paused(self, owner, paused: bool = True) -> None:
        """Hold or release a world pause owned by *owner*."""
        with self._world_pause_lock:
            owners = set(self._world_pause_owners)
            if paused:
                owners.add(owner)
            else:
                owners.discard(owner)
            self._world_pause_owners = frozenset(owners)

    @property
    def world_paused(self) -> bool:
        with self._world_pause_lock:
            return bool(self._world_pause_owners)

    def world_pause_owners(self) -> frozenset:
        with self._world_pause_lock:
            return self._world_pause_owners

    @property
    def physics_enabled(self):
        """Whether this session has physics at all (the setting is not Off)."""
        return self.physics_mode != 'off'

    @physics_enabled.setter
    def physics_enabled(self, value):
        # The old on/off switch: off is Off; on keeps the engine chosen, or
        # is the default one when the setting was Off.
        from .physics import DEFAULT_PHYSICS_MODE
        if not value:
            self.physics_mode = 'off'
        elif self.physics_mode == 'off':
            self.physics_mode = DEFAULT_PHYSICS_MODE

    def apply_play_mode(self, enabled: bool, spawn_start=None):
        """Enter or leave Play Mode under the session's tick lock.

        *spawn_start* is the PlayerStart the player was placed at; without one,
        the level's primary start (see :mod:`engine.player_starts`).
        """
        logic = self.logic
        with logic._tick_lock:
            try:
                return self._apply_play_mode_unlocked(enabled, spawn_start)
            finally:
                # Building or tearing down the session is not game time: the
                # loop must not run it off in catch-up ticks afterwards.
                resync = getattr(logic, 'request_clock_resync', None)
                if resync is not None:
                    resync()

    def _primary_start(self):
        if not PlayerStart:
            return None
        starts = [t for t in self.logic.editor_state.things if isinstance(t, PlayerStart)]
        position = start_rules.pick_start([t.properties for t in starts])
        return starts[position] if position is not None else None

    def add_session_thing(self, thing):
        """Add *thing* to the running world for this Play session only: a
        LogicSpawner's spawn, a barrel's fireball. Play stopping removes it,
        so a playtest leaves the map as it was authored."""
        self.add_session_things((thing,))

    def add_session_things(self, things):
        """:meth:`add_session_thing` for several at once. Only the new things
        are indexed (``LogicWorld.add_things``): the world is not rebuilt."""
        things = list(things)
        if not things:
            return
        logic = self.logic
        logic.editor_state.things.extend(things)
        self.session_things.extend(things)
        logic.world_runtime.add_things(things)

    def drop_session_things(self, things):
        """Take some of the session's things out of the world again (a fire
        put out, debris cleared), unindexing only them."""
        doomed = {id(thing) for thing in things}
        if not doomed:
            return
        logic = self.logic
        world = logic.editor_state.things
        world[:] = [other for other in world if id(other) not in doomed]
        self.session_things = [
            other for other in self.session_things if id(other) not in doomed]
        logic.world_runtime.remove_things(things)

    def remove_session_things(self):
        """Take the session's Things out of the world; whether there were any."""
        things = self.logic.editor_state.things
        removed = False
        for thing in getattr(self, 'session_things', ()):
            try:
                things.remove(thing)
                removed = True
            except ValueError:
                pass
        self.session_things = []
        return removed

    def _apply_play_mode_unlocked(self, enabled: bool, spawn_start=None):
        logic = self.logic
        self.play_mode = enabled
        self.spawn_start = (spawn_start or self._primary_start()) if enabled else None

        # GUIs read the live world while a session runs (engine.gui_bindings:
        # {Name.key} of any entity, {player.key}); the authored one otherwise.
        from engine import gui_bindings
        if enabled:
            gui_bindings.bind_world(logic)
        else:
            gui_bindings.unbind_world(logic)

        # A pause belongs to the session that took it: a new session, or the
        # editor after one, never starts frozen by a request nobody released.
        with self._world_pause_lock:
            self._world_pause_owners = frozenset()

        # Likewise a camera ceiling: a session that sets one (Big World) sets
        # it again from its play-start hook, which runs after this.
        logic.camera.overhead_height_limit = None

        if enabled:
            # A Play restarted without a Stop: the old session's AI must not
            # run through this one's setup (it is started again at the end).
            self.stop_monster_ai()
            # A new Play session clears any previous fault marker.
            logic._tick_faulted = False
            logic._gui_fault_teardown_requested = False
            logic._tick_fault_message = ""

            logic.mover_runtime._init_movers()
            logic.mover_runtime._init_doors()
            logic.parenting_runtime._init_parented_lights()
            logic.light_path_runtime.start()
            # Before the sky cycle: it reads the lights' authored colours and
            # tints the ones that follow a picture.
            logic.texture_light_runtime.start()
            logic.sky_cycle_runtime.start()
            logic.parenting_runtime._init_parented_portals()
            logic.parenting_runtime._init_parented_decals()

            # Before any of the world is built: a streaming plugin (Big World)
            # says what need not be built up-front -- the props far from the
            # start -- and builds it as the player comes near.
            logic.collision_runtime.clear_deferred_models()
            prepare = getattr(logic.plugins, 'dispatch_play_prepare', None)
            if prepare is not None:
                try:
                    prepare(logic)
                except Exception as exc:
                    print("[LogicThread] plugin play-prepare dispatch failed: "
                          f"{exc}")

            # Bake swept-mesh collision for angled (clipped/convex) brushes so
            # they collide as real slopes/wedges. Must run before the spatial
            # grid is populated below so the grid indexes them by true bounds.
            logic.collision_runtime.prepare_angled_brush_collision()
            # Solid curves collide as a rough mesh of their surface.
            logic.collision_runtime._curve_collision_brushes = (
                logic.collision_runtime.build_curve_collision_brushes())

            # Model files are read once for the session that starts here.
            logic.collision_runtime.forget_model_files()
            logic.collision_runtime._model_collision_brushes = (
                logic.collision_runtime.build_model_collision_brushes()
            )
            # Brushes made prop_physics: bodies too, out of the static world.
            logic.collision_runtime.prepare_physics_brushes()
            logic.collision_runtime._physics_body_brushes = (
                logic.collision_runtime._bodies_of(
                    logic.collision_runtime._model_collision_brushes))
            # A solid model riding a group's mover, or turning (Rotate), takes
            # its collision with it.
            logic.collision_runtime.carry_moving_models()
            logic.collision_runtime.refresh_collision_brushes_cache()

            # Runtime effect state belongs to this play session, not authoring.
            self.effect_store.begin_session(logic.editor_state.things)
            logic.explosion_runtime.start()
            logic.shake_runtime.stop()
            self.session_things = []
            # Each Play counts its spawners' spawns afresh (max_spawn).
            for thing in logic.editor_state.things:
                props = getattr(thing, 'properties', None)
                if isinstance(props, dict) and props.get('type') == 'logic_spawner':
                    props.pop('_spawn_count', None)

            # Reset player stats.
            logic.player_runtime.player_health = 100
            logic.player_runtime.player_max_health = 100
            logic.player_runtime.player_armor = 0
            logic.player_runtime.player_dead = False
            logic.player_runtime.god_mode = False
            logic.player_runtime.buddha_mode = False
            logic.player_runtime.notarget = False

            # Reset collection state.
            logic.trigger_runtime._reset_trigger_state()
            logic.player_runtime.collected_keys.clear()
            for thing in logic.editor_state.things:
                if PropThing and isinstance(thing, PropThing):
                    # Restores what the author set; forcing carry here made every
                    # Prop -- scenery models included -- carryable.
                    thing.reset_collection()
            logic.prop_runtime.start()

            # Reset speaker/interaction state.
            logic.trigger_runtime.hurt_trigger_timers.clear()
            logic.interaction_runtime.current_hud_message = ""
            logic.interaction_runtime.reset_hints()
            logic.interaction_runtime.current_hud_key_name = None

            # Reset water sound state (no spurious enter/exit on spawn).
            logic.player_runtime._player_was_in_water = False
            logic.player_runtime._waterwalk_timer = 0.0

            logic.timing_runtime.timer_states.clear()

            # The session's items, compiled once from the world's definitions;
            # the player starts unarmed, or with the weapon the spawn awards.
            logic.combat_runtime.items = logic.editor_state.item_definitions.registry()
            logic.combat_runtime.reset_weapons()
            logic.combat_runtime.award_starting_weapon(self.spawn_start)

            # Reset visual FX.
            logic.combat_runtime.bullet_marks = []
            logic.combat_runtime.blood.clear()
            logic.player_runtime.damage_marks = []
            logic.player_runtime.damage_source = None
            logic.combat_runtime.muzzle_flash_active = False

            # Reset P2 stats through the player runtime owner.
            logic.player_runtime.player2_health = 100
            logic.player_runtime.player2_max_health = 100
            logic.player_runtime.player2_dead = False

            self.reset_all_monsters(clear_dead=True)

            # Reset I/O system.
            if logic.io_manager:
                logic.io_manager.reset()
                from editor.io_system import get_connections

                for brush in logic.editor_state.brushes:
                    for conn in get_connections(brush):
                        conn.reset()
                for thing in logic.editor_state.things:
                    for conn in get_connections(thing):
                        conn.reset()

            # Gravity volumes: what the designer authored, to put back at Stop
            # (the grid built below says where they are).
            logic.gravity_runtime.start_session(logic.editor_state.brushes)

            # Build entity caches before constructing session-local physics.
            logic.world_runtime.build_entity_caches()

            from .physics import Soma
            from .spatial_grid import SpatialGrid

            self.spatial_grid = SpatialGrid(cell_size=512.0)
            self.spatial_grid.populate(
                logic.collision_runtime.world_collision_brushes())
            # The terrain is the world's too, and the editor can replace it
            # while the session runs: the grid asks for the current one.
            world_runtime = logic.world_runtime
            self.spatial_grid.set_terrain(lambda: world_runtime.terrain)
            # The volumes the grid filed, live from here on: spawn I/O (below)
            # and the physics world's first rebuild find them playing.
            logic.gravity_runtime.sync(self.spatial_grid)
            if self.physics_enabled:
                self.physics_world = Soma(self.spatial_grid)
                # Gravity volumes (read only while any exist).
                self.physics_world.gravity_field = logic.gravity_runtime
                self.physics_world.rebuild(logic.collision_runtime._physics_body_brushes)
            else:
                # Switched off: no physics world, and a prop_physics is scenery.
                self.physics_world = None
            logic.monster_ai.set_spatial_grid(self.spatial_grid)

            # Reset cinematic state.
            logic.cutscene_runtime.state = None
            logic.camera.camera_transition = None
            logic.render_runtime._hud_cinematic_last_active = False
            logic.render_runtime._hud_cinematic_fade_started = None

            # Start the health HUD hidden; player spawn uses the normal
            # fast 1.5-second fade-in followed by the 4-second fade-out.
            hud_now = time.perf_counter()
            logic.render_runtime._hud_health_alpha = 0.0
            logic.render_runtime._hud_health_last_value = logic.player_runtime.player_health
            logic.render_runtime._hud_health_fade_started = hud_now
            logic.render_runtime._hud_health_fade_from = 0.0
            logic.render_runtime._hud_health_fade_phase = "in"

            # Reset portal runtime state.
            logic.portal_runtime.reset_session()

            logic.interaction_runtime.level_complete_ui = None

            # Reset light fade transitions for a clean play session.
            logic.timing_runtime.light_fade_states.clear()
            if Light is not None:
                for thing in logic.editor_state.things:
                    if isinstance(thing, Light) and hasattr(
                        thing, "_fade_nominal"
                    ):
                        del thing._fade_nominal

            # The store, and the lights rockets carried (session things).
            logic.combat_runtime.clear_projectiles()
            logic.combat_runtime._gunfire_events.clear()

            # Spawn I/O is deliberately before timers and AI, matching the
            # original LogicThread ordering. This thread holds the tick lock,
            # so for now it is the I/O system's tick thread: spawn outputs are
            # delivered here, in place, in every session. (Before, the first
            # Play delivered them here and every later one queued them to the
            # next tick -- after the timers armed below.)
            claim = getattr(logic.io_manager, 'claim_tick_thread', None)
            if claim is not None:
                claim()
            self.fire_player_spawn_outputs()
            logic.timing_runtime.init_logic_timers()
            if claim is not None and _thread_alive(logic):
                # Setup is done: from here on the running loop is the tick
                # thread again, and outputs from this one are queued to it.
                claim(logic.ident)
            # Player events a previous session's AI queued are not this one's.
            discard = getattr(logic.trigger_runtime, 'discard_deferred_events', None)
            if discard is not None:
                discard()

        else:
            if (
                logic.cutscene_runtime.state
                and logic.cutscene_runtime.state.get("json_cutscene")
            ):
                logic.cutscene_runtime._finish_json_cutscene(
                    logic.cutscene_runtime.state,
                    fire_finished=False,
                )

            self.stop_monster_ai()
            discard = getattr(logic.trigger_runtime, 'discard_deferred_events', None)
            if discard is not None:
                discard()
            # An explosion still playing goes back to its type now: a FIRE
            # stopped mid-explosion is a FIRE in the editor, as authored.
            self.effect_store.cancel_returns()
            # Exploded barrels stand again; what the session added (barrels'
            # fireballs, spawned fires and monsters) goes.
            changed = logic.explosion_runtime.stop()
            logic.shake_runtime.stop()
            changed = self.remove_session_things() or changed
            if changed:
                logic.editor_state.mark_world_changed()
            logic.trigger_runtime._reset_trigger_state()
            logic.trigger_runtime.fired_once_triggers.clear()
            logic.player_runtime.collected_keys.clear()
            logic.trigger_runtime.hurt_trigger_timers.clear()
            logic.mover_runtime._reset_movers()
            logic.mover_runtime._reset_doors()
            logic.parenting_runtime._reset_parented_lights()
            logic.light_path_runtime.stop()
            logic.sky_cycle_runtime.stop()
            logic.texture_light_runtime.stop()
            logic.parenting_runtime._reset_parented_portals()
            logic.parenting_runtime._reset_parented_decals()
            logic.collision_runtime.clear_angled_brush_collision()
            logic.collision_runtime.forget_model_files()
            logic.collision_runtime.clear_deferred_models()
            logic.interaction_runtime.current_hud_message = ""
            logic.interaction_runtime.reset_hints()
            logic.interaction_runtime.current_hud_key_name = None
            logic.timing_runtime.timer_states.clear()
            logic.timing_runtime.light_fade_states.clear()
            logic.combat_runtime.reset_weapons()
            logic.combat_runtime.bullet_marks = []
            logic.combat_runtime.blood.clear()
            logic.player_runtime.damage_marks = []
            logic.player_runtime.damage_source = None
            logic.player_runtime.player_dead = False
            # The measured brushes are the session's: let them go.
            logic.player_runtime._brush_lows = None
            logic.combat_runtime.muzzle_flash_active = False

            logic.prop_runtime.stop()

            if self.physics_world is not None:
                self.physics_world.clear()
            self.physics_world = None
            logic.collision_runtime.release_physics_brushes()

            logic.monster_ai.set_spatial_grid(None)
            if self.spatial_grid is not None:
                self.spatial_grid.clear()
            self.spatial_grid = None
            logic.gravity_runtime.end_session()

            logic.mover_runtime.mover_path_states = {}
            logic.cutscene_runtime.state = None
            logic.camera.camera_transition = None
            logic.render_runtime._hud_cinematic_last_active = False
            logic.render_runtime._hud_cinematic_fade_started = None
            logic.render_runtime._hud_health_alpha = 0.5
            logic.render_runtime._hud_health_last_value = None
            logic.render_runtime._hud_health_fade_started = None
            logic.render_runtime._hud_health_fade_from = 0.5
            logic.render_runtime._hud_health_fade_phase = "idle"

            # Reset portal runtime state.
            logic.portal_runtime.reset_session()

            logic.interaction_runtime.level_complete_ui = None
            # The store, and the lights rockets carried (session things).
            logic.combat_runtime.clear_projectiles()
            logic.combat_runtime._gunfire_events.clear()

            self.reset_all_monsters(clear_dead=False)
            self.release_session_caches()

        # Plugin lifecycle runs only after the core session is coherent.
        if logic.plugins is not None:
            try:
                if enabled:
                    logic.plugins.dispatch_play_start(logic)
                else:
                    logic.plugins.dispatch_play_stop(logic)
            except Exception as exc:
                print(
                    "[LogicThread] plugin lifecycle dispatch failed: "
                    f"{exc}"
                )
            logic._plugin_emit("play_start" if enabled else "play_stop")

        if enabled:
            self.prepare_first_tick()

        # The AI thread starts last, once the session -- plugins' play-start
        # included -- is complete: it reads the world under the monster lock
        # alone, not the tick lock held for the rest of this.
        if enabled:
            self.start_monster_ai()

    def prepare_first_tick(self):
        """The first ticks' one-off work, done while Play starts (the world
        parked and tiered by the plugins' play-start): physics wakes what
        floats and parts what overlaps, and the level's kill height is
        measured. Each was a hitch on the first ticks of Play."""
        logic = self.logic
        try:
            if self.physics_world is not None:
                self.physics_world.prepare()
            logic.player_runtime.kill_height()
        except Exception as exc:            # the first tick does it instead
            print(f"[LogicThread] first tick not prepared: {exc}")

    #: What the player intentionally carries through a level change: the
    #: weapons they have, the one in hand, and their ammunition.
    LOADOUT_FIELDS = ("active_weapon", "weapons", "player_ammo")

    def carried_loadout(self) -> dict:
        """Capture the player's carried weapons for a level change."""
        logic = self.logic
        with logic._tick_lock:
            combat = logic.combat_runtime
            return {
                "active_weapon": combat.active_weapon,
                "weapons": sorted(combat.weapons),
                "player_ammo": combat.player_ammo,
            }

    def restore_loadout(self, loadout: dict) -> None:
        """Restore a carried weapon loadout after a new session starts."""
        logic = self.logic
        with logic._tick_lock:
            combat = logic.combat_runtime
            if "weapons" in loadout:
                combat.weapons = set(loadout["weapons"])
            if "active_weapon" in loadout:
                combat.active_weapon = loadout["active_weapon"]
            if "player_ammo" in loadout:
                combat.player_ammo = int(loadout["player_ammo"])

    def save_session(
        self,
        path: str,
        *,
        map_name: str = "",
        save_mode: str = "full",
        base_level: dict = None,
    ):
        logic = self.logic
        if not self.play_mode:
            return False, "Nothing to save — not in play mode."

        try:
            from engine import savegame

            # No plugin system (FIO_NO_PLUGINS, or it failed to load) means no
            # Big World session -- not a save that fails on None.
            # The tick lock, then the monster lock (the engine's lock order):
            # the MonsterAI thread inserts into monster_states, which the
            # snapshot reads, and a load replaces it under the thread.
            session = (logic.plugins.services.get("bigworld")
                       if logic.plugins is not None else None)
            if (session is not None and session.logic is logic
                    and session.streaming and session._started):
                with logic._tick_lock, self.monster_lock:
                    session.commit_all()
                    snapshot = savegame.build_snapshot(
                        logic,
                        map_name=map_name,
                        world_mode=savegame.WORLD_MODE_BIGWORLD,
                        cell_deltas=session.serialize_registry(),
                        base_world=session.base_identity(map_name),
                    )
            else:
                with logic._tick_lock, self.monster_lock:
                    snapshot = savegame.build_snapshot(
                        logic,
                        map_name=map_name,
                        save_mode=save_mode,
                        base_level=base_level,
                    )

            savegame.write(path, snapshot)
            mode_used = snapshot.get("save_mode", "full")
            world = snapshot.get("world_mode")
            label = f"{mode_used}/{world}" if world else mode_used
            return True, (
                f"Saved play session to '{os.path.basename(path)}' "
                f"({label})"
            )
        except Exception as exc:
            return False, f"Save failed: {exc}"

    def load_session(
        self,
        path: str,
        *,
        map_name: str = "",
        base_level: dict = None,
    ):
        logic = self.logic
        if not self.play_mode:
            return False, "Enter play mode before loading a session."

        try:
            from engine import savegame

            data = savegame.read(path)
            with logic._tick_lock, self.monster_lock:
                # Restoring is not game time either (see apply_play_mode).
                logic_resync = getattr(logic, 'request_clock_resync', None)
                if logic_resync is not None:
                    logic_resync()
                report = savegame.restore_auto(
                    logic,
                    data,
                    current_map_name=map_name,
                    base_level=base_level,
                )

            msg = f"Loaded play session from '{os.path.basename(path)}'"
            warning = report.get("warning")
            if warning:
                msg += f" — {warning}"
            return True, msg
        except FileNotFoundError:
            return False, f"Save file not found: {path}"
        except Exception as exc:
            return False, f"Load failed: {exc}"

    def release_session_caches(self):
        """Drop every reference held only for the finished play session."""
        logic = self.logic
        logic.world_runtime.release_session_indexes()
        logic.collision_runtime._collision_brushes_cache = []
        logic.collision_runtime._collision_rows = None
        logic.collision_runtime._model_collision_brushes = []
        logic.collision_runtime._curve_collision_brushes = []
        logic.collision_runtime._physics_body_brushes = []
        logic.mover_runtime._mover_brush_list = []
        logic.mover_runtime._door_brush_list = []
        logic.world_runtime.monster_spawn_health = {}
        # Placed decals are editor-world entities, not session-owned objects.
        # Drop the projection's references now; the next render prepare will
        # reconcile them from the current EditorState.
        logic.combat_runtime.blood.release_placed()

        if logic.io_manager is not None:
            logic.io_manager.reset()

        for player in (logic.player_runtime.player, logic.player_runtime.player2):
            if player is not None:
                player.ground_object = None
                player.release_movers()

    def start_monster_ai(self):
        logic = self.logic
        self.stop_monster_ai()
        if not getattr(logic, "threaded_ai", True):
            return
        self.monster_ai_thread = MonsterAIThread(
            logic,
            logic.monster_ai,
            self.monster_lock,
            tick_rate=30,
        )
        self.monster_ai_thread.start()

    def stop_monster_ai(self):
        logic = self.logic
        thread = self.monster_ai_thread
        self.monster_ai_thread = None
        if thread is not None:
            thread.stop()
            if (
                thread.is_alive()
                and thread is not threading.current_thread()
            ):
                thread.join(timeout=2.0)

    def reset_all_monsters(self, clear_dead=True):
        """Reset all monster AI state and capture authored spawn health."""
        logic = self.logic
        with self.monster_lock:
            logic.monster_ai.forget_monsters()

        if not MonsterThing:
            return

        if clear_dead:
            logic.world_runtime.monster_spawn_health = {}

        reset = []
        for thing in logic.editor_state.things:
            if not isinstance(thing, MonsterThing):
                continue

            reset.append(thing)
            if clear_dead:
                try:
                    logic.world_runtime.monster_spawn_health[
                        thing.properties.get("id")
                    ] = int(thing.properties.get("health", 100))
                except (TypeError, ValueError):
                    pass

            thing.properties.pop("is_shooting", None)
            thing.properties.pop("alert_icon", None)
            thing.properties.pop("_vel_y", None)
            if clear_dead:
                thing.properties.pop("dead", None)

            triggered = thing.properties.get("triggered", False)
            wake_sight = thing.properties.get("wake_on_sight", True)
            thing.properties["awake"] = bool(
                not (triggered or wake_sight)
            )

        JOURNAL.record_many(reset, STATE)

    def start_speakers_on_spawn(self):
        logic = self.logic
        if not logic.io_manager or not Speaker:
            return

        for thing in logic.editor_state.things:
            if not isinstance(thing, Speaker):
                continue
            if not bool(thing.properties.get("play_on_start", False)):
                continue

            target_name = thing.properties.get("name", "")
            target_id = thing.properties.get("id", "")
            logic.io_manager._execute_input(
                target_name,
                "PlaySound",
                "",
                "PlayerSpawn",
                target_id=target_id,
            )

    def fire_player_spawn_outputs(self):
        logic = self.logic
        if not logic.io_manager:
            return

        # Start-on speakers initialise before the PlayerStart output chain, so
        # an explicit OnPlayerSpawn connection can override authored state.
        self.start_speakers_on_spawn()

        start = self.spawn_start
        if start is not None:
            logic.io_manager.fire_output(start, "OnPlayerSpawn")
            logic._plugin_emit("player_spawn", start=start)
