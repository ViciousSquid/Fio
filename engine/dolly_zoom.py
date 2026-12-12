"""Dolly zoom: a trigger brush's view effect (purely visual).

A trigger with ``dolly_zoom`` on widens the player's view as they walk
through it, by how far they have come towards a *focus*: the wall straight
ahead along the trigger's length, found when they step in. The player keeps
control throughout; only the field of view changes.

The view angle keeps the focus at a chosen size: from ``d0`` away (on entry)
to ``d`` away now,

    fov = 2 atan((d0 / d) ** strength * tan(fov0 / 2))

* ``strength`` 1 -- the classic dolly zoom: the far wall stays the same size
  while the walls and ceiling spread away from it;
* above 1 -- the view widens faster than the player closes in, so the far
  wall *shrinks* as they walk at it: the corridor grows longer;
* below 1 -- a gentler stretch.

``dolly_direction`` says which way along the trigger the walk runs --
``east`` (+x), ``west`` (-x), ``north`` (+z) or ``south`` (-z); the editor
draws it as arrows on the brush. ``auto`` (a trigger saved without one)
takes the trigger's long side, in the direction the player faces as they
step in.

The effect follows the player's eyes: it is full while they look down the
walk (within ``LOOK_FULL`` degrees of it, up and down included), fades as they
turn away, and is gone by ``LOOK_NONE``, so a look at a side door or the floor
sees through a normal lens. The stretch is not undone: looking back down the
walk brings it back as far as they have come. The fade is eased over
``LOOK_TIME`` seconds so a glance or a twitch of the mouse does not pump
the lens.

It never narrows the view below the player's own, is capped at ``max_fov``,
comes in over the first ``ease_in`` units of the trigger, and eases back to
the player's own view over ``return_time`` seconds once they step out (or
back). Overlapping triggers: the widest view wins. The trigger's Once /
Multiple decides whether it plays again: a Once trigger plays the first
time it is entered, and never again. With a set direction the trigger only
counts a player walking that way (:func:`heads_its_way`): one walking
through it the other way sets nothing off -- no dolly, no outputs -- and a
Once trigger is still to come.

The view angle is published to the renderer each frame
(``render_state.view_fov``); the player's own field of view -- the one
settings and culling start from -- is never changed.

GL-free and Qt-free.
"""

from __future__ import annotations

import math

import numpy as np

#: A trigger's dolly zoom settings and their defaults.
DOLLY_DEFAULTS = {
    'dolly_zoom': False,
    'dolly_strength': 2.0,       # 1: the far wall keeps its size
    'dolly_max_fov': 130.0,      # degrees (vertical)
    'dolly_ease_in': 64.0,       # world units into the trigger
    'dolly_return_time': 0.6,    # seconds back to the player's own view
    'dolly_direction': 'auto',   # auto, east, west, north, south
}
DOLLY_KEYS = tuple(DOLLY_DEFAULTS)

#: Bounds of the settings.
STRENGTH_RANGE = (0.1, 5.0)
MAX_FOV_RANGE = (60.0, 170.0)
EASE_IN_RANGE = (0.0, 4096.0)
RETURN_TIME_RANGE = (0.0, 10.0)

#: The directions a walk can run, as (axis, sign): x is 0, z is 2. North is
#: +z, as for doors.
DIRECTIONS = {'east': (0, 1.0), 'west': (0, -1.0), 'north': (2, 1.0), 'south': (2, -1.0)}
DIRECTION_NAMES = ('auto',) + tuple(DIRECTIONS)

#: Looking within this many degrees of the walk: the full effect.
LOOK_FULL = 25.0
#: Looking this far or further off it: none.
LOOK_NONE = 70.0
#: How quickly the effect follows where the player looks (seconds).
LOOK_TIME = 0.3

#: How quickly the view follows the walk (seconds): smooths the trigger's
#: steps without lagging behind the player.
FOLLOW_TIME = 0.12

#: How far the focus may be looked for (world units).
MAX_FOCUS_DISTANCE = 65536.0

#: The focus is never nearer than this (world units): the angle's ratio stays
#: finite right up against the wall.
MIN_DISTANCE = 16.0


def _number(value, default, bounds):
    try:
        value = float(value)
    except (TypeError, ValueError):
        return default
    if not math.isfinite(value):
        return default
    return min(max(value, bounds[0]), bounds[1])


def settings(brush):
    """``(strength, max_fov, ease_in, return_time)`` of a trigger brush."""
    get = brush.get
    return (_number(get('dolly_strength'), DOLLY_DEFAULTS['dolly_strength'], STRENGTH_RANGE),
            _number(get('dolly_max_fov'), DOLLY_DEFAULTS['dolly_max_fov'], MAX_FOV_RANGE),
            _number(get('dolly_ease_in'), DOLLY_DEFAULTS['dolly_ease_in'], EASE_IN_RANGE),
            _number(get('dolly_return_time'), DOLLY_DEFAULTS['dolly_return_time'],
                    RETURN_TIME_RANGE))


