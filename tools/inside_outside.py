"""Inside versus outside for a box-brush map.

``classify(data)`` cuts a map into an 8-unit grid of cells and answers,
conservatively (when in doubt, a place counts as seen):

* **solid** -- a cell whose centre lies inside an *opaque* brush: not a
  trigger, mover, door, glass or glow brush, no tool texture (clip, nodraw,
  trigger, gui), no texture whose alpha lets light through.
* **outdoors** -- air joined to the edge of the map with every door and
  mover shut. Glass always counts as shut.
* **inside** -- air that is not outdoors and is joined, doors open, to the
  PlayerStart or to any thing (props, lights and speakers sit where people
  look). Rooms no one can reach stay out of it.
* **eyes** -- eye points where a player can stand outdoors: floors joined
  to the inside through a doorway or arch, never through a wall. A player
  steps up at most two cells and cannot climb a parapet. Each floor sample
  gets three heights: crouch, stand and jump.
* **panes** -- glass with inside air on one side. Anything beyond such a
  pane, in front of which some of the pane lies, may be seen through it.
* **near inside** -- cells next to the inside that no one brush covers
  whole: the centre rule calls them solid, but a sliver of a face in one
  may still show.

``Space.face_seen(brush, tag)`` says whether a face may ever be seen. First
every opaque brush pressed against the face is cut away from it exactly
(rectangles, not cells): a face buried whole is never seen. Each part left
is sampled every 4 units just in front of the face, and the face is seen when:
- a sample's cell is inside, or next to it and only partly filled; or
- a sample's cell is partly filled anywhere (the grid cannot call it); or
- it lies beyond a pane and turns back towards it; or
- an outdoor eye has a clear line of air to one of its sample points.

tools/nodraw_outside.py uses this to retexture unseen faces with nodraw.
Run as a script for a summary: ``python tools/inside_outside.py maps/X.json``.
``--outline plan.png`` also draws a plan of each storey, as qbsp's leak
check does for Quake: inside in cream edged in orange, the void outside in
navy, outdoor standing ground in green, sealed rooms in purple, and LEAK in
the title when the PlayerStart is joined to the void.
"""
import io
import json
import math
import os
import sys

import numpy as np

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
if ROOT not in sys.path:
    sys.path.insert(0, ROOT)

CELL = 8.0
#: face tag -> (axis, outward sign); engine.brush_geometry's convention.
FACES = {'east': (0, 1), 'west': (0, -1), 'top': (1, 1), 'down': (1, -1), 'north': (2, 1), 'south': (2, -1)}
SEE_THROUGH_WORDS = ('glass', 'grille', 'louvre', 'lens', 'blind', 'mesh', 'leaf', 'fence', 'grate', 'window',
                     'curtain', 'net', 'lattice', 'perforat', 'diffuser', 'prismatic', 'vent', 'gui', 'screen')
EYE_HEIGHTS = (48.0, 96.0, 132.0)
STEP_CELLS = 2
_alpha_cache = {}


# --------------------------------------------------------------------------
# Brushes
# --------------------------------------------------------------------------

def packs():
    """Every fiopak under assets/, for reading textures."""
    from engine.fiopak import FioPackage
    out = []
    folder = os.path.join(ROOT, 'assets')
    for name in sorted(os.listdir(folder)):
        if name.endswith('.fiopak'):
            try:
                out.append(FioPackage.open(os.path.join(folder, name)))
            except Exception:
                pass
    return out


def has_alpha(name, pack_list):
    """Whether texture *name* lets any light through. A texture that cannot
    be read counts as see-through."""
    if name in _alpha_cache:
        return _alpha_cache[name]
    raw = None
    loose = os.path.join(ROOT, 'assets', 'textures', name)
    if os.path.isfile(loose):
        with open(loose, 'rb') as handle:
            raw = handle.read()
    for pack in pack_list:
        if raw:
            break
        for candidate in ('assets/textures/' + name, 'textures/' + name):
            try:
                raw = pack.read_asset(candidate)
            except Exception:
                raw = None
            if raw:
                break
    result = True
    if raw:
        try:
            from PIL import Image
            image = Image.open(io.BytesIO(raw))
            if 'A' not in image.getbands() and image.mode != 'P':
                result = False
            else:
                result = image.convert('RGBA').getchannel('A').getextrema()[0] < 250
        except Exception:
            result = True
    _alpha_cache[name] = result
    return result


def is_tool_texture(name):
    from engine.brush_faces import TOOL_TEXTURE_STEMS
    stem = os.path.splitext(os.path.basename(name))[0].lower()
    return stem in TOOL_TEXTURE_STEMS or name.replace('\\', '/').startswith('tools/')


