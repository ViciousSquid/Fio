"""Monsters in gravity volumes (engine.gravity_volumes), over the AI's dense
monster table (engine.monster_table).

Outside every volume a monster is what it always was: the AI's dense pass
(or its per-monster path) moves it, its ground is the grid's, its up is +y.
This module is for the few monsters a volume holds, and it keeps what it
knows about every monster in the table's ``g_*`` columns, by row:

* ``g_volume`` -- the volume the row is in (an index into this module's
  volume arrays, -1 for none), and ``g_grace``, how long a volume it left
  keeps pulling (``GravityVolumes.tracked_gravity``'s rule, per row);
* ``g_cell`` / ``g_cellvol`` -- the grid cell the row was last placed in
  and whether that cell holds any volume (the spatial grid files the
  volumes in its cells: ``SpatialGrid.gravity_volume_cells``);
* ``g_active``, ``g_axis``, ``g_scale`` -- whether the row is under a
  volume's gravity this tick, its up (an index into :data:`SPRITE_UPS`) and
  the share of world gravity pulling it; ``g_vel`` its velocity;
* ``g_floor`` / ``g_probe`` / ``g_probe_ver`` / ``g_floor_moving`` -- the
  floor a walker last found under it, where and for which gravity, and
  whether that floor can move.

Nothing is looked up again that has not changed (:meth:`MonsterGravity.
select`): a row inside its volume's box is a vectorised compare; a row in a
cell with no volume costs one vectorised cell compare; only a row that left
its box, a row in a volume's cell, a row that moved into such a cell, or
every row when the volumes themselves change (their list, or which are
enabled), is tested against the volumes' boxes -- all of them at once, as
arrays. The volumes' directions and strengths are read once per
``GravityVolumes.version``. A walker standing still on a floor that cannot
move, under unchanged gravity, does not probe for it again.

Gravity rows sit the dense pass out (they stay in its table, so other
monsters still see them as targets) and run the AI's per-monster tick with
:attr:`MonsterGravity.current` naming the row, so the questions whose
answer depends on which way is down are answered here: a walker falls
along its down at its volume's strength onto whatever is floor for it (the
ceiling under ``up``, a wall under ``east``), walks in its floor plane,
drifts in zero-g, and holds off a target it cannot reach; a flyer never
falls and hovers above its target along its up. Floors and walls are the
grid's own resolved boxes (its ``_BoxRows``), never re-read from brushes.

A sprite's up reaches the renderer as ``_sprite_up`` on the monster,
written only when it changes (see ``entity_table`` and the sprite shader).

Cost: with no volume and no row still under one, :meth:`MonsterGravity.
wanted` is one attribute test and the AI takes the exact path it always did.
"""

from __future__ import annotations

import math

import glm
import numpy as np

from .brush_placement import world_bounds
from .change_journal import touch
from .actor_filters import PASS_MONSTERS
from .constants import brush_aabb_bounds, is_solid_world_brush
from .gravity_volumes import AFFECTS_MONSTERS, GRACE_TIME, ZERO_G
from .portal_holes import HOLE_FRONT
from .monster_constants import (MONSTER_TERMINAL_VEL, MONSTER_WALL_MARGIN,
                                monster_eye_rise)
from .spatial import cells_of_points

#: The six ups a monster can stand along (``g_axis`` and ``_sprite_up``
#: index it; 0 is the world's). The renderer's fixed-yaw column carries
#: ``SPRITE_UP_CODE - index``.
SPRITE_UPS = ((0.0, 1.0, 0.0), (0.0, -1.0, 0.0), (0.0, 0.0, 1.0),
              (0.0, 0.0, -1.0), (1.0, 0.0, 0.0), (-1.0, 0.0, 0.0))
SPRITE_UP_CODE = -20001.0
#: For each up: the world axis it lies along and its sign.
_AXIS = ((1, 1.0), (1, -1.0), (2, 1.0), (2, -1.0), (0, 1.0), (0, -1.0))
_UPS = np.array(SPRITE_UPS)

#: A walker steps over this much without calling it a wall.
STEP = 18.0
#: Share of its speed a drifting (zero-g) monster loses a second.
DRIFT_DRAG = 0.4
#: How far above its target, along its up, a flyer in a volume hovers.
FLYER_HOVER = 96.0
#: A target this much above a walker's floor, beyond its own height, is out
#: of its reach.
REACH_ABOVE = 32.0
#: Surfaces this far above a walker's centre still count as under it (the
#: world path's raycast starts 10 above the centre).
PROBE_ABOVE = 10.0