def direction(brush):
    """``(axis, sign)`` of a trigger's set walk direction, or None for
    ``auto``."""
    word = str(brush.get('dolly_direction') or 'auto').strip().lower()
    return DIRECTIONS.get(word)


#: Moving slower than this along a set direction (units a second), the
#: player's facing says which way they are going instead.
HEADING_SPEED = 20.0


def heads_its_way(brush, velocity, angle):
    """Whether a player stepping into dolly trigger *brush* is going its
    way: always for ``auto``; for a set direction, moving along it
    (*velocity* (x, y, z)), or, all but standing still, facing along it
    (*angle*, radians, forward ``(sin, 0, cos)``). A set direction is also
    the way in: a walk the other way through the trigger is not an entry."""
    walk = direction(brush)
    if walk is None:
        return True
    axis, sign = walk
    moving = float(velocity[axis]) * sign
    if abs(moving) >= HEADING_SPEED:
        return moving > 0.0
    facing = (math.sin(angle), 0.0, math.cos(angle))[axis] * sign
    return facing > 0.0


def look_weight(forward, axis, sign):
    """How much of the effect a player looking along *forward* (x, y, z)
    sees of a walk along *axis* towards *sign*: 1 within :data:`LOOK_FULL`
    degrees of it, 0 from :data:`LOOK_NONE`, smooth between."""
    fx, fy, fz = (float(v) for v in forward)
    length = math.sqrt(fx * fx + fy * fy + fz * fz)
    if length <= 1e-9:
        return 1.0
    along = (fx, fy, fz)[axis] * sign / length
    full = math.cos(math.radians(LOOK_FULL))
    none = math.cos(math.radians(LOOK_NONE))
    return _smoothstep((along - none) / (full - none))


def is_dolly_trigger(brush):
    return bool(brush.get('is_trigger')) and bool(brush.get('dolly_zoom'))


def fov_for(d0, d, fov0, strength=1.0, max_fov=DOLLY_DEFAULTS['dolly_max_fov']):
    """The view angle (degrees) that keeps a focus seen from *d0* at *fov0*
    the size ``(d0 / d) ** strength`` asks for from *d* -- never narrower
    than *fov0*, never wider than *max_fov*."""
    d0 = max(float(d0), MIN_DISTANCE)
    d = max(float(d), MIN_DISTANCE)
    fov0 = float(fov0)
    if d >= d0:
        return fov0
    half = math.tan(math.radians(fov0) * 0.5) * (d0 / d) ** float(strength)
    fov = math.degrees(2.0 * math.atan(half))
    return min(max(fov, fov0), max(float(max_fov), fov0))


def _smoothstep(t):
    t = min(max(t, 0.0), 1.0)
    return t * t * (3.0 - 2.0 * t)


def _box(brush):
    from .constants import brush_aabb_bounds
    b = brush_aabb_bounds(brush)
    return np.array(b[:3], dtype=np.float64), np.array(b[3:], dtype=np.float64)


def cast(origin, direction, brushes, reach=MAX_FOCUS_DISTANCE):
    """How far along *direction* (a unit vector) from *origin* the first solid
    world brush is (its box), or *reach* when none is met. A box the ray
    starts inside is not a wall in front of it."""
    from .constants import is_solid_world_brush
    o = np.asarray(origin, dtype=np.float64)
    d = np.asarray(direction, dtype=np.float64)
    best = float(reach)
    with np.errstate(divide='ignore', invalid='ignore'):
        inv = np.where(np.abs(d) > 1e-12, 1.0 / d, np.inf)
    for brush in brushes:
        if brush.get('is_trigger') or brush.get('is_door') or brush.get('is_mover'):
            continue
        if not is_solid_world_brush(brush):
            continue
        try:
            lo, hi = _box(brush)
        except (KeyError, TypeError, ValueError):
            continue
        if np.all(o >= lo) and np.all(o <= hi):
            continue
        with np.errstate(invalid='ignore'):
            t1 = (lo - o) * inv
            t2 = (hi - o) * inv
        flat = ~np.isfinite(inv)
        inside = (o >= lo) & (o <= hi)
        near = np.where(flat, np.where(inside, -np.inf, np.inf), np.minimum(t1, t2))
        far = np.where(flat, np.where(inside, np.inf, -np.inf), np.maximum(t1, t2))
        enter, leave = float(near.max()), float(far.min())
        if enter <= leave and 0.0 <= enter < best:
            best = enter
    return best


