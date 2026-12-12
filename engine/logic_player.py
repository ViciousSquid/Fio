"""
Player runtime for LogicThread.

Owns primary-player and split-screen Player 2 movement/input mechanics plus
the player's water-state sound feedback. LogicThread remains the tick-order
orchestrator.
"""

import math
import time
import threading
import glm

from .gameplay_sounds import ENTER_WATER_SOUND, EXIT_WATER_SOUND, WATER_WALK_SOUND
from .gravity_volumes import AFFECTS_PLAYER
from .physics import world_gravity

# Qt key values used by the engine's input state.
KEY_W = 0x57
KEY_S = 0x53
KEY_A = 0x41
KEY_D = 0x44
KEY_SPACE = 0x20
KEY_C = 0x43
# Qt::Key_Shift; kept numeric so the engine remains Qt-free.
KEY_SHIFT = 0x01000020

_WATER_LOUDNESS = 0.7


class LogicPlayer:
    """Runtime mechanics for the engine's player actors."""

    WATERWALK_INTERVAL = 0.45

    def __init__(self, logic):
        self.logic = logic
        self.player = None
        self.glasses_style = 'classic'
        self.player2 = None
        self._player_was_in_water = False
        self._waterwalk_timer = 0.0
        self.collected_keys = set()
        self.p2_turn_sensitivity = 10.0
        self.god_mode = False
        self.buddha_mode = False
        self.notarget = False
        self.player_health = 100
        self.player_max_health = 100
        #: Armor points, taken by damage before health (see
        #: LogicTriggers._apply_player_damage); given by armor pickups.
        self.player_armor = 0
        self.player_max_armor = 100
        self.player_dead = False
        self.damage_lock = threading.Lock()
        #: Where the next damage comes from, as (x, y, z), set by an attacker
        #: just before it calls LogicTriggers._apply_player_damage and taken
        #: there. None for damage with no direction (a hurt trigger, a crush).
        self.damage_source = None
        #: Recent damage with a direction, newest last: [x, y, z, time taken].
        #: The HUD's directional indicators (LogicRender publishes them).
        self.damage_marks = []
        self.player2_health = 100
        self.player2_max_health = 100
        self.player2_dead = False
        self._kill_height = None        # (world key, height); see kill_height
        self._brush_lows = None         # (epoch, {id(brush): (brush, low)})

    #: How far below the lowest geometry (and the spawn) the level's kill
    #: height is: room for a pit the terrain's coarse height estimate missed,
    #: and for a fall to look like one before the respawn.
    KILL_MARGIN = 1024.0
    #: Seconds a kill height stands when only the collision list changed.
    KILL_REFRESH = 0.5

    def kill_height(self):
        """The height below which a player or a falling Prop has left the
        world: :data:`KILL_MARGIN` under the lowest collision brush, the solid
        terrain's lowest point and the spawn, whichever is lowest. A level
        with none of these keeps the old fixed clamp
        (:data:`engine.player.Player.KILL_HEIGHT_DEFAULT`).

        Worked out again when the terrain, the world epoch or the spawn
        changes, and when the collision cache has, at most every
        :data:`KILL_REFRESH` seconds: Big World replaces that list nearly
        every tick while props stream in (far from the player, at the
        activation radius), and scanning a map's tens of thousands of
        brushes for it each tick was the logic thread's largest steady cost.
        Physics bodies are left out: they are not the level's geometry, and a
        falling Prop's own low point would keep the height under it."""
        from .player import Player
        logic = self.logic
        collision = getattr(logic, 'collision_runtime', None)
        brushes = getattr(collision, '_collision_brushes_cache', None) or ()
        world = getattr(logic, 'world_runtime', None)
        terrain = getattr(world, 'terrain', None)
        session = getattr(logic, 'session_runtime', None)
        start = getattr(session, 'spawn_start', None)
        epoch = getattr(getattr(logic, 'editor_state', None), 'world_epoch', 0)
        key = (id(brushes), len(brushes), id(terrain), epoch, id(start))
        cached = self._kill_height
        now = time.monotonic()
        if cached is not None:
            if cached[0] == key:
                return cached[1]
            if cached[0][2:] == key[2:] and 0.0 <= now - cached[2] < self.KILL_REFRESH:
                return cached[1]       # only the collision list: soon enough

        from .brush_placement import world_bounds
        # Each static brush's low point is measured once per world epoch: the
        # collision list changes whenever an entity comes or goes (a barrel's
        # debris), and re-measuring every brush and model proxy of the map
        # for that was tens of milliseconds. Movers and physics bodies move,
        # so they are measured each time, as before.
        memo = self._brush_lows
        if memo is None or memo[0] != epoch:
            memo = self._brush_lows = (epoch, {})
        known = memo[1]
        live = set()
        lows = []
        for brush in brushes:
            key_id = id(brush)
            entry = known.get(key_id)
            if entry is None and brush.get('_physics_body'):
                continue
            if entry is not None and entry[0] is brush:
                live.add(key_id)
                if entry[1] is not None:
                    lows.append(entry[1])
                continue
            try:
                low = float(world_bounds(brush)[1])
            except (KeyError, TypeError, ValueError, IndexError):
                low = None
            if not (brush.get('is_mover') or brush.get('is_door')):
                known[key_id] = (brush, low)
                live.add(key_id)
            if low is not None:
                lows.append(low)
        if len(known) > 2 * max(len(live), 64):
            for key_id in [k for k in known if k not in live]:
                del known[key_id]
        if terrain is not None:
            try:
                if terrain.is_solid():
                    lows.append(float(terrain._layer_height_range()[0]))
            except Exception:       # a terrain that cannot say: brushes decide
                pass
        if start is not None:
            try:
                lows.append(float(start.pos[1]))
            except (TypeError, ValueError, IndexError, AttributeError):
                pass
        lows = [v for v in lows if math.isfinite(v)]
        height = (min(lows) - self.KILL_MARGIN) if lows else Player.KILL_HEIGHT_DEFAULT
        self._kill_height = (key, height, now)
        return height

    def _place_void_exit(self, player, offset=0.0):
        """Give *player* the level's kill height and the spawn to go back to
        when it leaves the world (Player.leave_void)."""
        player.kill_height = self.kill_height()
        start = getattr(self.logic.session_runtime, 'spawn_start', None)
        point = None
        if start is not None:
            try:
                point = (float(start.pos[0]) + offset, float(start.pos[1]),
                         float(start.pos[2]))
            except (TypeError, ValueError, IndexError, AttributeError):
                point = None
        player.respawn_point = point

    def give_armor(self, amount):
        """Add *amount* armor, up to ``player_max_armor``."""
        self.player_armor = min(self.player_max_armor,
                                self.player_armor + max(0, int(amount)))

    def _bodies_near(self, player):
        """The physics bodies *player* collides with this tick (none with
        physics off, or for a player whose own physics is off)."""
        physics = self.logic.session_runtime.physics_world
        if physics is None or not getattr(player, 'physics_enabled', True):
            return None
        return physics.player_colliders(player)

    def update_primary(self, delta, keys, mouse_dx, mouse_dy):
        """Apply primary-player look, movement and physics for one tick."""
        logic = self.logic
        player = self.player
        if not player:
            return

        sensitivity = 0.002
        player.angle -= mouse_dx * sensitivity
        player.pitch -= mouse_dy * sensitivity
        player.pitch = max(-1.5, min(1.5, player.pitch))

        move_dir = glm.vec3(0)
        if KEY_W in keys:
            move_dir.z += 1
        if KEY_S in keys:
            move_dir.z -= 1
        if KEY_A in keys:
            move_dir.x += 1
        if KEY_D in keys:
            move_dir.x -= 1

        analog = getattr(logic.game_state, 'get_movement_axes', lambda: None)()
        if analog is not None:
            move_dir.x, move_dir.z = analog

        jump = KEY_SPACE in keys
        crouch = KEY_C in keys
        sprint = KEY_SHIFT in keys

        self._place_void_exit(player)
        gravity = world_gravity(logic.session_runtime.physics_world)
        args = (delta, move_dir, jump, crouch,
                logic.collision_runtime._collision_brushes_cache,
                logic.mover_runtime._mover_brush_list,
                logic.mover_runtime._door_brush_list,
                logic.world_runtime.terrain)
        kwargs = dict(spatial_grid=logic.session_runtime.spatial_grid,
                      sprint=sprint, bodies=self._bodies_near(player),
                      portal_holes=self._portal_holes())
        self._update_player(player, delta, gravity, args, kwargs)

    def _update_player(self, player, delta, gravity, args, kwargs):
        """One player's physics tick: its own path where no gravity volume
        pulls it (as always), else the framed one."""
        volumes = getattr(self.logic, 'gravity_runtime', None)
        if (volumes is None or not volumes.active
                or not volumes.affects & AFFECTS_PLAYER) and player.gravity_frame is None \
                and player.view_up is None:
            # No gravity volume about: the player's own path, as always.
            player.update(*args, gravity=gravity, **kwargs)
            return
        self._update_in_gravity(player, volumes, delta, gravity, args, kwargs)

    def _update_in_gravity(self, player, volumes, delta, gravity, args, kwargs):
        """The player's tick where gravity volumes are (engine.gravity_frame):
        its gravity looked up where it stands, its frame turned to that
        gravity where there is room, the tick run in that frame. Player 2
        is tracked apart from the primary player."""
        from .gravity_frame import step_player
        from .gravity_volumes import WORLD
        if volumes is None or not volumes.active:
            state = WORLD
        elif player is self.player:
            state = volumes.player_gravity(player.pos, delta)
        else:
            state = volumes.player2_gravity(player.pos, delta, player)
        logic = self.logic
        moving = tuple(logic.mover_runtime._mover_brush_list or ()) + tuple(
            logic.mover_runtime._door_brush_list or ())

        def update(frame, zero_g, scaled):
            player.update(*args, gravity=scaled, frame=frame, zero_g=zero_g, **kwargs)

        # The framed tick holds the player's position in its frame's
        # coordinates until it is carried back; the monster AI thread reads
        # the player's position under the monster lock, so it is held here
        # and the AI never sees the frame's coordinates as the world's.
        with logic.session_runtime.monster_lock:
            step_player(player, state, delta, gravity, update,
                        grid=kwargs.get('spatial_grid'), moving=moving)

    def _portal_holes(self):
        """The walls the portals open for the player (only the player
        transits portals, so only the player walks into them), after
        pushing the player out of any that closed since last tick."""
        portals = getattr(self.logic, 'portal_runtime', None)
        if portals is None:
            return ()
        return portals.release_player_from_closed_holes()

    def update_player2(self, delta):
        """Apply split-screen Player 2 input, look and physics for one tick."""
        logic = self.logic
        if not self.player2 or self.player2_dead:
            return

        p2 = logic.game_state.get_p2_input()
        p2_dir = glm.vec3(float(p2['move_x']), 0.0, float(p2['move_z']))

        turn_input = float(p2['look_dx'])
        self.player2.angle -= turn_input * self.p2_turn_sensitivity * delta
        self.player2.pitch -= float(p2['look_dy']) * 0.002
        self.player2.pitch = max(-1.5, min(1.5, self.player2.pitch))

        # Player 2 starts 32 units along from the spawn (qt_game_view).
        self._place_void_exit(self.player2, offset=32.0)
        args = (delta,
                p2_dir,
                bool(p2['jump']),
                False,
                logic.collision_runtime._collision_brushes_cache,
                logic.mover_runtime._mover_brush_list,
                logic.mover_runtime._door_brush_list,
                logic.world_runtime.terrain)
        kwargs = dict(spatial_grid=logic.session_runtime.spatial_grid,
                      bodies=self._bodies_near(self.player2))
        self._update_player(self.player2, delta,
                            world_gravity(logic.session_runtime.physics_world),
                            args, kwargs)

    def update_water_sounds(self, delta):
        """Queue sounds and monster-noise events from player water state."""
        logic = self.logic
        player = self.player
        if not player:
            return

        in_water = bool(player.in_water)

        if in_water and not self._player_was_in_water:
            logic.game_state.queue_sound(
                {'file': ENTER_WATER_SOUND, 'volume': 1.0})
            logic.combat_runtime._emit_noise_event(
                player.pos,
                source='water_enter',
                loudness=_WATER_LOUDNESS,
            )
            self._waterwalk_timer = 0.0
        elif not in_water and self._player_was_in_water:
            logic.game_state.queue_sound(
                {'file': EXIT_WATER_SOUND, 'volume': 1.0})
            logic.combat_runtime._emit_noise_event(
                player.pos,
                source='water_exit',
                loudness=_WATER_LOUDNESS,
            )

        self._player_was_in_water = in_water

        wading = (
            in_water
            and not player.swimming
            and player.on_ground
        )
        horiz_speed = math.hypot(
            player.velocity.x,
            player.velocity.z,
        )
        if wading and horiz_speed > 20.0:
            self._waterwalk_timer -= delta
            if self._waterwalk_timer <= 0.0:
                logic.game_state.queue_sound(
                    {'file': WATER_WALK_SOUND, 'volume': 0.8})
                self._waterwalk_timer = self.WATERWALK_INTERVAL
        else:
            self._waterwalk_timer = 0.0
