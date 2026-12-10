"""Collision and world-geometry runtime delegated from LogicThread.

Owns angled-brush mesh collision preparation, model collision generation,
collision-shape bounds, model-collision toggling, and the combined collision
brush cache. LogicThread retains the timing/orchestration surface.
"""

from __future__ import annotations

import math
import os
import threading
from itertools import chain

import numpy as np

from .brush_geometry import build_collision_mesh, brush_has_geometry
from . import brush_placement as _placement
from .brush_placement import shared_bulk_boxes, world_box
from .constants import brush_still_box, is_curve_brush, is_water_brush

_chain = chain.from_iterable

#: (-1, +1) as a (2, 1, 1) column: half-extents to the low and high corner.
_SIGNS = np.array([-1.0, 1.0]).reshape(2, 1, 1)

try:
    from editor.debug_console import debug_log
except ImportError:
    def debug_log(category, message):
        print(f"[{category}] {message}")


def model_basis(rotation, scale):
    """The 3x3 rotation/scale part of a model Prop's drawn transform.

    ``rotation`` is ``[pitch, yaw, roll]`` in degrees and ``scale`` a 3-vector.
    This is exactly what ``entity_table._model_transform_columns`` hands the
    renderer -- ``Ry(yaw) @ Rx(pitch) @ Rz(roll) @ S`` with right-handed GLM
    rotations -- so collision built from it sits where the model is drawn.

    Collision used to rotate yaw the opposite way (and apply the three angles
    in the reverse order). Yaw 0 and 180 agree either way, so most maps never
    showed it; a model at yaw 90 or 270 drew one way and collided mirrored.
    """
    try:
        pitch, yaw, roll = (math.radians(float(rotation[i])) for i in range(3))
    except (TypeError, ValueError, IndexError):
        pitch = yaw = roll = 0.0
    cy, sy = math.cos(yaw), math.sin(yaw)
    cp, sp = math.cos(pitch), math.sin(pitch)
    cr, sr = math.cos(roll), math.sin(roll)
    ry = np.array(((cy, 0.0, sy), (0.0, 1.0, 0.0), (-sy, 0.0, cy)))
    rx = np.array(((1.0, 0.0, 0.0), (0.0, cp, -sp), (0.0, sp, cp)))
    rz = np.array(((cr, -sr, 0.0), (sr, cr, 0.0), (0.0, 0.0, 1.0)))
    return ry @ rx @ rz @ np.diag(np.asarray(scale[:3], dtype=np.float64))


def model_world_box(bounds, pos, rotation, scale):
    """``(centre, size)`` of the world AABB around a model's rotated bounds.

    *bounds* is the model-space ``(min, max)``; ``None`` stands for the
    64-unit placeholder cube centred on the origin.
    """
    if bounds:
        low = np.asarray(bounds[0], dtype=np.float64)
        high = np.asarray(bounds[1], dtype=np.float64)
    else:
        low, high = np.full(3, -32.0), np.full(3, 32.0)
    basis = model_basis(rotation, scale)
    centre = np.asarray(pos[:3], dtype=np.float64) + basis @ ((low + high) * 0.5)
    half = np.abs(basis) @ ((high - low) * 0.5)
    return [float(v) for v in centre], [float(v) * 2.0 for v in half]


def model_file_path(model_path):
    """*model_path* with forward slashes: a map saved on Windows can hold
    ``assets\\models/Oil_Drum.obj``, which names no file anywhere else --
    its collision was then the 64-unit placeholder cube round its origin."""
    return str(model_path or '').replace('\\', '/')


def body_local_box(bounds, scale):
    """``(centre, half)``: a physics body's own box -- the model's bounds,
    scaled, before it is turned -- with its centre from the entity's origin.
    *bounds* ``None`` is the 64-unit placeholder cube."""
    if bounds:
        low = np.asarray(bounds[0], dtype=np.float64)
        high = np.asarray(bounds[1], dtype=np.float64)
    else:
        low, high = np.full(3, -32.0), np.full(3, 32.0)
    scale = np.asarray(scale[:3], dtype=np.float64)
    centre = (low + high) * 0.5 * scale
    half = np.abs((high - low) * 0.5 * scale)
    return [float(v) for v in centre], [float(v) for v in half]


#: Simplified collision by (model, its file stamp, its collision file's
#: stamp): kept across collision builds and sessions (LogicCollision.
#: simple_mesh), the oldest dropped past the limit.
_SIMPLE_MESHES = {}
_SIMPLE_MESH_LIMIT = 256
#: (model path, file stamp) -> bounds as _read_model_bounds gives them: kept
#: between play sessions (LogicCollision._kept_model_bounds). Two floats a
#: corner, so many more than the meshes.
_MODEL_BOUNDS = {}
_MODEL_BOUNDS_LIMIT = 4096
#: (model path, file stamp) -> ``(vertices, triangles)`` as
#: _read_model_file_mesh gives them: kept between collision builds and play
#: sessions (LogicCollision._kept_model_mesh), so the models a map opened in
#: the editor has read (warm_level_collision) are not read again in Play.
#: The oldest are dropped past either limit.
_MODEL_MESHES = {}
_MODEL_MESH_LIMIT = 1024
_MODEL_MESH_BYTES = 256 * 1024 * 1024
_model_mesh_bytes = 0
#: Guards the caches above, which the background reader fills too.
_CACHE_LOCK = threading.Lock()
#: The one background thread model files are read on ahead of a deferred
#: build (LogicCollision.read_ahead) or of Play (warm_level_collision),
#: made when first wanted.
_READER = None
_READER_LOCK = threading.Lock()
#: warm_level_collision's reads: (read key, stamps) -> future, and the
#: futures of the level it was last asked about (for its progress).
_WARMING = {}
_WARM_BATCH = []
_WARM_READER = None


def _cache_put(cache, limit, key, value):
    """File *value* under *key* -- ``(model path, stamps...)`` -- in a module
    cache of at most *limit* entries (under _CACHE_LOCK): what an older
    version of the same file left is dropped, then the oldest entries."""
    with _CACHE_LOCK:
        _drop_old_versions(cache, key)
        while len(cache) >= limit:
            cache.pop(next(iter(cache)))
        cache[key] = value


def _drop_old_versions(cache, key):
    """Drop *cache*'s entries for *key*'s file under other stamps, and
    return them: a file edited in the editor is read afresh (its stamp
    changed) and what was read of it before is never looked up again."""
    stale = [k for k in cache if k[0] == key[0] and k != key]
    return [cache.pop(k) for k in stale]


def _mesh_bytes(mesh):
    return 0 if mesh is None else int(mesh[0].nbytes + mesh[1].nbytes)


def warm_level_collision(things):
    """Read, on the background thread, every model file the collision of
    *things* will read in Play -- meshes, bounds, simplified pieces -- into
    the caches kept between sessions, so that Play (and a Big World walk)
    reads none. Each model once per version of its files. Returns how many
    reads it queued. Not for a game package (its reader is the session's)."""
    from .asset_archives import asset_stamp
    from .collision_file import collision_path, resolved_model_path
    global _WARM_BATCH
    keys = {LogicCollision.read_key(thing) for thing in things or ()}
    keys.discard(None)
    # What earlier levels warmed that this one does not use, and is done, is
    # in the caches (or dropped from them): forgotten.
    for done in [k for k, f in _WARMING.items() if f.done() and k[0] not in keys]:
        del _WARMING[done]
    batch, queued = [], 0
    for key in sorted(keys):
        try:
            stamps = (asset_stamp(resolved_model_path(key[0])),
                      asset_stamp(collision_path(key[0])))
        except Exception:
            continue
        if stamps[0] is None:
            continue                    # no such model: the build reports it
        future = _WARMING.get((key, stamps))
        if future is None or future.cancelled():
            future = _WARMING[(key, stamps)] = _reader().submit(_warm, key)
            queued += 1
        batch.append(future)
    _WARM_BATCH = batch
    return queued


def clear_caches():
    """Forget every model read the module caches keep, and the reads queued
    to fill them (Settings > Clear Cache): each is read again when wanted."""
    global _model_mesh_bytes, _WARM_BATCH
    for future in list(_WARMING.values()):
        future.cancel()
    _WARMING.clear()
    _WARM_BATCH = []
    with _CACHE_LOCK:
        _MODEL_MESHES.clear()
        _model_mesh_bytes = 0
        _SIMPLE_MESHES.clear()
        _MODEL_BOUNDS.clear()