def is_opaque(brush, pack_list):
    """Whether *brush* is a static box that hides what is behind it on
    every face."""
    if (brush.get('is_trigger') or brush.get('is_mover') or brush.get('is_door') or brush.get('shader')
            or brush.get('gui_faces') or brush.get('emissive') or brush.get('is_physics')
            or brush.get('vertices')):
        return False
    from engine.brush_faces import is_nodraw_texture
    textures = brush.get('textures') or {}
    if len(textures) < 6:
        return False
    # A face already nodraw is one of the brush's unseen sides (an earlier
    # pass); a brush nodraw on every side is invisible, so not opaque.
    drawn = [name for name in textures.values() if not is_nodraw_texture(name)]
    if not drawn:
        return False
    for name in drawn:
        low = name.lower()
        if is_tool_texture(name) or any(word in low for word in SEE_THROUGH_WORDS) or has_alpha(name, pack_list):
            return False
    return True


def is_glass(brush):
    if brush.get('is_trigger'):
        return False
    if (brush.get('shader') or '').lower() == 'glass':
        return True
    return any('glass' in name.lower() for name in (brush.get('textures') or {}).values())


def bounds(brush):
    p, s = brush['pos'], brush['size']
    return [p[i] - abs(s[i]) / 2.0 for i in range(3)], [p[i] + abs(s[i]) / 2.0 for i in range(3)]


# --------------------------------------------------------------------------
# Flood fill: whole straight runs at a time, so a few dozen sweeps suffice
# --------------------------------------------------------------------------

def _fill_runs(open_cells, reached, axis):
    a = np.moveaxis(open_cells, axis, -1)
    r = np.moveaxis(reached, axis, -1)
    shape = a.shape
    a = a.reshape(-1, shape[-1])
    r = r.reshape(-1, shape[-1])
    start = a.copy()
    start[:, 1:] &= ~a[:, :-1]
    seg = np.cumsum(start.ravel(), dtype=np.int64).reshape(a.shape)
    hit = np.zeros(int(seg[-1, -1]) + 2, dtype=bool)
    hit[seg.ravel()[(a & r).ravel()]] = True
    out = (a & hit[seg]).reshape(shape)
    return np.ascontiguousarray(np.moveaxis(out, -1, axis))


def flood(open_cells, seeds):
    """Every cell of *open_cells* joined (6-neighbour) to a seed."""
    reached = seeds & open_cells
    count = int(reached.sum())
    while True:
        for axis in (0, 2, 1):
            reached = _fill_runs(open_cells, reached, axis)
        now = int(reached.sum())
        if now == count:
            return reached
        count = now


def _grow(mask):
    """*mask* and its six neighbours."""
    out = mask.copy()
    for axis in range(3):
        for shift in (-1, 1):
            out |= np.roll(mask, shift, axis=axis)
    return out


# --------------------------------------------------------------------------
# The classified space
# --------------------------------------------------------------------------

