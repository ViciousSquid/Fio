"""
Monster AI – all enemy behaviour, patrol logic, sight, shooting, and physics.

PERF: All brush collision/raycast methods delegate to SpatialGrid,
reducing per-monster cost from O(all_brushes) to O(nearby_brushes).
"""

import threading
import time
import glm
import math

import numpy as np
from typing import Dict, List, Any, Optional
# The debug console is a Qt widget and lives in the editor package; the AI only
# wants somewhere to write a line.  Guarded exactly like the rest of the engine
# (see logic_thread) so the AI still runs - and is still testable - in the
# head-less player, where neither the editor package nor PyQt5 exists.
try:
    from editor.debug_console import debug_log
except ImportError:  # pragma: no cover - exercised by the head-less player
    def debug_log(category, message):
        print(f"[{category}] {message}")
from .change_journal import JOURNAL, STATE, set_positions, touch
from . import monster_table
from .monster_constants import (MONSTER_EYE_RISE, monster_body_rise,
                                monster_eye_rise, monster_sprite_height)
from .monster_facing import face_direction
from .monster_gravity import MonsterGravity
from .monster_alert import MonsterAlerts
from .monster_doors import MonsterDoors
from .monster_physics import MonsterPhysics, mass_of
from .portal_holes import HOLE_FRONT
from .spatial import TIER_DORMANT, tier_of
from .brush_placement import world_bounds
from .actor_filters import PASS_MONSTERS, PASS_SHOTS
from .constants import brush_aabb_bounds, is_solid_world_brush
from .physics import world_gravity
from .monster_constants import (
    MONSTER_SIGHT_RANGE,
    MONSTER_SHOOT_INTERVAL,
    MONSTER_SHOOT_ANIM_TIME,
    MONSTER_MOVE_SPEED,
    MONSTER_STOP_DISTANCE,
    MONSTER_TERMINAL_VEL,
    MONSTER_WALL_MARGIN,
    MONSTER_STUCK_THRESHOLD,
    MONSTER_DETOUR_RANGE,
    MONSTER_STUCK_PROGRESS,
    MONSTER_SIDESTEP_AFTER,
    MONSTER_SIDESTEP_TICKS,
    MONSTER_STUCK_CLEAR,
    MONSTER_SHOOT_SOUNDS,
    MONSTER_SHOOT_SOUND_DEFAULT,
    MONSTER_BITE_DISTANCE,
    MONSTER_BITE_DAMAGE_MULT,
    NOISE_HEARD_SECONDS,
)

try:
    from editor.things import PathNode, Monster as MonsterThing
except ImportError:
    PathNode = None
    MonsterThing = None


_NEAREST_ENEMY_MONOLITHIC_SMALL_COUNT = 64
_NEAREST_ENEMY_MONOLITHIC_MIN_TEAMS = 8
_NEAREST_ENEMY_MONOLITHIC_TEAM_RATIO = 0.25
_NEAREST_ENEMY_MONOLITHIC_MAX_COUNT = 1024


def _flatten_to_ground(direction):
    """Return a unit horizontal direction in the XZ plane, or ``None``.

Ground monsters ignore Y when moving.  A target directly above or below the
monster produces a zero horizontal vector; normalising that vector would
produce NaNs that can poison the spatial collision queries.  ``None`` makes
the caller leave the monster in place for that tick.
"""
    flat = glm.vec3(direction.x, 0.0, direction.z)
    length = glm.length(flat)
    if length < 1e-6:
        return None
    return flat / length


def _set_render_flag(thing, key, value):
    """Write a monster property its sprite is resolved from.

    The AI writes these every tick; the render projection is told only when
    the value actually changes, so a monster that keeps shooting costs no
    per-frame re-resolve.
    """
    props = thing.properties
    if props.get(key) != value:
        props[key] = value
        touch(thing)


