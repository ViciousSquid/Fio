"""A model's own collision file, and the brushes it is edited as.

A Prop whose Collision is **Simplified** collides as a few convex pieces
instead of its model's triangles. The pieces come from the model's
collision file when it has one -- ``<model>.collision.json`` beside the
model (``catwalk_straight_160.obj`` -> ``catwalk_straight_160.collision.json``),
loose even when the model is in a ``.fiopak`` -- and are generated
otherwise (:mod:`engine.collision_simplify`). The file belongs to the
model: every Prop showing it collides the same way.

The pieces are kept in the model's own space (the space
``LogicCollision._model_file_mesh`` reads a model into), each as the corner
points of a convex hull::

    {"version": 1, "model": "catwalk_straight_160.obj",
     "pieces": [{"points": [[x, y, z], ...]}, ...]}

**Editing** turns the pieces into brushes (:func:`piece_brush`): ordinary
convex brushes, put where the Prop is, clip on every face -- solid and
invisible in Play, drawn see-through while editing -- and marked
:data:`PIECE_KEY` with the Prop's id. Every brush tool edits them, with undo; Play collides with
them as it does with any brush, and the Prop's own collision stands aside
while any are in the scene. Saving takes them back into the model's space
(:func:`brush_model_points`) and writes the file.

NumPy only; no Qt or OpenGL.
"""

from __future__ import annotations

import json
import os

import numpy as np

from engine import brush_geometry as bg
from engine.collision_simplify import SimpleMesh

#: On a piece's brush: the id of the Prop whose collision it is.
PIECE_KEY = 'collision_of'
#: Solid and invisible in Play, drawn see-through while editing: the clip
#: texture (engine.brush_faces.is_clip).
from engine.tool_textures import CLIP as PIECE_TEXTURE  # noqa: E402
#: The collision file's name after the model's own, without its extension.
SUFFIX = '.collision.json'
VERSION = 1

_BOX_FACES = ('north', 'south', 'east', 'west', 'top', 'down')


def resolved_model_path(model_path):
    """Where *model_path* is as an asset: under ``assets/models`` when it
    names one there, as given otherwise (LogicCollision's own rule)."""
    from engine.asset_archives import asset_exists
    path = str(model_path or '').replace('\\', '/')
    under = os.path.join('assets', 'models', path)
    return under.replace('\\', '/') if asset_exists(under) else path


def collision_path(model_path):
    """The collision file of the model at *model_path*."""
    stem, _ext = os.path.splitext(resolved_model_path(model_path))
    return stem + SUFFIX


def has_collision_file(model_path):
    from engine.asset_archives import asset_exists
    return bool(model_path) and asset_exists(collision_path(model_path))


def load_pieces(model_path):
    """The pieces in the model's collision file -- a list of (k, 3) arrays
    in its own space -- or None when it has none (or it cannot be read,
    which is reported)."""
    if not model_path:
        return None
    from engine.asset_archives import asset_bytes
    path = collision_path(model_path)
    data = asset_bytes(path)
    if data is None:
        return None
    try:
        record = json.loads(data.decode('utf-8'))
        pieces = [np.asarray(p['points'], dtype=np.float64).reshape(-1, 3)
                  for p in record.get('pieces', [])]
    except (ValueError, KeyError, TypeError, AttributeError) as exc:
        print(f"[Collision] Cannot read {path}: {exc}")
        return None
    pieces = [p for p in pieces if len(p) >= 4 and np.isfinite(p).all()]
    return pieces or None


def save_pieces(model_path, pieces):
    """Write *pieces* ((k, 3) point arrays in the model's space) as the
    collision file of the model at *model_path*; returns the file's path.
    Raises OSError when it cannot be written."""
    path = collision_path(model_path)
    record = {
        'version': VERSION,
        'model': os.path.basename(resolved_model_path(model_path)),
        'pieces': [{'points': [[round(float(v), 4) for v in point] for point in piece]}
                   for piece in pieces],
    }
    folder = os.path.dirname(path)
    if folder:
        os.makedirs(folder, exist_ok=True)
    temporary = path + '.tmp'
    with open(temporary, 'w', encoding='utf-8') as handle:
        json.dump(record, handle, indent=1)
    os.replace(temporary, path)
    return path


def hull(points):
    """The :class:`ConvexGeometry` around *points*, or None when they
    enclose nothing."""
    planes = bg.convex_hull_planes(np.asarray(points, dtype=np.float64))
    if not planes:
        return None
    shape = bg.ConvexGeometry(planes)
    return shape if shape.is_valid and len(shape.verts) >= 4 else None


