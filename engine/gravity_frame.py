"""The player's gravity frame: the world as the player stands in it.

Inside a gravity volume (engine.gravity_volumes) down is one of the six
world axes. The player's physics (engine.player) is written for down being
-y; rather than teach every pass another axis, a tick inside a volume runs
those same passes in a *local frame* whose -y is that volume's down, and
the results are carried back out. The map between the two is a rotation
by quarter turns -- a signed permutation of the axes -- so it is exact:
an axis-aligned box is an axis-aligned box in either frame, no float is
rounded by it, and a convex brush's frame composes with it into another
:class:`engine.brush_placement.Frame`.

``G`` (:attr:`GravityFrame.m`, the nine entries row by row) takes a local
vector into world space, ``w = G l``; its transpose takes it back. Its
columns are the world images of the local x, y and z axes, picked for each
down so the determinant is +1 (a rotation, never a mirror):

========  =====================
down      columns (local x, y, z)
========  =====================
down      +X, +Y, +Z (the world)
up        +X, -Y, -Z
north     +X, -Z, +Y
south     +X, +Z, -Y
east      +Y, -X, +Z
west      +Y, +X, -Z
========  =====================

What the player collides with is handed to the passes in the local frame
(:meth:`GravityFrame.localise`): a box as a box copy of its world bounds, a
convex shape with its frame composed with this one, a model's surface mesh
as a copy turned into it. Each copy keeps the world brush as ``_src`` (see
:func:`source_of`), so ``ground_object`` names the real brush again once
the tick is carried out (a mover carries what stands on it by identity).
Copies are kept per frame against what they were made from -- a static
brush is copied once, a mover again only when it moves.

The world (down = -y) has no frame: :func:`frame_for` answers None, and the
player takes exactly the path it always did.
"""

from __future__ import annotations

import math

import glm
import numpy as np

from .brush_placement import Frame, world_bounds
from .constants import brush_aabb_bounds

#: Local -> world, columns as above, for each down vector.
_COLUMNS = {
    (0.0, 1.0, 0.0): ((1, 0, 0), (0, -1, 0), (0, 0, -1)),      # up
    (0.0, 0.0, 1.0): ((1, 0, 0), (0, 0, -1), (0, 1, 0)),       # north
    (0.0, 0.0, -1.0): ((1, 0, 0), (0, 0, 1), (0, -1, 0)),      # south
    (1.0, 0.0, 0.0): ((0, 1, 0), (-1, 0, 0), (0, 0, 1)),       # east
    (-1.0, 0.0, 0.0): ((0, 1, 0), (1, 0, 0), (0, 0, -1)),      # west
}

#: Copies a frame keeps before it starts again (a level's worth of brushes
#: near the player is far fewer).
_CACHE_LIMIT = 8192


def _key(down):
    return (float(down[0]) + 0.0, float(down[1]) + 0.0, float(down[2]) + 0.0)


