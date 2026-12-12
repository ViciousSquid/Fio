"""
Which actor is under the cursor: a ray test against the published tables.

The play view's entity picker (``QtGameView.begin_actor_pick``) asks this
module for the actor a screen ray hits. It reads the same dense projection the
renderer drew the frame from -- :class:`~engine.entity_table.EntityTable` for
the actors and :class:`~engine.render_table.RenderTable` for the walls in front
of them -- so a pick is a handful of vectorised operations over numeric
columns, with no walk over the scene's objects.

* **Actors** are the table's monster rows that are not hidden (Big World
  parks through ``hidden``, so a parked actor cannot be picked). Each is a
  sphere centred on its row position -- where the sprite pass centres the
  billboard -- with half the billboard's larger side as radius, so aiming at a
  tall sprite's head hits it.
* **Occluders** are the visible solid brushes (``CLASS_SHADOW_CASTER``: not a
  trigger, fog, water, glass or glow volume, not a subtract brush), tested as
  the boxes the renderer draws -- ``centre +/- half``, turned by the row's
  ``rot`` about its centre, so a swung door or a spinning mover occludes where
  it is drawn. An actor behind a wall is not clickable; a trigger volume around
  it does not get in the way. Terrain does not occlude.

The nearest actor hit in front of the nearest wall wins.
"""

from __future__ import annotations

import numpy as np

#: Smallest pick-sphere radius, so a tiny sprite can still be clicked.
MIN_PICK_RADIUS = 24.0

#: No actor was hit.
NO_SLOT = -1


def _as_vec(value):
    return np.asarray([float(value[0]), float(value[1]), float(value[2])],
                      dtype=np.float64)


def _box_entries(ray_o, ray_d, render_table, rows):
    """Distance along the ray to where it enters each of *rows*' boxes, or
    ``inf`` for a box it misses or that the eye is inside (one does not
    occlude, or get picked by, a click from within)."""
    from engine.render_table import rotation_matrices
    bounds = render_table.bounds[rows]
    half = bounds[:, 3:6]
    # Every ray in the box's own frame, where the box is centred at the origin
    # and axis-aligned: o' = R^T (o - c), d' = R^T d. Unrotated rows (almost
    # all of them) need only the translation.
    o = np.broadcast_to(_as_vec(ray_o) - bounds[:, 0:3], half.shape).copy()
    d = np.broadcast_to(_as_vec(ray_d), half.shape).copy()
    turned, r = rotation_matrices(render_table.rot[rows])
    if len(turned):
        o[turned] = np.einsum('nji,nj->ni', r, o[turned])
        d[turned] = np.einsum('nji,nj->ni', r, d[turned])
    lo, hi = -half, half
    with np.errstate(divide='ignore', invalid='ignore'):
        inv = 1.0 / d
        t1 = (lo - o) * inv
        t2 = (hi - o) * inv
    t_near = np.fmin(t1, t2)
    t_far = np.fmax(t1, t2)
    # An axis the ray runs parallel to: inside the slab it constrains nothing,
    # outside it the box is missed.
    flat = d == 0.0
    if flat.any():
        inside = (o >= lo) & (o <= hi)
        t_near[flat] = np.where(inside[flat], -np.inf, np.inf)
        t_far[flat] = np.where(inside[flat], np.inf, -np.inf)
    enter = np.max(t_near, axis=1)
    leave = np.min(t_far, axis=1)
    hit = (enter <= leave) & (leave > 0.0) & (enter > 0.0)
    return np.where(hit, enter, np.inf)


def nearest_wall(ray_o, ray_d, render_table, limit=np.inf) -> float:
    """Distance along the ray to the first visible solid brush, or *limit*."""
    if render_table is None or not getattr(render_table, 'count', 0):
        return float(limit)
    from engine.render_table import CLASS_SHADOW_CASTER
    n = render_table.count
    solid = ((render_table.class_bits[:n] & CLASS_SHADOW_CASTER) != 0) \
        & ~render_table.hidden[:n]
    rows = np.flatnonzero(solid)
    if not len(rows):
        return float(limit)
    entries = _box_entries(ray_o, ray_d, render_table, rows)
    return float(min(limit, entries.min()))


