"""Gravity volumes: brushes inside which gravity has its own direction and
strength (``is_gravity_volume``).

A gravity volume is an ordinary box brush the level designer draws and
turns into a volume (right-click, Gravity Volume). It is not solid, not
drawn in play, and is never also a trigger, mover, door, physics brush,
water or fog. Inside it, gravity pulls along one of the six world axes --
``down``, ``up``, ``north`` (+z), ``south`` (-z), ``east`` (+x) or ``west``
(-x) -- at ``gravity_strength`` times the world's gravity: 0 is zero-g.
The player, monsters and physics bodies inside take it; outside every
volume, gravity is the world's, as before.

The I/O inputs change a volume while the game runs (:meth:`GravityVolumes.
handle_input`): Enable, Disable, Toggle, SetGravity (a direction),
FlipGravity, SetStrength (0 is zero-g) and SetBlendTime. A change does not
snap: a new direction fades the volume's strength to nothing and then
back, the other way round, over ``gravity_blend_time`` -- what is inside
floats a moment and then falls the new way -- and a new strength ramps
over it. Outputs: OnEnabled, OnDisabled, OnGravityChanged (with the new
direction), OnPlayerEnter and OnPlayerLeave.

Where volumes overlap, the smallest one holding a point wins, so a volume
can sit inside another. Leaving a volume keeps its gravity for
:data:`GRACE_TIME` unless another one takes over first (the idea Prey's
gravity zones use): a body turning to the new gravity at a boundary does
not flicker between the two.

Cost: a map with no gravity volume pays nothing -- :attr:`GravityVolumes.
active` is False and every consumer tests that one attribute and takes
the code path it always had. Where the volumes are is the spatial grid's
to say (it files them in its cells, as it files everything): a point is
looked up in its cell's bucket -- a dict get and a few float compares --
and many points at once (physics bodies) are grouped by cell and tested
with NumPy when there are enough of them for that to be faster
(:data:`VECTORISE_FROM`).
"""

from __future__ import annotations

import math

import numpy as np

from .constants import brush_aabb_bounds
from .spatial import cells_of_points


#: Volume flag on a brush.
FLAG = 'is_gravity_volume'

#: The six directions gravity can pull along, as unit world vectors.
DIRECTIONS = {
    'down': (0.0, -1.0, 0.0),
    'up': (0.0, 1.0, 0.0),
    'north': (0.0, 0.0, 1.0),
    'south': (0.0, 0.0, -1.0),
    'east': (1.0, 0.0, 0.0),
    'west': (-1.0, 0.0, 0.0),
}
DIRECTION_NAMES = tuple(DIRECTIONS)
_NAME_OF = {v: k for k, v in DIRECTIONS.items()}
#: Words an I/O parameter may use for a direction as well.
_ALIASES = {'floor': 'down', 'ceiling': 'up', 'n': 'north', 's': 'south',
            'e': 'east', 'w': 'west', 'u': 'up', 'd': 'down',
            '+z': 'north', '-z': 'south', '+x': 'east', '-x': 'west',
            '+y': 'up', '-y': 'down'}

#: World gravity's direction.
DEFAULT_DOWN = DIRECTIONS['down']

#: Authored defaults (the editor writes them when it makes a volume).
DEFAULTS = {
    'gravity_direction': 'down',
    'gravity_strength': 1.0,
    'gravity_enabled': True,
    'gravity_blend_time': 0.5,
    'gravity_reorient': True,
}

#: Strongest multiple of world gravity a volume may ask for.
MAX_STRENGTH = 8.0
#: Longest blend.
MAX_BLEND_TIME = 30.0

#: How long gravity outlasts leaving a volume unless another takes over.
GRACE_TIME = 0.2

#: Below this share of world gravity a volume counts as zero-g.
ZERO_G = 1e-3

#: From this many points on, :meth:`GravityVolumes.gravity_many` groups them
#: by grid cell and tests each cell's volumes with NumPy; below it, looking
#: each point up in its bucket is faster.
VECTORISE_FROM = 32


def is_gravity_volume(brush):
    return bool(brush.get(FLAG))