class MonsterAI:
    """Handles all monster AI updates, patrol, sight, combat, and debug visualisation."""

    def __init__(self, logic_thread):
        self.lt = logic_thread                     # parent LogicThread
        self.monster_states: Dict[int, Dict[str, Any]] = {}
        self._debug_rays: List[Dict[str, Any]] = []   # for F7 debug lines
        self.monster_debug_active = False
        self._grid = None                          # SpatialGrid, set by LogicThread
        #: The dense projection the tick computes over; see _update_dense.
        self.table = monster_table.MonsterTable()
        self._sight_changed = np.zeros(0, dtype=bool)

        # Nearest-enemy batch. Every awake teamed monster without an aggro
        # target used to walk every monster, so the search was O(N^2) Python --
        # 22 ms per tick at 240 monsters. It is one dense pass now; see
        # _enemy_batch(). Invalidated at the top of every update and rebuilt on
        # the first query of the tick, so a map with no teams never builds it.
        self._enemy_rows = {}          # id(monster) -> row
        self._enemy_answered = np.zeros(0, dtype=bool)  # rows the batch answered
        self._enemy_monsters = ()      # row -> monster
        self._enemy_team_codes = {}    # team string -> MonsterTable team code
        self._enemy_nearest = None     # row -> nearest enemy row, or -1
        self._enemy_range = None       # the range the batch was built for
        self._enemy_ready = False      # has this tick's batch been attempted
        self._enemy_signature = None   # direct-helper validity signature
        self._enemy_pos = np.empty((0, 3), dtype=np.float64)
        # Camera-fitted Big World only (see _view_rect): this tick's resident
        # monsters, the off-screen cadence, and the time each monster sitting
        # a tick out is owed (id(monster) -> (monster, seconds)).
        self._tick_monsters = None
        self._offscreen_accum = 0.0
        self._owed = {}
        #: Monsters shoved by a blast: id(monster) -> [monster, vx, vz],
        #: world units a second, slowing by KNOCKBACK_DRAG (knock_back).
        self._knockback = {}
        #: The open portal pairs to see, shoot and chase through
        #: (engine.portal_sight), handed over by the portal runtime.
        self._portal_sight = None
        #: Whether ``table.portal_via`` holds any pair (cleared once when the
        #: portals close, not every tick).
        self._portal_via_rows = False
        #: Row -> the two legs of a shot fired through a portal pair this
        #: tick (the dense chase tests them; the shot flies them).
        self._shot_legs = {}
        #: ``{(id(monster), id(entrance)): its side of that entrance}`` for
        #: the monsters near an open one last tick (_portal_transit).
        self._portal_sides = {}
        #: (thing-list key, PathNodes) for detour searches; see _path_nodes.
        self._path_node_cache = None
        self.path_node_scans = 0        # thing-list scans by _path_nodes
        #: ids of the monsters on their way to a PathNode through a portal
        #: pair (state['_portal_goal']; _portal_patrol_aim). Empty, with no
        #: open pair, the patrol does no portal work at all.
        self._portal_goals = set()
        self.portal_route_checks = 0    # route searches by _portal_route_search
        #: Monsters in gravity volumes (engine.monster_gravity): with no
        #: volume, one attribute test a tick.
        self.gravity = MonsterGravity(self)
        #: What each monster perceived -- the "!" / "?" over its head -- and
        #: its investigation of a noise (engine.monster_alert).
        self.alerts = MonsterAlerts(self)
        #: Human type monsters opening doors, and their way back through
        #: them (engine.monster_doors).
        self.doors = MonsterDoors(self)
        #: Where physics bodies and monsters meet (engine.monster_physics):
        #: run by the logic thread after each physics step.
        self.physics = MonsterPhysics(self)
        #: Ground queries made to keep flyers out of the floor (_floor_clamp
        #: and the dense pass's batch): only for flyers that moved down.
        self.flyer_floor_checks = 0
        #: Chasing monsters that are stuck or sidestepping (_stuck_step):
        #: ``id(monster) -> [ticks without progress, sidestep ticks left,
        #: side, distance to the target when the spell began]``. A monster that is getting somewhere has no entry, so
        #: with nobody stuck this is empty and costs nothing to look at.
        self._chase_stuck = {}
        #: Set by a wall test made with a portal pair open (_mouth_clear,
        #: MonsterGravity._blocked): whether the box it tested was refused by
        #: an entrance's mouth -- reaching the opening but not taken at its
        #: point (PortalSight.mouths' ``refused``), or in the mouth and
        #: still meeting a solid there (its box does not fit through).
        self._mouth_refused = False
        #: The same for the first box of the last step (_try_step's step
        #: itself, before any slide): read by _stuck_step only while a pair
        #: is open, which resets it before the step.
        self._way_refused = False

    #: How fast a shove dies away (1/s): a monster pushed at v slides about
    #: v / KNOCKBACK_DRAG units.
    KNOCKBACK_DRAG = 6.0
    #: Below this speed a shove is over.
    KNOCKBACK_MIN_SPEED = 8.0
    #: Most wall-margin-long steps one tick's slide is tested in (1600 units
    #: a tick, 48000 u/s at 30 Hz: far beyond any blast's push).
    KNOCKBACK_MAX_STEPS = 16

    def knock_back(self, monster, dx, dz, speed):
        """Shove *monster* along (dx, dz) at *speed* (an explosion). Taken
        with the monster lock held; the slide runs in :meth:`update`,
        through the same wall test as walking, so a pushed monster stops at
        walls. Shoves add up."""
        length = (dx * dx + dz * dz) ** 0.5
        if length < 1e-6 or speed <= 0.0:
            return
        entry = self._knockback.get(id(monster))
        vx, vz = dx / length * speed, dz / length * speed
        if entry is None:
            self._knockback[id(monster)] = [monster, vx, vz]
        else:
            entry[1] += vx
            entry[2] += vz

    def mass_of(self, monster):
        """*monster*'s mass in kilograms, from its type (its table row's,
        resolved as the monster was set up)."""
        return mass_of(self.table, monster)

    def _apply_knockback(self, delta):
        """Slide every shoved monster on by this tick's share of its shove."""
        decay = math.exp(-self.KNOCKBACK_DRAG * delta)
        done = []
        for key, entry in self._knockback.items():
            monster, vx, vz = entry
            props = monster.properties
            if props.get('dead') or props.get('hidden'):
                done.append(key)
                continue
            x, y, z = (float(v) for v in monster.pos)
            if not (math.isfinite(vx) and math.isfinite(vz)):
                done.append(key)
                continue
            # The slide is tested along its path, not just where it ends: in
            # steps no longer than the wall margin (half the monster's box),
            # so a hard shove cannot carry the box clean over a thin wall.
            # Past KNOCKBACK_MAX_STEPS steps the rest of this tick's slide is
            # dropped rather than taken in longer, unsafe steps.
            reach = math.hypot(vx, vz) * delta
            steps = max(1, min(self.KNOCKBACK_MAX_STEPS,
                               math.ceil(reach / MONSTER_WALL_MARGIN)))
            scale = min(1.0, MONSTER_WALL_MARGIN * steps / reach) if reach > 0.0 else 1.0
            sx, sz = vx * delta * scale / steps, vz * delta * scale / steps
            moved = False
            for _ in range(steps):
                nx, nz = x + sx, z + sz
                if not self._monster_overlaps_wall(nx, y, nz, MONSTER_WALL_MARGIN):
                    x, z = nx, nz
                elif not self._monster_overlaps_wall(nx, y, z, MONSTER_WALL_MARGIN):
                    x = nx
                    sz = vz = 0.0
                elif not self._monster_overlaps_wall(x, y, nz, MONSTER_WALL_MARGIN):
                    z = nz
                    sx = vx = 0.0
                else:
                    vx = vz = 0.0
                    break
                moved = True
            if moved:
                if props.get('monster_type') == 'flying':
                    at = self._floor_clamp(monster, glm.vec3(x, y, z))
                    x, y, z = at.x, at.y, at.z
                monster.pos = [x, y, z]
            vx, vz = vx * decay, vz * decay
            if vx * vx + vz * vz < self.KNOCKBACK_MIN_SPEED ** 2:
                done.append(key)
            else:
                entry[1], entry[2] = vx, vz
        for key in done:
            del self._knockback[key]

    def set_spatial_grid(self, grid):
        """Called by LogicThread after populating the grid."""
        self._grid = grid

    def forget_monsters(self):
        """Drop every reference a finished session left to its monsters.

        The dense table and the nearest-enemy batch hold the monster objects
        (and their property dicts) until the next tick rebuilds them -- which,
        after Stop, is the next Play, possibly on another map. Debug Tables
        also showed that stale table as if it were live.
        """
        self.monster_states = {}
        # Sprites a gravity volume turned go upright before their rows go:
        # the editor and the next Play would otherwise keep them turned.
        self.gravity.drop_sprites()
        self.table.gather(())
        self.table.path = 'not run'
        self.table.phase_ms = {}
        self.table.rays_cast = self.table.python_rows = 0
        self._enemy_rows = {}
        self._enemy_monsters = ()
        self._enemy_team_codes = {}
        self._enemy_nearest = None
        self._enemy_ready = False
        self._enemy_signature = None
        self._tick_monsters = None
        self._offscreen_accum = 0.0
        self._owed = {}
        self._knockback = {}
        self._chase_stuck = {}
        self.physics.forget()
        self._portal_goals = set()
        self._debug_rays.clear()
        self.gravity.forget()
        self.doors.forget()

    # -------------------------------------------------------------------------
    # Main update entry point
    # -------------------------------------------------------------------------

    def update(self, delta: float):
        """Called every tick from LogicThread._tick_play_mode."""
        if not self.lt.player_runtime.player or not MonsterThing:
            return

        if self.lt.player_runtime.player_dead:
            return

        player_pos = self.lt.player_runtime.player.pos
        self._debug_rays.clear()
        # Spells of being more alert count down (only monsters in one); a
        # player's projectile in flight is noticed (engine.monster_alert).
        self.alerts.tick(delta)
        portals = getattr(self.lt, 'portal_runtime', None)
        if portals is not None and portals.monster_exit_pushes:
            # Monsters that stood in the player's way at a portal's exit.
            for monster, (vx, _vy, vz), _portal in portals.drain_monster_exit_pushes():
                speed = math.hypot(vx, vz)
                if speed > 0.0:
                    self.knock_back(monster, vx, vz, speed)
        if self._knockback:
            self._apply_knockback(delta)
        # The batch describes one tick. Dropping it here rather than building
        # it means a map with no teams never pays for one.
        self._enemy_ready = False
        self._enemy_nearest = None
        self._enemy_signature = None

        # PERF: iterate the precomputed monster list instead of isinstance-
        # scanning every brush/thing in the level every tick.
        monster_things = self.lt.world_runtime.monster_things
        # Fitted to an overhead camera, the pass and the enemy searches use
        # the resident monsters only: a parked (DORMANT) monster is hidden and
        # disabled, neither acts nor can be a target, so it is left out rather
        # than gathered and skipped every tick. Otherwise nothing new is kept
        # and they read the logic thread's list exactly as before.
        rect = self._view_rect()
        if rect is not None:
            monster_things = self._tick_monsters = [
                m for m in monster_things if tier_of(m) != TIER_DORMANT]
        else:
            self._tick_monsters = None

        path = self._fallback_reason()
        self.table.path = path
        row_delta, sit_out = self._offscreen_rows(monster_things, delta, player_pos, rect)
        gravity_rows = None
        gathered = False
        if self.gravity.wanted():
            # Monsters under a gravity volume's gravity (engine.monster_gravity),
            # chosen over the table's columns: gathered here, once, for the
            # whole tick.
            self.table.gather(monster_things)
            gathered = True
            gravity_rows = self.gravity.select(delta)
        if gravity_rows is not None:
            self._update_with_gravity(monster_things, delta, player_pos, path,
                                      row_delta, sit_out, gravity_rows)
        elif path == 'dense':
            self._update_dense(monster_things, delta if row_delta is None else row_delta,
                               player_pos, sit_out, gathered=gathered)
        else:
            # The table describes the dense pass; say it did not run.
            self.table.rows_read = 0
            for i, thing in enumerate(monster_things):
                if row_delta is None:
                    self._update_monster(thing, delta, player_pos)
                elif not sit_out[i]:
                    self._update_monster(thing, float(row_delta[i]), player_pos)

        if self._portal_sight is not None or self._portal_sides:
            self._portal_transit(monster_things)

        # ---- Player death check (after all monsters processed) ----
        if self.lt.player_runtime.player_health <= 0 and not self.lt.player_runtime.player_dead:
            self.lt.player_runtime.player_dead = True
            start = self.lt.session_runtime.spawn_start
            if self.lt.io_manager and start is not None:
                # The start this session began at reports the death.
                self.lt.io_manager.fire_output(start, 'OnPlayerDeath')
            debug_log("MonsterAI", "Player has died.")

    #: How near an open entrance's mouth a monster is followed, tick to
    #: tick, to see it cross (a wall-test margin, its box, and a step).
    PORTAL_NEAR = 100.0 + 64.0 + 32.0

    def _portal_transit(self, monsters):
        """Take each monster that walked into an open portal through it:
        its middle crossed the entrance's aperture front to back since last
        tick. Followed only near an open entrance (engine.portal_sight's
        broad phase over the table's positions); nothing with none open."""
        sight = self._portal_sight
        if sight is None or not sight.count or not monsters:
            self._portal_sides = {}
            return
        t = self.table
        n = len(monsters)
        if t.count == n and t.rows_read == n and t.monsters == monsters:
            # The table's positions (as this tick began): the broad phase.
            pts = t.pos[:n].astype(np.float64)
        else:
            pts = np.array([m.pos for m in monsters], dtype=np.float64).reshape(-1, 3)
        pts[:, 1] += PORTAL_MOUTH_RISE
        rows, pairs = sight.near(pts, self.PORTAL_NEAR)
        before = self._portal_sides
        sides = {}
        carried = None                  # ids of monsters taken through
        for i, k in zip(rows, pairs):
            monster = monsters[i]
            if carried is not None and id(monster) in carried:
                continue                # once a pass: it stands elsewhere now
            if monster.properties.get('dead'):
                continue
            centre = self._portal_point(*monster.pos)
            x, y, z = sight.local(k, centre)
            # By entrance, not by k: the sight is rebuilt as pairs open and
            # close, and a later entrance then takes an earlier one's index.
            key = (id(monster), id(sight.portals[k][0]))
            was = before.get(key)
            row = sight._rows[k]
            if (was is not None and was >= 0.0 > z
                    and abs(x) <= row[4] and abs(y) <= row[5]):
                self._carry_monster(monster, sight, k, centre)
                if carried is None:
                    carried = set()
                carried.add(id(monster))
                continue
            sides[key] = z
        if carried:
            # Sides seen before a monster was carried are not where it is:
            # each entrance near where it stands now sees it afresh (no
            # transit on it this pass), so the next pass finds a crossing.
            sides = {key: z for key, z in sides.items() if key[0] not in carried}
            moved = [m for m in monsters if id(m) in carried]
            pts = np.array([m.pos for m in moved], dtype=np.float64).reshape(-1, 3)
            pts[:, 1] += PORTAL_MOUTH_RISE
            rows, pairs = sight.near(pts, self.PORTAL_NEAR)
            for i, k in zip(rows, pairs):
                monster = moved[i]
                sides[(id(monster), id(sight.portals[k][0]))] = float(
                    sight.local(k, tuple(pts[i].tolist()))[2])
        self._portal_sides = sides

    @staticmethod
    def _portal_point(x, y, z):
        """The point of a monster at ``(x, y, z)`` that walks through a
        portal: :meth:`_portal_transit` takes it through when this crosses
        an aperture, so a gravity row's wall test (MonsterGravity._blocked)
        opens a mouth only for a body whose point is in that aperture."""
        return (float(x), float(y) + PORTAL_MOUTH_RISE, float(z))

    def _carry_monster(self, monster, sight, k, centre):
        """Put *monster* through pair *k*: out of the exit clear of its wall,
        facing the way it went in, turned through."""
        out = sight.carry(k, centre, out=MONSTER_WALL_MARGIN + 8.0)
        at = glm.vec3(out[0], out[1] - PORTAL_MOUTH_RISE, out[2])
        if (monster.properties.get('monster_type') == 'flying'
                and not monster.properties.get('dead')):
            at = self._floor_clamp(monster, at)     # never into the exit's floor
        monster.pos = [at.x, at.y, at.z]
        a = math.radians(float(monster.properties.get('angle', 0.0)))
        face_direction(monster, sight.carry_dir(k, (math.sin(a), 0.0, math.cos(a))))
        portal_a, portal_b = sight.portals[k]
        if self._portal_goals and id(monster) in self._portal_goals:
            # Through: the way it was going for its PathNode is done.
            self._drop_portal_goal(monster, self.monster_states.get(id(monster)),
                                   'transited')
        knock = self._knockback.get(id(monster))
        if knock is not None:
            vx, _vy, vz = sight.carry_dir(k, (knock[1], 0.0, knock[2]))
            knock[1], knock[2] = vx, vz
        self.lt._plugin_emit("portal_monster_transit", monster=monster,
                             portal_from=portal_a, portal_to=portal_b)
        debug_log("Portal", f"Monster '{monster.properties.get('name', '?')}' transited "
                  f"'{portal_a.properties.get('name')}' -> '{portal_b.properties.get('name')}'")

    def _update_with_gravity(self, monsters, delta, player_pos, path, row_delta,
                             sit_out, gravity_rows):
        """The tick where some monsters are under a gravity volume's
        gravity (engine.monster_gravity): every other monster as ever, the
        gravity rows sitting that pass out (they stay in its table, so they
        are still seen as targets), then each of them on its own."""
        held = np.zeros(len(monsters), dtype=bool)
        held[gravity_rows] = True
        skip = held if sit_out is None else (np.asarray(sit_out, dtype=bool) | held)
        if path == 'dense':
            self._update_dense(monsters, delta if row_delta is None else row_delta,
                               player_pos, skip, gathered=True)
        else:
            self.table.rows_read = 0
            for i, thing in enumerate(monsters):
                if skip[i]:
                    continue
                self._update_monster(
                    thing, delta if row_delta is None else float(row_delta[i]), player_pos)
        for row in gravity_rows.tolist():
            if sit_out is not None and sit_out[row]:
                continue
            self.gravity.update_row(
                row, delta if row_delta is None else float(row_delta[row]), player_pos)

    #: Set False to run every monster through the per-monster path (the
    #: reference the dense pass is tested against).
    DENSE_UPDATE = True

    #: Below this many chasing rows the dense pass hands the row to
    #: :meth:`_update_monster` instead of batching it -- only when no other
    #: row is irregular this tick. 1 means never: the batch always runs.
    #: Measured (CPython 3.13, NumPy 2.5.3; tests/performance/
    #: test_monster_chase_crossover_benchmark.py): one chasing monster costs
    #: about 0.52 ms batched and 0.10 ms stepped on its own, and at 2 the
    #: monster ends each tick in the same place and state
    #: (tests/monster_ai/test_chase_crossover.py). It is held at 1 because
    #: the per-monster step does not write the row's MonsterTable columns
    #: (dist_sq, ground_y, in_sight, target, target_pos, shoot_timer, pos),
    #: so Debug Tables would show last tick's values for that monster.
    CHASE_ROWS_BELOW = 1

    def _view_rect(self):
        """Return the overhead simulation rectangle ``(hx, hz)`` or ``None``.

The Big World session exposes ``tiers.near_rect`` only for the fitted overhead camera.
First-person sessions return ``None``, preserving the normal all-monster
tick path.
"""
        plugins = self.lt.plugins
        if plugins is None:
            return None
        session = plugins.services.get("bigworld")
        if session is None:
            return None
        rect = session.tiers.near_rect
        return rect if rect else None

    #: Seconds between AI passes for monsters off screen (see
    #: :meth:`_offscreen_rows`).
    OFFSCREEN_INTERVAL = 0.2

    def _offscreen_rows(self, monsters, delta, player_pos, rect):
        """Return per-row elapsed time and the rows to skip this tick.

This throttling is active only for a fitted overhead view.  Off-screen
monsters accumulate elapsed time and run every ``OFFSCREEN_INTERVAL``;
visible monsters continue at the normal tick rate.  A delayed row receives
all accumulated time when it runs, so simulation time is not lost.
"""
        if rect is None or not monsters:
            self._offscreen_accum = 0.0
            self._owed = {}
            return None, None
        n = len(monsters)
        xz = np.array([(m.pos[0], m.pos[2]) for m in monsters], dtype=np.float64)
        off = ((np.abs(xz[:, 0] - float(player_pos[0])) > float(rect[0]))
               | (np.abs(xz[:, 1] - float(player_pos[2])) > float(rect[1])))
        prev = self._owed               # id(monster) -> (monster, seconds)

        def _owed(m):
            entry = prev.get(id(m))
            return entry[1] if entry is not None and entry[0] is m else 0.0
        owed = (np.fromiter(map(_owed, monsters), dtype=np.float64, count=n)
                if prev else np.zeros(n))
        # The epsilon keeps a whole number of fixed ticks on the interval: six
        # 1/30 s ticks sum to just under 0.2 in floating point.
        self._offscreen_accum += delta
        due = self._offscreen_accum >= self.OFFSCREEN_INTERVAL - 1e-9
        if due:
            self._offscreen_accum = 0.0
        sit_out = off & (not due)
        if not sit_out.any() and not owed.any():
            self._owed = {}
            return None, None
        row_delta = owed + delta
        # The entry holds the monster itself, so its id cannot be reused by
        # another object while the time is owed.
        self._owed = {id(monsters[i]): (monsters[i], float(row_delta[i]))
                      for i in np.flatnonzero(sit_out).tolist()}
        return row_delta, sit_out

    def _fallback_reason(self):
        """``'dense'``, or why this tick runs the per-monster path (Debug Tables).

        The dense pass needs the spatial grid (its batched ground and wall
        queries), and it leaves two whole-tick modes to the per-monster path:
        ``notarget`` (a cheat, where every monster only patrols) and the F7
        debug view (which draws every monster's sight ray).
        """
        if not self.DENSE_UPDATE:
            return 'per-monster (DENSE_UPDATE off)'
        if self._grid is None:
            return 'per-monster (no spatial grid)'
        if self.lt.player_runtime.notarget:
            return 'per-monster (notarget)'
        if self.monster_debug_active:
            return 'per-monster (F7 debug view)'
        return 'dense'

    def _update_dense(self, monsters, delta: float, player_pos, sit_out=None,
                      gathered=False):
        """Every monster's tick as columns: gather, batch, scatter, then events.

        The same decisions :meth:`_update_monster` makes, made for all rows at
        once over :class:`engine.monster_table.MonsterTable`:

        * ground height for every falling or walking monster is one batched
          grid query, wall tests for every step one more;
        * target, distance and sight are array expressions, in the float32
          arithmetic the ``glm`` path used, so thresholds agree with it;
        * a line-of-sight ray is cast only for a monster whose shot is due --
          the one place its answer is used;
        * positions and state go back to the objects in one scatter.

        What stays Python is what is irregular or rare: a row whose tick is
        unusual (it wakes, it has a kill input or a named target, its aggro
        target has gone) runs :meth:`_update_monster`; shots, sight changes,
        patrol and sound investigation run per row, in row order, after the
        batch. One difference in ordering is deliberate and bounded: every
        monster's step is applied before any shot, so a monster killed by an
        earlier monster's shot this tick has already taken that tick's step.
        """
        t = self.table
        clock = time.perf_counter
        phase = {}
        started = clock()
        if not gathered:        # (the gravity rows' tick gathered it already)
            t.gather(monsters)
        n = t.count
        phase['gather'] = clock()
        if not n:
            t.phase_ms = {}
            return
        props = t.props
        states = self.monster_states
        self._sight_changed = np.zeros(n, dtype=bool)
        # *delta* may be one number or one per row, and *sit_out* marks rows
        # that skip this tick altogether (see _offscreen_rows). A plain number
        # with no mask is the ordinary tick for every row, exactly as before.
        dt = np.asarray(delta, dtype=np.float64)
        dt = dt[:n] if dt.ndim > 0 else np.full(n, float(dt))

        hidden = t.hidden[:n]
        skip = hidden | t.disabled[:n]
        if sit_out is not None:
            # A row sitting the tick out is not touched at all, exactly as the
            # per-monster path does not call _update_monster for it.
            sitting = np.asarray(sit_out, dtype=bool)[:n]
            skip = skip | sitting
            hidden = hidden & ~sitting
        dead = ~skip & t.dead[:n]
        mode = t.mode[:n]
        mode[dead] = monster_table.MODE_DEAD

        # Hidden and dead monsters are never mid-shot.
        for row in np.flatnonzero(hidden | dead):
            p = props[row]
            if 'is_shooting' in p:
                del p['is_shooting']
            if p.get('alert_icon'):
                self.alerts.clear(monsters[row])

        # ---- Dead monsters fall, as one batch -----------------------------
        dead_rows = np.flatnonzero(dead)
        if len(dead_rows):
            self._fall_dead(t, dead_rows, dt[dead_rows])
        phase['fall'] = clock()

        alive = ~skip & ~dead
        awake = alive & t.awake[:n]
        asleep = alive & ~t.awake[:n]
        pos32 = t.pos[:n].astype(np.float32)
        px, py, pz = float(player_pos[0]), float(player_pos[1]), float(player_pos[2])
        player32 = np.array((px, py, pz), dtype=np.float32)
        sight_sq = MONSTER_SIGHT_RANGE * MONSTER_SIGHT_RANGE
        nearest = None
        scalar = np.zeros(n, dtype=bool)

        # ---- Sleeping monsters: does anything wake them? -------------------
        waiting = asleep & t.triggered[:n]
        mode[waiting] = monster_table.MODE_WAITING
        scalar |= asleep & ~t.triggered[:n] & ~t.wake_on_sight[:n]
        watching = np.flatnonzero(asleep & ~t.triggered[:n] & t.wake_on_sight[:n])
        if len(watching):
            d = player32 - pos32[watching]
            seen = (d[:, 0] * d[:, 0] + d[:, 1] * d[:, 1] + d[:, 2] * d[:, 2]) <= sight_sq
            woke = seen.copy()
            teamed = ~seen & (t.team[:n][watching] >= 0)
            if teamed.any():
                nearest = self._enemy_batch(MONSTER_SIGHT_RANGE, t)
                for i in np.flatnonzero(teamed):
                    row = int(watching[i])
                    if nearest is not None:
                        woke[i] = nearest[row] >= 0
                    else:
                        woke[i] = self._find_closest_enemy_team_monster(
                            monsters[row], props[row].get('team', ''),
                            player_pos, MONSTER_SIGHT_RANGE) is not None
            listening = ~woke & t.can_hear[:n][watching]
            if listening.any() and self.lt.combat_runtime.get_recent_noise_events(
                    max_age=NOISE_HEARD_SECONDS):
                for i in np.flatnonzero(listening):
                    # Heard (and perceived: the "!" is up): awake now; the
                    # row's tick is the per-monster one below.
                    heard_by = monsters[int(watching[i])]
                    woke[i] = self.alerts.hear(heard_by) is not None
                    if woke[i]:
                        heard_by.properties['awake'] = True
            scalar[watching[woke]] = True
            mode[watching[~woke]] = monster_table.MODE_ASLEEP

        phase['wake'] = clock()

        # ---- Awake monsters: which ticks are irregular? --------------------
        awake_rows = np.flatnonzero(awake)
        aggro_row = np.full(n, -1, dtype=np.int64)
        row_of = t.row_of
        for row in awake_rows:
            p = props[row]
            if (p.get('_kill', False) or p.get('target_name', None) is not None
                    or p.get('non_hostile', False)):
                # Non-hostile monsters take the per-monster path, which
                # keeps them off the player (see _update_monster).
                scalar[row] = True
                continue
            aggro_id = p.get('_aggro_target', None)
            if aggro_id is not None:
                target_row = row_of.get(aggro_id)
                if target_row is None or props[target_row].get('dead', False):
                    scalar[row] = True       # the per-monster path drops it
                else:
                    aggro_row[row] = target_row
        chase = awake & ~scalar
        rows = np.flatnonzero(chase)
        if 0 < len(rows) < self.CHASE_ROWS_BELOW and not scalar.any():
            # One monster to step, and no irregular row to order it against:
            # its tick is the per-monster one (see CHASE_ROWS_BELOW).
            scalar[rows] = True
            rows = rows[:0]
        mode[scalar] = monster_table.MODE_SCALAR

        phase['classify'] = clock()
        if len(rows):
            self._chase(t, rows, aggro_row, pos32, player32, player_pos,
                        nearest, dt[rows])
        phase['chase'] = clock()

        # ---- Irregular rows, events, search: Python, in row order ----------
        # This tick's columns, as the batch left them: a row run through the
        # per-monster path below may look for enemies and re-gather the table
        # (MonsterAI._enemy_batch, once positions have moved), which would
        # reset them for every row after it -- a searching row then skipped
        # its search, a firing row its shot.
        fired = t.fired[:n].copy()
        mode_now = t.mode[:n].copy()
        target_now = t.target[:n].copy()
        dist_now = t.dist_sq[:n].copy()
        sight_now = t.in_sight[:n].copy()
        target_pos_now = t.target_pos[:n].copy()
        via_now = t.portal_via[:n].copy()
        event_rows = np.flatnonzero(scalar | fired
                                    | (mode_now == monster_table.MODE_SEARCH)
                                    | self._sight_changed[:n])
        t.python_rows = len(event_rows)
        crossfire = self._table_crossfire
        shot_legs = self._shot_legs     # this tick's shots through a pair
        for row in event_rows:
            row = int(row)
            thing = monsters[row]
            if scalar[row]:
                self._update_monster(thing, float(dt[row]), player_pos)
                continue
            if thing.properties.get('dead', False):
                continue                     # killed earlier in this tick
            state = states[id(thing)]
            # The target monster, aggro or nearest enemy: what the
            # per-monster path calls aggro_monster.
            aggro_monster = monsters[int(target_now[row])] if target_now[row] >= 0 else None
            if self._sight_changed[row]:
                if sight_now[row]:
                    self._sight_gained(thing, aggro_monster)
                else:
                    self._sight_lost(thing, aggro_monster, float(dist_now[row]))
            if fired[row]:
                target_pos = glm.vec3(*map(float, target_pos_now[row]))
                eye = glm.vec3(float(pos32[row, 0]),
                               float(pos32[row, 1]) + monster_eye_rise(props[row]),
                               float(pos32[row, 2]))
                if aggro_monster is not None:
                    target_eye = glm.vec3(
                        target_pos.x,
                        target_pos.y + monster_eye_rise(aggro_monster.properties),
                        target_pos.z)
                elif via_now[row] >= 0:
                    # The player's image through a portal pair: its eye.
                    target_eye = glm.vec3(
                        target_pos.x,
                        target_pos.y + self.lt.player_runtime.player.camera_height,
                        target_pos.z)
                else:
                    target_eye = glm.vec3(px, py + self.lt.player_runtime.player.camera_height, pz)
                self._monster_attack(thing, props[row].get('monster_type', 'human'),
                                     target_pos, aggro_monster,
                                     float(dist_now[row]), eye, target_eye,
                                     crossfire=crossfire,
                                     legs=shot_legs.get(row) if shot_legs else None,
                                     via=int(via_now[row]))
            if mode_now[row] == monster_table.MODE_SEARCH:
                if aggro_monster is not None:
                    thing.properties.pop('_aggro_target', None)
                self._search(thing, state, props[row].get('monster_type', 'human'),
                             float(dt[row]), player_pos)
        if shot_legs:
            shot_legs.clear()
        phase['events'] = clock()
        # Published whole, so a reader between ticks never sees half of one.
        phase_ms = {}
        last = started
        for name in ('gather', 'fall', 'wake', 'classify', 'chase', 'events'):
            phase_ms[name] = (phase[name] - last) * 1000.0
            last = phase[name]
        t.phase_ms = phase_ms

    def _gravity(self):
        """Gravity from the live physics, the one authority for it."""
        session = getattr(self.lt, 'session_runtime', None)
        return world_gravity(getattr(session, 'physics_world', None))

    def _fall_dead(self, t, rows, delta):
        """Dead monsters drop to the ground: the per-monster rule, batched."""
        props = t.props
        pos = t.pos[rows]
        ground = self._grid.raycast_down_batch(pos[:, 0], pos[:, 2], pos[:, 1],
                                               passes=PASS_MONSTERS)
        t.ground_y[rows] = ground
        vel = np.array([props[r].get('_vel_y', 0.0) for r in rows], dtype=np.float64)
        target_y = ground + t.sprite_height[rows] / 2.0
        has_ground = ~np.isnan(ground)
        falling = has_ground & (pos[:, 1] > target_y + 1.0)
        settle = has_ground & ~falling & (np.abs(pos[:, 1] - target_y) > 1.0)
        new_vel = np.where(has_ground & falling, vel, 0.0)
        dl = np.broadcast_to(np.asarray(delta, dtype=np.float64), (len(rows),))[falling]
        fv = vel[falling] + self._gravity() * dl
        fv = np.maximum(fv, MONSTER_TERMINAL_VEL)
        new_y = pos[falling, 1] + fv * dl
        landed = new_y <= target_y[falling]
        new_y[landed] = target_y[falling][landed]
        fv[landed] = 0.0
        new_vel[falling] = fv
        out_y = pos[:, 1].copy()
        out_y[falling] = new_y
        out_y[settle] = target_y[settle]
        moved = falling | settle
        monsters = t.monsters
        for i, row in enumerate(rows):
            if props[row].get('_vel_y') != new_vel[i] or '_vel_y' not in props[row]:
                props[row]['_vel_y'] = float(new_vel[i])
        if moved.any():
            which = rows[moved]
            out = pos[moved].copy()
            out[:, 1] = out_y[moved]
            self.table.pos[which] = out           # the column, not an entity
            set_positions([monsters[r] for r in which], out)

    def _chase(self, t, rows, aggro_row, pos32, player32, player_pos, nearest, delta):
        """Awake monsters with a regular tick: gravity, target, step, shot timers."""
        monsters = t.monsters
        props = t.props
        states = self.monster_states
        n = t.count
        # Per-monster state is created on the first awake tick, as before.
        state_for = self._state_for
        row_states = [state_for(monsters[row]) for row in rows]
        t.gather_states(rows, row_states)
        p32 = pos32[rows]
        # One delta per chased row (rows sitting this tick out were never
        # chased); a plain number still works.
        delta = np.broadcast_to(np.asarray(delta, dtype=np.float64), (len(rows),))

        # ---- Gravity for ground monsters (one batched ground query) -------
        ground_rows = ~t.flying[rows]
        gravity_y = np.full(len(rows), np.nan)
        vel = t.vel_y[rows].copy()
        if ground_rows.any():
            g = np.flatnonzero(ground_rows)
            x = p32[g, 0].astype(np.float64)
            y = p32[g, 1].astype(np.float64)
            z = p32[g, 2].astype(np.float64)
            ground = self._grid.raycast_down_batch(x, z, y + 10.0, passes=PASS_MONSTERS)
            t.ground_y[rows[g]] = ground
            half = t.sprite_height[rows[g]] / 2.0
            v = vel[g]
            has_ground = ~np.isnan(ground)
            foot = y - half
            falling = has_ground & (foot > ground + 1.0)
            dg = delta[g][falling]
            fv = np.maximum(v[falling] + self._gravity() * dg, MONSTER_TERMINAL_VEL)
            new_foot = foot[falling] + fv * dg
            landed = new_foot <= ground[falling]
            new_foot[landed] = ground[falling][landed]
            fv[landed] = 0.0
            gy = np.full(len(g), np.nan)
            gy[falling] = new_foot + half[falling]
            desired = ground + half
            settle = has_ground & ~falling & (np.abs(y - desired) > 1.0)
            gy[settle] = desired[settle]
            v = np.where(has_ground & ~falling, 0.0, v)
            v[falling] = fv
            vel[g] = v
            gravity_y[g] = gy
        t.vel_y[rows] = vel
        # The rest of the tick starts from where gravity left each monster, as
        # the per-monster path does (glm reads the new position as float32).
        fell = ~np.isnan(gravity_y)
        p32 = p32.copy()
        p32[fell, 1] = gravity_y[fell].astype(np.float32)

        # ---- Target: aggro monster, nearest enemy, else the player --------
        target = np.full(len(rows), monster_table.TARGET_PLAYER, dtype=np.int32)
        target_pos = np.broadcast_to(player32, (len(rows), 3)).copy()
        has_aggro = aggro_row[rows] >= 0
        target[has_aggro] = aggro_row[rows][has_aggro]
        teamed = ~has_aggro & (t.team[rows] >= 0)
        if teamed.any():
            if nearest is None:
                nearest = self._enemy_batch(MONSTER_SIGHT_RANGE, t)
            teamed_idx = np.flatnonzero(teamed)
            if nearest is not None:
                query_rows = rows[teamed_idx]
                enemy_rows = nearest[query_rows]
                valid = enemy_rows >= 0
                target[teamed_idx[valid]] = enemy_rows[valid]
            else:
                # Only the exceptional no-table path retains the scalar
                # reference implementation. Normal dense ticks already
                # have their MonsterTable gathered.
                for i in teamed_idx:
                    row = rows[i]
                    found = self._find_closest_enemy_team_monster(
                        monsters[row], props[row].get('team', ''), player_pos,
                        MONSTER_SIGHT_RANGE)
                    enemy = t.row_of[id(found)] if found is not None else -1
                    if enemy >= 0:
                        target[i] = enemy
        monster_target = target >= 0
        target_pos[monster_target] = t.pos[target[monster_target]].astype(np.float32)
        sight = self._portal_sight
        via = None
        straight = target_pos           # where each target really is
        if sight is not None and sight.count:
            # Seen through an open portal pair, nearer that way: aim, move
            # and measure to the target's image behind the entrance
            # (engine.portal_sight) -- a shot goes through, and so does a
            # monster walking at it.
            aimed, via = sight.aim(p32, target_pos)
            target_pos = aimed.astype(np.float32)
            t.portal_via[rows] = via
            self._portal_via_rows = True
        elif self._portal_via_rows:
            t.portal_via[:] = -1            # the portals closed: straight again
            self._portal_via_rows = False
        t.target[rows] = target
        t.target_pos[rows] = target_pos

        # ---- Distance and sight, in the float32 the glm path used ---------
        d = p32 - target_pos
        dist_sq = d[:, 0] * d[:, 0] + d[:, 1] * d[:, 1] + d[:, 2] * d[:, 2]
        t.dist_sq[rows] = dist_sq
        in_sight = dist_sq <= MONSTER_SIGHT_RANGE * MONSTER_SIGHT_RANGE
        was = t.in_sight[rows].copy()
        changed = np.zeros(n, dtype=bool)
        changed[rows] = in_sight != was
        self._sight_changed = changed
        t.in_sight[rows] = in_sight
        t.mode[rows] = np.where(in_sight, monster_table.MODE_CHASE,
                                monster_table.MODE_SEARCH)

        for i in np.flatnonzero(in_sight):
            face_direction(monsters[rows[i]], target_pos[i] - p32[i])

        # ---- Step toward the target, sliding along walls ------------------
        final = p32.copy()
        stepped = np.zeros(len(rows), dtype=bool)
        walked = None               # the rows that tried a step (for _chase_stuck)
        mover = in_sight & (dist_sq > MONSTER_STOP_DISTANCE * MONSTER_STOP_DISTANCE)
        if mover.any():
            m = np.flatnonzero(mover)
            direction = target_pos[m] - p32[m]
            dir_len = np.sqrt(direction[:, 0] * direction[:, 0]
                              + direction[:, 1] * direction[:, 1]
                              + direction[:, 2] * direction[:, 2])
            ok = dir_len > 0.001
            with np.errstate(divide='ignore', invalid='ignore'):
                direction = direction / dir_len[:, None]
                flat = ~t.flying[rows[m]]
                fl = np.sqrt(direction[:, 0] * direction[:, 0]
                             + np.float32(0.0) * np.float32(0.0)
                             + direction[:, 2] * direction[:, 2])
                ok &= ~(flat & (fl < 1e-6))
                flattened = np.stack((direction[:, 0] / fl,
                                      np.zeros_like(fl),
                                      direction[:, 2] / fl), axis=1)
            direction = np.where(flat[:, None], flattened, direction)
            m = m[ok]
            direction = direction[ok]
            # The rows that may sidestep (_stuck_step): all that step, but a
            # row whose way runs through an open portal pair holds its line
            # on the aperture. (One pressed against a mouth that refuses it
            # for its size holds too: known from the step's own mouth test,
            # below.)
            held = None
            if via is not None:
                held = via[m] >= 0
            walked = m if held is None else m[~held]
            if len(m):
                # Rows stuck or sidestepping (_stuck_step's records): looked
                # up from the records' side, so with none stuck this is one
                # truth test. A sidestepping row steps to its side instead
                # -- the same batched wall test, nothing added.
                stuck_recs = (self._chase_stuck_rows(t, rows, m, walked)
                              if self._chase_stuck else ())
                if stuck_recs:
                    direction = self._chase_side_ways(t, rows, m, direction, stuck_recs)
                step = (direction * np.float32(MONSTER_MOVE_SPEED)
                        * delta[m].astype(np.float32)[:, None])
                start = p32[m]
                full = start + step
                slide_x = start.copy()
                slide_x[:, 0] = start[:, 0] + step[:, 0]
                slide_z = start.copy()
                slide_z[:, 2] = start[:, 2] + step[:, 2]
                boxes = np.concatenate((full, slide_x, slide_z)).astype(np.float64)
                blocked = self._grid.overlaps_wall_batch(
                    boxes[:, 0], boxes[:, 1], boxes[:, 2], MONSTER_WALL_MARGIN,
                    passes=PASS_MONSTERS)
                sight = self._portal_sight
                k = len(m)
                refused = None              # rows whose step a mouth refused
                if sight is not None and sight.count and blocked.any():
                    # An open portal's mouth is a way through its wall (and
                    # only its wall: the few boxes in a mouth are looked at
                    # one by one). The same pass says which blocked boxes a
                    # mouth refused (_mouth_refused: _stuck_step's hold).
                    b = np.flatnonzero(blocked)
                    mouth = boxes[b] + np.array([0.0, PORTAL_MOUTH_RISE, 0.0])
                    inside, refusal = sight.mouths_refused_many(
                        mouth, MONSTER_WALL_MARGIN + PORTAL_MOUTH_RISE)
                    for i in np.flatnonzero(inside).tolist():
                        j = int(b[i])
                        if self._mouth_clear(sight, boxes[j, 0], boxes[j, 1], boxes[j, 2],
                                             MONSTER_WALL_MARGIN):
                            blocked[j] = False
                        else:
                            refusal[i] = True       # in the mouth, not let through
                    if refusal.any():
                        refused = b[refusal]
                        refused = refused[refused < k]      # the step itself
                free_full = ~blocked[:k]
                free_x = ~blocked[k:2 * k]
                free_z = ~blocked[2 * k:]
                choice = np.where(free_full[:, None], full,
                                  np.where(free_x[:, None], slide_x,
                                           np.where(free_z[:, None], slide_z, start)))
                moved = free_full | free_x | free_z
                final[m[moved]] = choice[moved]
                stepped[m[moved]] = True
                # Progress along the way each row wanted, in doubles from the
                # float32 positions (as _stuck_step sums it).
                disp = choice.astype(np.float64) - start.astype(np.float64)
                way = direction.astype(np.float64)
                progress = (disp[:, 0] * way[:, 0] + disp[:, 1] * way[:, 1]
                            + disp[:, 2] * way[:, 2])
                progressed = moved & (progress >= MONSTER_STUCK_PROGRESS
                                      * MONSTER_MOVE_SPEED * delta[m])
                if held is not None:
                    progressed |= held                # held on a portal: never stuck
                if refused is not None and len(refused):
                    # Pressed against a mouth that refuses it, and getting
                    # nowhere: it holds there, never stuck (_stuck_step).
                    hold = refused[~progressed[refused]]
                    if len(hold):
                        progressed[hold] = True
                        if stuck_recs:
                            gone = np.zeros(k, dtype=bool)
                            gone[hold] = True
                            for i, key, _rec, _side in stuck_recs:
                                if gone[i]:
                                    del self._chase_stuck[key]
                            stuck_recs = [r for r in stuck_recs if not gone[r[0]]]
                if stuck_recs or not progressed.all():
                    self._chase_stuck_update(t, rows, m, progressed, stuck_recs, dist_sq)
        if self._chase_stuck:
            self._chase_stuck_drop(t, rows, walked)

        # ---- A flyer that moved down never sinks into the floor ----------
        # (one batched ground query, for those rows only: _floor_clamp's rule)
        sank = stepped & t.flying[rows] & (final[:, 1] < p32[:, 1])
        if sank.any():
            f = np.flatnonzero(sank)
            half = t.sprite_height[rows[f]] / 2.0
            fy = final[f, 1].astype(np.float64)
            ground = self._grid.raycast_down_batch(
                final[f, 0].astype(np.float64), final[f, 2].astype(np.float64), fy + half,
                passes=PASS_MONSTERS)
            self.flyer_floor_checks += len(f)
            low = ~np.isnan(ground) & (fy - half < ground)
            if low.any():
                final[f[low], 1] = (ground[low] + half[low]).astype(np.float32)

        # ---- Shot timers; a ray only for a shot that is due ---------------
        shoot = t.shoot_timer[rows].copy()
        anim = t.anim_timer[rows].copy()
        shoot[in_sight] -= delta[in_sight]
        due = np.flatnonzero(in_sight & (shoot <= 0.0))
        fired = np.zeros(len(rows), dtype=bool)
        if len(due):
            camera_height = self.lt.player_runtime.player.camera_height
            # Eye heights from the table's columns (monster_eye_rise).
            n = t.count
            eye_rise = (np.where(t.flying[:n], MONSTER_EYE_RISE['flying'],
                                 MONSTER_EYE_RISE['human'])
                        * t.sprite_height[:n])
            for i in due:
                row = rows[i]
                eye = glm.vec3(float(p32[i, 0]), float(p32[i, 1]) + float(eye_rise[row]),
                               float(p32[i, 2]))
                rise = float(eye_rise[target[i]]) if target[i] >= 0 else camera_height
                real = straight[i]
                target_eye = glm.vec3(float(real[0]), float(real[1]) + rise, float(real[2]))
                k = -1 if via is None else int(via[i])
                if k < 0:
                    fired[i] = self._has_line_of_sight(eye, target_eye)
                else:
                    # Through pair k: the shot's two legs, as the per-monster
                    # path tests them (kept for the shot itself); else the
                    # straight line, if it is clear.
                    legs = self._portal_shot_legs(sight, k, eye, target_eye)
                    fired[i] = legs is not None
                    if fired[i]:
                        self._shot_legs[int(row)] = legs
                    elif self._straight_shot_clear(
                            p32[i], real, eye, target_eye):
                        # The shot goes straight: the row says so (events
                        # read its target there).
                        fired[i] = True
                        d = p32[i] - real
                        t.portal_via[row] = -1
                        t.target_pos[row] = real
                        t.dist_sq[row] = d[0] * d[0] + d[1] * d[1] + d[2] * d[2]
                t.ray_cast[row] = True
            t.rays_cast = len(due)
            shoot[due] = np.where(fired[due], MONSTER_SHOOT_INTERVAL, 0.1)
            anim[fired] = MONSTER_SHOOT_ANIM_TIME
        t.fired[rows] = fired
        shooting = in_sight & (anim > 0.0)
        anim[shooting] -= delta[shooting]
        anim[~in_sight] = 0.0
        t.shoot_timer[rows] = shoot
        t.anim_timer[rows] = anim

        # ---- Scatter: positions, state, sprite flags ----------------------
        # A step starts from the post-gravity position, so it carries the
        # fall with it; a monster that did not step keeps gravity's exact y.
        write = stepped | ~np.isnan(gravity_y)
        if write.any():
            which = np.flatnonzero(write)
            out = final[which].astype(np.float64)
            grav_only = ~stepped[which]
            out[grav_only, 1] = gravity_y[which][grav_only]
            self.table.pos[rows[which]] = out     # the column, not an entity
            set_positions([monsters[rows[i]] for i in which], out)
        for i, state in enumerate(row_states):
            state['shoot_timer'] = float(shoot[i])
            state['anim_timer'] = float(anim[i])
            state['in_sight'] = bool(in_sight[i])
            if ground_rows[i]:
                state['vel_y'] = float(vel[i])
        flag_changed = []
        for i, row in enumerate(rows):
            want = bool(shooting[i])
            p = props[row]
            if p.get('is_shooting') != want:
                p['is_shooting'] = want
                flag_changed.append(monsters[row])
        if flag_changed:
            JOURNAL.record_many(flag_changed, STATE)

    # -- Sidestepping in the batch: _stuck_step's rule over rows ------------

    def _chase_stuck_rows(self, t, rows, m, walked):
        """``[(i, key, rec, sidestepping)]`` for the rows ``rows[walked]``
        that have a _chase_stuck record (*i* indexes *m*)."""
        at = np.full(t.count, -1, dtype=np.int64)
        at[rows[m]] = np.arange(len(m))
        may = np.zeros(t.count, dtype=bool)
        may[rows[walked]] = True
        row_of = t.row_of
        found = []
        for key, rec in self._chase_stuck.items():
            row = row_of.get(key)
            if row is not None and row < t.count and may[row]:
                found.append((int(at[row]), key, rec, rec[1] > 0))
        return found

    def _chase_side_ways(self, t, rows, m, direction, stuck_recs):
        """*direction* with each sidestepping row's side way in its place:
        the vectors _side_direction makes (no gravity row is batched), in
        the same float32 arithmetic."""
        side = [(i, rec[2]) for i, _key, rec, sidestepping in stuck_recs if sidestepping]
        if not side:
            return direction
        idx = np.array([i for i, _ in side], dtype=np.int64)
        which = np.array([s for _, s in side], dtype=np.int64)
        d = direction[idx]
        fly = t.flying[rows[m[idx]]]
        zero = np.zeros(len(idx), dtype=np.float32)
        lateral = np.stack((-d[:, 2], zero, d[:, 0]), axis=1)
        length = np.sqrt(lateral[:, 0] * lateral[:, 0] + np.float32(0.0) * np.float32(0.0)
                         + lateral[:, 2] * lateral[:, 2])
        level = length.astype(np.float64) >= 1e-6
        with np.errstate(divide='ignore', invalid='ignore'):
            unit = lateral / length[:, None]
        unit = np.where(level[:, None], unit, np.array((1.0, 0.0, 0.0), dtype=np.float32))
        lateral = np.where(fly[:, None], unit, lateral)
        lateral = np.where((which % 2 == 0)[:, None], lateral, -lateral)
        vertical = np.zeros((len(idx), 3), dtype=np.float32)
        vertical[:, 1] = np.where(which == 0, 1.0, -1.0)
        ways = np.where((fly & (which < 2))[:, None], vertical, lateral)
        direction = direction.copy()
        direction[idx] = ways.astype(np.float32)
        return direction

    def _chase_stuck_update(self, t, rows, m, progressed, stuck_recs, dist_sq):
        """_stuck_step's bookkeeping for the rows that stepped: only rows
        with a record or without progress are touched."""
        store = self._chase_stuck
        has = np.zeros(len(m), dtype=bool)
        for i, key, rec, sidestepping in stuck_recs:
            has[i] = True
            if sidestepping:
                rec[1] -= 1
                if not progressed[i]:
                    rec[2] = (rec[2] + 1) % (4 if t.flying[rows[m[i]]] else 2)
            elif progressed[i]:
                if math.sqrt(float(dist_sq[m[i]])) < rec[3] - MONSTER_STUCK_CLEAR:
                    del store[key]
                else:
                    rec[0] = 0
            else:
                rec[0] += 1
                if rec[0] >= MONSTER_SIDESTEP_AFTER:
                    rec[0] = 0
                    rec[1] = MONSTER_SIDESTEP_TICKS
        monsters = t.monsters
        for i in np.flatnonzero(~progressed & ~has).tolist():
            rec = store[id(monsters[rows[m[i]]])] = [
                1, 0, 0, math.sqrt(float(dist_sq[m[i]]))]
            if rec[0] >= MONSTER_SIDESTEP_AFTER:
                rec[0] = 0
                rec[1] = MONSTER_SIDESTEP_TICKS

    def _chase_stuck_drop(self, t, rows, walked):
        """Forget the records of batched rows that did not step this tick
        (they stopped, lost sight, or cannot step), and of monsters no longer
        in the table; rows run by the per-monster path keep theirs."""
        here = np.zeros(t.count, dtype=bool)
        here[rows] = True
        if walked is not None and len(walked):
            here[rows[walked]] = False
        row_of = t.row_of
        for key in [key for key in self._chase_stuck
                    if (row := row_of.get(key)) is None or row >= t.count or here[row]]:
            del self._chase_stuck[key]

    def _portal_shot_legs(self, sight, k, eye, target_eye):
        """The two legs ``((eye, at_a), (at_b, target_eye))`` of a clear shot
        from *eye* at a target eye seen through pair *k* -- to the entrance
        and on from the exit -- or None: the eye line (to the target eye
        carried back through the pair) misses the aperture, or a leg is
        walled."""
        crossing = sight.through(k, tuple(eye), sight.image(k, tuple(target_eye)))
        if crossing is None:
            return None
        at_a, at_b = glm.vec3(*crossing[0]), glm.vec3(*crossing[1])
        if (self._has_line_of_sight(eye, at_a)
                and self._has_line_of_sight(at_b, target_eye)):
            return ((eye, at_a), (at_b, target_eye))
        return None

    def _portal_projectile_aim(self, k, eye, centre):
        """Where a projectile from *eye* crosses pair *k*'s entrance on its
        way to *centre* (the target's hit sphere, seen through the pair), or
        None: that line misses the aperture or a leg of it is walled."""
        sight = self._portal_sight
        if sight is None or not 0 <= k < sight.count:
            return None
        centre = (float(centre[0]), float(centre[1]), float(centre[2]))
        crossing = sight.through(k, tuple(eye), sight.image(k, centre))
        if crossing is None:
            return None
        at_a, at_b = glm.vec3(*crossing[0]), glm.vec3(*crossing[1])
        if (self._has_line_of_sight(eye, at_a)
                and self._has_line_of_sight(at_b, glm.vec3(*centre))):
            return at_a
        return None

    def _straight_shot_clear(self, pos, target_pos, eye, target_eye):
        """Whether a monster whose way through a portal is blocked can
        shoot its target straight: in sight range and in plain sight."""
        dx = float(pos[0]) - float(target_pos[0])
        dy = float(pos[1]) - float(target_pos[1])
        dz = float(pos[2]) - float(target_pos[2])
        if dx * dx + dy * dy + dz * dz > MONSTER_SIGHT_RANGE * MONSTER_SIGHT_RANGE:
            return False
        return self._has_line_of_sight(eye, target_eye)

    def _table_crossfire(self, shooter, ray_start, ray_end):
        """Crossfire from the tick's table instead of a walk over every monster."""
        row = self.table.row_of.get(id(shooter))
        if row is None:
            return self._find_monster_in_crossfire(shooter, ray_start, ray_end)
        return self.table.crossfire(row, (ray_start.x, ray_start.y, ray_start.z),
                                    (ray_end.x, ray_end.y, ray_end.z))

    def _update_monster(self, thing, delta: float, player_pos):
        """One monster's tick, object by object: the reference path.

        What every monster ran before the dense pass existed, unchanged in
        behaviour. :meth:`_update_dense` sends a monster here when its tick is
        irregular -- a kill input, a named target, a stale aggro target, the
        tick it wakes -- and every monster comes here when there is no spatial
        grid or when ``notarget`` is on.
        """
        if thing.properties.get('hidden', False):
            thing.properties.pop('is_shooting', None)
            if thing.properties.get('alert_icon'):
                self.alerts.clear(thing)
            return
        if thing.properties.get('disabled', False):
            return

        mid = id(thing)

        # ---- Dead monsters: sprite falls ----
        if thing.properties.get('dead', False):
            thing.properties.pop('is_shooting', None)
            if thing.properties.get('alert_icon'):
                self.alerts.clear(thing)
            vel_y = thing.properties.get('_vel_y', 0.0)
            pos = thing.pos
            ground_y = self._monster_raycast_down(pos[0], pos[2], pos[1])
            if ground_y is not None:
                sprite_h = thing.properties.get('sprite_height', 128)
                target_y = ground_y + sprite_h / 2.0
                if pos[1] > target_y + 1.0:
                    vel_y += self._gravity() * delta
                    if vel_y < MONSTER_TERMINAL_VEL:
                        vel_y = MONSTER_TERMINAL_VEL
                    new_y = pos[1] + vel_y * delta
                    if new_y <= target_y:
                        new_y = target_y
                        vel_y = 0.0
                    thing.pos = [pos[0], new_y, pos[2]]
                    thing.properties['_vel_y'] = vel_y
                else:
                    if abs(pos[1] - target_y) > 1.0:
                        thing.pos = [pos[0], target_y, pos[2]]
                    thing.properties['_vel_y'] = 0.0
            else:
                thing.properties['_vel_y'] = 0.0
            return

        # ---- Awake / triggered logic ----
        triggered = thing.properties.get('triggered', False)
        wake_sight = thing.properties.get('wake_on_sight', True)
        awake = thing.properties.get('awake', False)

        if not awake:
            if triggered:
                # Scripted ambush: waits for its I/O trigger, ignores sight & sound
                return
            elif not wake_sight:
                thing.properties['awake'] = True
                awake = True
            else:
                # Try, in order: see the player, see an enemy-team monster,
                # or HEAR a recent player noise (gunshot / water splash).
                woke_reason = None

                # Sight of the player (squared distance — threshold-only compare)
                diff_to_player = player_pos - glm.vec3(thing.pos)
                dist_to_player_sq = glm.dot(diff_to_player, diff_to_player)
                if dist_to_player_sq <= MONSTER_SIGHT_RANGE * MONSTER_SIGHT_RANGE:
                    woke_reason = 'sight'
                else:
                    # Sight of an enemy-team monster
                    my_team = thing.properties.get('team', '')
                    if my_team:
                        enemy = self._find_closest_enemy_team_monster(
                            thing, my_team, player_pos, MONSTER_SIGHT_RANGE)
                        if enemy is not None:
                            woke_reason = 'enemy'
                            if self.monster_debug_active:
                                name = thing.properties.get('name', '?')
                                ename = enemy.properties.get('name', '?')
                                eteam = enemy.properties.get('team', '?')
                                debug_log("MonsterAI",
                                          f"{name} woke to enemy {ename} (team={eteam})")

                # Hearing: a recent nearby noise wakes a can_hear monster.
                # Hearing it is perceiving it (engine.monster_alert): the "!"
                # is up and the investigation begun this tick.
                if woke_reason is None and self.alerts.hear(thing) is not None:
                    woke_reason = 'sound'
                    if self.monster_debug_active:
                        name = thing.properties.get('name', '?')
                        debug_log("MonsterAI", f"{name} woke to a noise")

                if woke_reason is None:
                    return

                thing.properties['awake'] = True
                awake = True

        # ---- Kill input handling ----
        if thing.properties.pop('_kill', False):
            _set_render_flag(thing, 'dead', True)
            thing.properties.pop('is_shooting', None)
            self.alerts.died(thing)
            if self.monster_debug_active:
                name = thing.properties.get('name', '?')
                debug_log("MonsterAI",
                    f'<a href="filter:{name}" style="color: #EF5350; font-weight: bold; text-decoration: none;">{name}</a> '
                    f'<span style="color: #B71C1C; font-weight: bold;">DIED</span> (killed by input)')
            return

        mtype = thing.properties.get('monster_type', 'human')
        thing_pos = glm.vec3(thing.pos)

        # ---- Per‑monster state initialisation ----
        state = self._state_for(thing)

        # ---- Gravity for ground monsters ----
        # (A monster under a gravity volume fell before its tick:
        # MonsterGravity.update_row.)
        g = self.gravity.current
        if mtype != 'flying' and g is None:
            vel_y = state.get('vel_y', 0.0)
            ground_y = self._monster_raycast_down(thing_pos.x, thing_pos.z, thing_pos.y + 10.0)
            sprite_height = thing.properties.get('sprite_height', 128)
            half_height = sprite_height / 2.0
            if ground_y is not None:
                foot_y = thing_pos.y - half_height
                if foot_y > ground_y + 1.0:
                    vel_y += self._gravity() * delta
                    if vel_y < MONSTER_TERMINAL_VEL:
                        vel_y = MONSTER_TERMINAL_VEL
                    new_foot_y = foot_y + vel_y * delta
                    if new_foot_y <= ground_y:
                        new_foot_y = ground_y
                        vel_y = 0.0
                    new_center_y = new_foot_y + half_height
                    thing.pos = [thing_pos.x, new_center_y, thing_pos.z]
                else:
                    desired_center_y = ground_y + half_height
                    if abs(thing_pos.y - desired_center_y) > 1.0:
                        thing.pos = [thing_pos.x, desired_center_y, thing_pos.z]
                    vel_y = 0.0
            state['vel_y'] = vel_y
            # Everything below starts from where gravity left the monster. It
            # used to start from the position read before gravity ran, so a
            # monster that stepped this tick overwrote its own fall and a
            # chasing monster walked off a ledge into mid-air and stayed there.
            thing_pos = glm.vec3(thing.pos)

        # ---- Notarget: skip all player-targeting when cheat is active ----
        #      Monsters still gravity-fall and patrol, just don't chase/attack.
        #      A Non-hostile monster (its property) is always like this.
        if self.lt.player_runtime.notarget or thing.properties.get('non_hostile', False):
            _set_render_flag(thing, 'is_shooting', False)
            if mid in self.monster_states:
                self.monster_states[mid]['anim_timer'] = 0.0
            if state.get('in_sight'):
                # It no longer targets the player: not chasing, no red "!".
                state['in_sight'] = False
                state.pop('chasing', None)
                self.alerts.sight_changed(thing, False, None)
            if self._chase_stuck:
                self._chase_stuck.pop(mid, None)
            # Even in notarget mode, monsters with can_hear investigate sounds
            if not self.alerts.search(thing, state, mtype, delta, player_pos):
                self._update_monster_patrol(thing, state, mtype, delta)
            return

        # ---- Target name override (set via I/O settarget input) ----
        target_name = thing.properties.get('target_name', None)
        override_target_pos = None
        target_entity = None
        if target_name is not None:
            if target_name == '':
                # Empty string: clear override and fall back to normal logic
                thing.properties.pop('target_name', None)
            else:
                target_entity = self.lt.world_runtime.find_entity_by_name(target_name)
                if target_entity is not None and hasattr(target_entity, 'pos'):
                    # Valid named target found — use its position
                    override_target_pos = glm.vec3(target_entity.pos)
                else:
                    # Missing or invalid name: clear override and fall back
                    thing.properties.pop('target_name', None)
                    target_entity = None

        # ---- Resolve target (player or aggro monster for infighting) ----
        if override_target_pos is not None:
            # Bypass normal target selection when a valid override is active
            target_pos = override_target_pos
            aggro_monster = None
        else:
            aggro_id = thing.properties.get('_aggro_target', None)
            aggro_monster = None
            if aggro_id is not None:
                aggro_monster = self._find_monster_by_id(aggro_id)
                if aggro_monster is None or aggro_monster.properties.get('dead', False):
                    # Aggro target gone — revert to player
                    thing.properties.pop('_aggro_target', None)
                    aggro_monster = None

            if aggro_monster is not None:
                target_pos = glm.vec3(aggro_monster.pos)
            else:
                # ---- Team-based enemy targeting (priority over player) ----
                my_team = thing.properties.get('team', '')
                if my_team:
                    enemy_monster = self._find_closest_enemy_team_monster(
                        thing, my_team, player_pos, MONSTER_SIGHT_RANGE)
                    if enemy_monster is not None:
                        aggro_monster = enemy_monster
                        target_pos = glm.vec3(enemy_monster.pos)
                        if self.monster_debug_active:
                            name = thing.properties.get('name', '?')
                            ename = enemy_monster.properties.get('name', '?')
                            eteam = enemy_monster.properties.get('team', '?')
                            debug_log("MonsterAI",
                                      f"{name} (team={my_team}) targeting enemy {ename} (team={eteam})")
                    else:
                        target_pos = player_pos
                else:
                    target_pos = player_pos

        # ---- Line of sight check ----
        monster_eye = glm.vec3(thing_pos.x, thing_pos.y + monster_eye_rise(thing.properties),
                               thing_pos.z)
        if g is not None:
            # Each eye along its own up.
            monster_eye, target_eye = self.gravity.eyes(
                g, thing, target_pos, aggro_monster, player_pos)
        elif aggro_monster is not None:
            target_eye = glm.vec3(target_pos.x,
                                  target_pos.y + monster_eye_rise(aggro_monster.properties),
                                  target_pos.z)
        else:
            target_eye = glm.vec3(player_pos.x, player_pos.y + self.lt.player_runtime.player.camera_height, player_pos.z)
        sight = self._portal_sight
        via = -1
        straight_shot = None
        if sight is not None and sight.count:
            aim, via_rows = sight.aim(((thing_pos.x, thing_pos.y, thing_pos.z),),
                                      ((target_pos.x, target_pos.y, target_pos.z),))
            via = int(via_rows[0])
        shot_legs = None
        if via >= 0:
            # Seen through a portal pair (engine.portal_sight): the sight
            # line in its two legs, to the entrance and on from the exit;
            # aimed, moved and measured to the target's image.
            image = glm.vec3(*map(float, aim[0]))
            # The eye carried back through the pair (turned with it, for a
            # pair whose two portals face different ways).
            image_eye = glm.vec3(*sight.image(via, tuple(target_eye)))
            crossing = sight.through(via, tuple(monster_eye), tuple(image_eye))
            if crossing is not None:
                at_a, at_b = glm.vec3(*crossing[0]), glm.vec3(*crossing[1])
                if (self._has_line_of_sight(monster_eye, at_a)
                        and self._has_line_of_sight(at_b, target_eye)):
                    shot_legs = ((monster_eye, at_a), (at_b, target_eye))
            has_los = shot_legs is not None
            if not has_los and self._straight_shot_clear(
                    thing_pos, target_pos, monster_eye, target_eye):
                # The way through is blocked but the target is in plain
                # sight: the shot goes straight (the monster still walks
                # the shorter way, as the dense pass moves it).
                has_los = True
                _d = thing_pos - target_pos
                straight_shot = (target_pos, target_eye, glm.dot(_d, _d))
            target_eye_real = target_eye
            target_pos = image
            target_eye = image_eye
        else:
            has_los = self._has_line_of_sight(monster_eye, target_eye)

        if self.monster_debug_active:
            if straight_shot is not None:
                self._debug_rays.append({
                    'start': [monster_eye.x, monster_eye.y, monster_eye.z],
                    'end': [target_eye_real.x, target_eye_real.y, target_eye_real.z],
                    'color': 'green'})
            elif via >= 0 and crossing is not None:
                # Through a portal pair: its two legs, orange when clear.
                real_eye = target_eye_real
                colour = 'orange' if has_los else 'red'
                self._debug_rays.append({
                    'start': [monster_eye.x, monster_eye.y, monster_eye.z],
                    'end': [at_a.x, at_a.y, at_a.z], 'color': colour, 'portal': via})
                self._debug_rays.append({
                    'start': [at_b.x, at_b.y, at_b.z],
                    'end': [real_eye.x, real_eye.y, real_eye.z],
                    'color': colour, 'portal': via})
            elif via >= 0:
                # The eye line misses the aperture: red, at the image.
                self._debug_rays.append({
                    'start': [monster_eye.x, monster_eye.y, monster_eye.z],
                    'end': [target_eye.x, target_eye.y, target_eye.z],
                    'color': 'red', 'portal': via})
            else:
                self._debug_rays.append({
                    'start': [monster_eye.x, monster_eye.y, monster_eye.z],
                    'end':   [target_eye.x, target_eye.y, target_eye.z],
                    'color': 'green' if has_los else 'red',
                })
        row = self.table.row_of.get(id(thing)) if (
            sight is not None or self._portal_via_rows) else None
        if row is not None and row < len(self.table.portal_via):
            self.table.portal_via[row] = via if straight_shot is None else -1
            self._portal_via_rows = via >= 0 or sight is not None

        # PERF: squared distance — every use below is a threshold compare.
        _dist_diff = thing_pos - target_pos
        distance_sq = glm.dot(_dist_diff, _dist_diff)

        if distance_sq <= MONSTER_SIGHT_RANGE * MONSTER_SIGHT_RANGE:
            face_direction(thing, target_pos - thing_pos)
            # ---- Entered sight range ----
            if not state['in_sight']:
                state['in_sight'] = True
                self._sight_gained(thing, aggro_monster)

            # ---- Move toward target ----
            # (Under a gravity volume a walker holds off a target it cannot
            # reach, and a flyer closes on a hover above it.)
            if distance_sq > MONSTER_STOP_DISTANCE * MONSTER_STOP_DISTANCE and (
                    g is None or not self.gravity.unreachable(
                        g, thing_pos, target_pos, aggro_monster, named=target_entity)):
                if g is None:
                    direction = target_pos - thing_pos
                else:
                    direction = self.gravity.aim(g, thing_pos, target_pos) - thing_pos
                dir_len = glm.length(direction)
                if dir_len > 0.001:
                    direction = direction / dir_len
                    if mtype != 'flying':
                        direction = self._flatten(direction)
                if dir_len > 0.001 and direction is not None and via < 0:
                    # Sidestepping when stuck (the dense chase's rule too);
                    # held at a mouth that refuses it (_stuck_step).
                    moved, _ = self._stuck_step(
                        self._chase_stuck, mid, thing_pos, direction,
                        (MONSTER_MOVE_SPEED, delta), mtype == 'flying',
                        math.sqrt(distance_sq))
                    if moved is not None:
                        if mtype == 'flying' and moved.y < thing_pos.y:
                            moved = self._floor_clamp(thing, moved)
                        thing.pos = [moved.x, moved.y, moved.z]
                elif dir_len > 0.001 and direction is not None:
                    # Through an open portal pair: it holds its line on the
                    # aperture, and is never stuck.
                    if self._chase_stuck:
                        self._chase_stuck.pop(mid, None)
                    moved = self._try_step(thing_pos, direction * MONSTER_MOVE_SPEED * delta)
                    if moved is not None:
                        if mtype == 'flying' and moved.y < thing_pos.y:
                            moved = self._floor_clamp(thing, moved)
                        thing.pos = [moved.x, moved.y, moved.z]
                    # else: blocked on both axes – no movement
                elif self._chase_stuck:
                    self._chase_stuck.pop(mid, None)
            elif self._chase_stuck:
                self._chase_stuck.pop(mid, None)    # not stepping: not stuck

            # ---- Shooting ----
            state['shoot_timer'] -= delta
            if state['shoot_timer'] <= 0.0 and has_los:
                state['shoot_timer'] = MONSTER_SHOOT_INTERVAL
                state['anim_timer'] = MONSTER_SHOOT_ANIM_TIME

                if straight_shot is not None:
                    shot_pos, shot_eye, shot_dist_sq = straight_shot
                    shot_legs = None
                else:
                    shot_pos, shot_eye, shot_dist_sq = target_pos, target_eye, distance_sq
                self._monster_attack(thing, mtype, shot_pos, aggro_monster,
                                     shot_dist_sq, monster_eye, shot_eye,
                                     legs=shot_legs, via=via)

            elif state['shoot_timer'] <= 0.0 and not has_los:
                state['shoot_timer'] = 0.1   # re-check soon

            if state['anim_timer'] > 0.0:
                state['anim_timer'] -= delta
                _set_render_flag(thing, 'is_shooting', True)
            else:
                _set_render_flag(thing, 'is_shooting', False)

        else:
            # ---- Out of sight ----
            if state['in_sight']:
                state['in_sight'] = False
                self._sight_lost(thing, aggro_monster, distance_sq)

            _set_render_flag(thing, 'is_shooting', False)
            state['anim_timer'] = 0.0

            # If we had an aggro target but it's out of range, drop it
            if aggro_monster is not None:
                thing.properties.pop('_aggro_target', None)
            if self._chase_stuck:
                self._chase_stuck.pop(mid, None)

            self._search(thing, state, mtype, delta, player_pos)

    # -------------------------------------------------------------------------
    # One monster's events -- shared by the per-monster and the dense paths
    # -------------------------------------------------------------------------

    def _sight_gained(self, thing, aggro_monster):
        """The target came into sight range: outputs and debug text.

        Spotting the player is perceiving it (engine.monster_alert): any
        investigation ends and the chase starts as ever; the red "!" shows
        while the target stays in sight.
        """
        self.alerts.sight_changed(thing, True, aggro_monster)
        if aggro_monster is None and self.lt.io_manager:
            self.lt.io_manager.fire_output(thing, 'OnSeePlayer')
        if self.monster_debug_active:
            name = thing.properties.get('name', '?')
            if aggro_monster is not None:
                tgt_name = aggro_monster.properties.get('name', '?')
                debug_log("MonsterAI",
                    f'<a href="filter:{name}" style="color: #42A5F5; font-weight: bold; text-decoration: none;">{name}</a> '
                    f'engaging enemy: '
                    f'<a href="filter:{tgt_name}" style="color: #EF5350; font-weight: bold; text-decoration: none;">{tgt_name}</a>')
            else:
                debug_log("MonsterAI",
                    f'<a href="filter:{name}" style="color: #42A5F5; font-weight: bold; text-decoration: none;">{name}</a> '
                    f'engaging enemy: '
                    f'<span style="color: #AB47BC; font-weight: bold;">player</span>')

    def _sight_lost(self, thing, aggro_monster, distance_sq):
        """The target left sight range: outputs and debug text (and, for the
        player it chased, the search for it, engine.monster_alert)."""
        self.alerts.sight_changed(thing, False, aggro_monster)
        if aggro_monster is None and self.lt.io_manager:
            self.lt.io_manager.fire_output(thing, 'OnLostPlayer')
        if self.monster_debug_active:
            name = thing.properties.get('name', '?')
            debug_log("MonsterAI", f"{name} lost target (dist={math.sqrt(distance_sq):.0f})")

    def _monster_attack(self, thing, mtype, target_pos, aggro_monster,
                        distance_sq, monster_eye, target_eye, crossfire=None,
                        legs=None, via=-1):
        """One shot's effects: damage, projectile, sound, outputs.

        Timers are the caller's: this is what a shot *does*. *crossfire*, when
        given, finds the monster standing in the line of fire (the dense pass
        answers it from its table); otherwise the per-monster walk does.
        *legs*, for a shot through a portal pair, are the physical segments
        it flies (eye -> entrance, exit -> target), tested in that order for
        a barrel or monster in the way; else the one line eye -> target.
        *via* is the pair those legs go through.
        """
        mid = id(thing)
        damage = int(thing.properties.get('damage', 20))

        if mtype == 'flying':
            # ---- Flying monsters: bite if very close, else projectile ----
            if distance_sq <= MONSTER_BITE_DISTANCE * MONSTER_BITE_DISTANCE and aggro_monster is None:
                # Bite attack: instant hitscan, double damage
                bite_damage = int(damage * MONSTER_BITE_DAMAGE_MULT)
                self.lt.player_runtime.damage_source = tuple(thing.pos)
                self.lt.trigger_runtime._apply_player_damage(bite_damage)
                name = thing.properties.get('name', '?')
                debug_log("MonsterAI", f"{name} used bite attack for 2x damage!")
            else:
                # Too far — spawn projectile sprite. Through a portal pair
                # it flies its own checked entry leg, aimed at the target's
                # hit sphere (its centre seen through the pair); where that
                # leg misses the aperture or is walled, the eye line's.
                if legs:
                    centre = (aggro_monster.pos if aggro_monster is not None
                              else self.lt.player_runtime.player.pos)
                    at_a = self._portal_projectile_aim(via, legs[0][0], centre)
                    self._spawn_monster_projectile(
                        thing, legs[0][1] if at_a is None else at_a, damage, mid,
                        start=legs[0][0])
                else:
                    self._spawn_monster_projectile(thing, target_pos, damage, mid)
                name = thing.properties.get('name', '?')
                debug_log("MonsterAI", f"{name} fired projectile")
        else:
            # ---- Human monsters: instant hitscan damage ----
            # Leg by leg (one leg for a straight shot): a barrel in the way
            # takes it; else, shooting at the player, a monster in the way.
            for start, end in (legs or ((monster_eye, target_eye),)):
                if self._shot_hits_barrel(thing, start, end, damage):
                    break                   # a barrel in the way took it
                if aggro_monster is not None:
                    continue
                # ---- Check for crossfire (Doom-style infighting) ----
                crossfire_victim = (
                    crossfire(thing, start, end)
                    if crossfire is not None else
                    self._find_monster_in_crossfire(thing, start, end))
                if crossfire_victim is not None:
                    self._apply_monster_damage(
                        crossfire_victim, damage, attacker=thing)
                    if self.monster_debug_active:
                        v_name = crossfire_victim.properties.get('name', '?')
                        a_name = thing.properties.get('name', '?')
                        debug_log("MonsterAI",
                                  f"CROSSFIRE: {a_name} hit {v_name} — infighting!")
                    break
            else:
                if aggro_monster is not None:
                    # ---- Infighting: damage the aggro target monster ----
                    self._apply_monster_damage(aggro_monster, damage, attacker=thing)
                else:
                    self.lt.player_runtime.damage_source = tuple(thing.pos)
                    self.lt.trigger_runtime._apply_player_damage(damage)

        # ---- Use per-type shoot sound ----
        sound_file = MONSTER_SHOOT_SOUNDS.get(mtype, MONSTER_SHOOT_SOUND_DEFAULT)
        self.lt.game_state.queue_sound({
            'file': sound_file,
            'volume': 0.6,
            'entity_id': mid,
        })

        if self.lt.io_manager:
            self.lt.io_manager.fire_output(thing, 'OnAttack')

        if self.monster_debug_active:
            name = thing.properties.get('name', '?')
            tgt = aggro_monster.properties.get('name', '?') if aggro_monster else 'player'
            debug_log("MonsterAI", f"{name} attacks {tgt} for {damage} damage (LOS clear)")

    def _shot_hits_barrel(self, thing, start, end, damage):
        """An explosive barrel standing in the line of fire takes the shot,
        and the shooter takes the blame for its blast. True if one did."""
        explosions = getattr(self.lt, 'explosion_runtime', None)
        if explosions is None or not explosions.explosives():
            return False
        sx, sy, sz = (float(v) for v in start)
        dx, dy, dz = float(end[0]) - sx, float(end[1]) - sy, float(end[2]) - sz
        reach = math.sqrt(dx * dx + dy * dy + dz * dz)
        if reach < 1e-6:
            return False
        hit = explosions.trace((sx, sy, sz), (dx / reach, dy / reach, dz / reach), reach)
        if hit is None:
            return False
        explosions.damage_prop(hit[0], damage, source=thing)
        return True

    def _search(self, thing, state, mtype, delta, player_pos):
        """Target out of range: listen and investigate a noise, else patrol.

        The only place an awake monster listens (engine.monster_alert): a
        monster whose target is in sight is chasing it and does not.
        """
        g = self.gravity.current
        can_walk = g is None or self.gravity.may_walk(g)
        # Adrift in zero-g it still hears (and shows it), but walks nowhere.
        if self.alerts.search(thing, state, mtype, delta, player_pos, can_walk):
            return
        if not can_walk:
            return
        self._update_monster_patrol(thing, state, mtype, delta)

    def _state_for(self, thing):
        """*thing*'s AI state, made (with its home) on first need."""
        state = self.monster_states.get(id(thing))
        if state is None:
            state = self.monster_states[id(thing)] = {
                'shoot_timer': MONSTER_SHOOT_INTERVAL,
                'anim_timer': 0.0,
                'in_sight': False,
                'vel_y': 0.0,
            }
            self._record_home(thing, state)
        return state

    def _floor_clamp(self, thing, pos):
        """*pos* (a glm vector) for the living flyer *thing*, raised so its
        sprite's lowest point is not below the floor under it: its middle at
        least half its sprite's height over the highest solid surface below
        its top (along a gravity row's down, under a volume). Asked only
        when a flyer moved down, was carried through a portal or shoved."""
        self.flyer_floor_checks += 1
        g = self.gravity.current
        if g is None:
            row = self.table.row_of.get(id(thing)) if self.gravity.rows_active() else None
            if row is not None and row < self.table.count and self.table.g_active[row]:
                g = row
        if g is not None:
            return glm.vec3(*self.gravity.floor_clamp(g, (pos.x, pos.y, pos.z)))
        half = monster_sprite_height(thing.properties) * 0.5
        ground = self._monster_raycast_down(pos.x, pos.z, pos.y + half)
        if ground is not None and pos.y - half < ground:
            return glm.vec3(pos.x, ground + half, pos.z)
        return pos

    @staticmethod
    def _record_home(thing, state):
        """Where a monster goes back to after investigating (no route)."""
        pos = thing.pos
        state['home'] = [float(pos[0]), float(pos[1]), float(pos[2])]
        state['home_angle'] = float(thing.properties.get('angle', 0.0) or 0.0)

    # -------------------------------------------------------------------------
    # Monster infighting helpers
    # -------------------------------------------------------------------------

    def _find_monster_by_id(self, monster_id: int):
        """Return a living Monster thing by Python id, or None."""
        monster_by_id = self.lt.world_runtime.monster_by_id
        return monster_by_id.get(monster_id)

    #: Below this many monsters the batch costs more to assemble than the walk
    #: it replaces, because only a fraction of monsters query in a given tick
    #: -- the rest are holding an aggro target -- so an N-by-N matrix is built
    #: to answer a handful of questions. Measured on a driven tick:
    #:
    #:     monsters   queries/tick   search: walk -> batch
    #:        30           4          0.056 -> 0.138 ms   0.41x
    #:        60           8          0.230 -> 0.230 ms   1.00x
    #:       120          15          0.752 -> 0.460 ms   1.63x
    #:       240          29          2.677 -> 1.428 ms   1.87x
    #:       480          68         12.770 -> 5.096 ms   2.51x
    #:
    def _find_closest_enemy_team_monster(self, thing, my_team: str, player_pos: glm.vec3, max_range: float):
        """Find the closest living monster on a different team within ``max_range``.

The dense tick path answers this for all monsters at once.  This helper is
the scalar fallback for callers that do not have the dense table.
"""
        if not my_team or MonsterThing is None:
            return None

        if self._enemy_batch(max_range) is not None:
            row = self._enemy_rows.get(id(thing))
            # The team is re-checked because it is the caller's argument, not
            team_code = self._enemy_team_codes.get(my_team, -1)
            if (row is not None and self.table.team[row] == team_code
                    and self._enemy_answered[row]):
                nearest = int(self._enemy_nearest[row])
                return self._enemy_monsters[nearest] if nearest >= 0 else None

        return self._find_closest_enemy_scalar(thing, my_team, max_range)

    def _enemy_batch(self, max_range: float, table=None):
        """This tick's nearest enemy for every monster, as one dense pass.

        MonsterTable already contains the gathered positions, team codes,
        and alive/hidden flags for this tick. The kernel consumes those
        columns directly in vectorized team blocks: squared distances, a
        team mask, and an argmin per block. There is no per-monster
        candidate walk.

        Direct helper calls may occur outside the dense tick in compatibility
        tests and tools. Those calls keep the batch while the queried monster
        set is unchanged, and invalidate it if a position/team/dead/hidden
        value changed.
        """
        refresh_table = False
        if self._enemy_ready:
            if self._enemy_range != max_range:
                return None
            if table is not None:
                return self._enemy_nearest
            if self._enemy_runtime_signature() == self._enemy_signature:
                return self._enemy_nearest
            self._enemy_ready = False
            refresh_table = True

        self._enemy_ready = True
        self._enemy_nearest = None
        self._enemy_range = max_range

        if table is None:
            monsters = getattr(self, '_tick_monsters', None)
            if monsters is None:
                monsters = self.lt.world_runtime.monster_things
            if not monsters:
                return None

            table = self.table
            same_rows = (
                table.count == len(monsters)
                and all(a is b for a, b in zip(table.monsters, monsters))
            )
            if self._enemy_signature is not None:
                live_signature = self._enemy_runtime_signature()
                if live_signature != self._enemy_signature:
                    refresh_table = True
            if refresh_table or not same_rows:
                table.gather(monsters)
        count = table.count
        if not count:
            return None

        team_id = table.team[:count]
        alive = ~(table.dead[:count] | table.hidden[:count])

        self._enemy_rows = table.row_of
        self._enemy_monsters = table.monsters
        self._enemy_team_codes = {
            name: code for code, name in enumerate(table.team_names)
        }
        self._enemy_answered = alive & (team_id >= 0)
        self._enemy_nearest = self._nearest_enemy_rows(
            table.pos[:count], team_id, alive, max_range)
        if table is not None:
            self._enemy_signature = self._enemy_runtime_signature()
        return self._enemy_nearest

    def _enemy_runtime_signature(self):
        """Return the small compatibility signature used by direct queries."""
        monsters = self._tick_monsters
        if monsters is None:
            monsters = self.lt.world_runtime.monster_things
        return tuple(
            (
                id(monster),
                bool(monster.properties.get("dead", False)),
                bool(monster.properties.get("hidden", False)),
                monster.properties.get("team", ""),
                tuple(float(value) for value in monster.pos),
            )
            for monster in monsters
        )

    @staticmethod
    def _nearest_enemy_rows(pos, team_id, alive, max_range):
        """Return each row's nearest living enemy row, or -1, in dense batches.

        The usual path works team-by-team so a very large monster population
        never requires one monolithic N x N allocation.  For small populations,
        or for a population split into many tiny teams, one monolithic active
        matrix is cheaper than launching many tiny block kernels.  The
        crossover is deliberately bounded so a large many-team battle still
        avoids an oversized dense matrix.
        """
        count = len(pos)
        nearest = np.full(count, -1, dtype=np.int32)
        if not count:
            return nearest

        p = np.asarray(pos, dtype=np.float32)
        team = np.asarray(team_id[:count], dtype=np.int32)
        active = np.asarray(alive[:count], dtype=bool) & (team >= 0)
        if not active.any():
            return nearest

        active_rows = np.flatnonzero(active)
        team_count = len(np.unique(team[active]))
        if (
            count <= _NEAREST_ENEMY_MONOLITHIC_MAX_COUNT
            and (
                count <= _NEAREST_ENEMY_MONOLITHIC_SMALL_COUNT
                or (
                    team_count >= _NEAREST_ENEMY_MONOLITHIC_MIN_TEAMS
                    and team_count / float(len(active_rows))
                    >= _NEAREST_ENEMY_MONOLITHIC_TEAM_RATIO
                )
            )
        ):
            return MonsterAI._nearest_enemy_rows_monolithic(
                p, team, active_rows, np.float32(max_range) * np.float32(max_range)
            )

        return MonsterAI._nearest_enemy_rows_by_team(
            p,
            team,
            active,
            np.float32(max_range) * np.float32(max_range),
        )

    @staticmethod
    def _nearest_enemy_rows_monolithic(p, team, active_rows, limit):
        """Dense N x N nearest-enemy kernel for the small/tiny-team crossover."""
        a = p[active_rows]
        distance = np.subtract.outer(a[:, 0], a[:, 0])
        np.multiply(distance, distance, out=distance)
        term = np.subtract.outer(a[:, 1], a[:, 1])
        np.multiply(term, term, out=term)
        distance += term
        np.subtract.outer(a[:, 2], a[:, 2], out=term)
        np.multiply(term, term, out=term)
        distance += term

        same_team = np.equal.outer(team[active_rows], team[active_rows])
        distance[same_team] = np.float32(np.inf)
        best = np.argmin(distance, axis=1)
        found = distance[np.arange(len(active_rows)), best] <= limit

        nearest = np.full(len(p), -1, dtype=np.int32)
        nearest[active_rows] = np.where(
            found, active_rows[best], -1
        )
        return nearest

    @staticmethod
    def _nearest_enemy_rows_by_team(p, team, active, limit):
        """Team-block kernel for larger populations."""
        count = len(p)
        nearest = np.full(count, -1, dtype=np.int32)
        for code in np.unique(team[active]):
            rows = np.flatnonzero(active & (team == code))
            cols = np.flatnonzero(active & (team != code))
            if not len(cols):
                continue

            a = p[rows]
            b = p[cols]
            distance = np.subtract.outer(a[:, 0], b[:, 0])
            np.multiply(distance, distance, out=distance)
            term = np.subtract.outer(a[:, 1], b[:, 1])
            np.multiply(term, term, out=term)
            distance += term
            np.subtract.outer(a[:, 2], b[:, 2], out=term)
            np.multiply(term, term, out=term)
            distance += term

            best = np.argmin(distance, axis=1)
            found = distance[np.arange(len(rows)), best] <= limit
            nearest[rows] = np.where(found, cols[best], -1)

        return nearest

    def _find_closest_enemy_scalar(self, thing, my_team: str, max_range: float):
        """The per-monster walk: the batch's reference, and its fallback."""
        my_pos = glm.vec3(thing.pos)
        best_dist_sq = float('inf')
        best_monster = None
        max_range_sq = max_range * max_range
        # This tick's resident monsters when the AI is running (parked ones
        # are hidden and never a candidate), else the logic thread's list.
        monster_things = getattr(self, '_tick_monsters', None)
        if monster_things is None:
            monster_things = self.lt.world_runtime.monster_things

        for t in monster_things:
            if t is thing:
                continue
            if t.properties.get('dead', False) or t.properties.get('hidden', False):
                continue
            other_team = t.properties.get('team', '')
            if not other_team:
                continue
            if other_team == my_team:
                continue  # Same team = ally, not enemy

            # PERF: compare squared distances — only used for a threshold
            # and closest-of check, so the sqrt in glm.distance is wasted.
            diff = my_pos - glm.vec3(t.pos)
            dist_sq = glm.dot(diff, diff)
            if dist_sq > max_range_sq:
                continue
            if dist_sq < best_dist_sq:
                best_dist_sq = dist_sq
                best_monster = t

        return best_monster


    def _find_monster_in_crossfire(self, shooter, ray_start: glm.vec3,
                                    ray_end: glm.vec3):
        """Check if a living monster (other than the shooter) intersects
        the ray from ray_start to ray_end.  Returns the closest hit monster
        or None.  Used for Doom-style infighting — when monster A fires at
        the player and monster B is in the way, B takes the hit instead.

        Team-aware: same-team monsters are never hit by crossfire."""
        ray_dir = ray_end - ray_start
        ray_len = glm.length(ray_dir)
        if ray_len < 1.0:
            return None
        ray_dir = ray_dir / ray_len

        best_t = ray_len
        best_victim = None
        shooter_team = shooter.properties.get('team', '')
        # This tick's resident monsters when the AI is running (parked ones
        # are hidden and never a candidate), else the logic thread's list.
        monster_things = getattr(self, '_tick_monsters', None)
        if monster_things is None:
            monster_things = self.lt.world_runtime.monster_things

        for t in monster_things:
            if t is shooter:
                continue
            if t.properties.get('dead', False) or t.properties.get('hidden', False):
                continue

            # Team-aware crossfire: never hit same-team allies
            target_team = t.properties.get('team', '')
            if shooter_team and target_team and shooter_team == target_team:
                continue

            # Sphere intersection on the middle of the body
            radius = 80.0
            center = glm.vec3(t.pos[0], t.pos[1] + monster_body_rise(t.properties), t.pos[2])
            oc = ray_start - center
            a = glm.dot(ray_dir, ray_dir)
            b = 2.0 * glm.dot(oc, ray_dir)
            c = glm.dot(oc, oc) - radius * radius
            disc = b * b - 4.0 * a * c
            if disc < 0.0:
                continue
            hit_t = (-b - math.sqrt(disc)) / (2.0 * a)
            if 0.0 < hit_t < best_t:
                best_t = hit_t
                best_victim = t

        return best_victim

    def _apply_monster_damage(self, victim, damage: int, attacker=None, source=None):
        """Deal damage to a monster from another monster (infighting).
        Sets the victim's aggro target to the attacker so it retaliates.
        With no attacker, *source* is where the hurt came from (a physics
        body's centre; :meth:`_hurt_source`'s answer when None)."""
        health_raw = victim.properties.get('health', 100)
        try:
            health = int(health_raw)
        except (ValueError, TypeError):
            health = 100

        new_health = health - damage
        victim.properties['health'] = new_health

        if self.lt.io_manager:
            self.lt.io_manager.fire_output(victim, 'OnDamaged')

        if self.monster_debug_active:
            v_name = victim.properties.get('name', '?')
            a_name = attacker.properties.get('name', '?') if attacker else '?'
            debug_log("MonsterAI",
                       f"Infighting: {v_name} took {damage} dmg from {a_name} "
                       f"(health {health} -> {new_health})")

        if new_health <= 0:
            _set_render_flag(victim, 'dead', True)
            victim.properties.pop('is_shooting', None)
            victim.properties.pop('_aggro_target', None)
            self.alerts.died(victim)
            if self.lt.io_manager:
                self.lt.io_manager.fire_output(victim, 'OnDeath')
            if self.monster_debug_active:
                v_name = victim.properties.get('name', '?')
                debug_log("MonsterAI",
                    f'<a href="filter:{v_name}" style="color: #EF5350; font-weight: bold; text-decoration: none;">{v_name}</a> '
                    f'<span style="color: #B71C1C; font-weight: bold;">DIED</span>')
        elif attacker is None:
            # A projectile or a blast it cannot pin on a monster in sight:
            # it goes to look where it came from (engine.monster_alert).
            self.alerts.hurt(victim, source if source is not None else self._hurt_source())
        elif attacker is not None:
            # Retaliate — set aggro toward the attacker (an investigation
            # is over: it turns on whoever shot it).
            victim.properties['_aggro_target'] = id(attacker)
            self.alerts.end_investigation(victim)
            # Wake the victim if it was asleep
            victim.properties['awake'] = True
            if self.monster_debug_active:
                v_name = victim.properties.get('name', '?')
                a_name = attacker.properties.get('name', '?')
                debug_log("MonsterAI",
                    f'<a href="filter:{v_name}" style="color: #EF5350; font-weight: bold; text-decoration: none;">{v_name}</a> '
                    f'was shot by '
                    f'<a href="filter:{a_name}" style="color: #42A5F5; font-weight: bold; text-decoration: none;">{a_name}</a> '
                    f'and has gone '
                    f'<span style="color: #FFEE58; font-weight: bold;">AGGRO</span>')

    def _hurt_source(self):
        """Where the shot that is hurting a monster now came from: the
        monster that fired the projectile being applied, else the player."""
        combat = self.lt.combat_runtime
        owner = getattr(combat, 'projectile_damage_owner', None)
        if owner:
            shooter = self.lt.world_runtime.monster_by_id.get(owner)
            if shooter is not None:
                return tuple(float(v) for v in shooter.pos)
        player = self.lt.player_runtime.player
        if player is None:
            return None
        return tuple(float(v) for v in player.pos)

    # -------------------------------------------------------------------------
    # Projectile system (flying monsters)
    # -------------------------------------------------------------------------

    def _spawn_monster_projectile(self, thing, target_pos: glm.vec3, damage: int, owner_id: int,
                                  start=None):
        """Spawn a projectile sprite for a flying monster.
        The projectile travels toward the target position and can be dodged.
        *start*, when given, is where it leaves from (a checked shot leg's
        start); else the monster's muzzle."""
        from .monster_constants import (
            MONSTER_PROJECTILE_SPEED,
            MONSTER_PROJECTILE_MAX_DIST,
        )

        # From the monster's muzzle (a flying monster's middle), not 64
        # units above its centre -- over the head of a 160-unit flyer.
        if start is not None:
            start_pos = glm.vec3(start)
        else:
            start_pos = glm.vec3(thing.pos[0],
                                 thing.pos[1] + monster_eye_rise(thing.properties),
                                 thing.pos[2])
        direction = target_pos - start_pos
        dir_len = glm.length(direction)
        if dir_len < 0.001:
            direction = glm.vec3(0, 0, 1)
            dir_len = 1.0
        direction = direction / dir_len

        lifetime = MONSTER_PROJECTILE_MAX_DIST / MONSTER_PROJECTILE_SPEED
        # The monster's own Projectile Sprite, when it has one.
        self.lt.combat_runtime.note_projectile_sprite(
            owner_id, thing.properties.get('projectile_sprite', ''))
        self.lt.combat_runtime._add_monster_projectile(
            (start_pos.x, start_pos.y, start_pos.z),
            (direction.x * MONSTER_PROJECTILE_SPEED,
             direction.y * MONSTER_PROJECTILE_SPEED,
             direction.z * MONSTER_PROJECTILE_SPEED),
            owner_id,
            damage,
            lifetime,
        )

        if self.monster_debug_active:
            name = thing.properties.get('name', '?')
            debug_log("MonsterAI", f"{name} spawned projectile → ({target_pos.x:.0f}, {target_pos.y:.0f}, {target_pos.z:.0f})")

    # -------------------------------------------------------------------------
    # Patrol system (PathNode navigation)
    # -------------------------------------------------------------------------

    def _update_monster_patrol(self, monster, state: Dict, mtype: str, delta: float):
        """Move monster along a chain of PathNodes when player is out of sight."""
        if not monster.properties.get('patrol', False):
            if state.get('patrol_at_target'):
                state['patrol_at_target'] = False
                state['patrol_chain'] = []
            state.pop('detour_node', None)
            if self._portal_goals and id(monster) in self._portal_goals:
                self._drop_portal_goal(monster, state, 'not patrolling')
            return

        target_name = monster.properties.get('patrol_target', '') or ''
        if not target_name:
            return

        mname = monster.properties.get('name', '?')
        patrol_mode = str(monster.properties.get('patrol_mode', 'loop')).lower()
        if patrol_mode not in ('loop', 'ping_pong', 'once'):
            patrol_mode = 'loop'

        # ---- Build / rebuild chain when target changes ----
        chain_built_from = state.get('patrol_chain_built_from', '')
        if chain_built_from != target_name or not state.get('patrol_chain'):
            chain = self._build_patrol_chain(target_name, mtype)
            if not chain:
                if state.get('patrol_warn_missing') != target_name:
                    state['patrol_warn_missing'] = target_name
                    node = self._find_path_node_by_name(target_name)
                    if node is None:
                        debug_log("Pathfinding", f"Monster '{mname}' patrol_target '{target_name}' not found.")
                    else:
                        debug_log("Pathfinding", f"Monster '{mname}' (type={mtype}) rejected by PathNode '{target_name}' (affects_type={node.get_affects_type()}).")
                return
            state['patrol_chain'] = chain
            state['patrol_chain_built_from'] = target_name
            state['patrol_chain_idx'] = 0
            state['patrol_chain_dir'] = 1
            state['patrol_at_target'] = False
            state['patrol_waiting'] = False
            state['patrol_wait_remaining'] = 0.0
            state['patrol_finished'] = False
            state['patrol_warn_missing'] = ''
            state['patrol_walking_to'] = ''
            state['detour_node'] = ''
            debug_log("Pathfinding", f"'{mname}' patrol chain built: {' -> '.join(chain)}  (mode={patrol_mode})")

        chain = state.get('patrol_chain', [])
        if not chain:
            return

        if state.get('patrol_finished'):
            return

        idx = state.get('patrol_chain_idx', 0)
        if idx < 0 or idx >= len(chain):
            idx = 0
            state['patrol_chain_idx'] = 0

        current_node_name = chain[idx]
        node = self._find_path_node_by_name(current_node_name)
        if node is None:
            state['patrol_chain'] = []
            return

        # ---- Waiting at node? ----
        if state.get('patrol_waiting'):
            remaining = state.get('patrol_wait_remaining', 0.0) - delta
            if remaining > 0.0:
                state['patrol_wait_remaining'] = remaining
                return
            state['patrol_waiting'] = False
            state['patrol_wait_remaining'] = 0.0
            if self.lt.io_manager:
                self.lt.io_manager.fire_output(node, 'OnWaitEnd')
            debug_log("Pathfinding", f"'{mname}' finished waiting at '{current_node_name}'")
            self._advance_patrol_index(monster, state, chain, patrol_mode, mname)
            if state.get('patrol_finished'):
                return
            idx = state.get('patrol_chain_idx', 0)
            if idx < 0 or idx >= len(chain):
                return
            current_node_name = chain[idx]
            node = self._find_path_node_by_name(current_node_name)
            if node is None:
                state['patrol_chain'] = []
                return

        # ---- Distance to target node ----
        m_pos = glm.vec3(monster.pos)
        n_pos = glm.vec3(node.pos)
        if mtype == 'flying':
            to_node = n_pos - m_pos
            dist_to_node = glm.length(to_node)
        else:
            flat = self._ground_vector(n_pos, m_pos)
            dist_to_node = glm.length(flat)
            to_node = flat

        radius = node.get_radius()

        # ---- Arrived at current node? ----
        if dist_to_node <= radius:
            state.pop('sidestep', None)     # there: whatever it was stuck on is behind it
            if not state.get('patrol_at_target'):
                state['patrol_at_target'] = True
                if self.lt.io_manager:
                    self.lt.io_manager.fire_output(node, 'OnMonsterArrived')
                debug_log("Pathfinding", f"'{mname}' arrived at '{current_node_name}' (dist={dist_to_node:.0f}, radius={radius:.0f})")

            wait = node.get_wait_time()
            if wait > 0.0 and not state.get('patrol_waiting'):
                state['patrol_waiting'] = True
                state['patrol_wait_remaining'] = wait
                if self.lt.io_manager:
                    self.lt.io_manager.fire_output(node, 'OnWaitStart')
                debug_log("Pathfinding", f"'{mname}' waiting {wait:.1f}s at '{current_node_name}'")
                return

            self._advance_patrol_index(monster, state, chain, patrol_mode, mname)
            if state.get('patrol_finished'):
                return
            idx = state.get('patrol_chain_idx', 0)
            if idx < 0 or idx >= len(chain):
                return
            current_node_name = chain[idx]
            node = self._find_path_node_by_name(current_node_name)
            if node is None:
                state['patrol_chain'] = []
                return
            n_pos = glm.vec3(node.pos)
            if mtype == 'flying':
                to_node = n_pos - m_pos
                dist_to_node = glm.length(to_node)
            else:
                flat = self._ground_vector(n_pos, m_pos)
                dist_to_node = glm.length(flat)
                to_node = flat
            radius = node.get_radius()
            if dist_to_node <= radius:
                return

        # ---- Left a node? ----
        if state.get('patrol_at_target'):
            prev_name = chain[state.get('patrol_chain_idx', 0)]
            prev_node = self._find_path_node_by_name(prev_name)
            if prev_node is not None and self.lt.io_manager:
                self.lt.io_manager.fire_output(prev_node, 'OnMonsterLeft')
            state['patrol_at_target'] = False
            debug_log("Pathfinding", f"'{mname}' left radius of '{prev_name}'")

        if state.get('patrol_walking_to') != current_node_name:
            state['patrol_walking_to'] = current_node_name
            debug_log("Pathfinding", f"'{mname}' patrolling -> '{current_node_name}' (dist={dist_to_node:.0f})")

        # ---- Detour handling ----
        detour_name = state.get('detour_node', '')
        if detour_name:
            detour_node = self._find_path_node_by_name(detour_name)
            if detour_node is None or detour_node.properties.get('disabled', False):
                state['detour_node'] = ''
                debug_log("Pathfinding", f"'{mname}' detour node '{detour_name}' gone – resuming normal patrol")
            else:
                d_pos = glm.vec3(detour_node.pos)
                if mtype == 'flying':
                    d_vec = d_pos - m_pos
                else:
                    d_vec = self._ground_vector(d_pos, m_pos)
                d_dist = glm.length(d_vec)
                d_radius = detour_node.get_radius()
                if d_dist <= d_radius:
                    state['detour_node'] = ''
                    state['patrol_blocked_count'] = 0
                    state.pop('sidestep', None)
                    debug_log("Pathfinding", f"'{mname}' reached detour node '{detour_name}' – resuming patrol toward '{current_node_name}'")
                    return
                to_node = d_vec
                dist_to_node = d_dist
                speed_mult = detour_node.get_speed()
        else:
            speed_mult = node.get_speed()

        # ---- Through a portal pair (portal-aware monsters) ----
        # Only with a pair open and a portal-aware monster, or this monster
        # already on its way through: otherwise nothing at all.
        portal_work = (
            (self._portal_sight is not None
             and monster.properties.get('portal_aware', False))
            or (bool(self._portal_goals) and id(monster) in self._portal_goals))
        if portal_work:
            want_name, want_node = current_node_name, node
            if state.get('detour_node'):
                want_name, want_node = detour_name, detour_node
            aim = self._portal_patrol_aim(monster, state, want_name, want_node, m_pos, mtype)
            if aim is not None:
                to_node = aim - m_pos if mtype == 'flying' else self._ground_vector(aim, m_pos)

        # ---- Movement toward node ----
        dir_len = glm.length(to_node)
        if dir_len <= 0.001:
            return
        direction = to_node / dir_len
        if mtype != 'flying':
            direction = self._flatten(direction)
            if direction is None:
                return      # the node is directly overhead; no way to walk to it

        face_direction(monster, direction)
        # A human type monster opens the doors in its way, and waits for them
        # (engine.monster_doors): waiting is not being blocked.
        door_work = self.doors.wanted(monster)
        if door_work and self.doors.before_step(monster, state, m_pos, direction,
                                                float(dist_to_node), delta):
            state['patrol_blocked_count'] = 0
            return
        # A step that gets the monster on its way resets the stuck count; a
        # slide that does not (a wall nearly across its way, a pillar met
        # head on) counts as blocked, and after MONSTER_SIDESTEP_AFTER such
        # ticks it sidesteps (_stuck_step) -- before, at
        # MONSTER_STUCK_THRESHOLD, it looks for a detour node.
        # Pressed against a portal mouth that refuses it, it holds there
        # (_stuck_step): the patrol's own portal route and detour search
        # decide where else to go.
        moved, free = self._stuck_step(
            state, 'sidestep', m_pos, direction,
            (MONSTER_MOVE_SPEED, speed_mult, delta), mtype == 'flying',
            float(dist_to_node))
        if moved is not None:
            if mtype == 'flying' and moved.y < m_pos.y:
                moved = self._floor_clamp(monster, moved)
            monster.pos = [moved.x, moved.y, moved.z]
            if door_work:
                self.doors.after_step(monster, state, m_pos, moved)
        if free:
            state['patrol_blocked_count'] = 0
        else:
            blocked_count = state.get('patrol_blocked_count', 0) + 1
            state['patrol_blocked_count'] = blocked_count
            if blocked_count == 1 or blocked_count % 120 == 0:
                debug_log("Pathfinding", f"'{mname}' blocked by wall en route to '{current_node_name}' (stuck for {blocked_count} ticks)")

            if (portal_work and blocked_count >= MONSTER_STUCK_THRESHOLD
                    and self._portal_patrol_stuck(monster, state, want_name, want_node,
                                                  m_pos, mtype)):
                state['patrol_blocked_count'] = 0
                return                  # on its way through a pair instead
            if (blocked_count >= MONSTER_STUCK_THRESHOLD and not state.get('detour_node')
                    and self._detour_search_due(state, m_pos, current_node_name, blocked_count)):
                detour = self._find_nearby_detour_node(m_pos, current_node_name, mtype)
                if detour:
                    state.pop('_detour_miss', None)
                    state['detour_node'] = detour
                    state['patrol_blocked_count'] = 0
                    state.pop('sidestep', None)     # a new goal: a new spell
                    debug_log("Pathfinding", f"'{mname}' DETOUR: blocked at '{current_node_name}', switching to '{detour}'")
                else:
                    # Nothing found from here: don't ask again every tick.
                    state['_detour_miss'] = (current_node_name,
                                            self._detour_cell(m_pos), blocked_count)

    # -- Through a portal pair to a PathNode (Monster ``portal_aware``) -------
    #
    # A portal-aware monster whose PathNode is out of plain sight but seen
    # through an open pair (engine.portal_sight, with the same two-leg sight
    # test a shot through a pair passes) walks into the pair's entrance; the
    # monster transit (_portal_transit) takes it through, and it goes on to
    # the node from the exit. The goal is kept by portal, not by the pair's
    # index (the sight table is made again as pairs open and close), and is
    # dropped when the pair closes, the monster is carried through, it is
    # stuck, or it wants another node. A search runs only when the node, the
    # node's place or the sight table changed (state['_portal_checked']), or
    # once when the monster is stuck.

    #: How far behind the entrance's plane a monster going through it aims:
    #: well past the plane, so it walks across.
    PORTAL_GOAL_DEPTH = MONSTER_WALL_MARGIN + 64.0
    #: How far in front of the entrance it lines up first when it stands
    #: beside the aperture.
    PORTAL_GOAL_APPROACH = MONSTER_WALL_MARGIN + 32.0
    #: How far off a portal's face its sight legs start and end.
    PORTAL_LEG_OFF = 1.0
    #: Walkers use only entrances standing in walls: |normal . up| below this.
    PORTAL_GOAL_WALL = 0.7

    def _monster_up(self):
        """The up of the monster being ticked (a gravity row's, or +y)."""
        g = self.gravity.current
        if g is None:
            return glm.vec3(0.0, 1.0, 0.0)
        return glm.vec3(*self.gravity.up(g))

    def _drop_portal_goal(self, monster, state, why):
        self._portal_goals.discard(id(monster))
        if state is None:
            return
        goal = state.pop('_portal_goal', None)
        if why == 'transited':
            # Seen afresh from the exit (normally: the node in plain sight).
            state['_portal_checked'] = None
        if goal is not None:
            debug_log("Pathfinding", f"'{monster.properties.get('name', '?')}' portal route to "
                      f"'{goal['node']}' dropped ({why})")

    @staticmethod
    def _pair_index(sight, entrance, exit_):
        """The index of the pair *entrance* -> *exit_* in *sight*, or -1."""
        for k, (a, b) in enumerate(sight.portals):
            if a is entrance and b is exit_:
                return k
        return -1

    def _portal_patrol_aim(self, monster, state, name, node, m_pos, mtype):
        """Where a portal-aware monster walks for the PathNode *name*
        instead of straight at it (glm, a monster position), or None: no
        pair to go through, or the node is in plain sight."""
        sight = self._portal_sight
        goal = state.get('_portal_goal')
        if goal is not None:
            if sight is None:
                self._drop_portal_goal(monster, state, 'pair closed')
                goal = None
            elif goal['node'] != name or not monster.properties.get('portal_aware', False):
                self._drop_portal_goal(monster, state, 'another node')
                goal = None
            elif goal['sight'] is not sight:
                k = self._pair_index(sight, goal['entrance'], goal['exit'])
                if k < 0:
                    self._drop_portal_goal(monster, state, 'pair closed')
                    goal = None
                else:
                    goal['sight'], goal['k'] = sight, k
        if goal is None:
            # (A goal a restored save left out, or one dropped above.)
            self._portal_goals.discard(id(monster))
            if sight is None or not monster.properties.get('portal_aware', False):
                return None
            key = (name, tuple(node.pos), sight)
            if state.get('_portal_checked') == key:
                return None             # nothing changed since the last search
            state['_portal_checked'] = key
            goal = self._portal_route_search(monster, state, name, node, m_pos, mtype, sight)
            if goal is None:
                return None
        return self._portal_goal_point(monster, goal, m_pos, mtype)

    def _portal_patrol_stuck(self, monster, state, name, node, m_pos, mtype):
        """A portal-aware monster stuck on its way to *name*: a route through
        a pair being walked is given up; otherwise one is searched for, once
        for this node and sight, from where it stands. True: it has one now."""
        sight = self._portal_sight
        key = (name, tuple(node.pos), sight)
        if state.get('_portal_goal') is not None:
            self._drop_portal_goal(monster, state, 'stuck')
            state['_portal_stuck'] = state['_portal_checked'] = key
            return False
        if sight is None or not monster.properties.get('portal_aware', False):
            return False
        if state.get('_portal_stuck') == key:
            return False
        state['_portal_stuck'] = state['_portal_checked'] = key
        return self._portal_route_search(monster, state, name, node, m_pos, mtype,
                                         sight) is not None

    def _portal_route_search(self, monster, state, name, node, m_pos, mtype, sight):
        """The pair a monster sees PathNode *node* through, when it does
        not see it straight: its goal (stored), or None."""
        self.portal_route_checks += 1
        up = self._monster_up()
        rise = monster_eye_rise(monster.properties)
        eye = m_pos + up * rise
        node_eye = glm.vec3(*map(float, node.pos)) + up * rise
        if self._has_line_of_sight(eye, node_eye):
            return None                 # in plain sight: the ordinary way
        best = None
        for k in range(sight.count):
            if mtype != 'flying':
                n = sight._rows[k][1][2]
                if abs(n[0] * up.x + n[1] * up.y + n[2] * up.z) >= self.PORTAL_GOAL_WALL:
                    continue            # in a floor or ceiling: not walked into
            crossing = sight.through(k, tuple(eye), sight.image(k, tuple(node_eye)))
            if crossing is None:
                continue                # the line to the node's image misses it
            # Each leg from just off the portal's face: the wall it stands
            # in is not in the way of a leg that starts on it.
            na, nb = sight._rows[k][1][2], sight._rows[k][3][2]
            at_a = glm.vec3(*crossing[0]) + glm.vec3(*na) * self.PORTAL_LEG_OFF
            at_b = glm.vec3(*crossing[1]) + glm.vec3(*nb) * self.PORTAL_LEG_OFF
            if not (self._has_line_of_sight(eye, at_a)
                    and self._has_line_of_sight(at_b, node_eye)):
                continue
            d = glm.length(at_a - eye) + glm.length(node_eye - at_b)
            if best is None or d < best[0]:
                best = (d, k)
        if best is None:
            return None
        k = best[1]
        entrance, exit_ = sight.portals[k]
        goal = {'node': name, 'entrance': entrance, 'exit': exit_, 'k': k, 'sight': sight}
        state['_portal_goal'] = goal
        self._portal_goals.add(id(monster))
        debug_log("Pathfinding", f"'{monster.properties.get('name', '?')}' sees '{name}' through "
                  f"portal '{entrance.properties.get('name')}' -> "
                  f"'{exit_.properties.get('name')}': going through")
        return goal

    def _portal_goal_point(self, monster, goal, m_pos, mtype):
        """Where a monster going through its goal's entrance walks this
        tick: just behind the aperture, across from where it stands (kept
        inside the aperture for its size); first in front of the aperture
        when it stands beside it."""
        sight, k = goal['sight'], goal['k']
        w2, h2 = sight._rows[k][4], sight._rows[k][5]
        x, y, z = sight.local(k, self._portal_point(m_pos.x, m_pos.y, m_pos.z))
        half = min(float(monster.properties.get('sprite_width', 64.0) or 64.0) * 0.5, w2)
        allowed = max(0.0, w2 - half)
        cx = max(-allowed, min(allowed, x))
        cy = y
        if mtype == 'flying':
            reach = max(0.0, h2 - PORTAL_MOUTH_RISE)
            cy = max(-reach, min(reach, y))
        if abs(x - cx) > 8.0 and z > 0.0:
            v = (cx, cy, self.PORTAL_GOAL_APPROACH)
        else:
            v = (cx, cy, -self.PORTAL_GOAL_DEPTH)
        px, py, pz = sight.entrance_point(k, v)
        return glm.vec3(px, py - PORTAL_MOUTH_RISE, pz)

    def _advance_patrol_index(self, monster, state: Dict, chain: List[str], patrol_mode: str, mname: str):
        """Advance the patrol index, firing OnMonsterLeft on the node left behind.

        The next index is worked out *before* anything is announced, because
        two cases advance to nowhere and must not announce a departure:

        * a ``once`` patrol that has reached the end holds at its final node;
        * a one-node chain advances back onto the node it is already standing
          on.  Announcing that would emit an OnMonsterLeft/OnMonsterArrived
          pair on every tick for the rest of the level - a logic counter wired
          to the node would count 30 arrivals a second.
        """
        if not chain:
            return

        old_idx = state.get('patrol_chain_idx', 0)
        old_name = chain[old_idx] if old_idx < len(chain) else ''
        direction = state.get('patrol_chain_dir', 1)

        new_idx = old_idx + direction

        if patrol_mode == 'loop':
            if new_idx >= len(chain):
                new_idx = 0
            elif new_idx < 0:
                new_idx = len(chain) - 1

        elif patrol_mode == 'ping_pong':
            if new_idx >= len(chain):
                direction = -1
                new_idx = max(0, old_idx - 1)
                if len(chain) == 1:
                    new_idx = 0
                debug_log("Pathfinding", f"'{mname}' ping_pong reverse at end of chain")
            elif new_idx < 0:
                direction = 1
                new_idx = min(len(chain) - 1, old_idx + 1)
                if len(chain) == 1:
                    new_idx = 0
                debug_log("Pathfinding", f"'{mname}' ping_pong reverse at start of chain")
            state['patrol_chain_dir'] = direction

        elif patrol_mode == 'once':
            if new_idx >= len(chain) or new_idx < 0:
                state['patrol_finished'] = True
                debug_log("Pathfinding", f"'{mname}' completed 'once' patrol – holding at '{old_name}'")
                return

        if new_idx == old_idx:
            return      # nowhere to advance to; the monster has not left

        if old_name:
            old_node = self._find_path_node_by_name(old_name)
            if old_node is not None and self.lt.io_manager:
                self.lt.io_manager.fire_output(old_node, 'OnMonsterLeft')
        state['patrol_at_target'] = False
        state['patrol_walking_to'] = ''

        state['patrol_chain_idx'] = new_idx
        next_name = chain[new_idx] if new_idx < len(chain) else ''
        if next_name:
            debug_log("Pathfinding", f"'{mname}' advancing → '{next_name}' (chain idx {new_idx}/{len(chain)-1})")

    def _build_patrol_chain(self, start_name: str, mtype: str) -> List[str]:
        """Walk next_node links to build an ordered patrol chain."""
        chain = []
        visited = set()
        current = start_name
        while current and current not in visited:
            node = self._find_path_node_by_name(current)
            if node is None:
                break
            if not node.accepts_monster_type(mtype):
                break
            visited.add(current)
            chain.append(current)
            current = node.get_next_node_name()
        return chain

    def _find_path_node_by_name(self, name: str):
        """Return PathNode thing with given name, or None.
        Uses LogicWorld's live name cache for O(1) lookup."""
        if not name or PathNode is None:
            return None
        # Use the O(1) name cache on the parent LogicThread
        entity = self.lt.world_runtime.find_entity_by_name(name)
        if entity is not None and isinstance(entity, PathNode):
            return entity
        return None

    #: AI ticks a stuck monster waits, after a detour search found nothing,
    #: before searching again from the same place for the same node (one
    #: second at 30 Hz). Moving to another DETOUR_MEMO_CELL, or being sent
    #: to another node, searches at once.
    DETOUR_RETRY_TICKS = 30
    #: The memo's notion of "the same place": world units per cell.
    DETOUR_MEMO_CELL = 32.0

    def _detour_cell(self, m_pos):
        size = self.DETOUR_MEMO_CELL
        return (math.floor(float(m_pos.x) / size), math.floor(float(m_pos.y) / size),
                math.floor(float(m_pos.z) / size))

    def _detour_search_due(self, state, m_pos, node_name, blocked_count):
        """Whether a stuck monster should search for a detour this tick: not
        when the last search, from this same place for this same node during
        this same spell of being stuck, found nothing less than
        DETOUR_RETRY_TICKS ago."""
        miss = state.get('_detour_miss')
        if miss is None:
            return True
        miss_node, miss_cell, miss_count = miss
        if miss_node != node_name or blocked_count < miss_count:
            return True                 # another node, or a new spell
        if miss_cell != self._detour_cell(m_pos):
            return True
        return blocked_count - miss_count >= self.DETOUR_RETRY_TICKS

    def _path_nodes(self):
        """Every PathNode in the world, cached per thing list (rebuilt when
        it is another list or its length changed); the nodes themselves are
        read live, so a node moved, renamed or disabled is seen at once."""
        things = self.lt.editor_state.things
        key = (id(things), len(things))
        cached = getattr(self, '_path_node_cache', None)
        if cached is None or cached[0] != key:
            self.path_node_scans = getattr(self, 'path_node_scans', 0) + 1
            cached = self._path_node_cache = (
                key, tuple(t for t in things if isinstance(t, PathNode)))
        return cached[1]

    def _find_nearby_detour_node(self, m_pos: glm.vec3, blocked_node_name: str, mtype: str) -> str:
        """Find a nearby PathNode that accepts this monster type to route around an obstacle."""
        if PathNode is None:
            return ''

        best_name = ''
        best_dist = MONSTER_DETOUR_RANGE + 1.0

        for t in self._path_nodes():
            node_name = t.properties.get('name', '')
            if not node_name or node_name == blocked_node_name:
                continue
            if t.properties.get('disabled', False):
                continue
            if not t.accepts_monster_type(mtype):
                continue

            n_pos = glm.vec3(t.pos)
            if mtype == 'flying':
                diff = n_pos - m_pos
            else:
                # The plane the patrol follows it in (XZ, or a gravity
                # row's floor plane).
                diff = self._ground_vector(n_pos, m_pos)
            dist = glm.length(diff)
            if dist > MONSTER_DETOUR_RANGE or dist < 1.0:
                continue
            if dist >= best_dist:
                continue

            direction = diff / dist
            test_pos = m_pos + direction * MONSTER_MOVE_SPEED * 0.016
            if self._step_blocked(test_pos):
                continue

            best_dist = dist
            best_name = node_name

        if best_name:
            debug_log("Pathfinding", f"Detour found: {best_name} at distance {best_dist:.0f}")
        return best_name

    # -------------------------------------------------------------------------
    # Helper methods — NOW DELEGATE TO SPATIAL GRID
    # -------------------------------------------------------------------------

    # -------------------------------------------------------------------------
    # Walking: horizontal, or in a gravity row's floor plane
    # (engine.monster_gravity)
    # -------------------------------------------------------------------------

    def _flatten(self, direction):
        """A ground monster's walking direction: horizontal, or in its
        floor plane under a gravity volume."""
        g = self.gravity.current
        if g is None:
            return _flatten_to_ground(direction)
        return self.gravity.flatten(g, direction)

    def _ground_vector(self, to_pos, from_pos):
        """*to_pos* - *from_pos* along the ground (XZ, or a gravity row's
        floor plane)."""
        g = self.gravity.current
        if g is None:
            return glm.vec3(to_pos.x - from_pos.x, 0.0, to_pos.z - from_pos.z)
        return self.gravity.planar(g, to_pos - from_pos)

    def _step_blocked(self, pos):
        """Whether the monster's body at *pos* meets a wall (stood along a
        gravity row's up, under a volume)."""
        g = self.gravity.current
        if g is not None:
            return self.gravity.blocked(g, pos)
        return self._monster_overlaps_wall(pos.x, pos.y, pos.z, MONSTER_WALL_MARGIN)

    def _try_step(self, pos, step):
        """Where a step from *pos* lands, sliding along walls: the step, or
        its X or Z part alone; None when all three are blocked."""
        g = self.gravity.current
        if g is not None:
            return self.gravity.try_step(g, pos, step)
        new_pos = pos + step
        if not self._monster_overlaps_wall(new_pos.x, new_pos.y, new_pos.z, MONSTER_WALL_MARGIN):
            return new_pos
        self._way_refused = self._mouth_refused     # the step's own mouth test
        slide_x = glm.vec3(pos.x + step.x, pos.y, pos.z)
        if not self._monster_overlaps_wall(slide_x.x, slide_x.y, slide_x.z, MONSTER_WALL_MARGIN):
            return slide_x
        slide_z = glm.vec3(pos.x, pos.y, pos.z + step.z)
        if not self._monster_overlaps_wall(slide_z.x, slide_z.y, slide_z.z, MONSTER_WALL_MARGIN):
            return slide_z
        return None

    # -------------------------------------------------------------------------
    # Sidestepping when stuck (patrol and chase; the dense chase has the same
    # rule over its rows, in _chase)
    # -------------------------------------------------------------------------

    def _side_direction(self, direction, side, flyer):
        """The unit way a stuck monster sidesteps, across *direction*: for a
        walker side 0 is its left and 1 its right (in its floor plane); for a
        flyer 0 is up, 1 down, 2 left and 3 right. The dense chase builds
        the same vectors (_chase), to the bit."""
        g = self.gravity.current
        if g is None:
            if flyer and side < 2:
                return glm.vec3(0.0, 1.0 if side == 0 else -1.0, 0.0)
            lateral = glm.vec3(-direction.z, 0.0, direction.x)
            if flyer:
                length = glm.length(lateral)
                if length >= 1e-6:
                    lateral = lateral / length
                else:
                    lateral = glm.vec3(1.0, 0.0, 0.0)    # flying straight up/down
            return lateral if side % 2 == 0 else -lateral
        # Under a gravity volume: along the row's own up, and across it.
        up = self._monster_up()
        if flyer and side < 2:
            return up if side == 0 else -up
        lateral = glm.cross(direction, up)
        length = glm.length(lateral)
        if length < 1e-6:
            lateral = glm.cross(glm.vec3(1.0, 0.0, 0.0) if abs(up.x) < 0.9
                                else glm.vec3(0.0, 0.0, 1.0), up)
            length = glm.length(lateral)
        lateral = lateral / length
        return lateral if side % 2 == 0 else -lateral

    def _stuck_step(self, store, key, pos, direction, factors, flyer, dist):
        """One step toward *direction* from *pos*, sidestepping when stuck.

        The step is ``direction * factors[0] * factors[1] ...`` (the very
        expression the caller used before), tried with :meth:`_try_step`.
        It *progresses* when it carries the monster at least
        MONSTER_STUCK_PROGRESS of its length along the way it took. A step
        that does not starts a spell of being stuck, ``store[key] = [ticks
        without progress, sidestep ticks left, side, distance to the goal
        when the spell began]`` (*dist*: the distance now). In a spell,
        MONSTER_SIDESTEP_AFTER ticks without progress send the monster
        MONSTER_SIDESTEP_TICKS ticks to one side instead
        (:meth:`_side_direction`); a sidestep that gets nowhere turns to the
        next side, one that does keeps its side for the next. The spell ends
        when a step progresses with the monster MONSTER_STUCK_CLEAR nearer
        its goal than when it began -- so sliding back into the corner it
        was stuck in is not getting free.

        A monster that is not stuck has no record: for it this is the plain
        step plus a few multiplications, and no extra wall test.

        A step that gets nowhere because it runs into an open portal's
        mouth that refuses the monster for its size (the wall test's own
        mouth test, recorded by _try_step: _mouth_refused)
        is held, not stuck: the record goes, and the monster waits at the
        portal rather than sidestepping along its wall. Free is then whether
        it moved at all (a patrol's detour search still counts it blocked).
        With no pair open nothing of this is looked at.

        Returns ``(where it moved or None, whether it is free: no spell)``.
        The dense chase applies the same rule to its rows (_chase).
        """
        rec = store.get(key) if store else None
        sidestep = rec is not None and rec[1] > 0
        way = self._side_direction(direction, rec[2], flyer) if sidestep else direction
        step = way
        for f in factors:
            step = step * f
        sight = self._portal_sight
        watch = sight is not None and sight.count
        if watch:
            self._way_refused = False
        moved = self._try_step(pos, step)
        progressed = False
        if moved is not None:
            need = MONSTER_STUCK_PROGRESS
            for f in factors:
                need *= f
            # In doubles from the float32 positions: the dense chase's sum.
            progressed = ((float(moved.x) - float(pos.x)) * float(way.x)
                          + (float(moved.y) - float(pos.y)) * float(way.y)
                          + (float(moved.z) - float(pos.z)) * float(way.z)) >= need
        if watch and not progressed and self._way_refused:
            if rec is not None:
                del store[key]          # held at the portal: never stuck
            return moved, moved is not None
        if rec is None:
            if progressed:
                return moved, True
            rec = store[key] = [0, 0, 0, dist]
        elif sidestep:
            rec[1] -= 1
            if not progressed:
                rec[2] = (rec[2] + 1) % (4 if flyer else 2)
            return moved, False
        elif progressed:
            if dist < rec[3] - MONSTER_STUCK_CLEAR:
                del store[key]
                return moved, True
            rec[0] = 0
            return moved, False
        rec[0] += 1
        if rec[0] >= MONSTER_SIDESTEP_AFTER:
            rec[0] = 0
            rec[1] = MONSTER_SIDESTEP_TICKS
        return moved, False

    def _has_line_of_sight(self, start: glm.vec3, end: glm.vec3) -> bool:
        """Return True if ray from start to end hits no solid wall brush."""
        if self._grid:
            return self._grid.has_line_of_sight(start, end)

        # Fallback: full brush scan (should not happen in play mode)
        ray_dir = end - start
        ray_len = glm.length(ray_dir)
        if ray_len < 0.001:
            return True
        ray_dir = ray_dir / ray_len

        for brush in self.lt.editor_state.brushes:
            if (not is_solid_world_brush(brush)
                    or brush.get('_passes', 0) & PASS_SHOTS):
                continue            # a clip brush: sight goes through
            b = brush_aabb_bounds(brush)
            b_min = glm.vec3(b[0], b[1], b[2])
            b_max = glm.vec3(b[3], b[4], b[5])
            hit, dist = self.lt.combat_runtime.intersect_ray_aabb(start, ray_dir, b_min, b_max)
            if hit and dist < ray_len - 0.1:
                return False
        return True

    def _has_line_of_sound(self, start: glm.vec3, end: glm.vec3) -> bool:
        """Whether a sound made at *start* reaches *end*: line of sight's
        test with doors left out (a sound goes through a door, open or
        shut; walls and movers stop it)."""
        if self._grid:
            return self._grid.has_line_of_sound(start, end)
        ray_dir = end - start
        ray_len = glm.length(ray_dir)
        if ray_len < 0.001:
            return True
        ray_dir = ray_dir / ray_len
        for brush in self.lt.editor_state.brushes:
            if (not is_solid_world_brush(brush) or brush.get('is_door')
                    or brush.get('_passes', 0) & PASS_SHOTS):
                continue
            b = brush_aabb_bounds(brush)
            hit, dist = self.lt.combat_runtime.intersect_ray_aabb(
                start, ray_dir, glm.vec3(b[0], b[1], b[2]), glm.vec3(b[3], b[4], b[5]))
            if hit and dist < ray_len - 0.1:
                return False
        return True

    def _monster_raycast_down(self, x: float, z: float, start_y: float = 10000.0) -> Optional[float]:
        """Return Y of the highest solid brush surface below (x, z), or None."""
        if self._grid:
            return self._grid.raycast_down(x, z, start_y, passes=PASS_MONSTERS)

        # Fallback
        best_y = None
        for brush in self.lt.editor_state.brushes:
            if (not is_solid_world_brush(brush)
                    or brush.get('_passes', 0) & PASS_MONSTERS):
                continue
            bx_min, _by_min, bz_min, bx_max, by_max, bz_max = world_bounds(brush)

            if bx_min <= x <= bx_max and bz_min <= z <= bz_max:
                if by_max <= start_y:
                    if best_y is None or by_max > best_y:
                        best_y = by_max
        return best_y

    def _mouth_clear(self, sight, mx, my, mz, margin):
        """For a monster box in an open entrance's mouth: whether it meets
        nothing but the wall the portal opens (whatever lies behind the
        aperture's plane, as the player's hole cuts it); a solid reaching
        out in front of the plane still blocks. None when the box is in no
        mouth."""
        mx, my, mz = float(mx), float(my), float(mz)
        pairs = sight.mouths((mx, my + PORTAL_MOUTH_RISE, mz), margin + PORTAL_MOUTH_RISE)
        if not pairs:
            self._mouth_refused = getattr(pairs, 'refused', False)
            return None
        lo = (mx - margin, my, mz - margin)
        hi = (mx + margin, my + 128.0, mz + margin)
        for b, _moving in self.gravity._boxes(lo, hi):
            if (hi[0] > b[0] and lo[0] < b[3] and hi[1] > b[1] and lo[1] < b[4]
                    and hi[2] > b[2] and lo[2] < b[5]
                    and all(sight.front(k, b) > HOLE_FRONT for k in pairs)):
                self._mouth_refused = True      # in the mouth, not let through
                return False
        self._mouth_refused = False
        return True

    def _monster_overlaps_wall(self, mx: float, my: float, mz: float, margin: float) -> bool:
        """Check if a monster-sized box at (mx, my, mz) overlaps any solid wall brush."""
        sight = self._portal_sight
        if sight is not None and sight.count:
            clear = self._mouth_clear(sight, mx, my, mz, margin)
            if clear is not None:
                return not clear    # an open portal's mouth: a way through
        if self._grid:
            return self._grid.overlaps_wall(mx, my, mz, margin, passes=PASS_MONSTERS)

        # Fallback
        for brush in self.lt.editor_state.brushes:
            if (not is_solid_world_brush(brush)
                    or brush.get('_passes', 0) & PASS_MONSTERS):
                continue
            bx_min, by_min, bz_min, bx_max, by_max, bz_max = world_bounds(brush)

            m_xmin = mx - margin
            m_xmax = mx + margin
            m_ymin = my
            m_ymax = my + 128.0
            m_zmin = mz - margin
            m_zmax = mz + margin

            if (m_xmax > bx_min and m_xmin < bx_max and
                m_ymax > by_min and m_ymin < by_max and
                m_zmax > bz_min and m_zmin < bz_max):
                return True
        return False