class Space:
    def __init__(self, origin, dims):
        self.origin = origin
        self.dims = dims
        self.air = None
        self.outdoors = None
        self.inside = None
        self.near_inside = None
        self.eyes = np.zeros((0, 3))
        self.panes = []
        self.feet = np.zeros((0, 3), dtype=np.int64)    # cells a player stands in outdoors
        self.glass = []                                 # (lo, hi) of every glass brush
        self.start = None
        self.leak = False                               # the PlayerStart is joined to the void

    def cell(self, point):
        return tuple(min(max(int(math.floor(point[i] / CELL)) - self.origin[i], 0), self.dims[i] - 1)
                     for i in range(3))

    def touching(self, lo, hi):
        """Slices of every cell a box overlaps."""
        return tuple(slice(max(int(math.floor(lo[i] / CELL)) - self.origin[i], 0),
                           min(max(int(math.ceil(hi[i] / CELL)), int(math.floor(lo[i] / CELL)) + 1)
                               - self.origin[i], self.dims[i])) for i in range(3))

    def covered(self, lo, hi):
        """Slices of every cell a box covers whole."""
        a = [math.ceil(v / CELL - 1e-6) for v in lo]
        b = [math.floor(v / CELL + 1e-6) for v in hi]
        return tuple(slice(max(a[i] - self.origin[i], 0), max(b[i] - self.origin[i], 0)) for i in range(3))

    def filled(self, lo, hi):
        """Slices of every cell whose centre a box holds."""
        a = [math.ceil(v / CELL - 0.5 - 1e-6) for v in lo]
        b = [math.floor(v / CELL - 0.5 + 1e-6) + 1 for v in hi]
        return tuple(slice(max(a[i] - self.origin[i], 0), max(b[i] - self.origin[i], 0)) for i in range(3))

    def outside_cells(self, lo, hi, tag):
        """Slices of the cells just beyond face *tag* of box (lo, hi), or
        None when that lies past the edge of the grid."""
        axis, sign = FACES[tag]
        plane = hi[axis] if sign > 0 else lo[axis]
        if sign > 0:
            k = int(math.floor(plane / CELL - 0.5 + 1e-6)) + 1 - self.origin[axis]
        else:
            k = int(math.ceil(plane / CELL - 0.5 - 1e-6)) - 1 - self.origin[axis]
        if not 0 <= k < self.dims[axis]:
            return None
        index = list(self.touching(lo, hi))
        index[axis] = slice(k, k + 1)
        return tuple(index)

    def exposed(self, brush, tag, eps=0.25):
        """The parts of face *tag* of *brush* that no other opaque brush
        presses against, exactly: a list of (u0, u1, v0, v1) rectangles in
        the face's plane, with the axes (u, v) and the plane coordinate."""
        lo, hi = bounds(brush)
        axis, sign = FACES[tag]
        plane = hi[axis] if sign > 0 else lo[axis]
        u, v = [i for i in range(3) if i != axis]
        probe = plane + sign * eps
        olo, ohi = self.opaque_lo, self.opaque_hi
        hit = ((olo[:, axis] < probe) & (ohi[:, axis] > probe) & (olo[:, u] < hi[u]) & (ohi[:, u] > lo[u])
               & (olo[:, v] < hi[v]) & (ohi[:, v] > lo[v]))
        rects = [(lo[u], hi[u], lo[v], hi[v])]
        for j in np.nonzero(hit)[0]:
            cu0, cu1, cv0, cv1 = olo[j, u], ohi[j, u], olo[j, v], ohi[j, v]
            out = []
            for r0, r1, s0, s1 in rects:
                if cu0 >= r1 or cu1 <= r0 or cv0 >= s1 or cv1 <= s0:
                    out.append((r0, r1, s0, s1))
                    continue
                if r0 < cu0:
                    out.append((r0, cu0, s0, s1))
                if cu1 < r1:
                    out.append((cu1, r1, s0, s1))
                m0, m1 = max(r0, cu0), min(r1, cu1)
                if s0 < cv0:
                    out.append((m0, m1, s0, cv0))
                if cv1 < s1:
                    out.append((m0, m1, cv1, s1))
            rects = [r for r in out if r[1] - r[0] > 1e-3 and r[3] - r[2] > 1e-3]
            if not rects:
                break
        return rects, (u, v), plane

    def face_seen(self, brush, tag):
        """Whether face *tag* of *brush* may ever be seen."""
        return self.face_state(brush, tag) == 'seen'

    def face_state(self, brush, tag):
        """'buried' when other opaque brushes press against the whole
        face, exactly; 'seen' when some exposed part of it may be seen;
        else 'void': what it is turned to no player can see. Each exposed
        part is judged by the cells just in front of it; a cell the grid
        cannot call (partly filled, not next to the inside) counts as seen."""
        rects, (u, v), plane = self.exposed(brush, tag)
        if not rects:
            return 'buried'
        return 'seen' if self._exposed_seen(brush, tag, rects, u, v, plane) else 'void'

    def _exposed_seen(self, brush, tag, rects, u, v, plane):
        axis, sign = FACES[tag]
        outdoor = False
        for r0, r1, s0, s1 in rects:
            nu = max(2, int((r1 - r0) / 4.0) + 1)
            nv = max(2, int((s1 - s0) / 4.0) + 1)
            us = np.linspace(r0 + min(0.05, (r1 - r0) / 3), r1 - min(0.05, (r1 - r0) / 3), nu)
            vs = np.linspace(s0 + min(0.05, (s1 - s0) / 3), s1 - min(0.05, (s1 - s0) / 3), nv)
            gu, gv = np.meshgrid(us, vs, indexing='ij')
            pts = np.zeros((gu.size, 3))
            pts[:, axis] = plane + sign * 0.5
            pts[:, u], pts[:, v] = gu.ravel(), gv.ravel()
            c = np.floor(pts / CELL).astype(np.int64) - np.array(self.origin)
            dims = np.array(self.dims)
            # A sample is in air (it is exposed), but its cell may be filled
            # by the face's own brush or a neighbour: step out along the
            # normal to the first air cell. A whole brush in the way first
            # means a pocket the grid cannot call: seen.
            found = np.zeros(len(c), dtype=bool)
            for step in range(4):
                cc = np.clip(c, 0, dims - 1)
                cc = (cc[:, 0], cc[:, 1], cc[:, 2])
                air = self.air[cc] & ~found
                if (air & (self.inside[cc] | self.near_inside[cc])).any():
                    return True
                if step and (~found & ~self.air[cc] & self.full[cc]).any():
                    return True
                outdoor = outdoor or bool((air & self.outdoors[cc]).any())
                found |= air
                if found.all():
                    break
                c[:, axis] += sign
            else:
                return True                 # no air within reach: cannot call
        lo, hi = bounds(brush)
        face_lo, face_hi = list(lo), list(hi)
        face_lo[axis] = face_hi[axis] = plane
        for pa, pp, ps, p_lo, p_hi in self.panes:
            # Some of the face lies beyond the pane, some of the pane lies in
            # front of the face, and the face does not turn away from it.
            beyond = face_hi[pa] > pp + 0.5 if ps > 0 else face_lo[pa] < pp - 0.5
            in_front = (p_hi[axis] - plane > 0.5) if sign > 0 else (plane - p_lo[axis] > 0.5)
            if beyond and in_front and not (pa == axis and ps == sign):
                return True
        if outdoor:
            return self.seen_from_eyes(face_lo, face_hi, axis, sign)
        return False

    def seen_from_eyes(self, face_lo, face_hi, axis, sign):
        """Whether any outdoor eye has a clear line of air to a sample of a
        face lying in plane *face_lo[axis]* and facing *sign*."""
        if not len(self.eyes):
            return False
        plane = face_lo[axis]
        front = self.eyes[(self.eyes[:, axis] - plane) * sign > 1.0]
        if not len(front):
            return False
        u, v = [i for i in range(3) if i != axis]
        nu = max(2, int((face_hi[u] - face_lo[u]) / 48.0) + 1)
        nv = max(2, int((face_hi[v] - face_lo[v]) / 48.0) + 1)
        dims = np.array(self.dims)
        org = np.array(self.origin)
        for a in np.linspace(0.02, 0.98, nu):
            for b in np.linspace(0.02, 0.98, nv):
                pt = np.zeros(3)
                pt[axis] = plane + sign * 1.0
                pt[u] = face_lo[u] + (face_hi[u] - face_lo[u]) * a
                pt[v] = face_lo[v] + (face_hi[v] - face_lo[v]) * b
                span = front - pt
                length = np.linalg.norm(span, axis=1)
                steps = int(length.max() / (CELL * 0.5)) + 2
                t = np.linspace(0.0, 1.0, steps)[None, :, None]
                # The first stretch, in cells the face's own brush may share, is skipped.
                skip = (t[..., 0] * length[:, None]) < CELL * 1.5
                cells = np.floor((pt[None, None, :] + span[:, None, :] * t) / CELL).astype(np.int64) - org
                cells = np.clip(cells, 0, dims - 1)
                if (self.air[cells[..., 0], cells[..., 1], cells[..., 2]] | skip).all(axis=1).any():
                    return True
        return False