def parse_direction(text):
    """A direction name, alias or ``"x y z"`` vector (turned to the world
    axis it lies closest to) as a unit world vector; None if it says none."""
    if text is None:
        return None
    if isinstance(text, (list, tuple)) and len(text) == 3:
        parts = text
    else:
        word = str(text).strip().lower()
        if not word:
            return None
        word = _ALIASES.get(word, word)
        if word in DIRECTIONS:
            return DIRECTIONS[word]
        parts = word.replace(',', ' ').split()
        if len(parts) != 3:
            return None
    try:
        v = [float(p) for p in parts]
    except (TypeError, ValueError):
        return None
    if not all(math.isfinite(c) for c in v):
        return None
    i = max(range(3), key=lambda k: abs(v[k]))
    if abs(v[i]) < 1e-9:
        return None
    out = [0.0, 0.0, 0.0]
    out[i] = 1.0 if v[i] > 0.0 else -1.0
    return tuple(out)


def direction_name(down):
    return _NAME_OF.get(tuple(float(c) for c in down), 'down')


def _finite(value, default, lo=None, hi=None):
    try:
        v = float(value)
    except (TypeError, ValueError):
        return default
    if not math.isfinite(v):
        return default
    if lo is not None:
        v = max(lo, v)
    if hi is not None:
        v = min(hi, v)
    return v


def _flag(value, default=True):
    if isinstance(value, str):
        return value.strip().lower() not in ('false', '0', 'no', 'off', '')
    if value is None:
        return default
    return bool(value)


class Volume:
    """One gravity volume while the game runs."""

    __slots__ = ('brush', 'name', 'lo', 'hi', 'size', 'enabled', 'down',
                 'strength', 'scale', 'blend_time', 'reorient', '_target_down',
                 '_from', '_to', '_t', '_span', '_phase')

    def __init__(self, brush):
        self.brush = brush
        self.name = brush.get('name', '')
        b = brush_aabb_bounds(brush)
        self.lo = (float(b[0]), float(b[1]), float(b[2]))
        self.hi = (float(b[3]), float(b[4]), float(b[5]))
        self.size = ((self.hi[0] - self.lo[0]) * (self.hi[1] - self.lo[1])
                     * (self.hi[2] - self.lo[2]))
        self.enabled = _flag(brush.get('gravity_enabled', True))
        self.down = parse_direction(brush.get('gravity_direction', 'down')) or DEFAULT_DOWN
        self.strength = _finite(brush.get('gravity_strength', 1.0), 1.0, 0.0, MAX_STRENGTH)
        self.blend_time = _finite(brush.get('gravity_blend_time', 0.5), 0.5, 0.0, MAX_BLEND_TIME)
        self.reorient = _flag(brush.get('gravity_reorient', True))
        #: The share of world gravity pulling now (strength, blended).
        self.scale = self.strength
        self._target_down = self.down
        self._phase = None          # None, 'out', 'in' or 'ramp'
        self._from = self._to = self.strength
        self._t = self._span = 0.0

    def contains(self, x, y, z):
        lo, hi = self.lo, self.hi
        return (lo[0] <= x <= hi[0] and lo[1] <= y <= hi[1] and lo[2] <= z <= hi[2])

    @property
    def blending(self):
        return self._phase is not None

    # -- changes -------------------------------------------------------------

    def set_direction(self, down):
        """Turn gravity to *down*: out to nothing and back in over the blend."""
        if down == self._target_down and self._phase in (None, 'out', 'in'):
            if self._phase is None and down == self.down:
                return False
        self._target_down = down
        if self.blend_time <= 0.0:
            self.down = down
            self.scale = self.strength
            self._phase = None
            return True
        if down == self.down and self._phase == 'out':
            # Back the way it was before the fade got to nothing.
            self._phase, self._from, self._to = 'in', self.scale, self.strength
            self._t, self._span = 0.0, self.blend_time * 0.5
            return True
        self._phase, self._from, self._to = 'out', self.scale, 0.0
        self._t, self._span = 0.0, self.blend_time * 0.5
        return True

    def set_strength(self, strength):
        strength = _finite(strength, self.strength, 0.0, MAX_STRENGTH)
        if strength == self.strength and self._phase is None and self.scale == strength:
            return False
        self.strength = strength
        if self._phase in ('out',):
            return True               # the fade back in will reach it
        if self.blend_time <= 0.0:
            self.scale = strength
            self._phase = None
            return True
        self._phase, self._from, self._to = 'ramp', self.scale, strength
        self._t, self._span = 0.0, self.blend_time
        return True

    def advance(self, delta):
        """Move the blend on by *delta* seconds; True if gravity changed."""
        if self._phase is None:
            return False
        self._t += delta
        f = 1.0 if self._span <= 0.0 else min(1.0, self._t / self._span)
        self.scale = self._from + (self._to - self._from) * f
        if f < 1.0:
            return True
        if self._phase == 'out':
            self.down = self._target_down
            self._phase, self._from, self._to = 'in', 0.0, self.strength
            self._t, self._span = 0.0, self.blend_time * 0.5
            if self._span <= 0.0:
                self.scale, self._phase = self.strength, None
            return True
        self.scale = self._to
        self._phase = None
        return True

    def write_back(self):
        """Keep the live state on the brush: a save carries it."""
        b = self.brush
        b['gravity_enabled'] = bool(self.enabled)
        b['gravity_direction'] = direction_name(self._target_down)
        b['gravity_strength'] = float(self.strength)
        b['gravity_blend_time'] = float(self.blend_time)


