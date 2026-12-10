"""``debugsounds``: where each player noise can be heard, drawn on the floor.

Experimental debug overlay. A noise event (engine.logic_combat:
``LogicCombat.get_recent_noise_events``) reaches ``MONSTER_SIGHT_RANGE *
loudness`` -- a monster's hearing range is its ``sight`` property, which
defaults to that (engine.monster_alert: ``hearing_range``) -- and is stopped by
walls the way line of sight is -- but not by doors, open or shut, which a sound
goes through. :func:`sound_reach_polygon` is that shape: rays fanned out in the
horizontal plane, each cut where line of sight's own test with doors left out
(``SpatialGrid.sound_hit_distances``) meets a wall. A monster standing inside
it, within its own range, has a clear line to the noise.

:class:`SoundReachOverlay` keeps one polygon per live event, computed once when
the event first appears and dropped when it ages out; drawing only fades it.
Nothing here exists while the overlay is off (``QtGameView.sound_debug`` is
None), so it costs nothing then.
"""

import math

import numpy as np

from engine.monster_constants import MONSTER_SIGHT_RANGE, SOUND_RISE

#: Rays fanned around a noise to find where walls cut its reach.
SOUND_DEBUG_RAYS = 96
#: Seconds a noise is shown: the age ``get_recent_noise_events`` and the
#: logic thread's prune keep events for.
SOUND_DEBUG_MAX_AGE = 3.0
#: Fill colour by noise source; anything else draws in the default.
SOUND_DEBUG_COLORS = {
    'gunfire': (1.0, 0.55, 0.05),       # orange
    'explosion': (1.0, 0.12, 0.08),     # red
    'water_enter': (0.15, 0.55, 1.0),   # blue
    'water_exit': (0.15, 0.55, 1.0),
    'portal': (0.65, 0.25, 1.0),        # purple
}
SOUND_DEBUG_DEFAULT_COLOR = (1.0, 1.0, 0.3)
#: Alpha of a brand-new noise's fill and outline; both fade to 0 with age.
SOUND_DEBUG_FILL_ALPHA = 0.35
SOUND_DEBUG_OUTLINE_ALPHA = 0.9
#: Height above the floor the disc is drawn at, clear of the floor's depth.
SOUND_DEBUG_FLOOR_LIFT = 4.0


def noise_reach(loudness, hearing_range=MONSTER_SIGHT_RANGE):
    """How far a noise of *loudness* carries for a default hearer."""
    return float(hearing_range) * float(loudness)


def ray_directions(n):
    """``(n, 3)`` unit vectors evenly around the horizontal (XZ) plane."""
    angles = np.arange(n, dtype=np.float64) * (2.0 * math.pi / n)
    dirs = np.zeros((n, 3))
    dirs[:, 0] = np.cos(angles)
    dirs[:, 2] = np.sin(angles)
    return dirs


def sound_reach_polygon(origin, reach, ray_fn, n=SOUND_DEBUG_RAYS):
    """The ``(n, 3)`` rim of the area a noise at *origin* reaches.

    ``ray_fn(origin, directions, reach)`` returns how far each ``(n, 3)``
    direction gets before a wall (``SpatialGrid.ray_hit_distances``): the rim
    point of each ray is there, or at *reach* in the open. The points lie at
    *origin*'s height, counter-clockwise seen from above (+Y).
    """
    o = np.asarray(origin, dtype=np.float64).reshape(3)
    dirs = ray_directions(int(n))
    dist = np.minimum(np.asarray(ray_fn(o, dirs, float(reach)), dtype=np.float64), reach)
    return o + dirs * dist[:, None]


class SoundReachOverlay:
    """The polygons of the live noise events, one each, computed once.

    *ray_fn* is as for :func:`sound_reach_polygon`; *floor_fn(x, z, y)* gives
    the floor height below a point (``SpatialGrid.raycast_down``) or None,
    and the disc is drawn there (at the noise's height without one).
    """

    def __init__(self, ray_fn, floor_fn=None, n=SOUND_DEBUG_RAYS):
        self.ray_fn = ray_fn
        self.floor_fn = floor_fn
        self.n = int(n)
        #: event key -> ``(time, colour)``, in the order they appeared.
        self.events = {}
        #: Polygons computed so far (tests count them).
        self.computed = 0
        #: Every live event's fan and outline, packed: float32 ``(k, 3)``.
        self.vertices = np.empty((0, 3), dtype=np.float32)
        #: Per event ``(key, first_vertex)``; each owns ``n + 2`` vertices:
        #: the centre, the rim, and the rim's first point again.
        self.spans = []
        self._fans = {}

    @staticmethod
    def key(event):
        return (event['time'], event['source'])

    def sync(self, events):
        """Bring the cache to *events*: new ones computed, gone ones dropped.
        Returns whether anything changed."""
        keys = [self.key(e) for e in events]
        if keys == list(self.events):
            return False
        live = set(keys)
        for key in [k for k in self.events if k not in live]:
            del self.events[key]
            del self._fans[key]
        for key, event in zip(keys, events):
            if key not in self.events:
                self._fans[key] = self._fan(event)
                self.events[key] = (float(event['time']),
                                    SOUND_DEBUG_COLORS.get(event['source'],
                                                           SOUND_DEBUG_DEFAULT_COLOR))
        self._pack()
        return True

    def _fan(self, event):
        pos = event['pos']
        reach = noise_reach(event.get('loudness', 1.0))
        # Rays start SOUND_RISE above the noise, as monster hearing does
        # (engine.monster_alert.sound_reaches), so the cut is what they hear.
        origin = (float(pos[0]), float(pos[1]) + SOUND_RISE, float(pos[2]))
        rim = sound_reach_polygon(origin, reach, self.ray_fn, self.n)
        self.computed += 1
        y = float(pos[1])
        if self.floor_fn is not None:
            floor = self.floor_fn(float(pos[0]), float(pos[2]), y)
            if floor is not None:
                y = float(floor)
        fan = np.empty((self.n + 2, 3), dtype=np.float32)
        fan[0] = (pos[0], y, pos[2])
        fan[1:-1] = rim
        fan[-1] = rim[0]
        fan[:, 1] = y + SOUND_DEBUG_FLOOR_LIFT
        return fan

    def _pack(self):
        spans, parts, first = [], [], 0
        for key in self.events:
            fan = self._fans[key]
            spans.append((key, first))
            parts.append(fan)
            first += len(fan)
        self.spans = spans
        self.vertices = (np.ascontiguousarray(np.concatenate(parts)) if parts
                         else np.empty((0, 3), dtype=np.float32))

    def draws(self, now):
        """``[(first, count, colour, fill_alpha, outline_alpha)]`` for the
        live events at time *now*, faded with age."""
        out = []
        count = self.n + 2
        for key, first in self.spans:
            t, colour = self.events[key]
            fade = 1.0 - (now - t) / SOUND_DEBUG_MAX_AGE
            if fade <= 0.0:
                continue
            fade = min(fade, 1.0)
            out.append((first, count, colour, SOUND_DEBUG_FILL_ALPHA * fade,
                        SOUND_DEBUG_OUTLINE_ALPHA * fade))
        return out