def terrain(data):
    """((lo, hi), sampler) for a map's terrain, or None: *sampler(x, z)*
    gives ground heights (NaN off the terrain) for arrays of points."""
    td = data.get('terrain_data')
    if not td or not td.get('enabled', True):
        return None
    try:
        from engine.terrain import Terrain
        ground = Terrain(None)
        ground.from_dict(td)
        if not ground.enabled:
            return None
        (x0, x1), (z0, z1) = ground.get_terrain_bounds()
    except Exception:
        return None
    xs, zs = np.meshgrid(np.arange(x0, x1 + CELL, CELL * 4), np.arange(z0, z1 + CELL, CELL * 4), indexing='ij')
    h = ground.get_heights_at_safe(xs.ravel(), zs.ravel())
    if not np.isfinite(h).any():
        return None
    lo, hi = float(np.nanmin(h)), float(np.nanmax(h))
    return ([x0, lo - CELL * 4, z0], [x1, hi + CELL, z1]), ground.get_heights_at_safe


def _carve_terrain(space, ground, air, full):
    """Every cell whose centre lies below the ground is solid; whole below
    its column's ground by a cell, also full."""
    (lo, hi), sample = ground
    ox, oy, oz = space.origin
    nx, ny, nz = space.dims
    xs = (np.arange(nx) + ox + 0.5) * CELL
    zs = (np.arange(nz) + oz + 0.5) * CELL
    gx, gz = np.meshgrid(xs, zs, indexing='ij')
    h = sample(gx.ravel(), gz.ravel()).reshape(nx, nz)
    ys = (np.arange(ny) + oy + 0.5) * CELL
    with np.errstate(invalid='ignore'):
        below = ys[None, :, None] < h[:, None, :]
        deep = (ys[None, :, None] + CELL) < (h[:, None, :] - CELL)
    air &= ~below
    full |= deep


