"""Where something added from a menu or the Asset Browser goes.

New models used to appear at the world origin, wherever the user was. They
now go where the user is: just ahead of the editor camera (along its heading,
so the new object is in view rather than underneath the camera), stopped
short of the first wall in the way, and set down on the floor -- the highest
solid brush top, or the terrain, below that point.

Qt-free: the editor passes the camera and the scene in.
"""

from __future__ import annotations

import math

from engine.brush_placement import ray_box_entry, world_box
from engine.constants import is_solid_world_brush

#: How far ahead of the camera a new object is placed, in world units.
PLACE_AHEAD = 160.0
#: How far short of a wall in the way it stops.
WALL_MARGIN = 24.0


def _solid_boxes(brushes):
    for brush in brushes or ():
        try:
            if is_solid_world_brush(brush):
                yield world_box(brush)
        except Exception:
            continue                    # a malformed brush is not a floor


def floor_below(x, z, top_y, brushes, terrain=None):
    """The highest solid surface at (x, z) no higher than *top_y*, or None."""
    best = None
    for cx, cy, cz, hx, hy, hz in _solid_boxes(brushes):
        if abs(x - cx) <= hx and abs(z - cz) <= hz:
            top = cy + hy
            if top <= top_y and (best is None or top > best):
                best = top
    if terrain is not None:
        try:
            ground = terrain.get_height_at_safe(x, z)
        except Exception:
            ground = None
        if ground is not None and ground <= top_y and (best is None or ground > best):
            best = float(ground)
    return best


def standing_feet(x, z, feet_y, height, brushes, terrain=None):
    """The lowest feet height at or above *feet_y* where a body *height* tall
    standing at (x, z) is in no solid brush and not under the terrain.

    For a new PlayerStart: never created in the ground. It is raised onto the
    floor it was put inside, and onto whatever that leaves it inside (a stack
    of brushes), never lowered. The column under (x, z) is what counts, not
    the body's whole footprint, so a start put beside a wall is not lifted on
    top of the wall. An angled brush counts as its bounding box. A surface the
    feet only touch does not count.
    """
    feet = float(feet_y)
    if terrain is not None:
        try:
            ground = terrain.get_height_at_safe(x, z)
        except Exception:
            ground = None
        if ground is not None and float(ground) > feet:
            feet = float(ground)
    column = [(cy - hy, cy + hy) for cx, cy, cz, hx, hy, hz in _solid_boxes(brushes)
              if abs(x - cx) <= hx and abs(z - cz) <= hz]
    eps = 1e-6
    for _ in range(len(column) + 1):    # each pass lifts past at least one box
        raised = feet
        for bottom, top in column:
            if bottom < feet + height - eps and top > feet + eps:
                raised = max(raised, top)
        if raised == feet:
            break
        feet = raised
    return feet


def placement_ahead(camera_pos, yaw_degrees, brushes, terrain=None,
                    distance=PLACE_AHEAD, grid=0):
    """``[x, y, z]`` for a new object placed in front of the camera.

    *yaw_degrees* is the editor camera's yaw (its front vector is
    ``(cos yaw, ., sin yaw)``). The point is *distance* ahead on the
    horizontal, pulled back to stop :data:`WALL_MARGIN` short of the first
    solid brush the camera looks through, snapped to *grid* (0: no snap) and
    dropped onto the floor below. With no floor under it, it stays at the
    camera's height.
    """
    ox, oy, oz = float(camera_pos[0]), float(camera_pos[1]), float(camera_pos[2])
    yaw = math.radians(float(yaw_degrees))
    dx, dz = math.cos(yaw), math.sin(yaw)
    reach = float(distance)
    origin, direction = (ox, oy, oz), (dx, 0.0, dz)
    for box in _solid_boxes(brushes):
        t = ray_box_entry(box, origin, direction)
        if t is not None and t < reach + WALL_MARGIN:
            reach = max(0.0, t - WALL_MARGIN)
    x, z = ox + dx * reach, oz + dz * reach
    if grid and grid > 0:
        x = round(x / grid) * grid
        z = round(z / grid) * grid
    floor = floor_below(x, z, oy, brushes, terrain)
    y = oy if floor is None else floor
    return [float(x), float(y), float(z)]


# -- never created inside solid geometry ---------------------------------------

#: Half the box a point Thing (a light, a logic entity, a node...) takes up
#: when it is kept clear of solid brushes: its editor marker.
POINT_HALF = 8.0

#: How far a new Thing is pushed, at most, to get it clear; past that the
#: smallest push upwards is used whatever it meets.
MAX_PUSH = 4096.0