class GravityFrame:
    """One of the five turned frames (see the module docstring)."""

    __slots__ = ('down', 'up', 'm', 'mt', '_mat', '_copies')

    def __init__(self, down):
        self.down = _key(down)
        cx, cy, cz = _COLUMNS[self.down]
        #: ``G`` row by row: ``m[3*i + j]`` is world axis i of local axis j.
        self.m = (cx[0], cy[0], cz[0], cx[1], cy[1], cz[1], cx[2], cy[2], cz[2])
        #: ``G^T`` row by row.
        self.mt = (cx[0], cx[1], cx[2], cy[0], cy[1], cy[2], cz[0], cz[1], cz[2])
        self.up = (-self.down[0], -self.down[1], -self.down[2])
        self._mat = np.array(self.m, dtype=np.float64).reshape(3, 3)
        self._copies = {}

    def __repr__(self):
        return 'GravityFrame(down=%r)' % (self.down,)

    # --- points and directions -------------------------------------------

    def to_world(self, x, y, z):
        m = self.m
        return (m[0] * x + m[1] * y + m[2] * z,
                m[3] * x + m[4] * y + m[5] * z,
                m[6] * x + m[7] * y + m[8] * z)

    def to_local(self, x, y, z):
        t = self.mt
        return (t[0] * x + t[1] * y + t[2] * z,
                t[3] * x + t[4] * y + t[5] * z,
                t[6] * x + t[7] * y + t[8] * z)

    def vec_to_world(self, v):
        return glm.vec3(*self.to_world(float(v.x), float(v.y), float(v.z)))

    def vec_to_local(self, v):
        return glm.vec3(*self.to_local(float(v.x), float(v.y), float(v.z)))

    def box_to_world(self, lo, hi):
        """The world box of the local box *lo*..*hi* (glm vectors)."""
        a = self.to_world(float(lo.x), float(lo.y), float(lo.z))
        b = self.to_world(float(hi.x), float(hi.y), float(hi.z))
        return (glm.vec3(min(a[0], b[0]), min(a[1], b[1]), min(a[2], b[2])),
                glm.vec3(max(a[0], b[0]), max(a[1], b[1]), max(a[2], b[2])))

    def bounds_to_local(self, bounds):
        """``(lo_x, lo_y, lo_z, hi_x, hi_y, hi_z)`` world -> the same, local."""
        a = self.to_local(bounds[0], bounds[1], bounds[2])
        b = self.to_local(bounds[3], bounds[4], bounds[5])
        return (min(a[0], b[0]), min(a[1], b[1]), min(a[2], b[2]),
                max(a[0], b[0]), max(a[1], b[1]), max(a[2], b[2]))

    # --- what the player collides with ---------------------------------

    def _box_copy(self, brush, bounds):
        lo_x, lo_y, lo_z, hi_x, hi_y, hi_z = self.bounds_to_local(bounds)
        copy = {'pos': [(lo_x + hi_x) * 0.5, (lo_y + hi_y) * 0.5, (lo_z + hi_z) * 0.5],
                'size': [hi_x - lo_x, hi_y - lo_y, hi_z - lo_z],
                '_src': brush}
        ball = brush.get('_ball_planes')
        if ball is not None:
            # A physics ball's proxy: still a ball nobody stands on
            # (engine.player's resolver reads the marker on what it met).
            copy['_ball_planes'] = ball
        return copy

    def _remember(self, brush, key, copy):
        if len(self._copies) >= _CACHE_LIMIT:
            self._copies.clear()
        self._copies[id(brush)] = (brush, key, copy)
        return copy

    def box(self, brush):
        """*brush*'s derived world box as a local box copy."""
        bounds = brush_aabb_bounds(brush)
        held = self._copies.get(id(brush))
        if held is not None and held[0] is brush and held[1] == bounds:
            return held[2]
        return self._remember(brush, bounds, self._box_copy(brush, bounds))

    def shape(self, brush, shape):
        """``(copy, local shape)`` for a solid shape the gather found."""
        held = self._copies.get(id(brush))
        if held is not None and held[0] is brush and held[1] is shape:
            return held[2]
        planes, triangles, bounds, frame = shape[0], shape[1], shape[2], shape[3]
        if frame is None and not planes and triangles:
            # A model's world-space surface mesh: turned into the frame.
            tris = np.asarray([t for t, _n in triangles], dtype=np.float64).reshape(-1, 3, 3)
            normals = np.asarray([n for _t, n in triangles], dtype=np.float64).reshape(-1, 3)
            # Row vectors: local = G^T w is w @ G.
            local = tris @ self._mat
            local_normals = normals @ self._mat
            local_tris = list(zip(local.tolist(), local_normals.tolist()))
            flat = local.reshape(-1, 3)
            lo, hi = flat.min(axis=0).tolist(), flat.max(axis=0).tolist()
            copy = {'_src': brush, '_collision_mode': 'mesh',
                    '_model_collision': bool(brush.get('_model_collision')),
                    '_mesh_triangles': local_tris, '_mesh_bounds': (lo, hi),
                    '_triangle_bounds': (local_tris, local.min(axis=1), local.max(axis=1)),
                    'pos': [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5, (lo[2] + hi[2]) * 0.5],
                    'size': [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]]}
            local_shape = ([], local_tris, (lo, hi), None)
        else:
            # A convex shape: its frame composed with this one,
            # s = A + R^T (G l - P) = A + (G^T R)^T (l - G^T P).
            if frame is None:
                authored, centre, rot = (0.0, 0.0, 0.0), (0.0, 0.0, 0.0), None
            else:
                authored = (frame.ax, frame.ay, frame.az)
                centre = (frame.px, frame.py, frame.pz)
                rot = frame.r
            t = self.mt
            if rot is None:
                rows = ((t[0], t[1], t[2]), (t[3], t[4], t[5]), (t[6], t[7], t[8]))
            else:
                rows = tuple(
                    tuple(t[3 * i] * rot[j] + t[3 * i + 1] * rot[3 + j] + t[3 * i + 2] * rot[6 + j]
                          for j in range(3))
                    for i in range(3))
            composed = Frame(authored, self.to_local(*centre), rows)
            copy = self._box_copy(brush, world_bounds(brush))
            local_shape = (planes, triangles, bounds, composed)
        return self._remember(brush, shape, (copy, local_shape))

    def localise(self, aabb_brushes, mesh_brushes, mesh_shapes):
        """The gather's three lists (engine.player._gather), in the frame."""
        boxes = [self.box(b) for b in aabb_brushes]
        brushes, shapes = [], []
        for b, s in zip(mesh_brushes, mesh_shapes):
            if s is None:
                continue
            copy, local = self.shape(b, s)
            brushes.append(copy)
            shapes.append(local)
        return boxes, brushes, shapes