def prepare(data, seeds=None, on_brush=None, on_space=None):
    """The grids a classification starts from, on a fresh :class:`Space`:
    air (opaque brushes carved out), full, walk (glass shut too), doors
    (door and mover cells), ring (the edge of the map) and seed (where a
    player or a thing is). *on_brush(n, total, brush)* is told of each opaque
    brush as it is carved, *on_space(space)* of the space before any is.
    None for a map with no brushes."""
    brushes = data.get('brushes') or []
    ground = terrain(data)
    if not brushes and ground is None:
        return None
    pack_list = packs()
    opaque = [b for b in brushes if is_opaque(b, pack_list)]
    boxes = [bounds(b) for b in brushes]
    if ground is not None:
        boxes.append(ground[0])
    all_lo = [min(box[0][i] for box in boxes) for i in range(3)]
    all_hi = [max(box[1][i] for box in boxes) for i in range(3)]
    # Room over the highest thing too: a player stands above the ground.
    for t in data.get('things') or []:
        pos = t.get('pos')
        if pos and len(pos) == 3:
            all_hi[1] = max(all_hi[1], pos[1] + 64.0)
    origin = [math.floor(all_lo[i] / CELL) - 2 for i in range(3)]
    dims = [math.ceil(all_hi[i] / CELL) + 2 - origin[i] for i in range(3)]
    space = Space(origin, dims)
    space.brushes = brushes
    space.opaque = opaque
    space.opaque_ids = {id(b) for b in opaque}
    space.opaque_lo = np.array([bounds(b)[0] for b in opaque]).reshape(-1, 3)
    space.opaque_hi = np.array([bounds(b)[1] for b in opaque]).reshape(-1, 3)

    air = np.ones(dims, dtype=bool)
    full = np.zeros(dims, dtype=bool)          # covered whole by one opaque brush
    space.air, space.full = air, full
    if ground is not None:
        _carve_terrain(space, ground, air, full)
    if on_space is not None:
        on_space(space)
    for n, b in enumerate(opaque):
        air[space.filled(*bounds(b))] = False
        full[space.covered(*bounds(b))] = True
        if on_brush is not None:
            on_brush(n, len(opaque), b)
    walk = air.copy()                       # glass shut
    doors = np.zeros(dims, dtype=bool)
    for b in brushes:
        if is_glass(b) and not (b.get('is_door') or b.get('is_mover')):
            walk[space.touching(*bounds(b))] = False
            space.glass.append(bounds(b))
        elif b.get('is_door') or b.get('is_mover'):
            doors[space.touching(*bounds(b))] = True
    ring = np.zeros(dims, dtype=bool)
    ring[0], ring[-1] = True, True
    ring[:, 0], ring[:, -1] = True, True
    ring[:, :, 0], ring[:, :, -1] = True, True

    points = list(seeds or [])
    for t in data.get('things') or []:
        pos = t.get('pos') or (t.get('properties') or {}).get('pos')
        if pos and len(pos) == 3:
            points.append(pos)
            if t.get('type') == 'playerstart' and space.start is None:
                space.start = pos
    seed = np.zeros(dims, dtype=bool)
    for point in points:
        seed[space.cell(point)] = True
    space.points = points
    space.walk, space.doors, space.ring, space.seed = walk, doors, ring, seed
    return space


