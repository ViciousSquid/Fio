"""A brush that is a physics object: a prop_physics made from a brush.

Right-clicking a brush in the editor and choosing *Convert to prop_physics*
sets :data:`FLAG` on it. It stays a brush -- moved, resized, clipped and
textured as any brush is -- and in play Soma simulates it: it falls, is
pushed, stacks, topples and crushes as a prop_physics does.

Its settings are the prop_physics' own, kept on the brush under
``physics_`` names (:data:`DEFAULTS`) so they meet no brush key of another
kind (a mover's ``speed``). Its mass is not stored: it is the brush's
volume times its density, so a brush made bigger is heavier however it was
made bigger, and setting a mass by hand sets the density that gives it
(:func:`set_mass`). Mass is kilograms: a 64-unit cube of density 1 weighs
20 kg (:data:`engine.physics.rules.STANDARD_MASS`), a prop_physics'
default; one of 140 units is heavy, 200 kg or more
(:data:`engine.physics.rules.HEAVY_MASS`). Density is a ratio (1 is the
standard), so brushes store nothing a change of mass unit touches.

The rules' constants and the brush's own geometry only: the editor reads it.
"""
from __future__ import annotations

import math

from .rules import MIN_MASS as _MIN_BODY_MASS, STANDARD_MASS

#: The brush key that makes a brush a physics object.
FLAG = 'is_physics'

#: The volume (cubic units) that weighs UNIT_MASS at density 1: a 64-unit
#: cube, about the player's own volume.
UNIT_VOLUME = 64.0 ** 3

#: What UNIT_VOLUME weighs at density 1, in kilograms: the standard body.
UNIT_MASS = STANDARD_MASS

#: The lightest a brush is, however small, in kilograms.
MIN_MASS = _MIN_BODY_MASS

#: Its settings and what a brush takes when it is made one. Collision is
#: the brush's own shape (``mesh``) unless set to its box (``aabb``); an
#: unclipped brush is its box either way.
DEFAULTS = {
    'physics_density': 1.0,
    'physics_collision': 'mesh',
    'physics_solid': True,
    'physics_gravity': True,
    'physics_friction': 0.55,
    'physics_bounciness': 0.0,
    'physics_linear_damping': 0.08,
    'physics_angular_damping': 0.12,
    'physics_rolls': False,
    'physics_topples': False,
}


def is_physics_brush(brush) -> bool:
    return isinstance(brush, dict) and bool(brush.get(FLAG))


def make(brush) -> None:
    """Make *brush* a physics object, keeping any settings it had."""
    brush[FLAG] = True
    for key, value in DEFAULTS.items():
        brush.setdefault(key, value)


def unmake(brush) -> None:
    """Make *brush* a plain brush again: its physics settings go with it."""
    brush.pop(FLAG, None)
    for key in DEFAULTS:
        brush.pop(key, None)


def setting(brush, key):
    """One of *brush*'s physics settings (:data:`DEFAULTS` names)."""
    value = brush.get(key)
    return DEFAULTS[key] if value is None else value


def volume(brush) -> float:
    """The brush's volume in cubic units: its clipped shape's, or its box's."""
    from engine import brush_geometry
    convex = brush_geometry.local_convex(brush)
    if convex is not None and convex.is_valid:
        verts = convex.verts
        c = verts.mean(axis=0)
        total = 0.0
        for face in convex.faces:
            ring = face['indices']
            a = verts[ring[0]] - c
            for k in range(1, len(ring) - 1):
                b, d = verts[ring[k]] - c, verts[ring[k + 1]] - c
                total += abs(float(a[0] * (b[1] * d[2] - b[2] * d[1])
                                   - a[1] * (b[0] * d[2] - b[2] * d[0])
                                   + a[2] * (b[0] * d[1] - b[1] * d[0])))
        return total / 6.0
    size = brush.get('size') or (64.0, 64.0, 64.0)
    return abs(float(size[0]) * float(size[1]) * float(size[2]))


