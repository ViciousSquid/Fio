"""A map's terrains: one or several, each a :class:`engine.terrain.Terrain`.

In the map file (version 5 still) the first terrain is ``terrain_data`` as it
has always been, and any others are ``additional_terrains``: a list of the
same records, written only when there are others. A build from before
several terrains loads the first of them (and, saving, keeps only that
one). Every record carries its terrain's ``id`` (and ``name``, when it has
one, and ``blend_width`` when it is not the default).

:class:`TerrainSet` answers what collision and the editor ask of "the
terrain" -- the height at a point, whether anything is solid -- for all of
them, by asking the one that holds the point. Terrains are not meant to
overlap (the editor refuses it); where loaded ones do, the first in the list
wins.
"""

import numpy as np

#: The level key of the terrains after the first.
ADDITIONAL_KEY = 'additional_terrains'
#: The level key of the first terrain.
FIRST_KEY = 'terrain_data'
#: Most terrains a map may have.
MAX_TERRAINS = 64
#: Most chunks all of a map's terrains may cover together (each is held to
#: Terrain.MAX_BOUNDED_CHUNKS on its own).
MAX_TOTAL_CHUNKS = 4 * 128 * 128


# -- The level document ---------------------------------------------------------

def level_terrains(level):
    """The terrain records of a level document, the first first: ``[]``
    for a level without terrain. Records that are not objects are left out;
    more than :data:`MAX_TERRAINS` are cut off."""
    if not isinstance(level, dict):
        return []
    records = []
    first = level.get(FIRST_KEY)
    if isinstance(first, dict) and first:
        records.append(first)
    others = level.get(ADDITIONAL_KEY)
    if isinstance(others, list):
        records.extend(r for r in others if isinstance(r, dict) and r)
    return records[:MAX_TERRAINS]


def set_level_terrains(level, records):
    """Write terrain *records* into a level document: the first as
    ``terrain_data``, the rest as ``additional_terrains`` -- that key only
    when there are any. Returns *level*."""
    records = [r for r in (records or ()) if isinstance(r, dict)]
    level.pop(ADDITIONAL_KEY, None)
    if records:
        level[FIRST_KEY] = records[0]
        if len(records) > 1:
            level[ADDITIONAL_KEY] = list(records[1:])
    else:
        level.pop(FIRST_KEY, None)
    return level


def record_id(record):
    """The ``id`` a terrain record carries, or None."""
    value = record.get('id') if isinstance(record, dict) else None
    return value if isinstance(value, str) and value else None


def record_chunks(record):
    """How many chunks a terrain record's bounds cover (0 when they are
    not numbers or not a range)."""
    try:
        span_x = int(record.get('max_chunk_x', 2)) - int(record.get('min_chunk_x', -2)) + 1
        span_z = int(record.get('max_chunk_z', 2)) - int(record.get('min_chunk_z', -2)) + 1
    except (TypeError, ValueError, OverflowError):
        return 0
    return span_x * span_z if span_x > 0 and span_z > 0 else 0


# -- Live terrains ----------------------------------------------------------------

def build_terrains(records, make_terrain):
    """Live terrains from *records* (``Terrain.from_dict`` each), made by
    *make_terrain()*. With several, every one keeps its id in what it saves.
    Records past the chunk budget (:data:`MAX_TOTAL_CHUNKS`) are left out."""
    terrains, total = [], 0
    for record in list(records)[:MAX_TERRAINS]:
        chunks = record_chunks(record)
        if terrains and total + chunks > MAX_TOTAL_CHUNKS:
            print(f"[Terrain] Leaving out terrain {record_id(record) or len(terrains)}: "
                  f"the map's terrains would cover more than {MAX_TOTAL_CHUNKS} chunks")
            continue
        terrain = make_terrain()
        terrain.from_dict(record)
        terrains.append(terrain)
        total += chunks
    seen = set()
    for terrain in terrains:
        if terrain.id in seen:              # a copied record: ids must differ
            import uuid
            terrain.id = uuid.uuid4().hex
        seen.add(terrain.id)
    weld_terrains(terrains)
    return terrains


_SIDE_INDEX = {'-x': 0, '+x': 1, '-z': 2, '+z': 3}