def finish(space, outdoors, inside, eye_spacing=4):
    """Fill in a prepared *space* from its two floods: outdoor standing
    ground and eyes, viewing panes, the leak flag. Returns *space*."""
    air, origin, start = space.air, space.origin, space.start
    space.outdoors, space.inside = outdoors, inside
    # Outdoor floors a player can walk onto: air with solid just below,
    # plus the cells a step up from it; entered from the inside or from a
    # PlayerStart that is itself outdoors.
    floor = outdoors & np.roll(~air, 1, axis=1)
    floor[:, 0, :] = False
    slab = floor.copy()
    for lift in range(1, STEP_CELLS + 1):
        slab |= np.roll(floor, lift, axis=1)
    slab &= outdoors
    entry = _grow(inside) & slab
    points = getattr(space, 'points', None) or []
    if not points:
        entry = slab.copy()                 # no one to start from: any floor may be stood on
    for point in points:
        # A PlayerStart or thing out of doors stands on the floor below it.
        c = list(space.cell(point))
        if not outdoors[tuple(c)]:
            continue
        while c[1] > 0 and air[tuple(c)] and not floor[tuple(c)]:
            c[1] -= 1
        entry[tuple(c)] = slab[tuple(c)]
    feet = flood(slab, entry) & floor
    idx = np.argwhere(feet)
    space.feet = idx
    space.leak = start is not None and bool(outdoors[space.cell(start)])
    if len(idx):
        idx = idx[(idx[:, 0] % eye_spacing == 0) & (idx[:, 2] % eye_spacing == 0)] if len(idx) > 64 else idx
        base = (idx + np.array(origin)).astype(float) * CELL + np.array([CELL / 2, 0.0, CELL / 2])
        space.eyes = np.concatenate([base + np.array([0.0, h, 0.0]) for h in EYE_HEIGHTS])
    space.panes = []
    for lo, hi in space.glass:
        axis = min(range(3), key=lambda i: hi[i] - lo[i])
        centre = [(lo[i] + hi[i]) / 2.0 for i in range(3)]
        for sign in (1, -1):
            probe = list(centre)
            probe[axis] = (hi[axis] if sign < 0 else lo[axis]) - sign * (CELL * 1.5)
            if inside[space.cell(probe)]:
                space.panes.append((axis, hi[axis] if sign > 0 else lo[axis], sign, lo, hi))
    # Cells only partly filled, next to the inside: a face there may peep out.
    space.near_inside = _grow(inside) & ~space.full & ~outdoors
    return space


def classify(data, seeds=None, eye_spacing=4, verbose=False):
    """A :class:`Space` for map *data*: see the module docstring."""
    space = prepare(data, seeds)
    if space is None:
        return None
    outdoors = flood(space.walk & ~space.doors, space.ring)
    inside = flood(space.walk & ~outdoors, space.seed)
    finish(space, outdoors, inside, eye_spacing)
    space.walk = space.doors = space.ring = space.seed = None
    if verbose:
        print('inside_outside: grid %s, %d opaque brushes, %d inside cells, %d outdoor cells, '
              '%d outdoor eyes, %d viewing panes%s' % (space.dims, len(space.opaque), int(space.inside.sum()),
                                                       int(space.outdoors.sum()), len(space.eyes), len(space.panes),
                                                       ', LEAK' if space.leak else ''))
    return space