def warming_progress():
    """``(done, total)`` of the reads of the level warm_level_collision was
    last asked about."""
    batch = _WARM_BATCH
    return sum(1 for f in batch if f.done()), len(batch)


def _warm(key):
    """One warm_level_collision read, on the background thread."""
    global _WARM_READER
    from types import SimpleNamespace
    if _WARM_READER is None:
        _WARM_READER = LogicCollision.__new__(LogicCollision)
        _WARM_READER.logic = SimpleNamespace(package=None)
    reader = _WARM_READER
    reader.forget_model_files()         # the module caches keep what it reads
    reader._read_for(key)


_MISSING = object()


def _finite_nonzero(value):
    try:
        value = float(value)
    except (TypeError, ValueError):
        return False
    return value != 0.0 and math.isfinite(value)


def _reader():
    global _READER
    with _READER_LOCK:
        if _READER is None:
            from concurrent.futures import ThreadPoolExecutor
            _READER = ThreadPoolExecutor(max_workers=1, thread_name_prefix='collision-read')
        return _READER


COLLISION_KEYS = (
    "_collision_mode",
    "_mesh_triangles",
    "_mesh_bounds",
    "_mesh_planes",
)


def _vectors(vectors):
    """``(n, 3)`` float64 of *n* 3-vectors (lists, tuples): one flat pass,
    Stage 1's values; any vector of another length falls back to reading
    each one's first three."""
    count = len(vectors)
    flat = np.fromiter(_chain(vectors), dtype=np.float64)
    if flat.size != 3 * count:
        flat = np.array([(v[0], v[1], v[2]) for v in vectors], dtype=np.float64)
    return flat.reshape(count, 3)


class CollisionRows:
    """Every box in the collision brush cache, as rows in the cache's order.

    What the per-brush walks over ``_collision_brushes_cache`` read, held as
    arrays so a query is a handful of NumPy operations instead of a Python
    loop over every brush. Two sets of boxes, because the two walks round
    differently:

    * ``lo32``/``hi32``: the corners the hitscan walk tests, the derived
      bounds' centre -/+ half rounded to float32 (for a box, ``glm.vec3(pos)
      -/+ glm.vec3(size) * 0.5``), held as float64, since the slab test
      itself then runs in Python floats;
    * ``lo``/``hi``: the corners the projectile wall walk tests, the same
      bounds in float64.

    Both are the brush's derived bounds (:mod:`engine.brush_placement`): a
    convex brush's planes, not its ``pos``/``size`` copy, and a spinning
    brush's turned box. Hitscan, projectiles and line of sight still test
    every brush as this box (a true-shape narrow phase is Stage 2e).

    Only geometry lives here. Whether a brush blocks (``hidden``, water, fog,
    trigger) is asked of the brush itself, live, for the few rows a query
    returns: a streaming layer or an I/O input can change those at any time.
    Movers and doors are the only brushes that move during play (by their
    runtime transform, Stage 2b), and their rows are re-derived when a
    placement stamp says something may have moved (:meth:`refresh_movers`);
    a query that changes nothing pays two integer reads.

    Rebuilt when the cache list is replaced or the editor's world epoch moves;
    see :meth:`LogicCollision.collision_rows`.
    """

    __slots__ = ('source', 'epoch', 'brushes', 'lo32', 'hi32', 'lo', 'hi', '_by_row',
                 'mover_rows', 'movers', '_mover_seen', '_mover_boxes', '_mover_at')

    def __init__(self, brushes, epoch):
        self.source = brushes
        self.epoch = epoch
        self.brushes = list(brushes)
        count = len(self.brushes)
        # One contiguous row per axis: every query reads a whole axis at once.
        # The four bounds are views of one block, so a refresh puts a row's
        # twelve numbers in place with one store (_store).
        block = np.empty((4, 3, count), dtype=np.float64)
        self.lo32, self.hi32, self.lo, self.hi = block
        #: The block indexed by row: ``(4, count, 3)``.
        self._by_row = block.transpose(0, 2, 1)
        movers = self._resolve(slice(None), self.brushes)
        self.mover_rows = np.asarray(movers, dtype=np.intp)
        self.movers = [self.brushes[row] for row in movers]
        #: The placement stamps the mover rows were last derived at (None
        #: until the first refresh): see refresh_movers.
        self._mover_seen = None
        #: Their world boxes, in bulk, from the tables that hold them -- the
        #: gather shared with any other structure keeping rows for the same
        #: brushes -- and the rows to put each one in.
        bulk, rows, at = shared_bulk_boxes(self.movers, self.mover_rows)
        self._mover_boxes = bulk
        self._mover_at = (rows, at)

    def _resolve(self, rows, brushes):
        # Each brush's derived bounds (brush_placement.world_box): a convex
        # brush's planes, a mover where it is now, a spinner's turned box.
        # A plain box's are its pos/size. One pass finds the rest
        # (membership tests: most brushes carry none of these keys); a still
        # angled brush's box is the one remembered with its AABB
        # (constants.brush_still_box), a mover's is asked of the resolver,
        # and each is put in place of the brush's pos/size before the
        # columns are read in bulk -- its half-extent doubled, which the
        # halving below undoes exactly. Returns the movers' and doors' rows.
        pos = [b['pos'] for b in brushes]
        size = [b['size'] for b in brushes]
        special = [i for i, brush in enumerate(brushes)
                   if 'geometry' in brush or '_mesh_bounds' in brush
                   or 'is_mover' in brush or 'is_door' in brush]
        movers = []
        for i in special:
            brush = brushes[i]
            if brush.get('is_mover') or brush.get('is_door'):
                movers.append(i)
                cx, cy, cz, hx, hy, hz = world_box(brush)
            elif 'geometry' in brush or '_mesh_bounds' in brush:
                cx, cy, cz, hx, hy, hz = brush_still_box(brush)
            else:
                continue                # a flag set false: a plain box
            pos[i] = (cx, cy, cz)
            size[i] = (hx * 2.0, hy * 2.0, hz * 2.0)
        self._store(rows, _vectors(pos), _vectors(size) * 0.5)
        return movers

    def _store(self, rows, pos, half):
        # *pos* and *half* are (k, 3), one row per brush. The corners are
        # pos + (-half, +half) -- a + (-b) is a - b exactly, and negation and
        # halving are exact, so float32(size * 0.5) == float32(size) * 0.5:
        # the hitscan corners round exactly as glm.vec3(size) * 0.5 did --
        # in float32 and in float64, stacked as the block is and stored at
        # once.
        signed = half * _SIGNS
        corners = np.concatenate((pos.astype(np.float32) + signed.astype(np.float32),
                                  pos + signed))
        self._by_row[:, rows] = corners

    def refresh_movers(self):
        """Re-derive the movers' and doors' rows if anything they are derived
        from may have changed since the last call.

        Every query calls this, so the common answer -- nothing moved -- is
        two integer reads: the resolver's placement stamps
        (``brush_placement.runtime_generation``, moved on by every runtime
        source after every change, and ``authored_generation``, by every
        edit the editor journals). Only when one has moved are the movers
        looked at, once, in bulk.
        """
        movers = self.movers
        if not movers:
            return
        runtime_stamp = _placement.runtime_generation
        authored_stamp = _placement.authored_generation
        seen = self._mover_seen
        if seen is not None and seen[0] == runtime_stamp and seen[1] == authored_stamp:
            return
        # Gathered from the tables that hold them (the mover table's columns),
        # not rediscovered brush by brush: brush_placement.BulkBoxes.
        centre, half = self._mover_boxes.boxes()
        rows, at = self._mover_at
        if at is not None:
            centre, half = centre[at], half[at]
        self._store(rows, centre, half)
        # The stamps read before the movers were: a change that lands while
        # this ran moves a stamp past them, and the next query looks again.
        self._mover_seen = (runtime_stamp, authored_stamp)

    def ray_hits(self, origin, direction, reach):
        """Rows whose box the ray meets within *reach*, nearest first.

        The slab test of :meth:`LogicCombat.intersect_ray_aabb` on every row
        at once, in the same float64 arithmetic: ``(rows, dist)``, ordered by
        distance and then by row, so the first row that blocks is the one the
        walk would have kept (it keeps the first brush at the least distance).
        """
        count = self.lo32.shape[1]
        t_min = np.zeros(count)
        t_max = np.full(count, float(reach))
        t1 = np.empty(count)
        t2 = np.empty(count)
        hit = None
        for axis in range(3):
            lo = self.lo32[axis]
            hi = self.hi32[axis]
            o = float(origin[axis])
            d = float(direction[axis])
            if abs(d) < 1e-6:
                within = (lo <= o) & (o <= hi)
                hit = within if hit is None else hit & within
                continue
            inv_d = 1.0 / d
            np.multiply(np.subtract(lo, o, out=t1), inv_d, out=t1)
            np.multiply(np.subtract(hi, o, out=t2), inv_d, out=t2)
            np.maximum(t_min, np.minimum(t1, t2), out=t_min)
            np.minimum(t_max, np.maximum(t1, t2), out=t_max)
        if hit is None:
            hit = t_min <= t_max
        else:
            hit &= t_min <= t_max
        rows = np.flatnonzero(hit)
        dist = t_min[rows]
        if len(rows) > 1:
            order = np.lexsort((rows, dist))
            rows, dist = rows[order], dist[order]
        # + 0.0: the walk's distance starts at 0.0 and can never become -0.0.
        return rows, dist + 0.0

    def point_hits(self, x, y, z):
        """Rows whose float64 box holds the point, boundaries included."""
        lo, hi = self.lo, self.hi
        return np.flatnonzero(
            (lo[0] <= x) & (x <= hi[0])
            & (lo[1] <= y) & (y <= hi[1])
            & (lo[2] <= z) & (z <= hi[2]))


