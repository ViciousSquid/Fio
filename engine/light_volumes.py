"""Light volumes: lights that light a box, from a source anywhere.

A :class:`editor.things.LightVolume` is a box and a light source. It lights
what is inside its box and nothing outside it; the light falls on each
surface from the source -- which way a surface faces it, and the shadows it
casts, are the source's -- while how bright it is depends only on where in
the box the surface is. So a source above a shaft lights its floor from above
without lighting the room beside it, and a box can light one side of a wall
and stop at a doorway. A surface still takes the light at the angle it meets
it from the source: where it leans away from the source it is dimmer, so a
floor far from the point under the source is lit at a slant, as from any
lamp. Moving the source shapes that (higher, and the floor is lit more
evenly).

How brightness spreads through the box is the volume's ``falloff``:

* ``round`` (the default) -- brightest at the box's centre, fading towards its
  corners (an ellipsoid through them; the middle of each face keeps about
  half): a point light stretched to the box.
* ``flat``  -- even through the box: the box filled with light.

Either way the box is lit to its faces -- a floor the box rests on is inside
it -- and the light softens out over a few units past them
(shaders.VOLUME_EDGE), not a hard line.

Each volume is a row of the frame's light list (EntityTable: its position is
the source; ``light_volume`` holds the box's half sizes and the falloff) and
lights every lit shader like any light, through the shaders' light hook
(shaders.LIGHT_VOLUME_GLSL). Its reach -- the radius every light has, which
decides which lights a surface considers and how far its shadow map
reaches -- is the distance from the source to the box's farthest corner, so
nothing in the box is out of it. A map without light volumes compiles none of
this into its shaders (ResourcesMixin._match_light_shaders).

Written for Fio; the idea of a bounded light lit from a separate point is
idTech 4's, and none of its code is used here.
"""

from __future__ import annotations

import math

import numpy as np

#: ``falloff`` -> the code the shaders read (light_volume[3]).
FALLOFFS = {'round': 1, 'flat': 2}
#: The choices of ``falloff``, as the editor offers them.
FALLOFF_CHOICES = ('round', 'flat')
DEFAULT_FALLOFF = 'round'


def falloff_of(props) -> int:
    """The falloff code of a light volume's properties (round by default)."""
    value = props.get('falloff', DEFAULT_FALLOFF) if isinstance(props, dict) else None
    if isinstance(value, str):
        return FALLOFFS.get(value.strip().lower(), FALLOFFS[DEFAULT_FALLOFF])
    return FALLOFFS[DEFAULT_FALLOFF]


def reach(half, source_offset) -> float:
    """The distance from the source (*source_offset* from the box's centre)
    to the box's farthest corner: the light's radius."""
    half = np.abs(np.asarray(half, dtype=np.float64).reshape(3))
    offset = np.asarray(source_offset, dtype=np.float64).reshape(3)
    far = half + np.abs(offset)          # the corner on the far side of each axis
    return float(math.sqrt(float((far * far).sum()))) + 1.0


def volume_light(volume):
    """``(colour, (intensity, radius), source_offset, (hx, hy, hz, falloff))``
    for a LightVolume: the columns of its light row."""
    props = getattr(volume, 'properties', {}) or {}
    colour = np.clip(np.asarray(volume.get_color(), dtype=np.float32)[:3], 0.0, 1.0)
    intensity = volume.get_intensity()
    if not math.isfinite(intensity):
        intensity = 1.0
    half = [v / 2.0 for v in volume.get_volume_size()]
    offset = volume.get_source_offset()
    shape = (half[0], half[1], half[2], float(falloff_of(props)))
    return colour, (max(0.0, intensity), reach(half, offset)), offset, shape


def falloff(points, centre, half, code):
    """How bright a light volume is at world *points* (``(n, 3)``): numpy's
    reading of the shaders' fioVolumeFalloff, for tests and tools."""
    from engine.shaders import VOLUME_EDGE
    offset = (np.asarray(points, dtype=np.float64).reshape(-1, 3)
              - np.asarray(centre, dtype=np.float64))
    half = np.maximum(np.asarray(half, dtype=np.float64), 1.0)
    past = np.clip((np.abs(offset) - half) / VOLUME_EDGE, 0.0, 1.0)
    box = np.prod(1.0 - past * past * (3.0 - 2.0 * past), axis=1)
    if int(code) == FALLOFFS['flat']:
        return box
    p = np.minimum(np.abs(offset) / half, 1.0)
    left = np.clip(1.0 - (p * p).sum(axis=1) / 3.0, 0.0, 1.0)
    return box * left * left