def wave(open_cells, seeds, dist, on_step=None):
    """Breadth-first flood, one ring of cells at a time, for watching it
    spread: fills *dist* (int32, -1 unreached) with each cell's step
    number. *on_step(step, frontier)* runs after every ring; when it returns
    False the flood stops. Returns the cells reached."""
    shape = open_cells.shape
    d1, d2 = shape[1], shape[2]
    flat_open = open_cells.ravel()
    flat = dist.ravel()
    frontier = np.flatnonzero(seeds.ravel() & flat_open)
    flat[frontier] = 0
    step = 0
    while len(frontier):
        if on_step is not None and on_step(step, frontier) is False:
            break
        step += 1
        x = frontier // (d1 * d2)
        y = (frontier // d2) % d1
        z = frontier % d2
        parts = [frontier[x > 0] - d1 * d2, frontier[x < shape[0] - 1] + d1 * d2,
                 frontier[y > 0] - d2, frontier[y < d1 - 1] + d2,
                 frontier[z > 0] - 1, frontier[z < d2 - 1] + 1]
        nxt = np.unique(np.concatenate(parts))
        nxt = nxt[flat_open[nxt] & (flat[nxt] < 0)]
        flat[nxt] = step
        frontier = nxt
    return dist >= 0


def leak_path(space, dist_out):
    """Cells from the PlayerStart down the outside flood's steps to the
    edge of the map (as qbsp's pointfile): a list of (x, y, z) cell indices,
    or [] when there is no leak."""
    if space.start is None:
        return []
    c = space.cell(space.start)
    if dist_out[c] < 0:
        return []
    path = [c]
    while dist_out[c] > 0:
        best = None
        for axis in range(3):
            for d in (-1, 1):
                n = list(c)
                n[axis] += d
                if 0 <= n[axis] < space.dims[axis]:
                    n = tuple(n)
                    if 0 <= dist_out[n] < dist_out[c] and (best is None or dist_out[n] < dist_out[best]):
                        best = n
        if best is None:
            break
        c = best
        path.append(c)
    return path


def audit(data, views=400, eyes=200, rays=300, seed=1):
    """An independent check of a nodraw pass, by exact geometry: random rays
    from things standing inside and from outdoor eyes, cast against the
    true boxes of opaque and nodraw brushes. Returns {(brush name, face):
    rays} for every nodraw face a ray hits first -- empty when none shows."""
    from engine.brush_faces import is_nodraw_texture
    pack_list = packs()
    blockers = [b for b in data.get('brushes') or []
                if is_opaque(b, pack_list) or (b.get('textures') and not b.get('is_trigger')
                                                and all(is_nodraw_texture(t) for t in b['textures'].values()))]
    if not blockers:
        return {}
    lo = np.array([bounds(b)[0] for b in blockers])
    hi = np.array([bounds(b)[1] for b in blockers])
    space = classify(data)
    rng = np.random.default_rng(seed)
    points = [t['pos'] for t in data.get('things') or []
              if t.get('pos') and len(t['pos']) == 3 and space.inside[space.cell(t['pos'])]]
    points = np.array(points, dtype=float).reshape(-1, 3)
    if len(points) > views:
        points = points[rng.choice(len(points), views, replace=False)]
    if len(space.eyes):
        pick = space.eyes[rng.choice(len(space.eyes), min(len(space.eyes), eyes), replace=False)]
        points = np.concatenate([points, pick])
    tags = ('west', 'east', 'down', 'top', 'south', 'north')
    ground = terrain(data)
    found = {}

    def behind_ground(v, d, t):
        # Whether the terrain hides the hit at distance t along the ray.
        if ground is None:
            return False
        ts = np.linspace(0.0, t, max(4, int(t / (CELL * 0.5))))[1:-1]
        pts = v[None, :] + d[None, :] * ts[:, None]
        h = ground[1](pts[:, 0], pts[:, 2])
        with np.errstate(invalid='ignore'):
            return bool((pts[:, 1] < h).any())
    for v in points:
        d = rng.normal(size=(rays, 3))
        d /= np.linalg.norm(d, axis=1)[:, None]
        inv = 1.0 / np.where(np.abs(d) < 1e-9, 1e-9, d)
        t1 = (lo[None] - v[None, None]) * inv[:, None]
        t2 = (hi[None] - v[None, None]) * inv[:, None]
        near = np.minimum(t1, t2)
        enter, leave = near.max(2), np.maximum(t1, t2).min(2)
        enter = np.where((leave >= enter) & (enter > 0.01), enter, np.inf)
        first = enter.argmin(1)
        for r in np.nonzero(np.isfinite(enter[np.arange(rays), first]))[0]:
            b = blockers[first[r]]
            axis = int(near[r, first[r]].argmax())
            tag = tags[axis * 2 + (1 if d[r, axis] < 0 else 0)]
            if is_nodraw_texture((b.get('textures') or {}).get(tag, '')) and not behind_ground(
                    v, d[r], enter[r, first[r]]):
                key = (b.get('name'), tag)
                found[key] = found.get(key, 0) + 1
    return found


# --------------------------------------------------------------------------
# Outline: a plan of each storey, inside against outside
# --------------------------------------------------------------------------

COLOURS = {
    'void': (16, 24, 40),          # outside: joined to the edge of the map
    'outdoor': (118, 168, 140),    # outside, where a player can stand
    'inside': (242, 230, 201),     # inside: joined to the PlayerStart or a thing
    'sealed': (96, 78, 112),       # enclosed air that no one reaches
    'solid': (58, 58, 62),         # opaque brushes
    'glass': (90, 210, 230),
    'edge': (232, 120, 40),        # the line between inside and everything else
    'start': (220, 30, 40),
}


def storeys(space, most=6, eye=56.0):
    """Heights to slice at: eye height over every floor that carries a fair
    share of the inside, highest share first, at most *most*."""
    floor = space.inside & np.roll(~space.air, 1, axis=1)
    floor[:, 0, :] = False
    counts = floor.sum(axis=(0, 2))
    total = counts.sum()
    if not total:
        return []
    levels = []
    for k in np.argsort(-counts):
        if counts[k] < total * 0.04 or len(levels) >= most:
            break
        y = (k + space.origin[1]) * CELL
        if all(abs(y - other) > 48.0 for other in levels):
            levels.append(y)
    return sorted(y + eye for y in levels)


def plan(space, y):
    """An RGB array (z rows from north at the top, x columns) of the slice
    through height *y*."""
    k = min(max(int(math.floor(y / CELL)) - space.origin[1], 0), space.dims[1] - 1)
    air = space.air[:, k, :]
    inside = space.inside[:, k, :]
    outdoors = space.outdoors[:, k, :]
    img = np.empty(air.shape + (3,), dtype=np.uint8)
    img[:] = COLOURS['sealed']
    img[outdoors] = COLOURS['void']
    if len(space.feet):
        near = space.feet[np.abs(space.feet[:, 1] - k) <= int(160 / CELL)]
        img[near[:, 0], near[:, 2]] = COLOURS['outdoor']
    img[inside] = COLOURS['inside']
    img[~air] = COLOURS['solid']
    for lo, hi in space.glass:
        if lo[1] <= y <= hi[1]:
            sl = space.touching(lo, hi)
            img[sl[0], sl[2]] = COLOURS['glass']
    edge = inside & ~(np.roll(inside, 1, 0) & np.roll(inside, -1, 0) & np.roll(inside, 1, 1) & np.roll(inside, -1, 1))
    img[edge] = COLOURS['edge']
    # x across, z down the page with north (+z) at the top.
    return np.ascontiguousarray(np.flip(img.transpose(1, 0, 2), axis=0))


def outline(space, out_path, title='', heights=None, scale=None):
    """Write a PNG plan of each storey: inside, outside and the line between."""
    from PIL import Image, ImageDraw, ImageFont
    heights = list(heights) if heights else storeys(space)
    if not heights:
        heights = [0.0]
    width, depth = space.dims[0], space.dims[2]
    scale = scale or max(1, min(4, int(900 / max(width, depth))))
    try:
        font = ImageFont.truetype('DejaVuSans.ttf', 14)
        small = ImageFont.truetype('DejaVuSans.ttf', 12)
    except OSError:
        font = small = ImageFont.load_default()
    pad, head, foot = 12, 44, 40
    panel_w, panel_h = width * scale, depth * scale
    sheet = Image.new('RGB', (max(pad + len(heights) * (panel_w + pad), 860), head + panel_h + foot), (24, 24, 28))
    draw = ImageDraw.Draw(sheet)
    leak = '   LEAK: the PlayerStart reaches the void' if space.leak else ''
    draw.text((pad, 8), (title or 'inside / outside') + leak, fill=COLOURS['start'] if space.leak else (235, 235, 235),
              font=font)
    for n, y in enumerate(heights):
        x0 = pad + n * (panel_w + pad)
        image = Image.fromarray(plan(space, y)).resize((panel_w, panel_h), Image.NEAREST)
        sheet.paste(image, (x0, head))
        draw.text((x0, head - 18), 'y = %d' % round(y), fill=(200, 200, 200), font=small)
        if space.start is not None and abs(space.start[1] - y) < 160:
            cx = x0 + (math.floor(space.start[0] / CELL) - space.origin[0]) * scale
            cz = head + (space.dims[2] - 1 - (math.floor(space.start[2] / CELL) - space.origin[2])) * scale
            r = 6
            draw.line((cx - r, cz - r, cx + r, cz + r), fill=COLOURS['start'], width=3)
            draw.line((cx - r, cz + r, cx + r, cz - r), fill=COLOURS['start'], width=3)
    lx = pad
    for key, label in (('inside', 'inside'), ('edge', 'inside edge'), ('void', 'outside (void)'),
                       ('outdoor', 'outside, standable'), ('sealed', 'sealed, unreached'), ('solid', 'solid'),
                       ('glass', 'glass'), ('start', 'PlayerStart')):
        draw.rectangle((lx, head + panel_h + 14, lx + 14, head + panel_h + 28), fill=COLOURS[key],
                       outline=(120, 120, 120))
        draw.text((lx + 20, head + panel_h + 13), label, fill=(220, 220, 220), font=small)
        lx += 30 + int(draw.textlength(label, font=small))
    sheet.save(out_path)
    return out_path


def main(argv):
    import argparse
    parser = argparse.ArgumentParser(description='Inside versus outside for a box-brush map.')
    parser.add_argument('maps', nargs='*', help='map .json files')
    parser.add_argument('--outline', metavar='PNG',
                        help='write a plan of each storey (inside, outside, the edge between); with several '
                             'maps, a folder for one PNG each')
    parser.add_argument('--heights', metavar='Y,Y', help='slice heights for --outline (default: every storey)')
    parser.add_argument('--gui', action='store_true',
                        help='open a window to browse for a map and watch the trace (tools/inside_outside_gui.py)')
    args = parser.parse_args(argv[1:])
    if args.gui:
        import inside_outside_gui
        return inside_outside_gui.main([argv[0]] + args.maps[:1])
    heights = [float(v) for v in args.heights.split(',')] if args.heights else None
    for path in args.maps:
        with open(path) as handle:
            space = classify(json.load(handle), verbose=True)
        if space is None or not args.outline:
            continue
        out = args.outline
        if len(args.maps) > 1 or os.path.isdir(out):
            os.makedirs(out, exist_ok=True)
            out = os.path.join(out, os.path.splitext(os.path.basename(path))[0] + '.png')
        print('outline: %s' % outline(space, out, os.path.basename(path), heights))


if __name__ == '__main__':
    main(sys.argv)
