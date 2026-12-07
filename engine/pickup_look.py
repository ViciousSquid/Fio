"""How weapon pickups look: their icon style, their spin, their lighting.

Settings > Appearance > Pickups chooses how the built-in weapons' pickups
(``gun1``, ``gun2``, ``gun3``) are drawn:

* **Neon** (the default): square tiles -- a dark plate with a glowing outline
  of the weapon and a coloured border -- that spin about their vertical axis
  like a thick plate, the plate's edge drawn in the border's colour;
* **Flat**: the round badges the pickups have always worn
  (``assets/sprites/gun1.png`` ...), spinning as coins whose edge is the
  badge's own colour.

**Rotates** turns the spin on or off. Flat with Rotates off is the pickup
exactly as it has always been drawn: the same sprite, the same size, the same
sprite pass.

Every collectible Prop also has **Lit by world** (``collect_lit``, on unless a
map says otherwise): its sprite is shaded by the world's lights instead of
being drawn full bright, so a pickup in a dark corner is dark.

What is here is GL-free and Qt-free: the settings, the icon data, and the
table arithmetic -- the spin angle from the play clock and the light at each
lit pickup -- that :class:`engine.entity_table.EntityTable` runs as column
operations. The renderers draw what the table holds
(``engine/renderer/core/pickup_pass.py``).
"""

from __future__ import annotations

import math
import zlib
from dataclasses import dataclass

import numpy as np

# ---------------------------------------------------------------------------
# Settings
# ---------------------------------------------------------------------------

#: The pickup styles, as ``[Appearance] pickup_style`` stores them, with the
#: label Settings shows for each.
PICKUP_STYLES = (('neon', 'Neon'), ('flat', 'Flat'))
STYLE_NEON = 'neon'
STYLE_FLAT = 'flat'
DEFAULT_PICKUP_STYLE = STYLE_NEON
DEFAULT_PICKUP_ROTATES = True

#: The settings keys (section ``Appearance``).
SETTINGS_SECTION = 'Appearance'
STYLE_KEY = 'pickup_style'
ROTATES_KEY = 'pickup_rotates'

#: The Prop property that says whether a pickup is lit by the world, and its
#: default (a map saved before it existed gets it).
LIT_KEY = 'collect_lit'
DEFAULT_LIT = True


def normalize_pickup_style(value):
    """*value* as one of the style names, the default for anything else."""
    text = str(value or '').strip().lower()
    for name, label in PICKUP_STYLES:
        if text in (name, label.lower()):
            return name
    return DEFAULT_PICKUP_STYLE


@dataclass(frozen=True, slots=True)
class PickupLook:
    """The pickup settings: the icon style and whether the icons spin."""
    style: str = DEFAULT_PICKUP_STYLE
    rotates: bool = DEFAULT_PICKUP_ROTATES

    @property
    def neon(self) -> bool:
        return self.style == STYLE_NEON


DEFAULT_LOOK = PickupLook()
#: Flat and still: the pickups as they were before there was a choice.
CLASSIC_LOOK = PickupLook(STYLE_FLAT, False)


def pickup_look_from(config):
    """The :class:`PickupLook` a settings *config* (a ConfigParser) asks for."""
    if config is None:
        return DEFAULT_LOOK
    try:
        style = config.get(SETTINGS_SECTION, STYLE_KEY, fallback=DEFAULT_PICKUP_STYLE)
    except Exception:
        style = DEFAULT_PICKUP_STYLE
    try:
        rotates = config.getboolean(SETTINGS_SECTION, ROTATES_KEY,
                                    fallback=DEFAULT_PICKUP_ROTATES)
    except (ValueError, Exception):
        rotates = DEFAULT_PICKUP_ROTATES
    return PickupLook(normalize_pickup_style(style), bool(rotates))


def store_pickup_look(config, look):
    """Write *look* into a settings *config*, beside the glasses."""
    if not config.has_section(SETTINGS_SECTION):
        config.add_section(SETTINGS_SECTION)
    config.set(SETTINGS_SECTION, STYLE_KEY, normalize_pickup_style(look.style))
    config.set(SETTINGS_SECTION, ROTATES_KEY, str(bool(look.rotates)))


def _flag(value, default):
    if value is None:
        return default
    if isinstance(value, str):
        return value.strip().lower() in ('1', 'true', 'yes', 'on')
    return bool(value)


def is_lit(properties):
    """Whether a pickup's *properties* ask for it to be lit by the world."""
    return _flag(properties.get(LIT_KEY), DEFAULT_LIT)


# ---------------------------------------------------------------------------
# Icons
# ---------------------------------------------------------------------------

#: The spin shapes a row of the table may have (``EntityTable.pickup_spin``).
SPIN_NONE = 0
SPIN_SQUARE = 1     # a Neon tile: a square plate
SPIN_ROUND = 2      # a Flat badge: a coin


@dataclass(frozen=True, slots=True)
class WeaponIcon:
    """One built-in weapon's two pickup faces and their edge colours (0-1)."""
    item_id: str
    flat_sprite: str
    neon_sprite: str
    flat_edge: tuple
    neon_edge: tuple


