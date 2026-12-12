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

from .spatial import cell_of_point, cells_of_points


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
    'gravity_affects_player': True,
    'gravity_affects_monsters': True,
    'gravity_affects_physics': True,
}

#: What a volume pulls (its ``gravity_affects_*`` flags), as bits: every
#: lookup says which mover asks, and a volume that does not pull that kind is
#: not there for it -- it neither holds it nor cuts its box.
AFFECTS_PLAYER = 1
AFFECTS_MONSTERS = 2
AFFECTS_PHYSICS = 4
AFFECTS_ALL = AFFECTS_PLAYER | AFFECTS_MONSTERS | AFFECTS_PHYSICS
_AFFECTS_KEYS = (('gravity_affects_player', AFFECTS_PLAYER),
                 ('gravity_affects_monsters', AFFECTS_MONSTERS),
                 ('gravity_affects_physics', AFFECTS_PHYSICS))

#: Strongest multiple of world gravity a volume may ask for.
MAX_STRENGTH = 8.0
#: Longest blend.
MAX_BLEND_TIME = 30.0

#: How long gravity outlasts leaving a volume unless another takes over.
GRACE_TIME = 0.2

#: Below this share of world gravity a volume counts as zero-g.
ZERO_G = 1e-3

#: Points from which a batched lookup (GravityVolumes.gravity_boxes) groups
#: them by cell and tests each cell's volumes with NumPy; fewer are looked up
#: one by one in Python, which is cheaper there. Measured on a real grid:
#: NumPy wins from about 64 points in one or two cells, about 96 spread over
#: several (tools/bench_gravity_crossover.py measures it again).
VECTORISE_FROM = 64


#: How many ulps (of the point's coordinate plus the gap) a lookup box stops
#: short of the nearest volume it is outside: the gap and the box's edge are
#: each rounded once, so two ulps keep the edge strictly before the face.
_GAP_ULPS = 2.0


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

    __slots__ = ('brush', 'name', 'lo', 'hi', 'alo', 'ahi', 'size', 'enabled', 'down',
                 'strength', 'scale', 'blend_time', 'reorient', 'affects', '_target_down',
                 '_from', '_to', '_t', '_span', '_phase')

    def __init__(self, brush):
        self.brush = brush
        self.name = brush.get('name', '')
        self.measure()
        self.enabled = _flag(brush.get('gravity_enabled', True))
        self.down = parse_direction(brush.get('gravity_direction', 'down')) or DEFAULT_DOWN
        self.strength = _finite(brush.get('gravity_strength', 1.0), 1.0, 0.0, MAX_STRENGTH)
        self.blend_time = _finite(brush.get('gravity_blend_time', 0.5), 0.5, 0.0, MAX_BLEND_TIME)
        self.reorient = _flag(brush.get('gravity_reorient', True))
        #: Which movers it pulls (AFFECTS_* bits): the player, monsters,
        #: physics bodies -- all by default.
        self.affects = sum(bit for key, bit in _AFFECTS_KEYS
                           if _flag(brush.get(key, True)))
        #: The share of world gravity pulling now (strength, blended).
        self.scale = self.strength
        self._target_down = self.down
        self._phase = None          # None, 'out', 'in' or 'ramp'
        self._from = self._to = self.strength
        self._t = self._span = 0.0

    def measure(self):
        """Take the bounds from the brush as it stands now (its live gravity
        state is left as it is)."""
        # Here, not at the top: engine.constants brings glm, and Soma (so the
        # plugin API) imports this module's flags.
        from .constants import brush_aabb_bounds
        b = brush_aabb_bounds(self.brush)
        self.lo = (float(b[0]), float(b[1]), float(b[2]))
        self.hi = (float(b[3]), float(b[4]), float(b[5]))
        #: The same bounds as arrays, for the batched lookups.
        self.alo = np.array(self.lo)
        self.ahi = np.array(self.hi)
        self.size = ((self.hi[0] - self.lo[0]) * (self.hi[1] - self.lo[1])
                     * (self.hi[2] - self.lo[2]))

    def contains(self, x, y, z):
        lo, hi = self.lo, self.hi
        return (lo[0] <= x <= hi[0] and lo[1] <= y <= hi[1] and lo[2] <= z <= hi[2])

    @property
    def blending(self):
        return self._phase is not None

    # -- changes -------------------------------------------------------------

    def set_direction(self, down):
        """Turn gravity to *down*: out to nothing and back in over the blend."""
        if down == self._target_down and (self._phase in ('out', 'in')
                                          or down == self.down):
            # Already pulling that way, or on the way to it: a repeat does
            # not start the blend again.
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

    __slots__ = ('volume', 'grace', 'lo', 'hi', 'version', 'state', 'owner')

    def __init__(self, owner=None):
        #: The mover tracked (None: whichever asks); a new one starts afresh.
        self.owner = owner
        self.volume = None
        self.grace = 0.0
        #: The box the last answer holds in, the volumes' version it was
        #: given under, and the answer: while the mover stays in the box and
        #: nothing has changed, it is not asked again.
        self.lo = self.hi = None
        self.version = -1
        self.state = None


