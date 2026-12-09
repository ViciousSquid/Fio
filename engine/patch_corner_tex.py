"""Shift+6: a Bevel takes its corner's texture, lined up with the walls.

A Bevel (Radiant's: :func:`engine.patch_tools.shape_curve` ``'bevel'``)
runs from one wall of a corner to the other. When the two walls it rests
against show the same texture, :func:`match_corner` gives the curve that
texture with a mapping that continues both walls' across it: the first
wall's mapping carried along the curve, stretched along it by the little
that makes it arrive exactly on the second wall's (texture repeats are
free: a whole repeat's difference does not show). Its height maps as the
walls' does. When the walls' textures do not run on into each other at
all (a box's X faces lie theirs on its side), the curve continues the
upright one.

Each wall face's mapping is the renderer's, exactly: the texture coordinate
it draws at a world point, ``T(p) = M p + c`` (in texture repeats), from the
face's base 0..1 projection (a box face's from the cube's own UV layout, a
cut face's along its texture basis over its extent), then rotated about the
middle, scaled (Natural: the face's extent over the texture's size) and
shifted -- ``textured.vert`` read backwards.

Nothing is matched on its own: the editor calls :func:`match_corner` for
the selected curves when Shift+6 is pressed, and the Surface Inspector can
change the result. Nothing here is GL or Qt.
"""
from __future__ import annotations

import math

import numpy as np

from engine import brush_faces, brush_geometry, patch_geometry as pg

#: A box face's base texture coordinates from the brush's unit-cube local
#: position ``l`` (-0.5..0.5): ``A @ l + 0.5`` (the cube VAO's layout, so a
#: box's X faces carry the texture turned on its side, as they draw).
_BOX_BASE = {
    'south': ((1, 0, 0), (0, 1, 0)), 'north': ((1, 0, 0), (0, 1, 0)),
    'west': ((0, 1, 0), (0, 0, -1)), 'east': ((0, 1, 0), (0, 0, -1)),
    'down': ((1, 0, 0), (0, 0, -1)), 'top': ((1, 0, 0), (0, 0, -1)),
}
_BOX_NORMAL = {
    'south': (0, 0, -1), 'north': (0, 0, 1), 'west': (-1, 0, 0),
    'east': (1, 0, 0), 'down': (0, -1, 0), 'top': (0, 1, 0),
}
#: The size axes a box face's Natural scale divides by the texture's size
#: (the renderer's: X by Y, Z by Y, X by Z).
_BOX_EXTENT = {'south': (0, 1), 'north': (0, 1), 'west': (2, 1), 'east': (2, 1),
               'down': (0, 2), 'top': (0, 2)}

#: Textures a corner never lends a curve.
_NOT_A_SURFACE = ('caulk', 'nodraw', 'skip', 'trigger', 'clip', 'gravity')

#: How far (world units) a wall face may be from the Bevel's edge.
_TOUCH = 0.5

#: The stretch along the curve kept within this (else the walls' textures
#: do not continue into each other, and the first wall's scale is kept).
_MAX_STRETCH = 1.5


class FaceMap:
    """One brush face's texture as drawn: ``T(p) = M @ p + c``."""
    __slots__ = ('texture', 'M', 'c', 'normal', 'offset', 'brush', 'key')

    def __init__(self, texture, M, c, normal, offset, brush=None, key=None):
        self.texture, self.M, self.c = texture, M, c
        self.normal, self.offset = normal, offset
        self.brush, self.key = brush, key

    def at(self, p):
        return self.M @ np.asarray(p, dtype=np.float64) + self.c


_SIZE_CACHE = {}