#: Above a monster's feet, the point its way into a portal's mouth is
#: judged at (engine.portal_sight): half its 128-unit wall-test box.
PORTAL_MOUTH_RISE = 64.0


class MonsterAIThread(threading.Thread):
    """
    Dedicated thread for running MonsterAI updates.
    Runs at a lower tick rate (default 30 Hz) to reduce contention
    with the main logic thread.
    """
    #: Seconds past a tick's due time to wake (an early wake runs nothing).
    WAKE_MARGIN = 0.0002
    #: Shortest sleep between iterations, so a late tick never spins.
    MIN_SLEEP = 0.0005

    def __init__(self, logic_thread, monster_ai, lock, tick_rate: int = 30):
        super().__init__(daemon=True, name="MonsterAIThread")
        self.lt = logic_thread
        self.monster_ai = monster_ai
        self.lock = lock
        self.tick_rate = tick_rate
        self.tick_duration = 1.0 / tick_rate
        self.running = False
        self._stop_event = threading.Event()
        self._failures = 0
        self._last_error = None

    #: Consecutive failed updates (one second at 30 Hz) after which Play is
    #: ended through the logic thread's fault path.
    MAX_CONSECUTIVE_FAILURES = 30

    def _update_failed(self):
        """Report a failed update (call inside ``except``).

        One bad update is logged and the AI carries on. The traceback is
        logged once per distinct error, not 30 times a second; an update that
        fails every tick (one bad monster aborts the pass, freezing every
        monster after it) ends Play the way a failed logic tick does.
        """
        import traceback
        trace = traceback.format_exc()
        key = trace.strip().splitlines()[-1] if trace.strip() else ""
        self._failures += 1
        if key != self._last_error:
            self._last_error = key
            debug_log("MonsterAI", "Unhandled exception in update:\n" + trace)
        if self._failures != self.MAX_CONSECUTIVE_FAILURES:
            return
        debug_log("MonsterAI", f"Monster AI failed {self._failures} updates in a "
                  "row; ending the play session.")
        lt = self.lt
        callback = getattr(lt, '_gui_fault_teardown', None)
        if callback is not None and not getattr(lt, '_gui_fault_teardown_requested', True):
            lt._gui_fault_teardown_requested = True
            try:
                callback(trace)
            except Exception:
                debug_log("MonsterAI", "Could not queue the play teardown:\n"
                          + traceback.format_exc())

    def start(self):
        # Set before the thread exists, not in run(): a stop() arriving before
        # run() got going would otherwise be overwritten, leaving a thread
        # nobody holds running for good.
        self.running = True
        super().start()

    def run(self):
        last_time = time.perf_counter()
        accumulator = 0.0

        while self.running:
            current_time = time.perf_counter()
            frame_time = current_time - last_time
            last_time = current_time

            if frame_time > 0.25:
                frame_time = 0.25

            accumulator += frame_time

            # The world is paused through LogicSession's pause ownership:
            # still, and the paused time is dropped rather than caught up on
            # resume, which would fast-forward every monster at once.
            if self.lt.session_runtime.world_paused:
                accumulator = 0.0

            while accumulator >= self.tick_duration and self.running:
                started = time.perf_counter()
                with self.lock:
                    #: How much of ``update_ms`` was spent waiting for the
                    #: logic thread to release the lock (Debug Tables).
                    self.lock_wait_ms = (time.perf_counter() - started) * 1000.0
                    try:
                        self.monster_ai.update(self.tick_duration)
                    except Exception:
                        self._update_failed()
                    else:
                        self._failures = 0
                #: Milliseconds the last AI update took, lock wait included
                #: (Debug Tables).
                self.update_ms = (time.perf_counter() - started) * 1000.0
                accumulator -= self.tick_duration

            # Sleep until the next tick is due -- what the accumulator still
            # lacks, less what this iteration took -- and wake just past it,
            # as LogicThread._run_loop does. 0.9 x (tick - elapsed) from the
            # iteration's start woke every ~0.9 ticks: updates landed in
            # alternating short and long gaps (sometimes two back to back),
            # and with no interpolation monsters visibly juddered.
            sleep_time = (self.tick_duration - accumulator
                          - (time.perf_counter() - current_time) + self.WAKE_MARGIN)
            self._stop_event.wait(max(sleep_time, self.MIN_SLEEP))

    def stop(self):
        self.running = False
        self._stop_event.set()