def _union(volumes):
    """Every kind of mover any of *volumes* pulls (AFFECTS_* bits)."""
    affects = 0
    for v in volumes:
        affects |= v.affects
    return affects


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
        #: The union of every volume's ``affects``: a kind of mover no volume
        #: pulls (the player, where every volume is physics-only) takes its
        #: own path, as in a world with none.
        self.affects = 0
        #: Bumped whenever any volume's gravity changes.
        self.version = 0
        self._grid = None
        self._epoch = None
        self._player = _Tracked()
        self._player2 = _Tracked()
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
        volumes = []
        for b in grid.gravity_volumes:
            v = old.get(id(b))
            if v is None or v.brush is not b:
                v = Volume(b)
            else:
                # Kept, with its live state; the brush may have moved or
                # been resized since it was measured.
                v.measure()
            volumes.append(v)
        self.volumes = volumes
        self._by_brush = {id(v.brush): v for v in self.volumes}
        self.active = bool(self.volumes)
        self.affects = _union(self.volumes)
        self.version += 1

    def start_session(self, brushes):
        """Play starts: keep each volume's authored settings to put back.
        Play started again without a Stop puts the last session's back
        first, so what that session changed is not taken as authored."""
        self._restore_authored()
        self._authored = [(b, {k: b.get(k) for k in DEFAULTS if k in b})
                          for b in brushes if b.get(FLAG)]
        self.clear()

    def end_session(self):
        """Play stops: the volumes as the designer left them."""
        self._restore_authored()
        self.clear()

    def _restore_authored(self):
        for brush, authored in self._authored:
            for key in DEFAULTS:
                if key in authored:
                    brush[key] = authored[key]
                else:
                    brush.pop(key, None)
        self._authored = []

    def reload(self):
        """A saved game was put back: each volume as its brush now says
        (the live state is written onto the brush, so it is in the save),
        blends finished, and the player's tracking started again."""
        self.volumes = [Volume(v.brush) for v in self.volumes]
        self._by_brush = {id(v.brush): v for v in self.volumes}
        self.active = bool(self.volumes)
        self.affects = _union(self.volumes)
        self._player = _Tracked()
        self._player2 = _Tracked()
        self.changed = list(self.volumes)
        self.version += 1

    def clear(self):
        self.volumes = []
        self._by_brush = {}
        self.active = False
        self.affects = 0
        self._grid = None
        self._epoch = None
        self._player = _Tracked()
        self._player2 = _Tracked()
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

    def volume_at(self, x, y, z, who=AFFECTS_ALL):
        """The smallest enabled volume holding the point that pulls *who*
        (AFFECTS_* bits: the kind of mover asking), or None."""
        grid = self._grid
        if grid is None:
            return None
        best = None
        by_brush = self._by_brush
        for brush in grid.gravity_volumes_at(x, z):
            v = by_brush.get(id(brush))
            if (v is None or not v.enabled or not v.affects & who
                    or not v.contains(x, y, z)):
                continue
            if best is None or v.size < best.size:
                best = v
        return best

    def gravity_at(self, x, y, z, who=AFFECTS_ALL):
        """The :class:`GravityState` at a point, for *who* (AFFECTS_*)."""
        if not self.active or not self.affects & who:
            return WORLD
        v = self.volume_at(x, y, z, who)
        if v is None:
            return WORLD
        return GravityState(v.down, v.scale, v)

    def lookup_box(self, x, y, z, who=AFFECTS_ALL):
        """``(volume or None, lo, hi)``: the smallest enabled volume holding
        the point, and the box (tuples) that answer holds in -- the point's
        grid cell, cut to that volume and to the point's distance from every
        other enabled volume filed in the cell. A mover asks again only once
        it leaves the box, or the volumes' :attr:`version` moves. Only
        volumes that pull *who* (AFFECTS_* bits) count: one that does not
        is not there for it."""
        grid = self._grid
        size = grid.cell_size
        kx, kz = cell_of_point(x, z, size)
        # The cell's far edges are the next cell's: kept out of the box (a
        # volume filed only there can start on them).
        lo = [kx * size, -math.inf, kz * size]
        hi = [math.nextafter((kx + 1) * size, -math.inf), math.inf,
              math.nextafter((kz + 1) * size, -math.inf)]
        best = None
        gap = math.inf
        by_brush = self._by_brush
        for brush in grid.gravity_volumes_at(x, z):
            v = by_brush.get(id(brush))
            if v is None or not v.enabled or not v.affects & who:
                continue
            vl, vh = v.lo, v.hi
            if vl[0] <= x <= vh[0] and vl[1] <= y <= vh[1] and vl[2] <= z <= vh[2]:
                if best is None or v.size < best.size:
                    best = v
            else:
                g = max(vl[0] - x, x - vh[0], vl[1] - y, y - vh[1], vl[2] - z, z - vh[2])
                if g < gap:
                    gap = g
        p = (x, y, z)
        for a in range(3):
            if gap < math.inf:
                # Short of the nearest volume's face by a few ulps: a volume
                # holds its faces (contains is inclusive), so the box must
                # stop before them, whatever the rounding (_GAP_ULPS).
                g = gap - _GAP_ULPS * math.ulp(abs(p[a]) + gap)
                lo[a] = max(lo[a], p[a] - g)
                hi[a] = min(hi[a], p[a] + g)
            if best is not None:
                lo[a] = max(lo[a], best.lo[a])
                hi[a] = min(hi[a], best.hi[a])
        return best, tuple(lo), tuple(hi)

    def gravity_boxes(self, positions, who=AFFECTS_ALL):
        """``(inside, down, scale, lo, hi)`` for an ``(N, 3)`` array of
        points: which a volume holds, the pull's direction and share of
        world gravity (the world's where none does), and the box each answer
        holds in (:meth:`lookup_box`), as arrays -- for a table of movers
        (engine.physics) to keep and ask again only for rows that leave
        their box. Few points one by one; many grouped by grid cell, each
        cell's volumes tested against its points at once. *who*: the kind
        of mover the points are (AFFECTS_* bits; physics bodies' table asks
        for AFFECTS_PHYSICS)."""
        pts = np.asarray(positions, dtype=np.float64).reshape(-1, 3)
        n = len(pts)
        inside = np.zeros(n, dtype=np.bool_)
        down = np.tile(np.asarray(DEFAULT_DOWN, dtype=np.float64), (n, 1))
        scale = np.ones(n)
        lo = np.empty((n, 3))
        hi = np.empty((n, 3))
        if n == 0:
            return inside, down, scale, lo, hi
        if not self.active or self._grid is None or not self.affects & who:
            # Nothing to hold: the world's, and an empty box (asked again).
            lo[:] = np.inf
            hi[:] = -np.inf
            return inside, down, scale, lo, hi
        if n < VECTORISE_FROM:
            for i in range(n):
                v, l, h = self.lookup_box(
                    float(pts[i, 0]), float(pts[i, 1]), float(pts[i, 2]), who)
                lo[i], hi[i] = l, h
                if v is not None:
                    inside[i] = True
                    down[i] = v.down
                    scale[i] = v.scale
            return inside, down, scale, lo, hi
        grid = self._grid
        size = float(grid.cell_size)
        buckets = grid.gravity_volume_cells()
        cx = np.floor(pts[:, 0] * (1.0 / size))
        cz = np.floor(pts[:, 2] * (1.0 / size))
        lo[:, 0], lo[:, 1], lo[:, 2] = cx * size, -np.inf, cz * size
        hi[:, 0], hi[:, 1], hi[:, 2] = (np.nextafter((cx + 1.0) * size, -np.inf), np.inf,
                                        np.nextafter((cz + 1.0) * size, -np.inf))
        if not buckets:
            return inside, down, scale, lo, hi
        # One integer key a cell (spatial.cells_of_points' convention):
        # the points grouped by it with a 1-D unique, not a row-wise one.
        ix = cx.astype(np.int64)
        iz = cz.astype(np.int64)
        key = (ix << 32) ^ (iz & 0xFFFFFFFF)
        cells, first, inverse = np.unique(key, return_index=True, return_inverse=True)
        best = np.full(n, np.inf)
        gap = np.full(n, np.inf)
        best_lo = np.full((n, 3), -np.inf)
        best_hi = np.full((n, 3), np.inf)
        by_brush = self._by_brush
        for k in range(len(cells)):
            j = first[k]
            bucket = buckets.get((int(ix[j]), int(iz[j])))
            if not bucket:
                continue
            rows = np.flatnonzero(inverse == k) if len(cells) > 1 else np.arange(n)
            p = pts[rows]
            for brush in bucket:
                v = by_brush.get(id(brush))
                if v is None or not v.enabled or not v.affects & who:
                    continue
                vl, vh = v.alo, v.ahi
                out = np.maximum(vl - p, p - vh).max(axis=1)
                holds = out <= 0.0
                gap[rows] = np.where(holds, gap[rows], np.minimum(gap[rows], out))
                take = holds & (v.size < best[rows])
                if take.any():
                    hit = rows[take]
                    inside[hit] = True
                    down[hit] = v.down
                    scale[hit] = v.scale
                    best[hit] = v.size
                    best_lo[hit] = vl
                    best_hi[hit] = vh
        g = gap[:, None]
        finite = np.isfinite(g)
        if finite.any():
            # As lookup_box: short of the nearest face by a few ulps.
            with np.errstate(invalid='ignore'):
                g = np.where(finite, g - _GAP_ULPS * np.spacing(np.abs(pts) + g), g)
        lo = np.maximum(np.maximum(lo, pts - g), best_lo)
        hi = np.minimum(np.minimum(hi, pts + g), best_hi)
        return inside, down, scale, lo, hi

    def gravity_many(self, positions, who=AFFECTS_ALL):
        """``(down (N,3), scale (N,))`` for an ``(N,3)`` array of points, or
        None when no volume holds any of them (the caller keeps world
        gravity). :meth:`gravity_boxes` without the boxes."""
        if not self.active or self._grid is None:
            return None
        inside, down, scale, _lo, _hi = self.gravity_boxes(positions, who)
        if not inside.any():
            return None
        return down, scale

    def tracked_gravity(self, tracked, x, y, z, delta, who=AFFECTS_ALL):
        """Gravity for a mover tracked across ticks (*tracked* is its
        :class:`_Tracked`): a volume left behind keeps pulling for
        :data:`GRACE_TIME` unless another holds the point. Returns
        ``(state, entered, left)`` -- the volumes it came into and went
        out of this tick, or None."""
        if not self.active:
            v = None
        elif (tracked.state is not None and tracked.version == self.version
              and tracked.lo[0] <= x <= tracked.hi[0]
              and tracked.lo[1] <= y <= tracked.hi[1]
              and tracked.lo[2] <= z <= tracked.hi[2]):
            # Where it was last asked, and nothing has changed: that answer.
            return tracked.state, None, None
        else:
            v, tracked.lo, tracked.hi = self.lookup_box(x, y, z, who)
            tracked.version = self.version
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
                    # Counting down: asked again each tick until it is over.
                    tracked.state = None
                    return GravityState(before.down, before.scale, before), None, None
            left = before
            tracked.volume = None
        if tracked.volume is None:
            state = WORLD
        else:
            tv = tracked.volume
            state = GravityState(tv.down, tv.scale, tv)
        # A settled answer: kept until the mover leaves its box or a volume
        # changes (version).
        tracked.state = state
        return state, entered, left

    def player_gravity(self, pos, delta):
        """The player's gravity this tick; fires OnPlayerEnter/OnPlayerLeave."""
        if not self.active:
            return WORLD
        state, entered, left = self.tracked_gravity(
            self._player, float(pos[0]), float(pos[1]), float(pos[2]), delta,
            AFFECTS_PLAYER)
        if left is not None:
            self._fire(left, 'OnPlayerLeave')
        if entered is not None:
            self._fire(entered, 'OnPlayerEnter')
        return state

    def player2_gravity(self, pos, delta, player=None):
        """Split-screen Player 2's gravity this tick, tracked on its own
        (the player outputs are the primary player's). *player*: the Player 2
        asking -- one put in its place (split-screen off and on again) is
        tracked afresh, with no grace from where the last one was."""
        if not self.active:
            return WORLD
        tracked = self._player2
        if tracked.owner is not player:
            tracked = self._player2 = _Tracked(player)
        return self.tracked_gravity(
            tracked, float(pos[0]), float(pos[1]), float(pos[2]), delta,
            AFFECTS_PLAYER)[0]

    def take_player(self, volume):
        """The player was put into *volume* (a portal transit): its gravity
        from now on, no grace from where they came from."""
        self._player.volume = volume
        self._player.grace = GRACE_TIME if volume is not None else 0.0
        self._player.state = None           # asked again where it now is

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