def texture_pixel_size(name):
    """A texture's ``(width, height)`` in pixels, read from its file's
    header -- what the renderer's Natural scale divides by (128 x 128 when
    it cannot be read, as the renderer falls back)."""
    if name in _SIZE_CACHE:
        return _SIZE_CACHE[name]
    size = (128.0, 128.0)
    try:
        from PIL import Image
        from engine.asset_archives import asset_exists, asset_source
        from engine.asset_paths import confined_path
        path = confined_path('assets', 'textures', name)
        if path is not None and asset_exists(path):
            with Image.open(asset_source(path)) as image:
                size = (float(image.width), float(image.height))
    except Exception:
        pass
    _SIZE_CACHE[name] = size
    return size


def _finish(material, base_A, base_b, extent, texture_size=None):
    """``(M, c)`` of a face whose base coordinates are ``base_A @ p +
    base_b``, drawn with *material* (``brush_faces.Material``)."""
    if material.natural:
        tex = texture_size or texture_pixel_size(material.texture)
        scale = np.array([extent[0] / max(tex[0], 1.0), extent[1] / max(tex[1], 1.0)])
    elif material.uv_scale is not None:
        scale = np.array([float(material.uv_scale[0]), float(material.uv_scale[1])])
    else:
        scale = np.ones(2)
    angle = math.radians(float(material.uv_angle or 0.0))
    co, si = math.cos(angle), math.sin(angle)
    R = np.array([[co, -si], [si, co]])
    shift = np.array([float(material.uv_shift[0]), float(material.uv_shift[1])])
    M = scale[:, None] * (R @ base_A)
    c = scale * (R @ (base_b - 0.5) + 0.5) + shift
    return M, c


def box_face_maps(brush, texture_size=None):
    """Every face of a plain box brush as a :class:`FaceMap`."""
    pos = np.asarray(brush.get('pos') or (0.0, 0.0, 0.0), dtype=np.float64)
    size = np.asarray(brush.get('size') or (64.0, 64.0, 64.0), dtype=np.float64)
    size = np.where(np.abs(size) > 1e-9, size, 1e-9)
    out = []
    for key, rows in _BOX_BASE.items():
        A = np.asarray(rows, dtype=np.float64) / size[None, :]
        b = np.full(2, 0.5) - A @ pos
        material = brush_faces.box_material(brush, key)
        extent = (abs(size[_BOX_EXTENT[key][0]]), abs(size[_BOX_EXTENT[key][1]]))
        M, c = _finish(material, A, b, extent, texture_size)
        n = np.asarray(_BOX_NORMAL[key], dtype=np.float64)
        axis = int(np.argmax(np.abs(n)))
        offset = float(n @ pos) + 0.5 * abs(size[axis])
        out.append(FaceMap(material.texture, M, c, n, offset, brush, key))
    return out


def convex_face_maps(brush, texture_size=None):
    """Every face of a brush with geometry (cut faces too)."""
    convex = brush_geometry.get_convex(brush)
    if convex is None or not convex.is_valid:
        return []
    materials = brush_faces.convex_materials(convex, brush.get('texture_tiling', False))
    out = []
    for face in convex.faces:
        ring = convex.verts[face['indices']]
        us, vs, (u0, eu), (v0, ev) = brush_geometry.face_uv_projection(ring, face)
        uaxis, vaxis = face.get('uv_axes') or brush_geometry.render_uv_axes(face['normal'])
        A = np.array([np.asarray(uaxis, dtype=np.float64) / eu,
                      np.asarray(vaxis, dtype=np.float64) / ev])
        b = np.array([-u0 / eu, -v0 / ev])
        material = materials.get(id(face)) if isinstance(materials, dict) else None
        if material is None:
            material = brush_faces.plane_material(brush, convex.planes[face['plane']])
        M, c = _finish(material, A, b, (eu, ev), texture_size)
        n = np.asarray(face['normal'], dtype=np.float64)
        offset = float(n @ ring.mean(axis=0))
        out.append(FaceMap(material.texture, M, c, n, offset, brush,
                           brush_geometry.face_key(face)))
    return out