_NO_CELL = np.iinfo(np.int64).min


def _cell_keys(cx, cz):
    cx = np.asarray(cx, dtype=np.int64)
    cz = np.asarray(cz, dtype=np.int64)
    return (cx << np.int64(32)) ^ (cz & np.int64(0xFFFFFFFF))


def _up_index(down):
    """The :data:`SPRITE_UPS` index of the up opposite *down*."""
    up = (-float(down[0]) + 0.0, -float(down[1]) + 0.0, -float(down[2]) + 0.0)
    try:
        return SPRITE_UPS.index(up)
    except ValueError:
        return 0


def sprite_up_code(props):
    """The fixed-yaw column's value for a monster stood along
    ``_sprite_up``, or None for an upright (+y) one (entity_table)."""
    index = props.get('_sprite_up')
    if index.__class__ is not int or not 0 < index < len(SPRITE_UPS):
        return None
    return SPRITE_UP_CODE - float(index)


class MonsterGravity:
    """The AI's gravity rows (see the module docstring)."""

    def __init__(self, ai):
        self.ai = ai
        #: The row the AI's per-monster tick is running, or None.
        self.current = None
        #: Any row under a volume's gravity as of the last tick.
        self._any_active = False
        self.forget()

    # -- the volumes, as arrays ------------------------------------------------

    def forget(self):
        """Nothing known: the next tick looks at everything afresh."""
        self.current = None
        self._any_active = False
        self._version = None
        self._list = None            # the runtime's volume list they were read from
        self._enabled = None
        self._fresh = True           # every row is to be placed again
        self._lo = self._hi = np.zeros((0, 3))
        self._size = self._down = np.zeros(0)
        self._axis = np.zeros(0, dtype=np.int8)
        self._scale = np.zeros(0)
        self._on = np.zeros(0, dtype=bool)
        self._nested = np.zeros(0, dtype=bool)
        self._cells = np.zeros(0, dtype=np.int64)
        self._cell_size = 512.0

    def drop_sprites(self):
        """Stand every monster the rows turned upright again (``_sprite_up``
        off, journalled for the renderer): the rows are about to be
        forgotten, so nothing would ever release them."""
        t = self.ai.table
        flipped = np.flatnonzero(t.g_sprite[:len(t.monsters)])
        for row in flipped.tolist():
            monster = t.monsters[row]
            t.g_sprite[row] = 0
            if monster.properties.pop('_sprite_up', None) is not None:
                touch(monster)

    def reset(self):
        """A saved game was put back: every row placed and set moving again.
        A sprite stood along another up is stood upright (the restore keeps
        runtime keys a record lacks); a row still in a volume publishes its
        up again on its next tick."""
        self.drop_sprites()
        t = self.ai.table
        n = len(t.g_active)
        for name, fill in (('g_volume', -1), ('g_grace', 0.0), ('g_active', False),
                           ('g_vel', 0.0), ('g_floor', np.nan), ('g_probe_ver', -1)):
            getattr(t, name)[:n] = fill
        self._any_active = False
        self._fresh = True
        self._version = None

    def _runtime(self):
        return getattr(self.ai.lt, 'gravity_runtime', None)

    def rows_active(self):
        """Whether any monster is under a volume's gravity now."""
        return bool(self._any_active)

    def wanted(self):
        """Whether this tick needs a look at all: a volume exists, or a row
        is still to be let go of."""
        runtime = self._runtime()
        return ((runtime is not None and runtime.active
                 and bool(runtime.affects & AFFECTS_MONSTERS)) or self._any_active)

    def _read_volumes(self, runtime):
        """The volumes' arrays: boxes when their list changes, which are on
        when that changes, directions and strengths every new version."""
        vols = runtime.volumes
        if vols is not self._list:
            self._list = vols
            n = len(vols)
            self._lo = np.array([v.lo for v in vols], dtype=np.float64).reshape(n, 3)
            self._hi = np.array([v.hi for v in vols], dtype=np.float64).reshape(n, 3)
            self._size = np.array([v.size for v in vols], dtype=np.float64)
            grid = runtime._grid
            self._cell_size = float(getattr(grid, 'cell_size', 512.0))
            keys = list((grid.gravity_volume_cells() or {}).keys()) if grid is not None else []
            self._cells = np.unique(_cell_keys([k[0] for k in keys], [k[1] for k in keys]))
            self._enabled = None
            self._fresh = True
            # Every row's g_volume indexed the old list.
            t = self.ai.table
            t.g_volume[:len(t.g_volume)] = -1
        # On: enabled, and pulling monsters (a physics- or player-only
        # volume is not there for them).
        enabled = tuple(bool(v.enabled and v.affects & AFFECTS_MONSTERS) for v in vols)
        if enabled != self._enabled:
            self._enabled = enabled
            self._on = np.array(enabled, dtype=bool)
            # A volume another overlaps and would win over (smaller, or as
            # small and earlier: _smallest's order): rows in it are tested
            # against all every tick (they may walk into the winner).
            lo, hi, size, on = self._lo, self._hi, self._size, self._on
            meets = np.all((lo[:, None, :] <= hi[None, :, :])
                           & (hi[:, None, :] >= lo[None, :, :]), axis=2)
            index = np.arange(len(size))
            wins = ((size[None, :] < size[:, None])
                    | ((size[None, :] == size[:, None]) & (index[None, :] < index[:, None])))
            self._nested = np.any(meets & wins & on[None, :], axis=1)
            self._fresh = True
        self._axis = np.array([_up_index(v.down) for v in vols], dtype=np.int8)
        self._scale = np.array([v.scale for v in vols], dtype=np.float64)
        self._version = runtime.version

    def _smallest(self, points):
        """The smallest enabled volume holding each point (index), or -1."""
        if not len(self._size) or not len(points):
            return np.full(len(points), -1, dtype=np.int32)
        p = points[:, None, :]
        inside = (np.all((p >= self._lo[None]) & (p <= self._hi[None]), axis=2)
                  & self._on[None, :])
        size = np.where(inside, self._size[None, :], np.inf)
        best = np.argmin(size, axis=1).astype(np.int32)
        best[~inside.any(axis=1)] = -1
        return best

    # -- which rows ------------------------------------------------------------

    def select(self, delta):
        """This tick's gravity rows of the AI's (already gathered) table, as
        row indices, or None. See the module docstring for what is looked
        at again."""
        t = self.ai.table
        n = t.count
        runtime = self._runtime()
        if (runtime is None or not runtime.active or runtime._grid is None
                or not runtime.affects & AFFECTS_MONSTERS):
            if self._any_active:
                self._release(np.flatnonzero(t.g_active[:n]))
                t.g_active[:n] = False
                self._any_active = False
            self.forget()
            return None
        if runtime.version != self._version or runtime.volumes is not self._list:
            self._read_volumes(runtime)
        if not n:
            return None
        pos = t.pos[:n]
        live = ~(t.hidden[:n] | t.disabled[:n])
        vol = t.g_volume[:n]
        cell = t.g_cell[:n]
        cx, cz = cells_of_points(pos[:, 0], pos[:, 2], self._cell_size)
        cx = np.asarray(cx, dtype=np.int64)
        cz = np.asarray(cz, dtype=np.int64)
        if self._fresh:
            moved = np.ones(n, dtype=bool)
        else:
            moved = (cx != cell[:, 0]) | (cz != cell[:, 1])
        if moved.any():
            cell[moved, 0] = cx[moved]
            cell[moved, 1] = cz[moved]
            t.g_cellvol[:n][moved] = np.isin(_cell_keys(cx[moved], cz[moved]), self._cells)
        cellvol = t.g_cellvol[:n]
        inside = vol >= 0
        held = np.zeros(n, dtype=bool)
        if inside.any():
            rows = np.flatnonzero(inside)
            v = vol[rows]
            p = pos[rows]
            within = np.all((p >= self._lo[v]) & (p <= self._hi[v]), axis=1) & self._on[v]
            held[rows] = within & ~self._nested[v]
        # Left its box (or in a volume that holds a smaller one), or in a
        # cell a volume is filed in (it may have walked into one).
        retest = live & ~held & (inside | cellvol)
        rows = np.flatnonzero(retest)
        if len(rows):
            found = self._smallest(pos[rows])
            entered = found >= 0
            if entered.any():
                vol[rows[entered]] = found[entered]
                t.g_grace[rows[entered]] = GRACE_TIME
            left = rows[~entered]
            had = left[vol[left] >= 0] if len(left) else left
            if len(had):
                # Grace: a volume left behind keeps pulling a moment, if on.
                grace = t.g_grace[had] - delta
                t.g_grace[had] = grace
                gone = (grace <= 0.0) | ~self._on[vol[had]]
                vol[had[gone]] = -1
        if held.any():
            t.g_grace[:n][held] = GRACE_TIME
        self._fresh = False
        vol[~live] = -1
        # Under a volume's gravity, unless it pulls just as the world does.
        inside = vol >= 0
        active = np.zeros(n, dtype=bool)
        if inside.any():
            rows = np.flatnonzero(inside)
            axis = self._axis[vol[rows]]
            scale = self._scale[vol[rows]]
            t.g_axis[rows] = axis
            t.g_scale[rows] = scale
            active[rows] = (axis != 0) | (scale != 1.0)
        was = t.g_active[:n]
        started = np.flatnonzero(active & ~was)
        stopped = np.flatnonzero(was & ~active)
        if len(stopped):
            self._release(stopped)
        if len(started):
            self._take(started)
        t.g_active[:n] = active
        self._any_active = bool(active.any())
        if not self._any_active:
            return None
        return np.flatnonzero(active)

    def _take(self, rows):
        """*rows* come under a volume's gravity: their fall so far goes on
        (the one look at their state record, as they arrive)."""
        t = self.ai.table
        states = self.ai.monster_states
        for row in rows.tolist():
            saved = states.get(id(t.monsters[row])) or {}
            vel = saved.get('gravity_vel')
            if isinstance(vel, (list, tuple)) and len(vel) == 3:
                t.g_vel[row] = [float(v) for v in vel]
            else:
                t.g_vel[row] = (0.0, float(saved.get('vel_y', 0.0) or 0.0), 0.0)
            t.g_floor[row] = np.nan
            t.g_probe_ver[row] = -1

    def _release(self, rows):
        """*rows* back to the world's gravity: their fall goes on in the AI's
        own path, their sprite upright again."""
        t = self.ai.table
        states = self.ai.monster_states
        for row in rows.tolist():
            if row >= len(t.monsters):
                continue
            monster = t.monsters[row]
            saved = states.get(id(monster))
            if saved is not None:
                saved.pop('gravity_vel', None)
                vy = float(t.g_vel[row, 1])
                saved['vel_y'] = max(MONSTER_TERMINAL_VEL, min(-MONSTER_TERMINAL_VEL, vy))
            t.g_vel[row] = 0.0
            if t.g_sprite[row]:
                t.g_sprite[row] = 0
                monster.properties.pop('_sprite_up', None)
                touch(monster)

    def saved_velocity(self, monster):
        """A row's gravity velocity for a savegame, or None."""
        t = self.ai.table
        row = t.row_of.get(id(monster))
        if row is None or row >= t.count or not t.g_active[row]:
            return None
        return [float(v) for v in t.g_vel[row]]

    # -- a row, as the AI's tick asks ------------------------------------------

    def up(self, row):
        return SPRITE_UPS[int(self.ai.table.g_axis[row])]

    def up_of(self, monster):
        t = self.ai.table
        row = t.row_of.get(id(monster))
        if row is None or row >= t.count or not t.g_active[row]:
            return SPRITE_UPS[0]
        return self.up(row)

    def flying(self, row):
        return bool(self.ai.table.flying[row])

    def zero_g(self, row):
        return float(self.ai.table.g_scale[row]) < ZERO_G

    def may_walk(self, row):
        return self.flying(row) or not self.zero_g(row)

    def planar(self, row, v):
        """*v* with its part along the row's up taken out (a glm vector)."""
        ux, uy, uz = self.up(row)
        along = v.x * ux + v.y * uy + v.z * uz
        return glm.vec3(v.x - ux * along, v.y - uy * along, v.z - uz * along)

    def flatten(self, row, direction):
        """A unit direction in the row's floor plane, or None."""
        flat = self.planar(row, direction)
        length = glm.length(flat)
        if length < 1e-6:
            return None
        return flat / length

    # -- one row's tick --------------------------------------------------------

    def update_row(self, row, delta, player_pos):
        """*row*'s tick: its gravity, then the AI's own tick for it with
        :attr:`current` naming it."""
        ai = self.ai
        t = ai.table
        monster = t.monsters[row]
        axis = int(t.g_axis[row])
        if t.g_sprite[row] != axis:
            # The renderer is told which way is up only when it changes.
            t.g_sprite[row] = axis
            if axis:
                monster.properties['_sprite_up'] = axis
            else:
                monster.properties.pop('_sprite_up', None)
            touch(monster)
        if t.dead[row]:
            monster.properties.pop('is_shooting', None)
            self.fall(row, delta, corpse=True)
            return
        self.fall(row, delta)
        self.current = row
        try:
            ai._update_monster(monster, delta, player_pos)
        finally:
            self.current = None

    # -- the world, as the grid already holds it -------------------------------

    def _boxes(self, lo, hi):
        """Every solid box that may meet the world box *lo*..*hi* (tuples),
        as ``(box, moving)``: the grid's resolved static boxes for the cells
        it covers, its movers and doors where they are now."""
        grid = self.ai._grid
        if grid is None:
            for brush in self.ai.lt.editor_state.brushes:
                if (not brush.get('_physics_body') and not brush.get('disabled')
                        and is_solid_world_brush(brush)
                        and not brush.get('_passes', 0) & PASS_MONSTERS):
                    yield brush_aabb_bounds(brush), bool(brush.get('is_mover') or brush.get('is_door'))
            return
        from .spatial_grid import _off_range_filed
        size = grid.cell_size
        rows = grid._boxes()
        statics, moving = rows.statics, rows.moving
        # What a monster goes through (a clip brush that does not block it)
        # is never a box to it: seen already.
        seen = set(grid._pass_ids.get(PASS_MONSTERS, ()))
        for cx in range(int(math.floor(lo[0] / size)), int(math.floor(hi[0] / size)) + 1):
            for cz in range(int(math.floor(lo[2] / size)), int(math.floor(hi[2] / size)) + 1):
                cell = (cx, cz)
                for entry in statics.get(cell, ()):
                    if entry[0] not in seen:
                        seen.add(entry[0])
                        yield entry[1:], False
                for brush in moving.get(cell, ()):
                    if id(brush) not in seen:
                        seen.add(id(brush))
                        yield world_bounds(brush), True
        for brush in _off_range_filed():
            if id(brush) not in seen:
                yield world_bounds(brush), True

    def _box(self, row, pos, bottom, top):
        """The world box of the row's body from *bottom* to *top* along its
        up (heights relative to its centre), a margin wide across it."""
        k, s = _AXIS[int(self.ai.table.g_axis[row])]
        m = MONSTER_WALL_MARGIN
        lo = [pos[0] - m, pos[1] - m, pos[2] - m]
        hi = [pos[0] + m, pos[1] + m, pos[2] + m]
        a, b = pos[k] + s * bottom, pos[k] + s * top
        lo[k], hi[k] = min(a, b), max(a, b)
        return lo, hi

    def _blocked(self, row, x, y, z):
        """Whether the row's body, stood up along its up with its centre at
        the world point, meets anything solid (a walker's feet clear a step)."""
        t = self.ai.table
        half = float(t.sprite_height[row]) * 0.5
        bottom = -half + (0.0 if t.flying[row] else STEP)
        lo, hi = self._box(row, (x, y, z), bottom, half - 0.5)
        # An open portal's mouth is a way through the wall it stands in, as
        # MonsterAI._mouth_clear has it for the upright box: in a mouth, only
        # a solid reaching out in front of the aperture's plane blocks. Which
        # mouths are open is asked at the point MonsterAI._portal_transit
        # carries through an aperture: a body that would not be taken
        # through finds the wall solid, not a way past the portal.
        sight = self.ai._portal_sight
        pairs = None
        if sight is not None and sight.count:
            point = self.ai._portal_point(x, y, z)
            depth = max((hi[i] - lo[i]) * 0.5 for i in range(3))
            k, s = _AXIS[int(t.g_axis[row])]
            if k != 1 or s < 0:
                # Not stood up along world up: the portal point (raised along
                # world up) is off the body's middle, so a body lying along a
                # floor portal can be in its mouth while the point is further
                # than half the body from the plane. Reach the whole body
                # from the point. An upright body keeps its half-size depth.
                depth = max(depth, max(max(hi[i] - point[i], point[i] - lo[i])
                                       for i in range(3)))
            pairs = sight.mouths(point, depth)
            # Refused for its size (MonsterAI._stuck_step holds it there).
            self.ai._mouth_refused = getattr(pairs, 'refused', False)
        for b, _moving in self._boxes(lo, hi):
            if (hi[0] > b[0] and lo[0] < b[3] and hi[1] > b[1] and lo[1] < b[4]
                    and hi[2] > b[2] and lo[2] < b[5]
                    and (not pairs
                         or all(sight.front(k, b) > HOLE_FRONT for k in pairs))):
                if pairs:
                    self.ai._mouth_refused = True   # in the mouth, not let through
                return True
        return False

    def blocked(self, row, pos):
        """:meth:`_blocked` at the world point *pos* (a glm vector)."""
        return self._blocked(row, float(pos.x), float(pos.y), float(pos.z))

    def _ground(self, row, pos, reach, above=PROBE_ABOVE):
        """``(height, moving)`` of the highest floor under the row's centre
        within *reach* below its feet (and no more than *above* over its
        centre), heights along its up; height None if none."""
        t = self.ai.table
        k, s = _AXIS[int(t.g_axis[row])]
        half = float(t.sprite_height[row]) * 0.5
        here = s * pos[k]
        top, low = here + above, here - half - reach
        lo = [pos[0] - 0.5, pos[1] - 0.5, pos[2] - 0.5]
        hi = [pos[0] + 0.5, pos[1] + 0.5, pos[2] + 0.5]
        lo[k], hi[k] = min(s * top, s * low), max(s * top, s * low)
        i, j = (a for a in range(3) if a != k)
        best, moving = None, False
        for b, live in self._boxes(lo, hi):
            if not (b[i] <= pos[i] <= b[3 + i] and b[j] <= pos[j] <= b[3 + j]):
                continue
            height = b[3 + k] if s > 0.0 else -b[k]
            if low <= height <= top and (best is None or height > best):
                best, moving = height, live
        return best, moving

    def _drift(self, row, pos, vel, delta):
        """Move by *vel* (world), axis by axis, stopping at what it meets."""
        x, y, z = pos
        for axis in range(3):
            step = vel[axis] * delta
            if abs(step) < 1e-9:
                continue
            moved = [x, y, z]
            moved[axis] += step
            if self._blocked(row, *moved):
                vel[axis] = 0.0
            else:
                x, y, z = moved
        return x, y, z

    def fall(self, row, delta, corpse=False):
        """The row's gravity for one tick (a living flyer only floats)."""
        ai = self.ai
        t = ai.table
        monster = t.monsters[row]
        vel = t.g_vel[row]
        if t.flying[row] and not corpse:
            vel[:] = 0.0
            return
        pos = tuple(float(v) for v in monster.pos)
        if self.zero_g(row):
            vel *= max(0.0, 1.0 - DRIFT_DRAG * delta)
            moved = self._drift(row, pos, vel, delta)
            t.g_floor[row] = np.nan
            if moved != pos:
                monster.pos = list(moved)
            return
        axis = int(t.g_axis[row])
        k, s = _AXIS[axis]
        up = SPRITE_UPS[axis]
        half = float(t.sprite_height[row]) * 0.5
        vy = float(vel[k]) * s                      # along up
        version = self._version
        standing = (vy == 0.0 and not math.isnan(t.g_floor[row])
                    and t.g_probe_ver[row] == version and not t.g_floor_moving[row]
                    and tuple(t.g_probe[row]) == pos)
        if standing:
            # Still, on a floor that cannot move, under the same gravity.
            return
        pull = ai._gravity() * float(t.g_scale[row])
        reach = max(0.0, -vy) * delta + abs(pull) * delta * delta + 2.0
        ground, floor_moves = self._ground(row, pos, reach)
        here = s * pos[k]
        foot = here - half
        across = [float(vel[a]) if a != k else 0.0 for a in range(3)]
        if ground is not None and foot <= ground + 1.0:
            # Standing: on the floor exactly, and still.
            vy = 0.0
            across = [0.0, 0.0, 0.0]
            if abs(here - (ground + half)) > 1.0:
                here = ground + half
        else:
            vy = max(vy + pull * delta, MONSTER_TERMINAL_VEL)
            new_foot = foot + vy * delta
            if ground is not None and new_foot <= ground:
                new_foot, vy = ground, 0.0
            here = new_foot + half
        new = list(pos)
        new[k] = s * here
        probed = True                   # *ground* was found under *new*
        if any(abs(v) > 1e-6 for v in across):
            # What drift it had carries on across its floor.
            new = list(self._drift(row, new, across, delta))
            probed = all(new[a] == pos[a] for a in range(3) if a != k)
        vel[:] = across
        vel[k] = s * vy
        new = tuple(new)
        if vy == 0.0 and ground is not None and probed:
            t.g_floor[row] = ground
            t.g_probe[row] = new
            t.g_probe_ver[row] = version
            t.g_floor_moving[row] = floor_moves
        else:
            t.g_floor[row] = np.nan
        if new != pos:
            monster.pos = [new[0], new[1], new[2]]

    def floor_clamp(self, row, pos):
        """*pos* (x, y, z) for the row's living flyer, moved up along its up
        so its sprite's lowest point is not below the floor under it (the
        highest floor between its top and its feet, along its down)."""
        t = self.ai.table
        k, s = _AXIS[int(t.g_axis[row])]
        half = float(t.sprite_height[row]) * 0.5
        p = [float(pos[0]), float(pos[1]), float(pos[2])]
        ground, _moving = self._ground(row, p, 0.0, above=half)
        here = s * p[k]
        if ground is not None and here - half < ground:
            p[k] = s * (ground + half)
        return p

    # -- what the AI's tick asks -----------------------------------------------

    def try_step(self, row, pos, step):
        """Where a step of *step* from *pos* puts the row's monster, sliding
        along what blocks it in its floor plane; None if it cannot move."""
        if not self.may_walk(row):
            return None
        new = pos + step
        if not self._blocked(row, new.x, new.y, new.z):
            return new
        self.ai._way_refused = self.ai._mouth_refused   # the step's own mouth test
        k = _AXIS[int(self.ai.table.g_axis[row])][0]
        flying = self.flying(row)
        for axis in range(3):
            if (axis == k and not flying) or abs(step[axis]) < 1e-9:
                continue                    # never along gravity
            slide = glm.vec3(pos)
            slide[axis] += step[axis]
            if not self._blocked(row, slide.x, slide.y, slide.z):
                return slide
        return None

    def eyes(self, row, thing, target_pos, aggro_monster, player_pos):
        """``(monster eye, target eye)``, each along its own up."""
        ux, uy, uz = self.up(row)
        pos = glm.vec3(thing.pos)
        rise = monster_eye_rise(thing.properties)
        eye = glm.vec3(pos.x + ux * rise, pos.y + uy * rise, pos.z + uz * rise)
        if aggro_monster is not None:
            ax, ay, az = self.up_of(aggro_monster)
            r = monster_eye_rise(aggro_monster.properties)
            target = glm.vec3(target_pos.x + ax * r, target_pos.y + ay * r,
                              target_pos.z + az * r)
        else:
            player = self.ai.lt.player_runtime.player
            frame = getattr(player, 'gravity_frame', None)
            px, py, pz = SPRITE_UPS[0] if frame is None else frame.up
            h = float(player.camera_height)
            target = glm.vec3(player_pos.x + px * h, player_pos.y + py * h,
                              player_pos.z + pz * h)
        return eye, target

    def aim(self, row, thing_pos, target_pos):
        """Where the row's monster moves to close on *target_pos*: for a
        flyer, a hover above it along its up."""
        if not self.flying(row):
            return target_pos
        ux, uy, uz = self.up(row)
        return glm.vec3(target_pos.x + ux * FLYER_HOVER, target_pos.y + uy * FLYER_HOVER,
                        target_pos.z + uz * FLYER_HOVER)

    def unreachable(self, row, thing_pos, target_pos, aggro_monster, named=None):
        """Whether a walker cannot get to *target_pos*: the target stands
        under other gravity, or well above the walker's floor. *named* is
        the entity a ``settarget`` named, when that is the target: a monster
        stands along its own up, anything else under no gravity of its own
        (only the height test applies)."""
        if self.flying(row):
            return False
        up = self.up(row)
        if named is not None:
            other = self.up_of(named) if id(named) in self.ai.table.row_of else up
        elif aggro_monster is not None:
            other = self.up_of(aggro_monster)
        else:
            frame = getattr(self.ai.lt.player_runtime.player, 'gravity_frame', None)
            other = SPRITE_UPS[0] if frame is None else tuple(frame.up)
        if tuple(other) != up:
            return True
        ux, uy, uz = up
        d = target_pos - thing_pos
        above = d.x * ux + d.y * uy + d.z * uz
        return above > float(self.ai.table.sprite_height[row]) + REACH_ABOVE