def thing_half_extents(thing):
    """``(hx, hy, hz)``: half the box *thing* fills about its ``pos``.

    A PlayerStart's player hull, a Monster's sprite, a Portal's opening, a
    prop's collision box or sprite; any other Thing its editor marker
    (:data:`POINT_HALF` each way).
    """
    from engine.constants import PLAYER_HULL_SIZE
    props = getattr(thing, 'properties', None) or {}
    kind = props.get('type') or type(thing).__name__.lower()

    def num(value, fallback=0.0):
        try:
            return float(value)
        except (TypeError, ValueError):
            return fallback

    if kind == 'playerstart':
        return tuple(float(s) / 2.0 for s in PLAYER_HULL_SIZE)
    if 'sprite_width' in props or 'sprite_height' in props:
        w = num(props.get('sprite_width'), 2 * POINT_HALF)
        h = num(props.get('sprite_height'), 2 * POINT_HALF)
        return (w / 2.0, h / 2.0, w / 2.0)
    if kind == 'portal':
        w = num(props.get('width'), 2 * POINT_HALF)
        h = num(props.get('height'), 2 * POINT_HALF)
        return (w / 2.0, h / 2.0, w / 2.0)
    collision = props.get('collision_size')
    try:
        if collision and any(float(c) > 0 for c in collision):
            return tuple(max(float(c), 2 * POINT_HALF) / 2.0 for c in collision[:3])
    except (TypeError, ValueError):
        pass
    sprite = props.get('sprite_size')
    try:
        if sprite:
            w, h = float(sprite[0]), float(sprite[1])
            return (w / 2.0, h / 2.0, w / 2.0)
    except (TypeError, ValueError, IndexError):
        pass
    return (POINT_HALF, POINT_HALF, POINT_HALF)


def _overlaps(centre, half, box, eps=1e-6):
    cx, cy, cz, hx, hy, hz = box
    return (abs(centre[0] - cx) < half[0] + hx - eps
            and abs(centre[1] - cy) < half[1] + hy - eps
            and abs(centre[2] - cz) < half[2] + hz - eps)


def _terrain_floor(terrain, x, z):
    if terrain is None:
        return None
    try:
        ground = terrain.get_height_at_safe(x, z)
    except Exception:
        return None
    return None if ground is None else float(ground)


def _push(centre, half, boxes, terrain, axis, sign):
    """*centre* pushed along one axis (``sign`` +1 / -1) until the box is in
    no solid brush, lifted above the terrain on the way; None when that
    takes more than :data:`MAX_PUSH`."""
    pos = list(centre)
    start = pos[axis]
    for _ in range(len(boxes) + 2):
        moved = False
        ground = _terrain_floor(terrain, pos[0], pos[2])
        if ground is not None and pos[1] - half[1] < ground - 1e-6:
            if axis != 1 or sign < 0:
                return None             # sideways or down: still under ground
            pos[1] = ground + half[1]
            moved = True
        for box in boxes:
            if _overlaps(pos, half, box):
                face = box[axis] + sign * box[3 + axis]
                pos[axis] = face + sign * half[axis]
                moved = True
        if not moved:
            return pos if abs(pos[axis] - start) <= MAX_PUSH else None
    return None


def clear_of_solid(pos, half, brushes, terrain=None, depth_axis=None):
    """``[x, y, z]``: *pos* moved the least it takes for a box of half-size
    *half* about it to be in no solid brush and not under the terrain.

    Where it is already clear it stays put. Otherwise it is pushed straight
    out along one axis -- up, or either way along x or z, never down (under
    the floor) -- whichever is the shortest move. A tie goes to *depth_axis*
    (the axis a 2D view does not show, so the point clicked stays under the
    cursor), then to up. An angled brush counts as its bounding box. With no
    way out within :data:`MAX_PUSH` it goes up regardless.
    """
    centre = [float(c) for c in pos]
    half = [float(h) for h in half]
    boxes = list(_solid_boxes(brushes))
    ground = _terrain_floor(terrain, centre[0], centre[2])
    if (not any(_overlaps(centre, half, box) for box in boxes)
            and (ground is None or centre[1] - half[1] >= ground - 1e-6)):
        return centre
    order = []
    if depth_axis in (0, 2):
        order += [(depth_axis, 1), (depth_axis, -1)]
    order.append((1, 1))
    for axis in (0, 2):
        for sign in (1, -1):
            if (axis, sign) not in order:
                order.append((axis, sign))
    best = None
    for axis, sign in order:
        moved = _push(centre, half, boxes, terrain, axis, sign)
        if moved is None:
            continue
        distance = sum(abs(a - b) for a, b in zip(moved, centre))
        if best is None or distance < best[0] - 1e-6:
            best = (distance, moved)
    if best is not None:
        return best[1]
    # Boxed in: straight up, past everything, whatever the distance.
    pos_up = list(centre)
    for _ in range(len(boxes) + 2):
        hit = [b for b in boxes if _overlaps(pos_up, half, b)]
        ground = _terrain_floor(terrain, pos_up[0], pos_up[2])
        if ground is not None and pos_up[1] - half[1] < ground:
            pos_up[1] = ground + half[1]
            continue
        if not hit:
            break
        pos_up[1] = max(b[1] + b[4] for b in hit) + half[1]
    return pos_up


def place_thing_clear(thing, brushes, terrain=None, depth_axis=None):
    """Move *thing* (its ``pos``) out of any solid brush or terrain it was
    created inside (:func:`clear_of_solid`). Returns whether it moved."""
    pos = [float(c) for c in thing.pos]
    moved = clear_of_solid(pos, thing_half_extents(thing), brushes,
                           terrain=terrain, depth_axis=depth_axis)
    if all(abs(a - b) < 1e-9 for a, b in zip(moved, pos)):
        return False
    thing.pos = moved
    return True