def face_maps(brush, texture_size=None):
    if brush_geometry.brush_has_geometry(brush):
        return convex_face_maps(brush, texture_size)
    return box_face_maps(brush, texture_size)


def _could_be_wall(brush):
    if not isinstance(brush, dict) or pg.is_curve(brush):
        return False
    if brush.get('operation') == 'subtract':
        return False
    for flag in ('is_trigger', 'is_mover', 'is_door', 'is_physics',
                 'is_gravity_volume', 'hidden'):
        if brush.get(flag):
            return False
    return True


def _inside(brush, point, eps=_TOUCH):
    """Whether *point* is in *brush* (or on it, within *eps*)."""
    if brush_geometry.brush_has_geometry(brush):
        convex = brush_geometry.get_convex(brush)
        if convex is None or not convex.is_valid:
            return False
        for plane in convex.planes:
            n = np.asarray(plane['n'], dtype=np.float64)
            if n @ point - float(plane['d']) > eps:
                return False
        return True
    pos = np.asarray(brush.get('pos') or (0.0, 0.0, 0.0), dtype=np.float64)
    half = np.abs(np.asarray(brush.get('size') or (64.0, 64.0, 64.0), dtype=np.float64)) * 0.5
    return bool(np.all(np.abs(point - pos) <= half + eps))


def _near(brush, lo, hi, eps=_TOUCH):
    """A cheap first look: whether *brush*'s bounds reach the box lo..hi."""
    from engine import brush_placement
    try:
        cx, cy, cz, hx, hy, hz = brush_placement.world_box(brush)
    except Exception:
        return True
    return (cx - abs(hx) - eps <= hi[0] and cx + abs(hx) + eps >= lo[0]
            and cy - abs(hy) - eps <= hi[1] and cy + abs(hy) + eps >= lo[1]
            and cz - abs(hz) - eps <= hi[2] and cz + abs(hz) + eps >= lo[2])


def wall_face(brushes, edge_points, normal, texture_size=None):
    """The face of one of *brushes* the edge through *edge_points* rests on:
    facing *normal*, its plane through the points, the brush around them."""
    normal = np.asarray(normal, dtype=np.float64)
    pts = np.asarray(edge_points, dtype=np.float64)
    lo, hi = [float(v) for v in pts.min(axis=0)], [float(v) for v in pts.max(axis=0)]
    for brush in brushes:
        if not _could_be_wall(brush) or not _near(brush, lo, hi):
            continue
        if not all(_inside(brush, p) for p in pts):
            continue
        for face in face_maps(brush, texture_size):
            if face.normal @ normal < 0.999:
                continue
            if np.all(np.abs(pts @ face.normal - face.offset) <= _TOUCH):
                return face
    return None


def _usable(texture):
    name = str(texture or '').lower()
    return bool(name) and not any(word in name for word in _NOT_A_SURFACE)


def _upright(along, up):
    """How much a mapping's texture stands up: its v running up the wall
    rather than along it (1: upright, 0: on its side)."""
    total = float(np.abs(along).sum() + np.abs(up).sum())
    return 0.0 if total < 1e-12 else float(abs(up[1]) + abs(along[0])) / total