def pick_moving_brush(ray_o, ray_d, render_table):
    """``(row, distance)`` of the door or mover the ray hits first, in front of
    every other wall, or ``(NO_SLOT, inf)``. *ray_d* must be unit length."""
    if render_table is None or not getattr(render_table, 'count', 0):
        return NO_SLOT, np.inf
    from engine.render_table import CLASS_DYNAMIC
    n = render_table.count
    rows = np.flatnonzero(((render_table.class_bits[:n] & CLASS_DYNAMIC) != 0)
                          & ~render_table.hidden[:n])
    if not len(rows):
        return NO_SLOT, np.inf
    entries = _box_entries(ray_o, ray_d, render_table, rows)
    best = int(np.argmin(entries))
    t = float(entries[best])
    # A door is solid itself, so it is its own nearest wall: a hair of slack.
    if not np.isfinite(t) or t > nearest_wall(ray_o, ray_d, render_table) + 1e-6:
        return NO_SLOT, np.inf
    return int(rows[best]), t


def pick_actor(ray_o, ray_d, entity_table, render_table=None,
               min_radius: float = MIN_PICK_RADIUS) -> int:
    """The entity-table slot of the actor the ray hits first, or ``NO_SLOT``.

    *ray_d* must be unit length. Brushes in *render_table* occlude; pass None
    to ignore walls.
    """
    return pick_actor_hit(ray_o, ray_d, entity_table, render_table, min_radius)[0]


def pick_target(ray_o, ray_d, entity_table, render_table=None,
                min_radius: float = MIN_PICK_RADIUS):
    """What a click picks when doors and movers count too: ``('actor',
    slot)``, ``('brush', row)`` (a door or mover of *render_table*) or None,
    whichever the ray reaches first."""
    hit = pick_target_hit(ray_o, ray_d, entity_table, render_table, min_radius)
    return None if hit is None else hit[:2]


def pick_target_hit(ray_o, ray_d, entity_table, render_table=None,
                    min_radius: float = MIN_PICK_RADIUS):
    """:func:`pick_target` with the distance: ``(kind, index, distance)``."""
    slot, t_actor = pick_actor_hit(ray_o, ray_d, entity_table, render_table, min_radius)
    row, t_brush = pick_moving_brush(ray_o, ray_d, render_table)
    if slot == NO_SLOT and row == NO_SLOT:
        return None
    if row != NO_SLOT and (slot == NO_SLOT or t_brush < t_actor):
        return ('brush', row, t_brush)
    return ('actor', slot, t_actor)


def pick_actor_hit(ray_o, ray_d, entity_table, render_table=None,
                   min_radius: float = MIN_PICK_RADIUS):
    """``(slot, distance)`` of the actor the ray hits first, or
    ``(NO_SLOT, inf)``; see :func:`pick_actor`."""
    miss = (NO_SLOT, np.inf)
    if entity_table is None:
        return miss
    slots = np.asarray(getattr(entity_table, 'monster_slots', ()), dtype=np.intp)
    if not len(slots):
        return miss
    slots = slots[~entity_table.hidden[slots]]
    if not len(slots):
        return miss
    o, d = _as_vec(ray_o), _as_vec(ray_d)
    # The fancy index is already a fresh array; asarray only guards the dtype
    # (the column is float64, so it costs nothing).
    centres = np.asarray(entity_table.pos[slots], dtype=np.float64)
    radius = np.maximum(entity_table.sprite_size[slots].max(axis=1) * 0.5,
                        float(min_radius)).astype(np.float64)
    oc = o - centres
    b = oc @ d
    c = np.einsum('ij,ij->i', oc, oc) - radius * radius
    disc = b * b - c
    hit = disc >= 0.0
    if not hit.any():
        return miss
    root = np.sqrt(np.where(hit, disc, 0.0))
    t = -b - root
    # The eye inside a sphere: the far crossing is the one in front of it.
    t = np.where(t > 0.0, t, -b + root)
    hit &= t > 0.0
    if not hit.any():
        return miss
    wall = nearest_wall(o, d, render_table)
    hit &= t < wall
    if not hit.any():
        return miss
    candidates = np.flatnonzero(hit)
    best = candidates[np.argmin(t[candidates])]
    return int(slots[best]), float(t[best])