_FRAMES = {}


def frame_for(down):
    """The frame for gravity pulling along *down* (a unit axis), or None for
    the world's own (-y)."""
    key = _key(down)
    if key == (0.0, -1.0, 0.0):
        return None
    frame = _FRAMES.get(key)
    if frame is None:
        frame = _FRAMES[key] = GravityFrame(key)
    return frame


def source_of(brush):
    """The world brush a frame's copy was made from (or *brush* itself)."""
    if brush.__class__ is dict:
        return brush.get('_src', brush)
    return brush


def world_up_of(frame):
    return (0.0, 1.0, 0.0) if frame is None else frame.up


def view_vectors(angle, pitch, frame):
    """``(forward, up)`` world unit tuples for a view of *angle*/*pitch* in
    *frame*'s local space (None: the world's)."""
    cp = math.cos(pitch)
    fwd = (math.sin(angle) * cp, math.sin(pitch), math.cos(angle) * cp)
    if frame is None:
        return fwd, (0.0, 1.0, 0.0)
    return frame.to_world(*fwd), frame.up


def angles_of(direction, frame):
    """``(angle, pitch)`` of a world *direction* seen from *frame*."""
    x, y, z = direction
    if frame is not None:
        x, y, z = frame.to_local(x, y, z)
    length = math.sqrt(x * x + y * y + z * z)
    if length <= 1e-9:
        return None
    x, y, z = x / length, y / length, z / length
    pitch = math.asin(max(-1.0, min(1.0, y)))
    flat = math.hypot(x, z)
    angle = math.atan2(x, z) if flat > 1e-6 else None
    return angle, pitch


# ---------------------------------------------------------------------------
# The player in a gravity volume
# ---------------------------------------------------------------------------

#: Seconds the view takes to roll round to a new up.
ROLL_TIME = 0.35


def _rotate_towards(start, target, forward, t):
    """*start* turned toward *target* (unit tuples) by the fraction *t* of
    the angle between them -- about their common normal, or, when they are
    opposite, about *forward* (a roll over the shoulder of the view)."""
    sx, sy, sz = start
    tx, ty, tz = target
    dot = max(-1.0, min(1.0, sx * tx + sy * ty + sz * tz))
    angle = math.acos(dot)
    if angle < 1e-6:
        return target
    kx, ky, kz = sy * tz - sz * ty, sz * tx - sx * tz, sx * ty - sy * tx
    k = math.sqrt(kx * kx + ky * ky + kz * kz)
    if k < 1e-6:
        fx, fy, fz = forward
        along = fx * sx + fy * sy + fz * sz
        kx, ky, kz = fx - sx * along, fy - sy * along, fz - sz * along
        k = math.sqrt(kx * kx + ky * ky + kz * kz)
        if k < 1e-6:
            kx, ky, kz = (1.0, 0.0, 0.0) if abs(sx) < 0.9 else (0.0, 0.0, 1.0)
            k = 1.0
    kx, ky, kz = kx / k, ky / k, kz / k
    a = angle * t
    c, s = math.cos(a), math.sin(a)
    kv = kx * sx + ky * sy + kz * sz
    cx, cy, cz = ky * sz - kz * sy, kz * sx - kx * sz, kx * sy - ky * sx
    return (sx * c + cx * s + kx * kv * (1.0 - c),
            sy * c + cy * s + ky * kv * (1.0 - c),
            sz * c + cz * s + kz * kv * (1.0 - c))