def pieces_mesh(pieces):
    """One :class:`SimpleMesh` of *pieces*: each piece's hull, its faces
    fanned into triangles wound outward."""
    vertices, triangles, kept = [], [], []
    for piece in pieces:
        shape = hull(piece)
        if shape is None:
            continue
        base = sum(len(v) for v in vertices)
        verts = np.asarray(shape.verts, dtype=np.float64)
        centre = verts.mean(axis=0)
        for face in shape.faces:
            ring = list(face['indices'])
            for k in range(1, len(ring) - 1):
                tri = [ring[0], ring[k], ring[k + 1]]
                a, b, c = verts[tri]
                if np.dot(np.cross(b - a, c - a), a - centre) < 0:
                    tri = [tri[0], tri[2], tri[1]]
                triangles.append([base + i for i in tri])
        vertices.append(verts)
        kept.append(verts.copy())
    if not kept:
        return None
    return SimpleMesh(np.concatenate(vertices), np.asarray(triangles, dtype=np.int64),
                      pieces=kept)


# -- the Prop's transform ------------------------------------------------------

def prop_transform(thing):
    """``(basis 3x3, position)`` of a Prop's model: model space to world,
    the renderer's own transform (``logic_collision.model_basis``)."""
    from engine.logic_collision import model_basis
    props = thing.properties
    scale = props.get('scale', 1.0)
    if isinstance(scale, (int, float)):
        scale = [scale] * 3
    pos = thing.pos
    if hasattr(pos, 'x'):
        pos = [pos.x, pos.y, pos.z]
    basis = model_basis(props.get('rotation', [0, 0, 0]), [float(v) for v in scale][:3])
    return basis, np.asarray([float(v) for v in pos][:3], dtype=np.float64)


def to_world(points, thing):
    basis, pos = prop_transform(thing)
    return np.asarray(points, dtype=np.float64) @ basis.T + pos


def to_model(points, thing):
    """World *points* into the model space of *thing* (None when its
    transform cannot be undone: a zero scale)."""
    basis, pos = prop_transform(thing)
    if abs(float(np.linalg.det(basis))) < 1e-12:
        return None
    return (np.asarray(points, dtype=np.float64) - pos) @ np.linalg.inv(basis).T


# -- pieces as brushes ------------------------------------------------------------

def prop_id(thing):
    return str(thing.properties.get('id') or '')


def is_piece(brush, thing=None):
    """Whether *brush* is a collision piece (of *thing*, when given)."""
    if not isinstance(brush, dict) or not brush.get(PIECE_KEY):
        return False
    return thing is None or brush.get(PIECE_KEY) == prop_id(thing)


def piece_brush(world_points, thing, name=None):
    """A brush around *world_points* (a convex hull) for editing a piece of
    *thing*'s collision: clip on every face, marked :data:`PIECE_KEY`.
    None when the points enclose nothing."""
    pts = np.asarray(world_points, dtype=np.float64).reshape(-1, 3)
    if len(pts) < 4:
        return None
    lo, hi = pts.min(axis=0), pts.max(axis=0)
    size = np.maximum(hi - lo, 1e-3)
    brush = {
        'pos': [float(v) for v in (lo + hi) * 0.5],
        'size': [float(v) for v in size],
        'operation': 'add',
        'textures': {face: PIECE_TEXTURE for face in _BOX_FACES},
        PIECE_KEY: prop_id(thing),
        'name': name or 'collision',
    }
    shape = hull(pts)
    if shape is None:
        return None
    box = np.array([[hi[0] if b & 4 else lo[0], hi[1] if b & 2 else lo[1],
                     hi[2] if b & 1 else lo[2]] for b in range(8)])
    if not _same_points(shape.verts, box):
        # Not the box around it (a turned Prop, or an edited piece): the
        # brush is the hull, its faces keeping the box's clip.
        if not bg.rebuild_brush_from_points(brush, shape.verts):
            return None
    return brush


def _same_points(a, b, eps=1e-4):
    a = np.asarray(a, dtype=np.float64)
    b = np.asarray(b, dtype=np.float64)
    if len(a) != len(b):
        return False
    d = np.linalg.norm(a[:, None, :] - b[None, :, :], axis=2)
    return bool((d.min(axis=1) < eps).all())


def brush_world_points(brush):
    """The corners of a piece's brush, in world space."""
    shape = bg.get_shape(brush)
    if shape is None or not shape.is_valid:
        return None
    return np.asarray(shape.verts, dtype=np.float64)


def brushes_to_pieces(brushes, thing):
    """The pieces *brushes* make, in *thing*'s model space."""
    pieces = []
    for brush in brushes:
        world = brush_world_points(brush)
        if world is None or len(world) < 4:
            continue
        local = to_model(world, thing)
        if local is not None:
            pieces.append(local)
    return pieces