class LogicCollision:
    """Runtime for static and model-backed collision geometry."""

    def __init__(self, logic):
        self.logic = logic
        self._dirty = False
        self.model_collision_enabled = True
        self._model_collision_brushes = []
        #: Solid curves' rough collision meshes, one proxy a curve, for the
        #: play session (build_curve_collision_brushes).
        self._curve_collision_brushes = []
        self.forget_model_files()
        self._physics_body_brushes = []
        #: Brushes made prop_physics (engine.physics.brush_body), bodies for
        #: this play session (prepare_physics_brushes).
        self._physics_brushes = []
        self._collision_brushes_cache = []
        self._collision_rows = None
        #: Models whose collision this play session has not built yet, by
        #: ``id``: a streaming plugin (Big World) defers the props far from
        #: the start before the session builds its world, and builds each
        #: when it is needed (defer_model_collision).
        self._deferred_models = {}
        #: Scenery proxies built by a deferred build that left the grid
        #: alone (``file=False``), and the grid's populate count then: filed
        #: together by file_built_collision.
        self._unfiled = []
        self._unfiled_at = None

    # -- reading model files ahead of a deferred build --------------------
    @staticmethod
    def read_key(thing):
        """What building *thing*'s collision reads from its model file:
        ``(model path, shape, body)`` -- shape 'aabb', 'mesh' or 'simple',
        body whether it is a prop_physics (its own box is the model's
        bounds) -- or None when it reads nothing (no model, an authored
        collision_size, a billboard)."""
        props = getattr(thing, 'properties', None) or {}
        path = model_file_path(props.get('model_path', ''))
        if not path or str(props.get('render_mode', 'model')).lower() == 'billboard':
            return None
        size = props.get('collision_size')
        if (isinstance(size, (list, tuple)) and len(size) == 3
                and any(_finite_nonzero(v) for v in size)):
            return None
        shape = str(props.get('collision_shape', 'aabb')).lower()
        if shape not in ('mesh', 'simple'):
            shape = 'aabb'
        return path, shape, props.get('type') == 'prop_physics'

    def read_ahead(self, things, limit=8):
        """Start reading, on a background thread, the model files that
        building *things*' collision will read (up to *limit* new ones), so
        that the build, when it comes, finds them read: a first read of a
        detailed model -- parsing it, simplifying it -- takes a few hundred
        milliseconds, a stall if a tick does it."""
        reads = self._reads
        for thing in things:
            key = self.read_key(thing)
            if key is None or key in reads:
                continue
            if limit <= 0:
                break
            limit -= 1
            reads[key] = _reader().submit(self._read_for, key)

    def read_ready(self, thing):
        """Whether building *thing*'s collision can go ahead without waiting
        on its model file: nothing to read, or read_ahead has read it (a
        thing it was never asked about is ready: the build reads it)."""
        key = self.read_key(thing)
        if key is None:
            return True
        future = self._reads.get(key)
        return future is None or future.done()

    def _read_for(self, key):
        """Fill the caches the build reads (on the background thread)."""
        path, shape, body = key
        try:
            if shape == 'aabb' or body:
                self.compute_model_bounds(path)
            if shape == 'simple' and self.simple_mesh(path) is not None:
                return
            if shape != 'aabb':
                self._model_file_mesh(path)
        except Exception as exc:                     # the build reports it
            debug_log("Collision", f"Reading {path} ahead failed: {exc}")

    def stop_reading_ahead(self):
        """Forget what read_ahead read, and drop the reads not started yet."""
        for future in getattr(self, '_reads', {}).values():
            future.cancel()
        #: What read_ahead has read, or is reading, on the background
        #: thread: read keys (:meth:`read_key`) -> their futures.
        self._reads = {}

    # -- deferred model collision -----------------------------------------
    def defer_model_collision(self, things):
        """Leave *things*' model collision out of every build until
        :meth:`build_deferred_model_collision` asks for it.

        For a plugin's ``on_play_prepare``: a map of thousands of props far
        from the player need not read every model file and build every
        proxy and physics body before the first frame. Cleared when a play
        session starts or stops (:meth:`clear_deferred_models`).
        """
        for thing in things:
            self._deferred_models[id(thing)] = thing

    def clear_deferred_models(self):
        self._deferred_models = {}
        self._unfiled = []
        self._unfiled_at = None

    def is_model_collision_deferred(self, thing) -> bool:
        return id(thing) in self._deferred_models

    def build_deferred_model_collision(self, things, file=True) -> int:
        """Build the collision of those of *things* still deferred (their
        proxies, physics bodies and the grid, as :meth:`sync_things`), and
        stop deferring them. Returns how many were built; the rest of
        *things* are left exactly as they are.

        With *file* False the spatial grid is left as it is: the scenery
        proxies built wait for :meth:`file_built_collision`, so a streaming
        layer building a cell's props a few at a time files them in the grid
        once, not once a few."""
        deferred = self._deferred_models
        if not deferred:
            return 0
        present = [thing for thing in things
                   if deferred.pop(id(thing), None) is not None]
        if present:
            self.sync_things(present=present, file=file, fresh=True)
        return len(present)

    def file_built_collision(self) -> int:
        """File in the spatial grid the scenery proxies deferred builds made
        with ``file=False``; how many were waiting. Those a populate has
        filed since (an entity spawning, a model-collision toggle) are not
        filed twice."""
        waiting, self._unfiled = self._unfiled, []
        at, self._unfiled_at = self._unfiled_at, None
        grid = self.logic.session_runtime.spatial_grid
        if not waiting or grid is None or getattr(grid, 'populations', None) != at:
            return len(waiting)
        built = {id(b) for b in self._model_collision_brushes}
        waiting = [b for b in waiting if id(b) in built]
        if waiting and not grid.add_static(waiting):
            grid.populate(self.world_collision_brushes())
        return len(waiting)

    def mark_dirty(self):
        self._dirty = True

    def rebuild_if_dirty(self) -> bool:
        if not self._dirty:
            return False
        self._dirty = False
        logic = self.logic
        with logic.session_runtime.monster_lock:
            logic.world_runtime.notify_authored_visibility_changed()
        return True

    def angled_brush_is_solid(self, brush):
        """Which angled brushes get solid mesh collision.

        Mirrors the player's own collision-skip logic (hidden / water / fog /
        trigger volumes are non-solid) and excludes movers/doors, which keep
        their existing dynamic AABB path.  Non-solid angled brushes simply fall
        through to the default AABB handling — a water/trigger volume never
        blocks the player, angled or not.
        """
        logic = self.logic
        if brush.get('hidden') or brush.get('is_fog'):
            return False
        if is_water_brush(brush):
            return False
        if brush.get('operation') == 'subtract':
            return False
        if brush.get('is_mover') or brush.get('is_door'):
            return False
        if brush.get('is_trigger') or brush.get('is_gravity_volume'):
            return False
        # A curve's own brush never collides: a solid curve's rough mesh
        # does, as a proxy (build_curve_collision_brushes).
        if is_curve_brush(brush):
            return False
        return True


    def prepare_angled_brush_collision(self):
        """Attach swept-mesh collision to angled (clipped/convex) brushes.

        Angled brushes carry a ``geometry`` plane set instead of a plain box, so
        they can't collide as an AABB.  Here we bake each solid angled brush into
        world-space collision triangles and flag it ``_collision_mode='mesh'`` —
        the exact format the player's collide-and-slide path already uses for
        models — so ramps and wedges collide correctly and you can walk up
        slopes.  Box brushes are left untouched and keep the fast AABB path.

        Runs at play start; results are private keys stripped on save.
        """
        logic = self.logic
        count = 0
        for brush in logic.editor_state.brushes:
            if not brush_has_geometry(brush):
                continue
            if not self.angled_brush_is_solid(brush):
                # Ensure a previously-solid brush that became non-solid loses
                # its stale mesh flag.
                self.clear_brush_collision(brush)
                continue
            if build_collision_mesh(brush):
                count += 1
            else:
                # Degenerate geometry — fall back to AABB rather than break.
                self.clear_brush_collision(brush)
        if count:
            debug_log("Collision", f"Prepared mesh collision for {count} angled brush(es)")
        return count

    #: What build_collision_mesh attaches, and all a revert may remove. The
    #: rest of GEO_RUNTIME_KEYS is the brush's geometry identity and cache:
    #: popping ``_geo_epoch`` gave every angled brush a new epoch behind the
    #: render tables' back at each play start/stop, so their rows held stale
    #: records and every convex shape was re-derived.
    _COLLISION_KEYS = ('_collision_mode', '_mesh_triangles', '_mesh_bounds',
                       '_mesh_planes')


    @staticmethod
    def clear_brush_collision(brush):
        """Strip runtime mesh-collision keys so the brush reverts to AABB."""
        for k in COLLISION_KEYS:
            brush.pop(k, None)


    def clear_angled_brush_collision(self):
        logic = self.logic
        """Remove play-time mesh-collision data from all angled brushes."""
        for brush in logic.editor_state.brushes:
            if brush_has_geometry(brush):
                self.clear_brush_collision(brush)


    def build_curve_collision_brushes(self, curves=None):
        """A proxy for each solid curve (Collision on): its rough triangle
        mesh in the world (``patch_geometry.collision_triangles``), shaped as
        a Prop's Mesh collision (build_model_collision_brushes), so the
        player, physics, the grid, bots and ``showcollision`` take it as
        they take a model's. The curve's own brush stays out of the solid
        world (``constants.is_curve_brush``)."""
        from . import patch_geometry
        source = self.logic.editor_state.brushes if curves is None else curves
        proxies = []
        for curve in source:
            if not patch_geometry.is_curve(curve) or not patch_geometry.collides(curve):
                continue
            if (curve.get('hidden') or curve.get('authored_hidden')
                    or curve.get('operation') == 'subtract'):
                continue
            try:
                verts, normals = patch_geometry.collision_triangles(curve)
            except Exception as exc:            # a malformed grid: no collision
                debug_log("Collision", f"Curve collision skipped: {exc}")
                continue
            if not len(verts):
                continue
            triangles = [(tuple(map(tuple, tri)), tuple(normal))
                         for tri, normal in zip(verts.tolist(), normals.tolist())]
            lo = verts.reshape(-1, 3).min(axis=0)
            hi = verts.reshape(-1, 3).max(axis=0)
            proxies.append({
                'pos': ((lo + hi) * 0.5).tolist(),
                'size': [1, 1, 1],
                'hidden': False,
                'is_trigger': False,
                'is_mover': False,
                'is_door': False,
                'is_water': False,
                'is_fog': False,
                '_model_collision': True,
                '_curve_collision': curve,
                '_physics_entity': None,
                '_physics_body': False,
                '_body_local': None,
                '_passes_through': False,
                '_collision_mode': 'mesh',
                '_mesh_triangles': triangles,
                '_mesh_bounds': (lo.tolist(), hi.tolist()),
                '_mesh_arrays': (triangles, verts, normals),
            })
        return proxies

    def world_collision_brushes(self, models=True):
        """Everything static the world collides with: the map's brushes,
        the solid curves' mesh proxies and (*models*) the props' collision."""
        logic = self.logic
        brushes = logic.editor_state.brushes + self._curve_collision_brushes
        return brushes + self._model_collision_brushes if models else brushes

    def _bodies_of(self, model_brushes):
        """The collision entries Soma simulates: the physics models' among
        *model_brushes*, and the brushes made prop_physics."""
        return [b for b in model_brushes if b.get('_physics_body')] + list(self._physics_brushes)

    def prepare_physics_brushes(self):
        """Make the brushes made prop_physics bodies for the play session
        that starts (:func:`engine.physics.brush_body.prepare`): with physics
        on, each is left to Soma -- out of the static world -- and drawn
        where its body is. With physics off it stays the scenery it is in
        the editor. After the angled-brush bake (a clipped one's Mesh
        collision is its baked faces). Returns them."""
        from .physics import brush_body
        from .brush_kinds import playable
        self.release_physics_brushes()
        logic = self.logic
        if not logic.session_runtime.physics_enabled:
            return []
        # A prop_physics that is also a kind it excludes (a trigger, mover,
        # door, water, fog or gravity volume: engine.brush_kinds) -- set since
        # the map loaded -- stays scenery rather than two things at once.
        self._physics_brushes = [
            brush_body.prepare(brush) for brush in logic.editor_state.brushes
            if brush_body.is_physics_brush(brush) and not brush.get('hidden')
            and playable(brush)]
        return self._physics_brushes

    def release_physics_brushes(self):
        """The play session is over: the physics brushes are plain brushes
        where they were authored again (their runtime transforms went with
        the physics world), drawn there."""
        from .change_journal import moved
        from .physics import brush_body
        for brush in self._physics_brushes:
            brush_body.release(brush)
            brush.pop('_aabb_runtime', None)
            brush.pop('_aabb_sig', None)
            moved(brush)
        self._physics_brushes = []

    def build_model_collision_brushes(self, things=None):
        """Create collision data for model entities.

        Props choose AABB (the default) or Mesh collision. A
        non-zero collision_size always overrides the shape choice with a
        custom AABB.

        *things* limits the build to those entities (:meth:`sync_things`);
        by default every entity in the scene is built.
        """
        logic = self.logic
        model_collision_enabled = self.model_collision_enabled
        brushes = []
        if not logic.session_runtime.play_mode:
            self.forget_model_files()       # the editor: a file may have changed
        if things is None:
            things = logic.editor_state.things

        physics_on = bool(getattr(logic.session_runtime, 'physics_enabled', True))
        # Props whose collision is being edited: its pieces are brushes in
        # the scene (engine.collision_file), which collide in its place.
        from .collision_file import PIECE_KEY
        edited = {b.get(PIECE_KEY) for b in (logic.editor_state.brushes or ())
                  if isinstance(b, dict) and b.get(PIECE_KEY)}
        explosions = getattr(logic, 'explosion_runtime', None)
        exploded = explosions.exploded if explosions is not None else {}
        deferred = self._deferred_models
        for thing in things:
            props = getattr(thing, 'properties', {})
            if not props.get('model_path'):
                continue
            if deferred and id(thing) in deferred:
                continue            # not built until it is needed
            if exploded and id(thing) in exploded and id(thing) not in explosions.husks:
                continue            # blown up this session: nothing there
            # With physics switched off for the session nothing is a body: a
            # prop_physics collides as the scenery it otherwise is. Only a
            # prop_physics is ever a body: a Prop never has physics.
            physics_enabled = (physics_on and props.get('type') == 'prop_physics'
                               and bool(props.get('physics_enabled', True)))
            if not model_collision_enabled and not physics_enabled:
                continue
            if props.get('no_collision', False) and not physics_enabled:
                continue

            pos = getattr(thing, 'pos', [0, 0, 0])
            if hasattr(pos, 'x'):
                pos = [pos.x, pos.y, pos.z]
            else:
                pos = list(pos)

            scale = props.get('scale', 1.0)
            if isinstance(scale, (int, float)):
                scale = [scale, scale, scale]
            else:
                scale = list(scale)
            if (len(pos) < 3 or len(scale) < 3
                    or not all(math.isfinite(float(v)) for v in pos[:3])
                    or not all(math.isfinite(float(v)) for v in scale[:3])):
                debug_log("Collision", f"Skipping model with non-finite transform: {props.get('model_path', '')}")
                continue

            rot = props.get('rotation', [0, 0, 0])
            is_physics_body = physics_enabled
            # A body that collides with nothing is here for the physics alone
            # (a Prop record that never collided, now a prop_physics): to
            # shots, projectiles and every other wall test it is not there.
            passes_through = physics_enabled and bool(props.get('no_collision', False))
            # Two shapes, both taken from the model: AABB (the compatibility
            # default for existing Prop records, and the Ball/Barrel presets)
            # or Mesh (the model's actual triangles). Newly placed generic
            # models are assigned Mesh by Prop.for_model(). 'auto', which older
            # maps hold, remains AABB.
            collision_shape = str(
                props.get('collision_shape', 'aabb')
            ).lower()
            if collision_shape not in ('mesh', 'simple'):
                collision_shape = 'aabb'
            if (collision_shape == 'simple' and not is_physics_body
                    and str(props.get('id') or '') in edited):
                continue            # its pieces' brushes collide instead

            # A non-zero explicit collision_size always forces a custom AABB.
            collision_size = props.get('collision_size')
            has_collision_size = (
                isinstance(collision_size, (list, tuple))
                and len(collision_size) == 3
                and any(float(v) != 0.0 for v in collision_size)            )

            if has_collision_size:
                size = list(collision_size)
                if is_physics_body:
                    body_local = ([0.0, 0.0, 0.0], [abs(float(v)) * 0.5 for v in size])
                brushes.append({
                    'pos': pos,
                    'size': size,
                    'hidden': False,
                    'is_trigger': False,
                    'is_mover': False,
                    'is_door': False,
                    'is_water': False,
                    'is_fog': False,
                    '_model_collision': True,
                    '_physics_entity': thing,
                    '_physics_body': is_physics_body,
                    '_body_local': body_local if is_physics_body else None,
                    '_passes_through': passes_through,
                    '_collision_mode': 'aabb',
                })
                continue

            # A Prop drawn as a sprite has no model-shaped collision.
            # ``model_path`` alone decides whether this loop looks at a Thing,
            # which is right for a Model entity but wrong for a Prop: a Prop
            # keeps its mesh path when its representation is switched back to
            # Billboard, and would otherwise collide as a mesh nobody can see.
            # An explicit collision_size still applies -- that is authored for
            # the entity, not derived from the model -- and is handled above.
            if str(props.get('render_mode', 'model')).lower() == 'billboard':
                continue

            model_path = model_file_path(props.get('model_path', ''))
            # A body's own box, turned with it by physics.
            body_local = (body_local_box(self.compute_model_bounds(model_path), scale)
                          if is_physics_body else None)

            # Explicit AABB mode skips mesh loading and always uses the model's
            # scaled bounds. This is useful for barrels, bricks and other props
            # where a stable box is preferable to triangle-level collision.
            if collision_shape == 'aabb':
                # The box encloses the model as drawn, rotation included: a
                # long model turned 90 degrees swaps its X and Z extents.
                aabb_pos, size = model_world_box(
                    self.compute_model_bounds(model_path), pos, rot, scale
                )

                if not all(math.isfinite(float(v)) for v in size + aabb_pos):
                    debug_log("Collision", f"Skipping model with invalid AABB bounds: {model_path}")
                    continue
                brushes.append({
                    'pos': aabb_pos,
                    'size': size,
                    'hidden': False,
                    'is_trigger': False,
                    'is_mover': False,
                    'is_door': False,
                    'is_water': False,
                    'is_fog': False,
                    '_model_collision': True,
                    '_physics_entity': thing,
                    '_physics_body': is_physics_body,
                    '_body_local': body_local if is_physics_body else None,
                    '_passes_through': passes_through,
                    '_collision_mode': 'aabb',
                })
                continue

            # Mesh: the model's own triangles. A model that cannot give any
            # (an unreadable file, an unsupported format) falls back to the
            # box below.
            mesh_tris = self._placed_mesh(thing, model_path, pos, scale, rot,
                                          simple=collision_shape == 'simple')
            if mesh_tris and collision_shape in ('mesh', 'simple'):
                brushes.append({
                    'pos': pos,
                    'size': [1, 1, 1],
                    'hidden': False,
                    'is_trigger': False,
                    'is_mover': False,
                    'is_door': False,
                    'is_water': False,
                    'is_fog': False,
                    '_model_collision': True,
                    '_physics_entity': thing,
                    '_physics_body': is_physics_body,
                    '_body_local': body_local if is_physics_body else None,
                    '_passes_through': passes_through,
                    '_collision_mode': 'mesh',
                    '_mesh_triangles': mesh_tris,
                    '_mesh_bounds': self.compute_mesh_bounds(mesh_tris),
                    # Simplified pieces, not the model's own triangles: the
                    # collision overlay draws their outlines.
                    '_collision_simple': (collision_shape == 'simple'
                                          and self.simple_mesh(model_path) is not None),
                })
                built, self._built_mesh = self._built_mesh, None
                if built is not None and built[0] is mesh_tris:
                    # The arrays the list was made from, where
                    # brush_placement keeps a mesh proxy's.
                    brushes[-1]['_mesh_arrays'] = built
                continue

            # Fallback for Automatic/Mesh when the model has no CPU collision
            # mesh (for example OBJ today).
            aabb_pos, size = model_world_box(
                self.compute_model_bounds(model_path), pos, rot, scale
            )

            if not all(math.isfinite(float(v)) for v in size + aabb_pos):
                debug_log("Collision", f"Skipping model with invalid AABB fallback: {model_path}")
                continue
            brushes.append({
                'pos': aabb_pos,
                'size': size,
                'hidden': False,
                'is_trigger': False,
                'is_mover': False,
                'is_door': False,
                'is_water': False,
                'is_fog': False,
                '_model_collision': True,
                '_physics_entity': thing,
                '_physics_body': is_physics_body,
                '_body_local': body_local if is_physics_body else None,
                '_passes_through': passes_through,
                '_collision_mode': 'aabb',
            })

        return brushes


    def forget_model_files(self):
        """Drop what was read from model files (:meth:`_model_file_mesh`,
        :meth:`compute_model_bounds`). They are kept for a Play session, in
        which a model file does not change; outside one, each build reads
        them afresh."""
        self._model_file_meshes = {}
        self._model_file_bounds = {}
        self._built_mesh = None
        self._placed_meshes = {}
        # What was read ahead went into the caches just dropped.
        self.stop_reading_ahead()

    def simple_mesh(self, model_path):
        """A model's simplified collision (engine.collision_simplify) in its
        own space: its collision file's pieces, else the generated pieces
        when they can stand in for it (``SimpleMesh.usable``), else None --
        a Simplified Prop then collides as its model's own triangles."""
        return self.simple_collision(model_path)[0]

    def simple_collision(self, model_path):
        """``(mesh, source, candidate)`` for *model_path*: *mesh* as
        :meth:`simple_mesh` gives it; *source* 'file' (its collision file),
        'generated', 'unusable' (generated, but it would bury a walkable
        surface: the model's own triangles collide instead) or 'none' (no
        simpler mesh, or no model to read); *candidate* the mesh read or
        generated even when unusable (what Edit starts from), or None.

        Read or generated once per version of the model file and of its
        collision file, whatever :meth:`forget_model_files` drops:
        generating one is too slow to repeat on every rebuild of the
        editor's collision."""
        from .asset_archives import asset_stamp
        from .collision_file import collision_path, resolved_model_path
        model_path = model_file_path(model_path)
        if not model_path:
            return None, 'none', None
        key = (model_path, asset_stamp(resolved_model_path(model_path)),
               asset_stamp(collision_path(model_path)))
        found = _SIMPLE_MESHES.get(key)
        if found is None:
            found = self._read_simple_mesh(model_path)
            _cache_put(_SIMPLE_MESHES, _SIMPLE_MESH_LIMIT, key, found)
        return found

    def _read_simple_mesh(self, model_path):
        from .collision_file import load_pieces, pieces_mesh
        from .collision_simplify import simplify
        try:
            pieces = load_pieces(model_path)
            if pieces:
                mesh = pieces_mesh(pieces)
                if mesh is not None:
                    return mesh, 'file', mesh
            model = self._model_file_mesh(model_path)
            if model is None:
                return None, 'none', None
            simple = simplify(*model)
            if simple is None:
                return None, 'none', None
            if simple.usable:
                return simple, 'generated', simple
            return None, 'unusable', simple
        except Exception as exc:                     # reported, not fatal
            debug_log("Collision", f"No simplified collision for {model_path}: {exc}")
            return None, 'none', None

    def _placed_mesh(self, thing, model_path, pos, scale, rot, simple=False):
        """:meth:`compute_model_collision_mesh` for *thing*, kept while it
        stays where it is: the rebuild that follows an entity coming or going
        (:meth:`sync_bodies` -- a barrel exploding, a plugin's spawn) makes
        new proxies for every model, but only what moved needs new triangles.
        """
        local = self.simple_mesh(model_path) if simple else None
        placed = (model_path, tuple(pos), tuple(scale), tuple(rot), id(local))
        kept = self._placed_meshes.get(id(thing))
        if kept is not None and kept[0] is thing and kept[1] == placed:
            self._built_mesh = kept[3]
            return kept[2]
        if local is None:
            mesh_tris = self.compute_model_collision_mesh(model_path, pos, scale, rot)
        else:
            mesh_tris = self.compute_model_collision_mesh(model_path, pos, scale, rot,
                                                          mesh=local)
        built = self._built_mesh
        if built is None or built[0] is not mesh_tris:
            built = None
        self._placed_meshes[id(thing)] = (thing, placed, mesh_tris, built)
        return mesh_tris

    def _model_file_mesh(self, model_path):
        """A model file's collision geometry in its own space:
        ``(vertices (n, 3) float64, triangles (m, 3) int64)``, or None.

        Read and parsed once per model file, not once per Prop that uses it:
        forty chairs placed from the Asset Browser are one file. Uses the
        loaders' CPU side only (no OpenGL calls), so it is safe on the logic
        thread.
        """
        model_path = model_file_path(model_path)
        cache = self._model_file_meshes
        if model_path in cache:
            return cache[model_path]
        mesh = cache[model_path] = self._kept_model_mesh(model_path)
        return mesh

    def _kept_model_mesh(self, model_path):
        """:meth:`_read_model_file_mesh`, kept between builds and play
        sessions for each version of the file (``_MODEL_MESHES``)."""
        global _model_mesh_bytes
        if getattr(self.logic, 'package', None):
            return self._read_model_file_mesh(model_path)
        from .asset_archives import asset_stamp
        from .collision_file import resolved_model_path
        key = (model_path, asset_stamp(resolved_model_path(model_path)))
        found = _MODEL_MESHES.get(key, _MISSING)
        if found is not _MISSING:
            return found
        found = self._read_model_file_mesh(model_path)
        size = _mesh_bytes(found)
        with _CACHE_LOCK:
            for old in _drop_old_versions(_MODEL_MESHES, key):
                _model_mesh_bytes -= _mesh_bytes(old)
            while _MODEL_MESHES and (len(_MODEL_MESHES) >= _MODEL_MESH_LIMIT
                                     or _model_mesh_bytes + size > _MODEL_MESH_BYTES):
                _model_mesh_bytes -= _mesh_bytes(_MODEL_MESHES.pop(next(iter(_MODEL_MESHES))))
            if key not in _MODEL_MESHES:
                _MODEL_MESHES[key] = found
                _model_mesh_bytes += size
        return found

    def _read_model_file_mesh(self, model_path):
        logic = self.logic
        from engine.asset_archives import asset_exists
        full_path = os.path.join('assets', 'models', model_path)
        if not asset_exists(full_path):
            full_path = model_path
        package = getattr(logic, 'package', None)
        if not package and not asset_exists(full_path):
            from engine.missing_files import model_report_path, report_missing
            report_missing(model_report_path(model_path), 'model', 'collision')
            return None

        ext = os.path.splitext(model_path)[1].lower()
        if ext not in ('.glb', '.obj'):
            return None

        from .model_source import load_model
        if ext == '.obj':
            # CPU geometry only: the OpenGL-backed OBJ model is not made
            # on the logic thread. The same origin repair the drawn model
            # and its bounds get (compute_model_bounds), then each face
            # as a fan of triangles.
            from .obj_loader import OBJLoader, obj_collision_mesh
            # Positions and faces only, parsed in bulk (engine.obj_loader
            # .obj_collision_mesh): what the full loader gives, at a third of
            # the time; the full loader for what only it reads the same way.
            quick = None if package else obj_collision_mesh(full_path)
            if quick is not None:
                source = quick[0].astype(np.float32)
                all_tris = quick[1]
            else:
                loader = OBJLoader()
                if package:
                    loader = load_model(model_path, package)
                if loader is None or (not package and not loader.load(full_path)):
                    debug_log("Collision", f"OBJLoader failed to load {model_path}")
                    return None
                source = np.asarray(loader.vertices, dtype=np.float32)
                all_tris = None
            if source.size == 0:
                return None
            source_min, source_max = source.min(axis=0), source.max(axis=0)
            centre = (source_min + source_max) * 0.5
            threshold = np.maximum((source_max - source_min) * 2.0, 2.0)
            all_verts = source - np.where(np.abs(centre) > threshold, centre, 0.0)
            if all_tris is None:
                all_tris = []
                for face in loader.faces:
                    corners = [c[0] for c in face['vertices']]
                    for k in range(1, len(corners) - 1):
                        all_tris.append((corners[0], corners[k], corners[k + 1]))
        else:
            # GLBLoader is pure file I/O + JSON parsing — zero OpenGL calls.
            from .glb_loader import GLBLoader

            loader = GLBLoader()
            loader._filepath_hint = full_path
            if package:
                loader = load_model(model_path, package)
            if loader is None or (not package and not loader.load(full_path)):
                debug_log("Collision", f"GLBLoader failed to load {model_path}")
                return None

            all_verts = loader.get_flattened_vertices()   # list of (x, y, z)
            all_tris  = loader.get_flattened_triangles()  # list of (i0, i1, i2)

        if len(all_verts) == 0 or len(all_tris) == 0:
            debug_log("Collision", f"No geometry in {model_path}")
            return None
        vertices = np.asarray(all_verts, dtype=np.float64).reshape(-1, 3)
        triangles = np.asarray(all_tris, dtype=np.int64).reshape(-1, 3)
        # A triangle naming a vertex that is not there is no surface.
        triangles = triangles[((triangles >= 0) & (triangles < len(vertices))).all(axis=1)]
        return vertices, triangles

    def compute_model_collision_mesh(self, model_path, world_pos, scale, rotation,
                                     mesh=None):
        """A model's world-space triangles for collision:
        ``[((v0, v1, v2), normal)]``, or None when the file gives none.

        The file's geometry comes from :meth:`_model_file_mesh` -- or is
        *mesh* ``(vertices, triangles)`` in the model's space, when given (a
        simplified mesh, :meth:`simple_mesh`); here it is put where this
        Prop is (the renderer's own transform) and each triangle is given
        its face normal, in bulk.
        """
        if not model_path:
            return None
        try:
            if mesh is None:
                mesh = self._model_file_mesh(model_path)
            if mesh is None:
                return None
            vertices, triangles = mesh

            # Model space to world space with the renderer's own transform.
            basis = model_basis(rotation, scale)
            world = vertices @ basis.T + np.asarray(world_pos[:3], dtype=np.float64)
            corners = world[triangles]                              # (m, 3, 3)

            # Face normals from the world-space edge vectors.
            e1 = corners[:, 1] - corners[:, 0]
            e2 = corners[:, 2] - corners[:, 0]
            nx = e1[:, 1] * e2[:, 2] - e1[:, 2] * e2[:, 1]
            ny = e1[:, 2] * e2[:, 0] - e1[:, 0] * e2[:, 2]
            nz = e1[:, 0] * e2[:, 1] - e1[:, 1] * e2[:, 0]
            with np.errstate(over='ignore', invalid='ignore'):
                length = np.sqrt(nx * nx + ny * ny + nz * nz)
                # Zero-area faces cannot define collision surfaces. Do not
                # publish a degenerate triangle with a fake normal.
                sound = np.isfinite(length) & (length > 1e-8)
            if not sound.any():
                return None
            length = length[sound]
            normals = np.stack((nx[sound] / length, ny[sound] / length,
                                nz[sound] / length), axis=1)
            corners = corners[sound]
            # The list every collision pass walks, made in two conversions
            # (as a turned mesh's is, brush_placement._turned_mesh), and the
            # arrays it came from, kept for the proxy built from it.
            world_tris = list(zip(corners.tolist(), normals.tolist()))
            self._built_mesh = (world_tris, corners, normals)

            debug_log("Collision", f"Built {len(world_tris)} mesh-collision tris for {model_path}")
            return world_tris

        except Exception as e:
            debug_log("Collision", f"Failed to build mesh collision for {model_path}: {e}")
            return None


    def compute_mesh_bounds(self, mesh_tris):
        """Compute AABB from mesh triangles for broad-phase culling."""
        if not mesh_tris:
            return None
        built = self._built_mesh
        if built is not None and built[0] is mesh_tris:
            points = built[1].reshape(-1, 3)
        else:
            points = np.asarray([tri for tri, _normal in mesh_tris],
                                dtype=np.float64).reshape(-1, 3)
        return (points.min(axis=0).tolist(), points.max(axis=0).tolist())


    def compute_model_bounds(self, model_path):
        """Axis-aligned bounds of a model file: ``(min, max)`` or None. Read
        once per file (:meth:`forget_model_files`)."""
        model_path = model_file_path(model_path)
        if not model_path:
            return None
        cache = self._model_file_bounds
        if model_path not in cache:
            cache[model_path] = self._kept_model_bounds(model_path)
        return cache[model_path]

    def _kept_model_bounds(self, model_path):
        """:meth:`_read_model_bounds`, kept between play sessions for each
        version of the file (as simplified meshes are, :meth:`simple_collision`):
        a large map's first build in a session reads a few hundred models."""
        if getattr(self.logic, 'package', None):
            return self._read_model_bounds(model_path)
        from .asset_archives import asset_stamp
        from .collision_file import resolved_model_path
        key = (model_path, asset_stamp(resolved_model_path(model_path)))
        if key in _MODEL_BOUNDS:
            return _MODEL_BOUNDS[key]
        found = self._read_model_bounds(model_path)
        _cache_put(_MODEL_BOUNDS, _MODEL_BOUNDS_LIMIT, key, found)
        return found

    def _read_model_bounds(self, model_path):
        logic = self.logic

        from engine.asset_archives import asset_exists
        full_path = os.path.join('assets', 'models', model_path)
        if not asset_exists(full_path):
            full_path = model_path
        package = getattr(logic, 'package', None)
        if not package and not asset_exists(full_path):
            from engine.missing_files import model_report_path, report_missing
            report_missing(model_report_path(model_path), 'model', 'collision')
            return None

        ext = os.path.splitext(model_path)[1].lower()
        try:
            if ext == '.glb':
                from .glb_loader import GLBLoader
                loader = GLBLoader()
                loader._filepath_hint = full_path
                from .model_source import load_model
                if package:
                    loader = load_model(model_path, package)
                if loader is not None and (package or loader.load(full_path)):
                    verts = loader.get_flattened_vertices()
                else:
                    verts = None
            elif ext == '.obj':
                # OBJ collision only needs CPU geometry.  Do not instantiate the
                # OpenGL-backed OBJ model on the logic thread.
                from .obj_loader import OBJLoader, obj_vertices
                # Only the vertices are wanted: read without parsing the
                # faces and materials, else by the full loader.
                source_vertices = None if package else obj_vertices(full_path)
                if source_vertices is None:
                    loader = OBJLoader()
                    from .model_source import load_model
                    if package:
                        loader = load_model(model_path, package)
                    if loader is not None and (package or loader.load(full_path)):
                        source_vertices = loader.vertices
                if source_vertices is not None:
                    source_vertices = np.asarray(source_vertices, dtype=np.float32).reshape(-1, 3)
                    if source_vertices.size == 0:
                        verts = None
                    else:
                        source_min = source_vertices.min(axis=0)
                        source_max = source_vertices.max(axis=0)
                        source_centre = (source_min + source_max) * 0.5
                        half_extent = (source_max - source_min) * 0.5
                        threshold = np.maximum(half_extent * 4.0, 2.0)
                        offset = np.where(
                            np.abs(source_centre) > threshold,
                            source_centre,
                            0.0,
                        ).astype(np.float32)
                        verts = source_vertices - offset
                else:
                    verts = None
            else:
                return None

            if verts is not None and len(verts):
                values = np.asarray(verts, dtype=np.float64)
                if (values.ndim != 2 or values.shape[1] < 3
                        or not np.isfinite(values[:, :3]).all()):
                    debug_log("Collision", f"Non-finite model vertices in {model_path}")
                    return None
                min_v = values[:, :3].min(axis=0).tolist()
                max_v = values[:, :3].max(axis=0).tolist()
                if not all(math.isfinite(v) for v in min_v + max_v):
                    debug_log("Collision", f"Non-finite model bounds in {model_path}")
                    return None
                return min_v, max_v
        except Exception as e:
            debug_log("Collision", f"Failed to compute {ext.upper()} bounds for {model_path}: {e}")
        return None


    def toggle_model_collision(self, enabled: bool = None) -> bool:
        """Toggle model collision on/off. If enabled is None, flip current state.
        Returns the new state. Works in both play mode and editor mode.

        Called from the UI thread (F6, showcollision): it repopulates the
        session's spatial grid and rebuilds its physics, which the logic tick
        and the monster AI read, so it holds the tick lock and then the
        monster lock -- the engine's lock order -- for the whole change.
        """
        logic = self.logic
        session = logic.session_runtime
        with logic._tick_lock, session.monster_lock:
            return self._toggle_model_collision_locked(enabled)

    def _toggle_model_collision_locked(self, enabled):
        logic = self.logic
        if enabled is None:
            self.model_collision_enabled = not self.model_collision_enabled
        else:
            self.model_collision_enabled = bool(enabled)

        # Rebuild collision brushes in both play mode and editor mode
        # (editor mode uses them for visualization via showcollision command)
        if self.model_collision_enabled:
            self._model_collision_brushes = self.build_model_collision_brushes()
            self._physics_body_brushes = self._bodies_of(self._model_collision_brushes)
            if logic.session_runtime.play_mode:
                self.carry_moving_models()
            if logic.session_runtime.play_mode and logic.session_runtime.spatial_grid is not None:
                logic.session_runtime.spatial_grid.populate(self.world_collision_brushes())
                if logic.session_runtime.physics_world is not None:
                    logic.session_runtime.physics_world.rebuild(self._physics_body_brushes)
        else:
            self._model_collision_brushes = []
            if logic.session_runtime.play_mode:
                self.carry_moving_models()
            if logic.session_runtime.play_mode and logic.session_runtime.spatial_grid is not None:
                logic.session_runtime.spatial_grid.populate(self.world_collision_brushes(models=False))
                if logic.session_runtime.physics_world is not None:
                    logic.session_runtime.physics_world.rebuild(self._physics_body_brushes)
        self.refresh_collision_brushes_cache()

        return self.model_collision_enabled


    def sync_bodies(self):
        """Entities came or went while the session runs (a plugin spawned or
        despawned one): rebuild the model collision brushes, and give the
        physics engine the bodies that are new and take away those that are
        gone -- the rest carry on exactly as they are.

        Solid scenery among them is in the spatial grid, which is repopulated
        only if that changed; a physics Prop is a body, not a grid brush.
        """
        logic = self.logic
        session = logic.session_runtime
        if not session.play_mode:
            return
        before_bodies = {id(b.get('_physics_entity')): b for b in self._physics_body_brushes}
        before_scenery = {id(b.get('_physics_entity'))
                          for b in self._model_collision_brushes
                          if not b.get('_physics_body')}
        self._model_collision_brushes = (
            self.build_model_collision_brushes() if self.model_collision_enabled else [])
        self._physics_body_brushes = self._bodies_of(self._model_collision_brushes)
        scenery = {id(b.get('_physics_entity')) for b in self._model_collision_brushes
                   if not b.get('_physics_body')}
        # A carried or turning model's proxy is new too, and only the new one
        # is carried:
        # the grid must hold it instead of the old one.
        carried = self.carry_moving_models()
        if (scenery != before_scenery or carried) and session.spatial_grid is not None:
            session.spatial_grid.populate(
                self.world_collision_brushes())
        physics = session.physics_world
        if physics is not None:
            now = {id(b.get('_physics_entity')): b for b in self._physics_body_brushes}
            for key, brush in before_bodies.items():
                if key not in now:
                    physics.remove_body(brush.get('_physics_entity'))
            for key, brush in now.items():
                if key not in before_bodies:
                    physics.add_body(brush)
        self.refresh_collision_brushes_cache()

    def sync_things(self, present=(), gone=(), file=True, fresh=False):
        """:meth:`sync_bodies` for the named entities only.

        *present* came into the scene or changed what they collide as (a
        barrel blown up, a husk expiring); *gone* left it. Only their proxies
        are rebuilt, and only their physics bodies added or removed: every
        other model keeps its proxy and body as they are. Rebuilding every
        model's proxy (mesh bounds included) for one barrel cost over half a
        second on a map of a few thousand props.

        The spatial grid is repopulated only when a scenery proxy (not a
        physics body) came or went, which a barrel with physics on never is.
        """
        logic = self.logic
        session = logic.session_runtime
        if not session.play_mode:
            return
        present = list(present)
        keys = {id(thing) for thing in present}
        keys.update(id(thing) for thing in gone)
        if not keys:
            return
        old, kept = [], []
        if fresh and not gone:
            # *present* never had collision built (a deferred build): there
            # is nothing of theirs to find among the proxies.
            kept = self._model_collision_brushes
        else:
            for brush in self._model_collision_brushes:
                (old if id(brush.get('_physics_entity')) in keys else kept).append(brush)
        if not old and not present:
            return
        # As sync_bodies: with model collision off there are no proxies.
        new = (self.build_model_collision_brushes(present)
               if present and self.model_collision_enabled else [])
        self._model_collision_brushes = kept + new
        changed_bodies = any(b.get('_physics_body') for b in old) or any(
            b.get('_physics_body') for b in new)
        if changed_bodies:
            self._physics_body_brushes = self._bodies_of(self._model_collision_brushes)
        scenery_gone = any(not b.get('_physics_body') for b in old)
        scenery_new = [b for b in new if not b.get('_physics_body')]
        if scenery_gone or scenery_new:
            # The grid has no removal of its own, and a carried proxy must be
            # handed to its group: either repopulates. Proxies that only
            # came (a streamed-in cell's props) are added to it.
            if scenery_gone or self._would_carry(scenery_new):
                carried = self.carry_moving_models()
            else:
                carried = False     # what is carried already is unchanged
            grid = session.spatial_grid
            if grid is not None:
                if scenery_gone or carried or self._unfiled:
                    if not file and not scenery_gone and not carried:
                        self._unfiled.extend(scenery_new)
                    else:
                        self._unfiled, self._unfiled_at = [], None
                        grid.populate(self.world_collision_brushes())
                elif not file:
                    self._unfiled = scenery_new
                    self._unfiled_at = getattr(grid, 'populations', None)
                elif not grid.add_static(scenery_new):
                    grid.populate(self.world_collision_brushes())
        physics = session.physics_world
        if physics is not None and changed_bodies:
            before = {id(b.get('_physics_entity')): b for b in old if b.get('_physics_body')}
            after = {id(b.get('_physics_entity')): b for b in new if b.get('_physics_body')}
            for key, brush in before.items():
                if key not in after:
                    physics.remove_body(brush.get('_physics_entity'))
            added = [brush for key, brush in after.items() if key not in before]
            add_many = getattr(physics, 'add_bodies', None)
            if add_many is not None and len(added) > 1:
                add_many(added)
            else:
                for brush in added:
                    physics.add_body(brush)
        self.refresh_collision_brushes_cache()

    def _would_carry(self, proxies):
        groups = getattr(getattr(self.logic, 'mover_runtime', None), 'groups', None)
        would = getattr(groups, 'would_carry', None)
        return True if would is None else would(proxies)

    def carry_moving_models(self):
        """Hand the model collision proxies just built to the brush groups,
        which move those of solid models riding a group's mover or door, or
        turning about their own axis (Rotate), where the model is drawn
        (engine.logic_groups.CarriedModels). In play, before the spatial grid
        is populated with them; whether any is carried (or was)."""
        groups = getattr(getattr(self.logic, 'mover_runtime', None), 'groups', None)
        if groups is None:
            return False
        return groups.carry_models(self._model_collision_brushes)

    def refresh_collision_brushes_cache(self):
        """Recompute the combined static+model collision brush list.

        PERF: `logic.editor_state.brushes + self._model_collision_brushes` was previously
        rebuilt (a full list concatenation) every single tick — and, worse,
        once per active projectile per tick. Both collections only change
        here (model-collision toggle, play-mode enter/exit), so cache the
        concatenation and reuse it from the hot paths instead.
        """
        logic = self.logic
        self._collision_brushes_cache = self.world_collision_brushes()
        self._collision_rows = None

    #: Brushes the collision cache must hold before a whole-cache walk (the
    #: hitscan, the small-swarm projectile wall test) is run as one NumPy
    #: query over :class:`CollisionRows` instead of a Python loop.
    #:
    #: The walk never exits early -- it must see every brush to find the
    #: nearest -- so it costs about 2 us a brush; the query is a fixed ~21 us
    #: of NumPy dispatch until the rows get long. One pellet's brush pass, 200
    #: rays, best of 7:
    #:
    #: =======  =========  ========
    #: brushes  scalar us  dense us
    #: =======  =========  ========
    #:       4        8.2      20.5
    #:       8       16.4      21.5
    #:      16       32.3      21.4
    #:      64      130.2      20.8
    #:     256      552.4      23.4
    #:    3600     7718.4      59.4
    #: =======  =========  ========
    #:
    #: Both answer identically, so this is purely a speed knob; zero means
    #: always dense. Re-measure with
    #: ``tests/performance/test_hitscan_threshold_benchmark.py``.
    DENSE_WALK_MIN_BRUSHES = 16

    def collision_rows(self):
        """:class:`CollisionRows` for the current cache, or None below the
        dense threshold.

        Built on first use after :meth:`refresh_collision_brushes_cache`, and
        again if the cache list is replaced behind its back (Stop assigns an
        empty one) or an editor edit moves the world epoch; movers and doors
        are re-read on every call.
        """
        brushes = self._collision_brushes_cache
        if len(brushes) < self.DENSE_WALK_MIN_BRUSHES:
            return None
        epoch = getattr(self.logic.editor_state, 'world_epoch', 0)
        rows = self._collision_rows
        if rows is None or rows.source is not brushes or rows.epoch != epoch:
            rows = self._collision_rows = CollisionRows(brushes, epoch)
        rows.refresh_movers()
        return rows

    # -- visibility invalidation ------------------------------------------
    #
    # Two notifications, because "what is drawn" and "what is collided with"
    # go stale at different costs.  Both are the *host* side of the streaming
    # contract in ``plugins.bigworld.runtime.StreamingHost``; neither knows
    # anything about a particular streaming layer.