def weld_terrains(terrains):
    """Weld every group of *terrains* that touch, edge to edge (directly or
    through one another), into one surface (Terrain.set_weld): no step, no
    crease, no wall and no crack where they meet. A terrain that is off or
    built as blocks is welded to none. Returns whether any weld changed.
    Call again whenever terrains are added, removed, moved or resized."""
    terrains = [t for t in terrains if t is not None]
    live = [t for t in terrains
            if t.enabled and getattr(t.appearance, 'terrace_mode', 'none') != 'blocks']
    group_of = {id(t): {id(t)} for t in live}
    sides = {}
    #: (inner, outer): *inner* sits in a hole of *outer* (Big World's fill),
    #: its every edge on *outer*'s ground.
    held = set()
    for i, a in enumerate(live):
        for b in live[i + 1:]:
            side = touching_side(a, b)
            if side is None:
                if _in_hole_of(b, a):
                    held.add((id(b), id(a)))
                elif _in_hole_of(a, b):
                    held.add((id(a), id(b)))
                else:
                    continue
            else:
                sides[(id(a), id(b))] = side
                sides[(id(b), id(a))] = touching_side(b, a)
            merged = group_of[id(a)] | group_of[id(b)]
            for key in merged:
                group_of[key] = merged
    changed = False
    for terrain in terrains:
        group = group_of.get(id(terrain), ())
        members = tuple(t for t in terrains if id(t) in group) if len(group) > 1 else ()
        joins = []
        for other in members:
            if (id(terrain), id(other)) in held:
                # In a hole of *other*: every edge joins its ground.
                ax0, ax1, az0, az1 = _rect(terrain)
                bx0, bx1, bz0, bz1 = _rect(other)
                for index in (0, 1):
                    joins.append((index, float(max(az0, bz0)), float(min(az1, bz1))))
                for index in (2, 3):
                    joins.append((index, float(max(ax0, bx0)), float(min(ax1, bx1))))
                continue
            side = sides.get((id(terrain), id(other)))
            if side is None:
                continue
            ax0, ax1, az0, az1 = _rect(terrain)
            bx0, bx1, bz0, bz1 = _rect(other)
            if side in ('-x', '+x'):
                span = (max(az0, bz0), min(az1, bz1))
            else:
                span = (max(ax0, bx0), min(ax1, bx1))
            joins.append((_SIDE_INDEX[side], float(span[0]), float(span[1])))
        changed |= terrain.set_weld(members, tuple(sorted(joins)))
    return changed


def _in_hole_of(inner, outer):
    """Whether terrain *inner* sits in one of *outer*'s holes."""
    rect = _rect(inner)
    return any(overlaps(hole, rect) for hole in getattr(outer, '_holes', ()))


def collision_terrain(terrains):
    """What collision asks heights of (``world_runtime.terrain``): None for
    no terrain, the terrain itself for one, a :class:`TerrainSet` for
    several."""
    terrains = [t for t in (terrains or ()) if t is not None]
    if not terrains:
        return None
    if len(terrains) == 1:
        return terrains[0]
    return TerrainSet(terrains)


def authored_rect(terrain):
    """``(x0, x1, z0, z1)`` of the terrain the mapper made: while Big World
    fills it over the world (Terrain.editor_fill_world), its own bounds,
    not the world's."""
    held = getattr(terrain, '_authored_bounds', None)
    if held is None:
        return _rect(terrain)
    cs = terrain.chunk_size
    mnx, mxx, mnz, mxz = held
    return (mnx * cs + terrain.offset_x, (mxx + 1) * cs + terrain.offset_x,
            mnz * cs + terrain.offset_z, (mxz + 1) * cs + terrain.offset_z)


def _rect(terrain):
    (x0, x1), (z0, z1) = terrain.get_terrain_bounds()
    return x0, x1, z0, z1