def _rgb(*values):
    return tuple(round(v / 255.0, 4) for v in values)


#: The icons, by index (``EntityTable.pickup_icon``). The flat faces are the
#: shipped world sprites (engine.items.DEFAULT_DEFINITIONS); the edge colours
#: are each face's own: a Neon tile's border, a Flat badge's disc.
WEAPON_ICONS = (
    WeaponIcon('gun1', 'assets/sprites/gun1.png', 'assets/sprites/gun1_neon.png',
               _rgb(196, 152, 105), _rgb(255, 196, 62)),
    WeaponIcon('gun2', 'assets/sprites/gun2.png', 'assets/sprites/gun2_neon.png',
               _rgb(13, 98, 127), _rgb(62, 227, 255)),
    WeaponIcon('gun3', 'assets/sprites/gun3.png', 'assets/sprites/gun3_neon.png',
               _rgb(178, 44, 38), _rgb(255, 82, 62)),
    # The two customisable items spin too while they wear their shipped
    # sprites; one given a sprite of its own keeps it, still (icon_of).
    WeaponIcon('custom1', 'assets/sprites/custom1.png', 'assets/sprites/custom1_neon.png',
               _rgb(41, 179, 226), _rgb(96, 196, 255)),
    WeaponIcon('custom2', 'assets/sprites/custom2.png', 'assets/sprites/custom2_neon.png',
               _rgb(112, 15, 48), _rgb(255, 72, 150)),
)
_ICON_OF_ITEM = {icon.item_id: index for index, icon in enumerate(WEAPON_ICONS)}
_ICON_OF_SPRITE = {icon.flat_sprite: index for index, icon in enumerate(WEAPON_ICONS)}

#: Edge colours by [neon?, icon]: the table's style switch is one gather.
EDGE_COLOURS = np.array(
    [[icon.flat_edge for icon in WEAPON_ICONS],
     [icon.neon_edge for icon in WEAPON_ICONS]], dtype=np.float32)


def icon_of(properties):
    """The :data:`WEAPON_ICONS` index a pickup's *properties* show, or -1.

    A collectible billboard giving a built-in weapon and wearing that
    weapon's shipped sprite has an icon; one an author gave a sprite of
    their own keeps it, as it is, and does not spin."""
    if not properties.get('collect_enabled'):
        return -1
    if str(properties.get('render_mode', '')).lower() != 'billboard':
        return -1
    if str(properties.get('collect_type', '')).lower() != 'item':
        return -1
    index = _ICON_OF_ITEM.get(properties.get('collect_item'))
    if index is None:
        return -1
    sprite = str(properties.get('sprite_path') or '').replace('\\', '/')
    return index if _ICON_OF_SPRITE.get(sprite) == index else -1


def is_lit_pickup(properties):
    """Whether *properties* are a collectible billboard lit by the world."""
    return (bool(properties.get('collect_enabled'))
            and str(properties.get('render_mode', '')).lower() == 'billboard'
            and is_lit(properties))


def spin_phase(entity_id):
    """Where in its turn a pickup starts (radians): from its id, so pickups
    side by side do not turn in step, and the same one always starts the same."""
    text = str(entity_id or '').encode('utf-8', 'replace')
    return (zlib.crc32(text) % 3600) * (2.0 * math.pi / 3600.0)


# ---------------------------------------------------------------------------
# Spin
# ---------------------------------------------------------------------------

#: Radians a second: one turn in 2.4 seconds.
SPIN_RATE = 2.0 * math.pi / 2.4
#: How thick the plate (Neon) and the coin (Flat) are, as a fraction of the
#: sprite's width (7 pixels of a 96-pixel face, as previewed).
SPIN_THICKNESS = {SPIN_SQUARE: 7.0 / 92.0, SPIN_ROUND: 7.0 / 88.0}


def spin_angles(clock, phases, out=None):
    """Each pickup's angle (radians) at play-clock time *clock*: one
    vectorised step over the *phases* of the spinning rows."""
    phases = np.asarray(phases, dtype=np.float32)
    if out is None:
        out = np.empty(phases.shape, dtype=np.float32)
    turned = math.fmod(float(clock) * SPIN_RATE, 2.0 * math.pi)
    np.add(phases, np.float32(turned), out=out)
    return out


# ---------------------------------------------------------------------------
# Light
# ---------------------------------------------------------------------------

#: The light every lit surface has with no light near it (lit.frag's 0.1);
#: the renderer adds the level's global ambient (``uAmbient``) to it.
BASE_AMBIENT = 0.1


def light_at(points, light_pos, light_rgb, light_radius, visible=None):
    """The light (rgb, unclamped) at each of *points* ``(P, 3)`` from lights
    at ``(L, 3)`` of colour times intensity ``(L, 3)`` and reach ``(L,)``:
    the base ambient plus each light's ``(1 - d / r)^2`` falloff -- the lit
    shaders' arithmetic, for a sprite that faces its lights. *visible*
    ``(P, L)`` bool takes out the lights a point cannot see."""
    points = np.asarray(points, dtype=np.float64).reshape(-1, 3)
    out = np.full((len(points), 3), BASE_AMBIENT, dtype=np.float64)
    if not len(points) or not len(light_pos):
        return out
    weights = falloff(distances(points, light_pos), light_radius)
    if visible is not None:
        weights = weights * visible
    out += weights @ np.asarray(light_rgb, dtype=np.float64)
    return out


