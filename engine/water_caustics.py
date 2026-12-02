"""Water caustics: the dancing light water casts on what is around it.

A water brush with ``water_caustics`` set casts an animated network of light:

* ``top``  -- on what is above it (a ceiling, a bridge's underside) and on
             its own bed;
* ``side`` -- out through its sides, on the walls beside it (water behind
             glass: an aquarium lighting the room);
* ``both``;
* ``off``  (the default): none, and no cost (the lit shaders are compiled
             without caustics while no water casts them).

Each body of water (touching brushes are one: engine.water_joins) that casts
caustics is one light, standing in the water -- just under its surface for
``top``, half way down for ``side`` -- so every lit shader lights the
surfaces that face it as it lights anything, and in both renderers. What
makes it a caustic is its colour: ``fioLightColor`` (shaders.
LIGHT_COOKIE_GLSL) gives such a light, at each fragment, the pattern
projected from the water instead of a plain colour, kept to the water's
footprint (up) or beside its sides (sideways), spreading and fading over
``caustic_reach``. It casts no shadows.

The light is a row of the frame's light list past the entities (EntityTable.
set_aux_lights), marked by ``light_caustic`` (mode, half sizes). Numpy only.
"""

from __future__ import annotations

import math

import numpy as np

#: ``light_caustic`` modes (bits).
UP = 1
SIDES = 2
#: The choices of ``water_caustics``, as the editor offers them.
CHOICES = ('off', 'top', 'side', 'both')
MODES = {'off': 0, 'top': UP, 'side': SIDES, 'both': UP | SIDES,
         # Earlier names.
         'up': UP, 'sides': SIDES}

#: Defaults of a water brush's caustic settings.
DEFAULT_STRENGTH = 1.0
#: The most ``caustic_strength`` can be.
STRENGTH_MAX = 8.0
DEFAULT_REACH = 384.0
#: The range of ``caustic_reach`` (world units).
REACH_MIN = 16.0
REACH_MAX = 4096.0
#: How far under the surface an upward caustic's light stands (world units);
#: a sideways one stands half way down (shaders: the same rule finds the top).
UP_DEPTH = 8.0


def mode_of(brush) -> int:
    """A water brush's caustic mode (0: none)."""
    value = brush.get('water_caustics', 'off') if isinstance(brush, dict) else 'off'
    if value is True:
        return UP
    if not isinstance(value, str):
        return 0
    return MODES.get(value.strip().lower(), 0)


def _number(value, default, low, high):
    try:
        v = float(value)
    except (TypeError, ValueError):
        return default
    if not math.isfinite(v):
        return default
    return min(max(v, low), high)


def reach_of(brush) -> float:
    """A water brush's caustic reach, world units (REACH_MIN..REACH_MAX)."""
    value = brush.get('caustic_reach') if isinstance(brush, dict) else None
    return _number(value, DEFAULT_REACH, REACH_MIN, REACH_MAX)


def strength_of(brush) -> float:
    """A water brush's caustic strength (0..STRENGTH_MAX; 1 as they come)."""
    value = brush.get('caustic_strength') if isinstance(brush, dict) else None
    return _number(value, DEFAULT_STRENGTH, 0.0, STRENGTH_MAX)


def caustic_colour(tint):
    """The colour of the light water of *tint* (RGB 0..1) casts: the tint's
    own hue at full brightness -- blue water casts blue light, green water
    green -- with a little white so a deep tint is still seen."""
    tint = np.clip(np.asarray(tint, dtype=np.float64).reshape(3), 0.0, 1.0)
    peak = float(tint.max())
    hue = tint / peak if peak > 1.0e-3 else np.ones(3)
    return np.clip(0.15 + 0.85 * hue, 0.0, 1.0).astype(np.float32)


def caustic_lights(table):
    """The caustic lights of render *table*'s water, or None for none:
    ``(positions (k, 3), colours (k, 3), params (k, 2), on (k,), sizes (k,),
    caustic (k, 4))`` -- the arrays EntityTable.set_aux_lights takes, the
    last one ``light_caustic``."""
    from engine import render_table
    from engine.constants import normalize_color
    from engine.water_joins import water_bodies
    n = int(getattr(table, 'count', 0) or 0)
    if not n:
        return None
    bits = table.class_bits[:n]
    rows = np.flatnonzero(((bits & render_table.CLASS_WATER) != 0) & ~table.hidden[:n])
    if not len(rows):
        return None
    brushes = table.brushes
    casting = [int(r) for r in rows if mode_of(brushes[int(r)])]
    if not casting:
        return None
    body, _lo, _hi = water_bodies(table) if len(casting) else ({}, None, None)
    groups = {}
    for slot in casting:
        key = ('body', body[slot]) if slot in body else ('brush', slot)
        groups.setdefault(key, []).append(slot)
    k = len(groups)
    positions = np.zeros((k, 3), dtype=np.float64)
    colours = np.zeros((k, 3), dtype=np.float32)
    params = np.zeros((k, 2), dtype=np.float32)
    on = np.ones(k, dtype=bool)
    sizes = np.zeros(k, dtype=np.float32)
    caustic = np.zeros((k, 4), dtype=np.float32)
    for row, slots in enumerate(groups.values()):
        b = np.asarray(table.bounds[slots], dtype=np.float64)
        lo = (b[:, 0:3] - b[:, 3:6]).min(axis=0)
        hi = (b[:, 0:3] + b[:, 3:6]).max(axis=0)
        centre, half = (lo + hi) * 0.5, (hi - lo) * 0.5
        mode = 0
        strength, reach, tint = 0.0, 0.0, np.zeros(3)
        for slot in slots:
            brush = brushes[slot]
            mode |= mode_of(brush)
            strength = max(strength, strength_of(brush))
            reach = max(reach, reach_of(brush))
            tint += normalize_color(brush.get('water_tint', [0.05, 0.35, 0.45]))
        tint /= len(slots)
        top = hi[1]
        depth = UP_DEPTH if not (mode & SIDES) else half[1]
        positions[row] = (centre[0], top - min(depth, max(half[1], 1.0)), centre[2])
        colours[row] = caustic_colour(tint)
        params[row] = (strength, math.hypot(half[0], half[2]) + reach)
        caustic[row] = (mode, half[0], half[2], half[1])
    return positions, colours, params, on, sizes, caustic


def same_lights(a, b) -> bool:
    """Whether two caustic light tuples hold the same lights."""
    if a is None or b is None:
        return a is b
    return len(a) == len(b) and all(np.array_equal(x, y) for x, y in zip(a, b))