class TerrainSet:
    """The map's terrains, in order, as one thing to ask heights of.

    Immutable: a change of terrains makes a new set (the logic and render
    threads each hold the set they were given, never one half-changed).
    """

    __slots__ = ('terrains',)

    def __init__(self, terrains=()):
        self.terrains = tuple(t for t in terrains if t is not None)

    def __iter__(self):
        return iter(self.terrains)

    def __len__(self):
        return len(self.terrains)

    def __bool__(self):
        return bool(self.terrains)

    @property
    def first(self):
        return self.terrains[0] if self.terrains else None

    def by_id(self, terrain_id):
        for terrain in self.terrains:
            if terrain.id == terrain_id:
                return terrain
        return None

    def terrain_at(self, world_x, world_z):
        """The enabled terrain whose bounds hold the point, or None."""
        for terrain in self.terrains:
            if not terrain.enabled:
                continue
            x0, x1, z0, z1 = _rect(terrain)
            if x0 <= world_x <= x1 and z0 <= world_z <= z1 and not (
                    terrain._holes and terrain._in_holes(world_x, world_z)):
                return terrain              # (a hole: another terrain's ground)
        return None

    def is_solid(self):
        return any(t.is_solid() for t in self.terrains)

    def get_height_at_safe(self, world_x, world_z):
        terrain = self.terrain_at(world_x, world_z)
        return None if terrain is None else terrain.get_height_at_safe(world_x, world_z)

    def get_heights_at_safe(self, world_x, world_z):
        """Heights at many points (float64, NaN off every terrain): each
        point from the first terrain that has it."""
        world_x = np.asarray(world_x, dtype=np.float64)
        world_z = np.asarray(world_z, dtype=np.float64)
        out = np.full(world_x.shape, np.nan)
        for terrain in self.terrains:
            todo = np.isnan(out)
            if not todo.any():
                break
            heights = terrain.get_heights_at_safe(world_x[todo], world_z[todo])
            out[todo] = heights
        return out

    def _layer_height_range(self):
        """``(low, high)`` over every terrain."""
        ranges = [t._layer_height_range() for t in self.terrains]
        if not ranges:
            return 0.0, 1.0
        return min(r[0] for r in ranges), max(r[1] for r in ranges)

    def bounds(self):
        """``((x0, x1), (z0, z1))`` around every terrain, or None."""
        if not self.terrains:
            return None
        rects = [_rect(t) for t in self.terrains]
        return ((min(r[0] for r in rects), max(r[1] for r in rects)),
                (min(r[2] for r in rects), max(r[3] for r in rects)))

    def advance_all(self, camera_pos, frustum_planes=None):
        for terrain in self.terrains:
            terrain.advance(camera_pos, frustum_planes)

    def publish_all(self):
        return tuple(terrain.publish() for terrain in self.terrains)

    def touching(self, tolerance=None):
        """``[(a, b, side)]``: each pair of terrains sharing part of an edge,
        *side* the side of *a* it is on ('-x', '+x', '-z', '+z')."""
        pairs = []
        for i, a in enumerate(self.terrains):
            for b in self.terrains[i + 1:]:
                side = touching_side(a, b, tolerance)
                if side is not None:
                    pairs.append((a, b, side))
        return pairs


def display_name(terrain, index):
    """A terrain as the editor names it everywhere (Scene Hierarchy row,
    Terrain Editor list, tooltips, toasts): its name if it has one, else
    "Terrain N (Biome)". *terrain* is a Terrain or its record; *index* its
    place among the map's terrains."""
    if isinstance(terrain, dict):
        name, biome = terrain.get('name', ''), terrain.get('biome', '')
    else:
        name = getattr(terrain, 'name', '')
        biome = getattr(getattr(terrain, 'biome', None), 'name', '')
    if isinstance(name, str) and name.strip():
        return name.strip()
    label = f"Terrain {int(index) + 1}"
    return f"{label} ({biome})" if isinstance(biome, str) and biome else label


def short_id(terrain):
    """The start of a terrain's id, to tell two of the same name apart."""
    value = terrain.get('id', '') if isinstance(terrain, dict) else getattr(terrain, 'id', '')
    return str(value or '')[:6]


def touching_side(a, b, tolerance=None):
    """The side of terrain *a* that terrain *b* touches along part of an
    edge ('-x', '+x', '-z', '+z'), or None."""
    tol = tolerance if tolerance is not None else 1e-4 * min(a.chunk_size, b.chunk_size)
    ax0, ax1, az0, az1 = _rect(a)
    bx0, bx1, bz0, bz1 = _rect(b)
    overlap_z = min(az1, bz1) - max(az0, bz0) > tol
    overlap_x = min(ax1, bx1) - max(ax0, bx0) > tol
    if overlap_z and abs(ax1 - bx0) <= tol:
        return '+x'
    if overlap_z and abs(ax0 - bx1) <= tol:
        return '-x'
    if overlap_x and abs(az1 - bz0) <= tol:
        return '+z'
    if overlap_x and abs(az0 - bz1) <= tol:
        return '-z'
    return None


def overlaps(a_rect, b_rect, tolerance=1e-6):
    """Whether two ``(x0, x1, z0, z1)`` rectangles share area."""
    return (min(a_rect[1], b_rect[1]) - max(a_rect[0], b_rect[0]) > tolerance
            and min(a_rect[3], b_rect[3]) - max(a_rect[2], b_rect[2]) > tolerance)


def snap_offset(moving, others, reach=None):
    """``(dx, dz)`` that puts terrain *moving*'s edge on the nearest edge of
    one of *others* within *reach* (default an eighth of a chunk) on each
    axis -- "Snap to neighbour" -- or ``(0, 0)``."""
    reach = reach if reach is not None else moving.chunk_size / 8.0
    mx0, mx1, mz0, mz1 = _rect(moving)
    best = [None, None]
    for other in others:
        if other is moving:
            continue
        ox0, ox1, oz0, oz1 = _rect(other)
        for axis, (m0, m1, o0, o1) in enumerate(((mx0, mx1, ox0, ox1), (mz0, mz1, oz0, oz1))):
            for gap in (o0 - m1, o1 - m0, o0 - m0, o1 - m1):
                if abs(gap) <= reach and (best[axis] is None or abs(gap) < abs(best[axis])):
                    best[axis] = gap
    return (best[0] or 0.0, best[1] or 0.0)