def mass(brush) -> float:
    """What *brush* weighs, in kilograms: its volume times its density."""
    density = max(0.0, _number(setting(brush, 'physics_density'), 1.0))
    return max(MIN_MASS, density * UNIT_MASS * volume(brush) / UNIT_VOLUME)


def set_mass(brush, value) -> None:
    """Make *brush* weigh *value* kilograms at its present size: its density
    is set to what gives that mass, so it goes on scaling with the brush."""
    size = UNIT_MASS * volume(brush) / UNIT_VOLUME
    if size <= 0.0:
        return
    brush['physics_density'] = max(MIN_MASS, _number(value, UNIT_MASS)) / size


def body_properties(brush) -> dict:
    """The prop_physics properties Soma reads, from *brush*'s settings."""
    collision = str(setting(brush, 'physics_collision')).lower()
    return {
        'type': 'prop_physics',
        'physics_enabled': True,
        'mass': mass(brush),
        'no_collision': not bool(setting(brush, 'physics_solid')),
        'gravity': bool(setting(brush, 'physics_gravity')),
        'friction': _number(setting(brush, 'physics_friction'), 0.55),
        'bounciness': _number(setting(brush, 'physics_bounciness'), 0.0),
        'linear_damping': _number(setting(brush, 'physics_linear_damping'), 0.08),
        'angular_damping': _number(setting(brush, 'physics_angular_damping'), 0.12),
        'rolls': bool(setting(brush, 'physics_rolls')),
        'topples': bool(setting(brush, 'physics_topples')),
        'collision_shape': 'aabb' if collision == 'aabb' else 'mesh',
        'rotation': [0.0, 0.0, 0.0],
        # A brush is its box: one that topples goes over as a box (a crate),
        # never as a barrel -- it has no model to say it is round.
        'brush_body': True,
    }


def _number(value, default):
    try:
        out = float(value)
    except (TypeError, ValueError):
        return default
    return out if math.isfinite(out) else default


#: Keys play puts on a physics brush while Soma has it, and takes off at
#: the end (:func:`release`). Never saved.
PLAY_KEYS = ('_physics_body', '_physics_entity', '_body_geometry')


class BrushBody:
    """What Soma simulates for a physics brush in play: an entity as Soma
    knows one -- ``pos`` (the brush's centre, where its body's is) and
    ``properties`` (:func:`body_properties`) -- standing for the brush.
    Soma writes the body's pose here and hands it to the brush as its
    runtime transform, which draws it there."""

    def __init__(self, brush, centre):
        self.brush = brush
        self.pos = [float(centre[0]), float(centre[1]), float(centre[2])]
        self.properties = body_properties(brush)
        name = brush.get('name')
        if name:
            self.properties['name'] = name


def prepare(brush):
    """Make *brush* a body for this play session: marks it so the static
    world (the spatial grid, the player's own collision) leaves it to Soma,
    and returns the collision entry Soma takes -- the brush itself, its
    shape its box, or (Collision Shape Mesh, a clipped brush) its own faces.
    Expects the angled-brush bake to have run: a clipped brush then carries
    its world-space triangles, which Mesh keeps and AABB drops."""
    from engine import brush_geometry
    from engine.brush_placement import world_box
    mesh = (str(setting(brush, 'physics_collision')).lower() != 'aabb'
            and brush_geometry.brush_has_geometry(brush)
            and brush.get('_collision_mode') == 'mesh')
    if not mesh:
        for key in ('_collision_mode', '_mesh_triangles', '_mesh_bounds', '_mesh_planes'):
            brush.pop(key, None)
    cx, cy, cz = world_box(brush)[:3]
    entity = BrushBody(brush, (cx, cy, cz))
    brush['_physics_body'] = True
    brush['_physics_entity'] = entity
    if mesh:
        # The player meets its faces, turned with it (Soma's proxy).
        brush['_body_geometry'] = brush['geometry']
    else:
        brush.pop('_body_geometry', None)
    return brush


def release(brush):
    """Take this play session's keys off *brush* (:data:`PLAY_KEYS`)."""
    for key in PLAY_KEYS:
        brush.pop(key, None)