def corner_mapping(curve, brushes, texture_size=None):
    """``(texture, uv_scale, uv_shift, uv_angle)`` that continues the
    corner's texture across Bevel *curve* -- or None when its two ends do
    not rest on walls showing the same texture."""
    patch = curve[pg.KEY]
    pts = pg.world_points(curve)                      # (h, w, 3)
    h, w = pts.shape[:2]
    if w != 3:
        return None
    a, c, b = pts[0, 0], pts[0, 1], pts[0, 2]
    top = pts[-1, 0]
    up = top - a
    height = float(np.linalg.norm(up))
    if height < 1e-6:
        return None
    up /= height
    t_a, t_b = c - a, b - c
    if np.linalg.norm(t_a) < 1e-6 or np.linalg.norm(t_b) < 1e-6:
        return None
    t_a, t_b = t_a / np.linalg.norm(t_a), t_b / np.linalg.norm(t_b)
    # Each wall faces the room: away from the corner, toward the other end.
    n_a = np.cross(t_a, up)
    n_a *= 1.0 if (b - a) @ n_a > 0 else -1.0
    n_b = np.cross(t_b, up)
    n_b *= 1.0 if (a - b) @ n_b > 0 else -1.0
    wall_a = wall_face(brushes, (a, top, (a + top) * 0.5), n_a, texture_size)
    wall_b = wall_face(brushes, (b, pts[-1, -1], (b + pts[-1, -1]) * 0.5), n_b, texture_size)
    if wall_a is None or wall_b is None:
        return None
    if wall_a.texture != wall_b.texture or not _usable(wall_a.texture):
        return None

    mesh = pg.tessellate(patch)
    eu, ev = mesh.extent                              # what u, v run 0..1 over
    # The curve's texture as an affine map of (distance along it, up it),
    # one wall's carried along the curve: T = G @ (s, y) + origin.
    along_a, up_a = wall_a.M @ t_a, wall_a.M @ up
    along_b, up_b = wall_b.M @ t_b, wall_b.M @ up
    scale = max(float(np.abs(np.concatenate([along_a, up_a])).max()), 1e-12)
    continuous = (np.abs(along_a - along_b).max() <= 1e-3 * scale
                  and np.abs(up_a - up_b).max() <= 1e-3 * scale)
    if continuous or _upright(along_a, up_a) >= _upright(along_b, up_b):
        g_s, g_y, origin = along_a, up_a, wall_a.at(a)
    else:
        # Only one wall can be met without a seam: the one whose texture
        # stands upright (a box's X faces lie theirs on its side).
        g_s, g_y = along_b, up_b
        origin = wall_b.at(b) - g_s * eu
    stretch = 1.0
    if continuous and g_s @ g_s > 1e-12:
        # Arriving on wall B: the stretch along the curve that lands on its
        # texture, give or take whole repeats.
        landing = wall_b.at(b) - origin
        reach = g_s * eu
        target = landing + np.round(reach - landing)
        k = float(target @ reach) / float(reach @ reach)
        if 1.0 / _MAX_STRETCH <= k <= _MAX_STRETCH:
            stretch = k
    G = np.column_stack([g_s * stretch, g_y])         # T = G @ (s, y) + origin
    # The shader's transform for the curve: T = S (R (b - 1/2) + 1/2) + t,
    # b = (s / eu, y / ev).
    K = G @ np.diag([eu, ev])                         # = S R
    angle = math.atan2(K[1, 0], K[1, 1])
    co, si = math.cos(angle), math.sin(angle)
    sy = math.hypot(K[1, 0], K[1, 1])
    sx = K[0, 0] * co - K[0, 1] * si
    if abs(sx) < 1e-9 or sy < 1e-9:
        return None
    S = np.array([sx, sy])
    R = np.array([[co, -si], [si, co]])
    shift = origin - S * (R @ np.array([-0.5, -0.5]) + 0.5)
    shift = shift - np.floor(shift)                   # whole repeats do not show
    return (wall_a.texture, [float(sx), float(sy)],
            [float(shift[0]), float(shift[1])], float(math.degrees(angle)))


def match_corner(curve, brushes, texture_size=None):
    """Give *curve* its corner's texture, lined up (see the module), when
    it is in a corner of one texture. Returns whether it was textured."""
    if not pg.is_curve(curve):
        return False
    found = corner_mapping(curve, [b for b in brushes if b is not curve], texture_size)
    if found is None:
        return False
    texture, scale, shift, angle = found
    return brush_faces.set_face_material(
        curve, pg.FACE_KEY, texture=texture, uv_scale=scale, uv_shift=shift,
        uv_angle=angle, uv_natural=False)