class _Pass:
    """One walk through one dolly trigger."""

    __slots__ = ('axis', 'sign', 'focus', 'd0', 'entry', 'strength', 'max_fov',
                 'ease_in', 'return_time', 'look')

    def __init__(self, axis, sign, focus, d0, entry, brush, look=1.0):
        self.axis, self.sign, self.focus, self.d0, self.entry = axis, sign, focus, d0, entry
        self.strength, self.max_fov, self.ease_in, self.return_time = settings(brush)
        self.look = look            # how much of it the player's eyes see now

    def target(self, position, fov0):
        """The view angle for the player at *position* (x, y, z)."""
        along = float(position[self.axis])
        d = (self.focus - along) * self.sign
        come = (along - self.entry) * self.sign
        ease = 1.0 if self.ease_in <= 0.0 else _smoothstep(come / self.ease_in)
        return fov_for(self.d0, d, fov0, self.strength * ease, self.max_fov)


class DollyZoomRuntime:
    """The dolly zooms of a play session: which triggers the player is
    walking through, and the view angle they make."""

    def __init__(self):
        self.passes = {}            # trigger id -> _Pass
        self.extra = 0.0            # degrees the view is widened by now
        self.return_time = DOLLY_DEFAULTS['dolly_return_time']

    def reset(self):
        self.passes.clear()
        self.extra = 0.0

    @property
    def active(self):
        return bool(self.passes) or self.extra > 1e-3

    def begin(self, trigger_id, brush, eye, angle, brushes, pitch=0.0):
        """The player stepped into dolly trigger *brush* at *eye* (x, y, z),
        facing *angle* (radians, yaw: forward ``(sin, 0, cos)``) and *pitch*."""
        lo, hi = _box(brush)
        size = hi - lo
        walk = direction(brush)
        if walk is not None:
            axis, sign = walk
        else:
            axis = 0 if size[0] >= size[2] else 2
            forward = (math.sin(angle), math.cos(angle))[0 if axis == 0 else 1]
            if abs(forward) > 0.2:
                sign = 1.0 if forward > 0.0 else -1.0
            else:
                # Facing across it: towards its far end.
                centre = 0.5 * (lo[axis] + hi[axis])
                sign = 1.0 if eye[axis] <= centre else -1.0
        ahead = np.zeros(3)
        ahead[axis] = sign
        reach = cast(eye, ahead, brushes)
        if reach >= MAX_FOCUS_DISTANCE:
            # Nothing ahead: the trigger's far face is the focus.
            far = hi[axis] if sign > 0.0 else lo[axis]
            reach = max(abs(far - float(eye[axis])), MIN_DISTANCE)
        focus = float(eye[axis]) + sign * reach
        looking = (math.sin(angle) * math.cos(pitch), math.sin(pitch),
                   math.cos(angle) * math.cos(pitch))
        self.passes[trigger_id] = _Pass(axis, sign, focus, reach, float(eye[axis]), brush,
                                        look_weight(looking, axis, sign))

    def end(self, trigger_id):
        """The player stepped out of dolly trigger *trigger_id*."""
        p = self.passes.pop(trigger_id, None)
        if p is not None:
            self.return_time = p.return_time

    def update(self, delta, position, fov0, forward=None):
        """Advance by *delta* seconds with the player at *position* looking
        along *forward* (x, y, z; None: straight down every walk); their own
        view angle is *fov0*."""
        delta = max(0.0, float(delta))
        if self.passes:
            follow = 1.0 - math.exp(-delta / LOOK_TIME) if LOOK_TIME > 0 else 1.0
            target = 0.0
            for p in self.passes.values():
                seen = 1.0 if forward is None else look_weight(forward, p.axis, p.sign)
                p.look += (seen - p.look) * follow
                if abs(seen - p.look) < 0.01:
                    p.look = seen           # settled: exactly none, or all
                target = max(target, (p.target(position, fov0) - fov0) * p.look)
            alpha = 1.0 - math.exp(-delta / FOLLOW_TIME) if FOLLOW_TIME > 0 else 1.0
            self.extra += (target - self.extra) * alpha
            if abs(target - self.extra) < 0.05:
                self.extra = target
        elif self.extra > 0.0:
            if self.return_time <= 0.0:
                self.extra = 0.0
            else:
                # Back along a smooth curve: the same fraction a second.
                alpha = 1.0 - math.exp(-delta * 4.0 / self.return_time)
                self.extra -= self.extra * alpha
                if self.extra < 0.05:
                    self.extra = 0.0

    def fov(self, fov0):
        """The view angle to draw with, or 0.0 for the player's own."""
        if self.extra <= 1e-3:
            return 0.0
        return float(fov0) + self.extra