def advance_roll(player, delta):
    """Ease the player's displayed up (``player.view_up``) toward its
    frame's. Back at the world's, ``view_up`` is None again: the world's
    path, exactly as it always was."""
    roll = player._gravity_roll
    if roll is None:
        return
    start, t = roll
    t = min(1.0, t + delta / ROLL_TIME)
    target = world_up_of(player.gravity_frame)
    if t >= 1.0:
        player._gravity_roll = None
        player.view_up = None if player.gravity_frame is None else target
        return
    roll[1] = t
    eased = t * t * (3.0 - 2.0 * t)
    forward = view_vectors(player.angle, player.pitch, player.gravity_frame)[0]
    player.view_up = _rotate_towards(start, target, forward, eased)


def _hull_fits(player, frame, centre, grid, moving):
    """Whether the player's hull, stood up in *frame* with its centre at the
    world point *centre*, is clear of everything solid (boxes by their
    derived bounds: a turn is only taken where it is plainly free)."""
    from .player import _blocks_player
    half = player._half
    if frame is None:
        hx, hy, hz = float(half.x), float(half.y), float(half.z)
    else:
        hx, hy, hz = (abs(v) for v in frame.to_world(float(half.x), float(half.y),
                                                     float(half.z)))
    cx, cy, cz = centre
    lo = glm.vec3(cx - hx, cy - hy, cz - hz)
    hi = glm.vec3(cx + hx, cy + hy, cz + hz)
    candidates = list(grid.get_potential_colliders(lo, hi)) if grid is not None else []
    candidates.extend(moving)
    for brush in candidates:
        if not _blocks_player(brush):
            continue
        try:
            b = world_bounds(brush)
        except (KeyError, TypeError, ValueError, IndexError):
            continue
        if (lo.x < b[3] and hi.x > b[0] and lo.y < b[4] and hi.y > b[1]
                and lo.z < b[5] and hi.z > b[2]):
            return False
    return True


def _try_reorient(player, frame, grid, moving):
    """Stand the player up in *frame* if there is room: where it is, or a
    little toward the new floor or away from it. Returns whether it turned
    (keeping where it looks, in the world, and easing the view's roll)."""
    half = player._half
    reach = max(0.0, float(half.y) - min(float(half.x), float(half.z))) + 1.0
    down = (frame.down if frame is not None else (0.0, -1.0, 0.0))
    px, py, pz = float(player.pos.x), float(player.pos.y), float(player.pos.z)
    for along in (0.0, reach, -reach, 2.0 * reach, -2.0 * reach):
        centre = (px + down[0] * along, py + down[1] * along, pz + down[2] * along)
        if _hull_fits(player, frame, centre, grid, moving):
            break
    else:
        return False
    old = player.gravity_frame
    forward, old_up = view_vectors(player.angle, player.pitch, old)
    shown = player.view_up if player.view_up is not None else old_up
    angles = angles_of(forward, frame)
    if angles is not None:
        if angles[0] is not None:
            player.angle = angles[0]
        player.pitch = max(-1.5, min(1.5, angles[1]))
    player.pos = glm.vec3(*centre)
    player.gravity_frame = frame
    player.on_ground = False
    player.ground_object = None
    player.view_up = shown
    player._gravity_roll = [shown, 0.0]
    return True