class GravityState:
    """What gravity does at a point: *down* (a unit world axis), *scale*
    (multiple of world gravity's strength; 0 is zero-g) and the *volume*
    it comes from (None outside every volume)."""

    __slots__ = ('down', 'scale', 'volume')

    def __init__(self, down, scale, volume):
        self.down = down
        self.scale = scale
        self.volume = volume

    @property
    def zero_g(self):
        return self.scale < ZERO_G

    def __eq__(self, other):
        return (isinstance(other, GravityState) and self.down == other.down
                and self.scale == other.scale and self.volume is other.volume)

    def __repr__(self):
        return 'GravityState(%s, %.3f, %r)' % (
            direction_name(self.down), self.scale,
            None if self.volume is None else self.volume.name)


#: Gravity outside every volume.
WORLD = GravityState(DEFAULT_DOWN, 1.0, None)


class _Tracked:
    """Where one mover (the player, a monster) gets gravity from, with the
    grace a volume's gravity outlasts it by."""

    __slots__ = ('volume', 'grace')

    def __init__(self):
        self.volume = None
        self.grace = 0.0


class GravityVolumes:
    """Every gravity volume of the play session: their live state only.

    Where the volumes are is the spatial grid's to say: it files them as it
    files everything else (:meth:`engine.spatial_grid.SpatialGrid.populate`,
    in its cell convention, by authored -- not streaming -- visibility), and
    a lookup asks it for the point's bucket. This keeps what each volume is
    doing now (enabled, direction, strength, blend), by brush."""

    def __init__(self, logic=None):
        self.logic = logic
        self.volumes = []
        self._by_brush = {}
        self.active = False
        #: Bumped whenever any volume's gravity changes.
        self.version = 0
        self._grid = None
        self._epoch = None
        self._player = _Tracked()
        self._authored = []
        #: Volumes whose gravity changed this tick (bodies resting in them
        #: wake: engine.physics).
        self.changed = []
        self._touched = []

    # -- session ---------------------------------------------------------------

    def _session_grid(self):
        logic = self.logic
        session = getattr(logic, 'session_runtime', None) if logic is not None else None
        return getattr(session, 'spatial_grid', None)

    def sync(self, grid=None):
        """Re-read the volumes the grid filed, if it has populated since:
        a volume already known keeps its live state."""
        if grid is None:
            grid = self._session_grid()
        if grid is None:
            if self.active:
                self.clear()
            return
        epoch = grid.gravity_epoch
        if grid is self._grid and epoch == self._epoch:
            return
        self._grid, self._epoch = grid, epoch
        old = self._by_brush
        self.volumes = [old.get(id(b)) or Volume(b) for b in grid.gravity_volumes]
        self._by_brush = {id(v.brush): v for v in self.volumes}
        self.active = bool(self.volumes)
        self.version += 1

    def start_session(self, brushes):
        """Play starts: keep each volume's authored settings to put back."""
        self._authored = [(b, {k: b.get(k) for k in DEFAULTS if k in b})
                          for b in brushes if b.get(FLAG)]
        self.clear()

    def end_session(self):
        """Play stops: the volumes as the designer left them."""
        for brush, authored in self._authored:
            for key in DEFAULTS:
                if key in authored:
                    brush[key] = authored[key]
                else:
                    brush.pop(key, None)
        self._authored = []
        self.clear()

    def reload(self):
        """A saved game was put back: each volume as its brush now says
        (the live state is written onto the brush, so it is in the save),
        blends finished, and the player's tracking started again."""
        self.volumes = [Volume(v.brush) for v in self.volumes]
        self._by_brush = {id(v.brush): v for v in self.volumes}
        self.active = bool(self.volumes)
        self._player = _Tracked()
        self.changed = list(self.volumes)
        self.version += 1

    def clear(self):
        self.volumes = []
        self._by_brush = {}
        self.active = False
        self._grid = None
        self._epoch = None
        self._player = _Tracked()
        self.changed = []
        self._touched = []

    def volume_of(self, brush):
        return self._by_brush.get(id(brush))

    # -- the tick ------------------------------------------------------------

    def update(self, delta, grid=None):
        """Move blends on (once a logic tick, before anything takes gravity).
        With no volume this is one integer compare."""
        if grid is None:
            grid = self._session_grid()
        if grid is not None and (grid is not self._grid or grid.gravity_epoch != self._epoch):
            self.sync(grid)
        if not self.active:
            if self.changed:
                self.changed = []
            self._touched = []
            return
        changed = [v for v in self.volumes if v.advance(delta)]
        if self._touched:
            changed.extend(v for v in self._touched if v not in changed)
            self._touched = []
        self.changed = changed
        if changed:
            self.version += 1

    # -- lookups ---------------------------------------------------------------

    def volume_at(self, x, y, z):
        """The smallest enabled volume holding the point, or None."""
        grid = self._grid
        if grid is None:
            return None
        best = None
        by_brush = self._by_brush
        for brush in grid.gravity_volumes_at(x, z):
            v = by_brush.get(id(brush))
            if v is None or not v.enabled or not v.contains(x, y, z):
                continue
            if best is None or v.size < best.size:
                best = v
        return best

    def gravity_at(self, x, y, z):
        """The :class:`GravityState` at a point."""
        if not self.active:
            return WORLD
        v = self.volume_at(x, y, z)
        if v is None:
            return WORLD
        return GravityState(v.down, v.scale, v)

    def gravity_many(self, positions):
        """``(down (N,3), scale (N,))`` for an ``(N,3)`` array of points,
        or None when no volume holds any of them (the caller keeps world
        gravity: nothing to do). Few points are looked up one by one; many
        are grouped by grid cell and each cell's volumes tested at once."""
        if not self.active or self._grid is None:
            return None
        pts = np.asarray(positions, dtype=np.float64)
        n = len(pts)
        if n == 0:
            return None
        down = scale = None
        if n < VECTORISE_FROM:
            for i in range(n):
                v = self.volume_at(pts[i, 0], pts[i, 1], pts[i, 2])
                if v is None:
                    continue
                if down is None:
                    down = np.tile(np.asarray(DEFAULT_DOWN), (n, 1))
                    scale = np.ones(n)
                down[i] = v.down
                scale[i] = v.scale
            return None if down is None else (down, scale)
        buckets = self._grid.gravity_volume_cells()
        if not buckets:
            return None
        size = self._grid.cell_size
        cx, cz = cells_of_points(pts[:, 0], pts[:, 2], size)
        keys = np.stack([cx, cz], axis=1).astype(np.int64)
        cells, inverse = np.unique(keys, axis=0, return_inverse=True)
        inverse = np.asarray(inverse).reshape(-1)
        best = np.full(n, np.inf)
        by_brush = self._by_brush
        for k, (kx, kz) in enumerate(cells):
            bucket = buckets.get((int(kx), int(kz)))
            if not bucket:
                continue
            rows = np.flatnonzero(inverse == k)
            p = pts[rows]
            for brush in bucket:
                v = by_brush.get(id(brush))
                if v is None or not v.enabled:
                    continue
                lo, hi = v.lo, v.hi
                inside = ((p[:, 0] >= lo[0]) & (p[:, 0] <= hi[0])
                          & (p[:, 1] >= lo[1]) & (p[:, 1] <= hi[1])
                          & (p[:, 2] >= lo[2]) & (p[:, 2] <= hi[2])
                          & (v.size < best[rows]))
                if not inside.any():
                    continue
                hit = rows[inside]
                if down is None:
                    down = np.tile(np.asarray(DEFAULT_DOWN), (n, 1))
                    scale = np.ones(n)
                down[hit] = v.down
                scale[hit] = v.scale
                best[hit] = v.size
        return None if down is None else (down, scale)

    def tracked_gravity(self, tracked, x, y, z, delta):
        """Gravity for a mover tracked across ticks (*tracked* is its
        :class:`_Tracked`): a volume left behind keeps pulling for
        :data:`GRACE_TIME` unless another holds the point. Returns
        ``(state, entered, left)`` -- the volumes it came into and went
        out of this tick, or None."""
        v = self.volume_at(x, y, z) if self.active else None
        before = tracked.volume
        entered = left = None
        if v is not None:
            tracked.grace = GRACE_TIME
            if v is not before:
                entered, left = v, before
            tracked.volume = v
        elif before is not None:
            if before.enabled and self._by_brush.get(id(before.brush)) is before:
                tracked.grace -= delta
                if tracked.grace > 0.0:
                    return GravityState(before.down, before.scale, before), None, None
            left = before
            tracked.volume = None
        if tracked.volume is None:
            return WORLD, entered, left
        tv = tracked.volume
        return GravityState(tv.down, tv.scale, tv), entered, left

    def player_gravity(self, pos, delta):
        """The player's gravity this tick; fires OnPlayerEnter/OnPlayerLeave."""
        if not self.active:
            return WORLD
        state, entered, left = self.tracked_gravity(
            self._player, float(pos[0]), float(pos[1]), float(pos[2]), delta)
        if left is not None:
            self._fire(left, 'OnPlayerLeave')
        if entered is not None:
            self._fire(entered, 'OnPlayerEnter')
        return state

    def take_player(self, volume):
        """The player was put into *volume* (a portal transit): its gravity
        from now on, no grace from where they came from."""
        self._player.volume = volume
        self._player.grace = GRACE_TIME if volume is not None else 0.0

    # -- I/O -------------------------------------------------------------------

    def handle_input(self, brush, name, param=''):
        """An I/O input sent to the volume *brush*. True if it was one."""
        v = self.volume_of(brush)
        key = str(name or '').strip().lower()
        if v is None:
            # Not playing (or not a volume): keep the setting on the brush.
            return self._edit_brush(brush, key, param)
        changed = False
        if key == 'enable':
            if not v.enabled:
                v.enabled = changed = True
                self._fire(v, 'OnEnabled')
        elif key == 'disable':
            if v.enabled:
                v.enabled = False
                changed = True
                self._fire(v, 'OnDisabled')
        elif key == 'toggle':
            return self.handle_input(brush, 'disable' if v.enabled else 'enable', param)
        elif key == 'setgravity':
            down = parse_direction(param)
            if down is None:
                return True
            changed = v.set_direction(down)
            if changed:
                self._fire(v, 'OnGravityChanged', direction_name(down))
        elif key == 'flipgravity':
            target = v._target_down
            changed = v.set_direction((-target[0], -target[1], -target[2]))
            if changed:
                self._fire(v, 'OnGravityChanged', direction_name(v._target_down))
        elif key == 'setstrength':
            changed = v.set_strength(param if str(param).strip() else 1.0)
            if changed:
                self._fire(v, 'OnGravityChanged', direction_name(v._target_down))
        elif key == 'setblendtime':
            v.blend_time = _finite(param, v.blend_time, 0.0, MAX_BLEND_TIME)
        else:
            return False
        v.write_back()
        if changed:
            # Taken into this tick's ``changed`` by the next update (I/O
            # runs before it): an instant change wakes what is inside too.
            self._touched.append(v)
            self.version += 1
        return True

    @staticmethod
    def _edit_brush(brush, key, param):
        if key == 'enable':
            brush['gravity_enabled'] = True
        elif key == 'disable':
            brush['gravity_enabled'] = False
        elif key == 'toggle':
            brush['gravity_enabled'] = not _flag(brush.get('gravity_enabled', True))
        elif key == 'setgravity':
            down = parse_direction(param)
            if down is not None:
                brush['gravity_direction'] = direction_name(down)
        elif key == 'flipgravity':
            down = parse_direction(brush.get('gravity_direction', 'down')) or DEFAULT_DOWN
            brush['gravity_direction'] = direction_name((-down[0], -down[1], -down[2]))
        elif key == 'setstrength':
            brush['gravity_strength'] = _finite(param, 1.0, 0.0, MAX_STRENGTH)
        elif key == 'setblendtime':
            brush['gravity_blend_time'] = _finite(param, 0.5, 0.0, MAX_BLEND_TIME)
        else:
            return False
        return True

    def _fire(self, volume, output, value=None):
        logic = self.logic
        io = getattr(logic, 'io_manager', None) if logic is not None else None
        if io is None:
            return
        try:
            io.fire_output(volume.brush, output, value)
        except Exception as exc:          # an output must not stop the tick
            print(f"[Gravity] {output} failed: {exc}")