def distances(points, light_pos):
    """``(P, L)`` distances from each point to each light."""
    delta = (np.asarray(points, dtype=np.float64)[:, None, :]
             - np.asarray(light_pos, dtype=np.float64)[None, :, :])
    return np.sqrt(np.einsum('plk,plk->pl', delta, delta))


def falloff(dist, radius):
    """``(1 - d / r)^2`` inside each light's reach, 0 past it."""
    radius = np.asarray(radius, dtype=np.float64)
    with np.errstate(divide='ignore', invalid='ignore'):
        f = 1.0 - dist / np.where(radius > 0.0, radius, 1.0)[None, :]
    f = np.where(radius[None, :] > 0.0, np.clip(f, 0.0, 1.0), 0.0)
    return f * f


class PickupLighting:
    """The light at a table's lit pickups, kept while nothing it depends on
    has changed.

    The weights each light gives each pickup (its falloff, and whether a
    wall stands between them) depend on where they are; the light itself on
    the lights' colour and intensity too. So a fire's flicker is a matrix
    product over weights already known, and a line of sight is traced again
    only for a pickup or a light that moved -- found by comparing the
    positions as arrays, not pair by pair.

    Lines of sight are traced only to lights that cast shadows: a light
    that casts none shines through walls on every surface it reaches, and on
    a pickup too.
    """

    __slots__ = ('key', 'rows', 'lights', 'points', 'light_points', 'reach',
                 'visible', 'reached', 'weights_key', 'weights', 'traced')

    def __init__(self):
        self.key = None
        self.rows = None
        self.lights = None
        self.points = None
        self.light_points = None
        self.reach = None
        self.visible = None
        self.reached = None
        self.weights_key = None
        self.weights = None
        #: How many lines of sight were traced (for tests and diagnostics).
        self.traced = 0

    def update(self, table, rows, lights, sight=None):
        """Write ``table.pickup_light`` for *rows* (the lit pickups) from the
        light rows *lights*. *sight(start, end)* says whether a point sees
        another (None: everything sees everything)."""
        if not len(rows):
            return
        if not len(lights):
            table.pickup_light[rows] = BASE_AMBIENT
            self.key = None
            return
        points = table.pos[rows].astype(np.float64)
        light_points = table.pos[lights].astype(np.float64)
        params = table.light_params[lights]
        radius = params[:, 1].astype(np.float64)
        same_rows = (self.rows is not None and len(self.rows) == len(rows)
                     and np.array_equal(self.rows, rows)
                     and np.array_equal(self.lights, lights)
                     # Traced with walls, or without: not the same answers.
                     and self.key == (sight is not None))
        weights_key = None
        if same_rows:
            moved_p = (points != self.points).any(axis=1)
            moved_l = (light_points != self.light_points).any(axis=1)
            reach_changed = not np.array_equal(radius, self.reach)
            if not (moved_p.any() or moved_l.any() or reach_changed):
                weights_key = self.weights_key
        else:
            moved_p = np.ones(len(rows), dtype=bool)
            moved_l = np.ones(len(lights), dtype=bool)
        if weights_key is None or self.weights is None:
            weights = falloff(distances(points, light_points), radius)
            visible = self._visibility(table, rows, lights, points, light_points,
                                       weights > 0.0, moved_p, moved_l, same_rows,
                                       sight)
            self.weights = weights * visible
            self.visible = visible
            self.rows, self.lights = np.array(rows, copy=True), np.array(lights, copy=True)
            self.points, self.light_points = points, light_points
            self.reach = radius
            self.key = sight is not None
            self.weights_key = object()
        colour = (table.light_color[lights].astype(np.float64)
                  * params[:, 0:1].astype(np.float64))
        light = BASE_AMBIENT + self.weights @ colour
        table.pickup_light[rows] = light.astype(np.float32)

    def _visibility(self, table, rows, lights, points, light_points, reached,
                    moved_p, moved_l, same_rows, sight):
        visible = np.ones(reached.shape, dtype=bool)
        if sight is None:
            self.reached = reached
            return visible
        casting = table.light_casts_shadows[lights]
        trace = reached & casting[None, :]
        if same_rows and self.visible is not None and self.reached is not None:
            # Only a pair one of whose ends moved, or that has just come
            # into a light's reach, is traced again.
            keep = ~(moved_p[:, None] | moved_l[None, :]) & self.reached
            visible[keep] = self.visible[keep]
            trace &= ~keep
        for p, l in zip(*np.nonzero(trace)):
            self.traced += 1
            visible[p, l] = bool(sight(points[p], light_points[l]))
        self.reached = reached
        return visible