def step_player(player, state, delta, base_gravity, update, grid=None, moving=()):
    """One physics tick of *player* under gravity *state*
    (engine.gravity_volumes.GravityState) -- its frame chosen, turned to if
    there is room, the tick run there by ``update(frame, zero_g, gravity)``
    (Player.update with those three) and carried back to the world.

    Where the player cannot turn yet (no room, or a volume that does not
    turn the player, ``gravity_reorient`` off), it stays as it stands and
    the volume's pull is added to its velocity in the world: it is pushed
    toward the new floor until there is room to stand on it.
    """
    target = None if state.volume is None else frame_for(state.down)
    reorient = state.volume is None or state.volume.reorient
    if target is not player.gravity_frame and reorient:
        _try_reorient(player, target, grid, moving)
    frame = player.gravity_frame
    gravity = float(base_gravity) * float(state.scale)
    zero_g = state.zero_g
    if frame is not target:
        # Not turned (yet): the pull, in the world, and floating otherwise.
        pull = -gravity * delta
        player.velocity += glm.vec3(state.down[0] * pull, state.down[1] * pull,
                                    state.down[2] * pull)
        gravity, zero_g = 0.0, True
    advance_roll(player, delta)
    if frame is None:
        update(None, zero_g, gravity)
        return
    player.pos = frame.vec_to_local(player.pos)
    player.velocity = frame.vec_to_local(player.velocity)
    # The push velocity is written afresh (a new vector) only by a physical
    # tick; a kinematic one (physics off) returns before it, and whatever is
    # there then is already the world's -- or there is none.
    pushed = getattr(player, 'push_velocity', None)
    try:
        update(frame, zero_g, gravity)
    finally:
        player.pos = frame.vec_to_world(player.pos)
        player.velocity = frame.vec_to_world(player.velocity)
        push = getattr(player, 'push_velocity', None)
        if push is not None and push is not pushed:
            player.push_velocity = frame.vec_to_world(push)
        player.ground_object = source_of(player.ground_object)
    player.leave_void()


def view_basis(player):
    """``(eye, forward, up)`` as glm vectors, world space, for *player*'s
    view in its gravity frame (with the roll easing in)."""
    frame = player.gravity_frame
    forward, up = view_vectors(player.angle, player.pitch, frame)
    shown = player.view_up
    if shown is not None:
        up = shown
    height = player.view_height
    eye = glm.vec3(player.pos.x + up[0] * height, player.pos.y + up[1] * height,
                   player.pos.z + up[2] * height)
    if shown is not None:
        up = _look_up(forward, up, world_up_of(frame))
    return eye, glm.vec3(*forward), glm.vec3(*up)


#: Past this |cos| between the view's forward and its up, lookAt has no
#: steady right vector (engine.logic_camera.LogicCamera._safe_up's limit).
_PARALLEL = 0.999


def _look_up(forward, up, goal):
    """An up for lookAt along *forward*: *up* (the rolling view's), unless
    the roll has brought it in line with *forward* -- then the up the roll
    is heading for (*goal*), or failing that a world axis across the view."""
    fx, fy, fz = forward
    if abs(fx * up[0] + fy * up[1] + fz * up[2]) <= _PARALLEL:
        return up
    if abs(fx * goal[0] + fy * goal[1] + fz * goal[2]) <= _PARALLEL:
        return goal
    return (0.0, 0.0, 1.0) if abs(fy) > 0.9 else (0.0, 1.0, 0.0)


def flat_forward(player):
    """The way the player faces along its floor, as a world unit tuple."""
    a = player.angle
    if player.gravity_frame is None:
        return (math.sin(a), 0.0, math.cos(a))
    return player.gravity_frame.to_world(math.sin(a), 0.0, math.cos(a))


def carry_view_through(player, map_direction, state, grid=None, moving=()):
    """The player came out of a portal: its view carried through whole --
    where it looks *and* which way its head is (``map_direction`` turns a
    world direction from the entry portal's space to the exit's) -- and its
    frame turned to the gravity it came out into (*state*), if there is
    room. Coming out of a portal rolled over, into a volume whose up is the
    other way, the view is upside down for a moment and rolls round to the
    new floor, as the frame is taken at once."""
    old = player.gravity_frame
    forward, up = view_vectors(player.angle, player.pitch, old)
    if player.view_up is not None:
        up = player.view_up
    forward = map_direction(forward)
    up = map_direction(up)
    target = None if state.volume is None else frame_for(state.down)
    frame = old
    if target is not old and (state.volume is None or state.volume.reorient):
        c = (float(player.pos.x), float(player.pos.y), float(player.pos.z))
        if _hull_fits(player, target, c, grid, moving):
            frame = target
    player.gravity_frame = frame
    angles = angles_of(forward, frame)
    if angles is not None:
        if angles[0] is not None:
            player.angle = angles[0]
        player.pitch = max(-1.5, min(1.5, angles[1]))
    goal = world_up_of(frame)
    if sum(a * b for a, b in zip(up, goal)) > 0.9999:
        player.view_up = None if frame is None else goal
        player._gravity_roll = None
    else:
        player.view_up = tuple(up)
        player._gravity_roll = [tuple(up), 0.0]
    return frame
