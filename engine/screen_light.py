"""Screens that light the room in the colours they are showing.

A screen marked **emissive** gives off light that follows what it shows, with
no light entity in the map:

* **GUI screens on brushes** -- a face painted ``tools/gui`` that holds a GUI
  (engine.gui_surface) -- and **animated textures on brushes** (a GIF on a
  face, such as the conference room's LED wall), when the brush is marked
  **Emissive** (its ``emissive`` key, the switch a Glow brush, water and a
  decal already use). A Glow or water brush that is emissive is a light of
  its own (RenderTable.brush_lights) and is not a screen here.
* **GUI screens on models** -- a material of a Prop's OBJ model whose texture
  is ``tools/gui.png`` (engine.gui_models) -- when that material is marked
  emissive: a ``Ke`` above black in the model's MTL. A Prop's own
  ``emissive`` (true or false) overrides its model's marking.

Each screen's controls are ``emissive_intensity`` (a multiplier, 1 by
default) and ``emissive_radius`` (world units; absent or 0: from the
screen's size) on the brush or the Prop.

Colour
------
* A GUI screen's colour is the mean colour of its bake (gui_surface.bake),
  measured small, in linear light, once per **look**: the layout without its
  text (its style, phosphor, colours, pages and what its conditions show)
  and the values it is bound to. Forty terminals showing different mail in
  the same green style are one look, measured once; a terminal whose state
  turns it amber is measured again when it does. Measuring is spread over
  the logic ticks (:data:`MEASURE_SECONDS` a tick at most), and a screen not
  yet measured gives no light. Looks are re-checked :data:`CHECK_SECONDS`
  apart; a blinking cursor is not part of a look.
* An animated texture's colour is that of the frame it is showing, from the
  frame means engine.texture_light measures once, on the same clock the
  renderer animates the texture by (TextureLights.clock in Play, the first
  frame while editing). A face showing part of the picture (its
  ``uv_scale``/``uv_shift``) is lit by that part.
* The light is the colour times :data:`GAIN`, scaled down as a whole if over
  full (its hue kept): a dark screen gives a dim light, a bright one a
  bright one.

Light
-----
Light falls in front of a screen, never behind it: each light is a **light
volume** (engine.light_volumes): a box from just off the screen's face out
to its reach, wider and lower than the screen (a desk, a keyboard, the face
of whoever sits at it), lit from a source just in front of the screen. Its
reach comes from the screen's area (:func:`auto_radius`). No shadows.

Batching
--------
Screens close together that face the same way and show near enough the same
colour share one light (:func:`group`): a row or block of terminals in the
same style is one light volume spanning them, in their mean colour, not one
light a terminal. Groups are made when the screens or their colours change,
never per frame: a screen whose look changes colour leaves its group for
another (or one of its own). Animated screens group only with screens of
the same picture, and their group's colour follows the picture frame by
frame (a precomputed table: a lookup a frame).

What runs per frame is a few attribute reads, and for animated screens one
frame lookup a group. The result is the same tuple while nothing changed, so
the entity table writes nothing (EntityTable.set_aux_lights).

Nothing here is saved: it is all made again from the map (the animation
clock is engine.texture_light's, which a save keeps).

No Qt, no OpenGL.
"""

from __future__ import annotations

import json
import math
import os
import time

import numpy as np

#: How far in front of the screen its light's source stands, world units.
STANDOFF = 2.0
#: The light's reach from the screen's area: this times its square root,
#: between RADIUS_MIN and RADIUS_MAX.
RADIUS_PER_UNIT = 8.0
RADIUS_MIN = 64.0
RADIUS_MAX = 640.0
#: The light's colour: the screen's mean colour times this (hue kept).
GAIN = 4.0
#: A screen light's intensity at ``emissive_intensity`` 1.
BASE_INTENSITY = 1.0
#: A GUI's bake is measured this many pixels along its longest side.
MEASURE_SIDE = 48
#: How often GUI looks and screen placements are checked, seconds.
CHECK_SECONDS = 0.1
#: How often the map is searched for screens again without a change seen,
#: and at most how often with one (a world whose rows change every tick).
RESCAN_SECONDS = 1.0
SCAN_SECONDS = 0.25
#: Most time measuring GUI looks in one call, seconds (at least one is).
MEASURE_SECONDS = 0.006
#: Looks remembered.
CACHE_LIMIT = 1024

# -- the light box, in the screen's own frame, as fractions of its reach ------
#: Beside the screen: half its width plus this.
BOX_SIDE = 0.45
#: Below and above its centre.
BOX_BELOW = 0.75
BOX_ABOVE = 0.35
#: From the screen out: the box starts this far off its face (world units).
BOX_NEAR = 0.5

# -- batching ------------------------------------------------------------------
#: Whether screens share lights (FIO_SCREEN_LIGHT_BATCH=0 turns it off, to
#: compare).
BATCH = os.environ.get('FIO_SCREEN_LIGHT_BATCH', '1') not in ('0', 'false', 'no', 'off')
#: A group spans at most this times its screens' reach, across and deep.
BATCH_SPAN = 2.75
#: ... and this times it up and down.
BATCH_RISE = 0.5
#: Colours within one group: hue bins round the wheel, brightness bins (a
#: factor of BRIGHTNESS_STEP apart), and below GREY_SATURATION one grey bin.
HUE_BINS = 12
BRIGHTNESS_STEP = 1.6
GREY_SATURATION = 0.12

FALLOFF_ROUND = 1.0

_TRUE = ('1', 'true', 'yes', 'on')


def _truthy(value, default=False):
    if value is None:
        return default
    if isinstance(value, str):
        return value.strip().lower() in _TRUE
    return bool(value)


def _number(value, default):
    try:
        out = float(value)
    except (TypeError, ValueError):
        return default
    return out if math.isfinite(out) else default


def auto_radius(area):
    """A screen's reach from its area (world units squared)."""
    return float(min(RADIUS_MAX, max(RADIUS_MIN, RADIUS_PER_UNIT * math.sqrt(max(area, 0.0)))))


def light_colour(mean):
    """The light's colour (0..1) for a screen's mean display colour (0..255):
    times :data:`GAIN`, scaled down as a whole if over full."""
    c = np.asarray(mean, dtype=np.float64).reshape(3) * (GAIN / 255.0)
    top = float(c.max())
    if top > 1.0:
        c = c / top
    return np.clip(c, 0.0, 1.0)


def colour_class(mean):
    """The bin a mean display colour falls in, for batching: screens in
    different bins never share a light."""
    c = np.asarray(mean, dtype=np.float64).reshape(3) / 255.0
    top, low = float(c.max()), float(c.min())
    if top <= 1e-4:
        return ('dark',)
    brightness = int(math.floor(math.log(top) / math.log(BRIGHTNESS_STEP)))
    saturation = (top - low) / top
    if saturation < GREY_SATURATION:
        return ('grey', brightness)
    r, g, b = c
    if top == r:
        hue = ((g - b) / (top - low)) % 6.0
    elif top == g:
        hue = (b - r) / (top - low) + 2.0
    else:
        hue = (r - g) / (top - low) + 4.0
    return ('hue', int(round(hue / 6.0 * HUE_BINS)) % HUE_BINS, brightness)


def _normal_bin(normal):
    """Which way a screen faces, coarsely: 8 headings, or up or down."""
    n = np.asarray(normal, dtype=np.float64)
    if n[1] > 0.7:
        return 'up'
    if n[1] < -0.7:
        return 'down'
    return int(round(math.atan2(n[0], n[2]) / (math.pi / 4.0))) % 8


# ---------------------------------------------------------------------------
# GUI looks
# ---------------------------------------------------------------------------

#: Keys of a layout (or element) left out of its look: what it says, not
#: how it looks.
_WORDS = frozenset(('text', 'items', 'params', 'name', 'selected', 'typed', 'message'))


def _without_words(value):
    if isinstance(value, dict):
        return {k: _without_words(v) for k, v in value.items() if k not in _WORDS}
    if isinstance(value, (list, tuple)):
        return [_without_words(v) for v in value]
    return value


def look_of(layout):
    """The look of a GUI *layout*: its JSON without its words (a str)."""
    return json.dumps(_without_words(layout), sort_keys=True, default=str,
                      separators=(',', ':'))


def measure_layout(layout, lookup=None):
    """The mean display colour (0..255) of *layout*'s bake, measured small;
    None if it cannot be baked."""
    from engine import gui_surface as gs
    from engine.texture_light import mean_colour
    cw, ch = gs.canvas_size(layout)
    scale = min(1.0, MEASURE_SIDE / float(max(cw, ch, 1)))
    image = gs.bake(layout, lookup, scale=scale)
    if image is None:
        return None
    return np.asarray(mean_colour(image), dtype=np.float64)


# ---------------------------------------------------------------------------
# Screens
# ---------------------------------------------------------------------------

def _face_region(material):
    """``(u0, v0, u1, v1)`` of the picture a brush face shows (its uv_scale
    and uv_shift, as the renderer lays them), or None for all of it."""
    scale = getattr(material, 'uv_scale', None)
    if scale is None or getattr(material, 'natural', False):
        return None
    shift = getattr(material, 'uv_shift', None) or (0.0, 0.0)
    out = []
    for s, t in ((scale[0], shift[0]), (scale[1], shift[1])):
        s, t = abs(_number(s, 1.0)), _number(t, 0.0)
        if s >= 1.0:
            out.append((0.0, 1.0))
            continue
        a = t - math.floor(t)
        b = a + s
        out.append((0.0, 1.0) if b > 1.0 + 1e-6 else (a, b))
    (u0, u1), (v0, v1) = out
    return (u0, v0, u1, v1)


class Screen:
    """One emissive screen."""

    __slots__ = ('carrier', 'key', 'kind', 'layout', 'frames', 'intensity',
                 'radius_setting', 'centre', 'normal', 'right', 'up', 'width',
                 'height', 'area', 'radius', 'placed', 'look', 'colour', 'cls',
                 'texture')

    def __init__(self, carrier, key, kind, layout=None, frames=None, texture=''):
        self.carrier, self.key, self.kind = carrier, key, kind
        self.layout, self.frames, self.texture = layout, frames, texture
        self.intensity = 1.0
        self.radius_setting = 0.0
        self.centre = None
        self.normal = self.right = self.up = None
        self.width = self.height = self.area = self.radius = 0.0
        self.placed = None
        self.look = None
        self.colour = None
        self.cls = None


def _placement_of(carrier):
    """What decides where a screen is: compared, not interpreted."""
    from engine import gui_surface as gs
    if gs.is_thing(carrier):
        props = getattr(carrier, 'properties', None) or {}
        try:
            pos = tuple(float(v) for v in list(carrier.pos)[:3])
        except (TypeError, ValueError, AttributeError):
            pos = ()
        return (pos, repr(props.get('rotation')), repr(props.get('scale')),
                props.get('model_path'))
    from engine import brush_placement
    spin = brush_placement.runtime_spin(carrier)
    return (tuple(brush_placement.placed_box(carrier)),
            None if spin is None else tuple(spin))


def _place(screen):
    """Work out where *screen* is now; False if it has no face."""
    from engine import gui_surface as gs
    frame = gs.face_frame(screen.carrier, screen.key, screen.layout)
    if frame is None:
        return False
    normal = np.asarray(frame.normal, dtype=np.float64)
    right = np.asarray(frame.right, dtype=np.float64)
    down = np.asarray(frame.down, dtype=np.float64)
    width, height = float(frame.width), float(frame.height)
    if width <= 1e-6 or height <= 1e-6:
        return False
    screen.normal = normal
    screen.right = right / width
    screen.up = -down / height
    screen.centre = np.asarray(frame.point(0.5, 0.5), dtype=np.float64)
    screen.width, screen.height = width, height
    screen.area = width * height
    screen.radius = (screen.radius_setting if screen.radius_setting > 0.0
                     else auto_radius(screen.area))
    return True


def _hidden(carrier):
    from engine import gui_surface as gs
    if gs.is_thing(carrier):
        props = getattr(carrier, 'properties', None) or {}
        return _truthy(props.get('hidden'))
    return _truthy(carrier.get('hidden'))


def _brush_screens(brush):
    """``[(key, kind, layout, texture)]`` of an emissive brush's screens."""
    from engine import brush_faces
    from engine import gui_surface as gs
    from engine import render_table
    if not isinstance(brush, dict) or not _truthy(brush.get('emissive')):
        return []
    if render_table._brush_class_bits(brush) & (render_table.CLASS_GLOW | render_table.CLASS_WATER):
        return []                       # a light of its own (brush_lights)
    out = [(key, 'gui', layout, '') for key, layout in gs.gui_faces(brush)]
    gui_keys = {key for key, _k, _l, _t in out}
    for key in brush_faces.face_keys(brush):
        if key in gui_keys:
            continue
        try:
            material = brush_faces.face_material(brush, key)
        except Exception:
            continue
        name = material.texture or ''
        if isinstance(name, str) and name.lower().endswith('.gif'):
            out.append((key, 'texture', material, name))
    return out


def _thing_screens(thing):
    """``[(material, 'gui', layout, '')]`` of a Prop's emissive model screens
    that hold a GUI -- or show the built-in picture the Prop names
    (gui_models.shared_screen: one layout, one look, measured once)."""
    from engine import gui_models
    from engine import gui_surface as gs
    path = gui_models.model_path_of(thing)
    if not path:
        return []
    screens = gui_models.screens(path)
    if not screens:
        return []
    props = getattr(thing, 'properties', None) or {}
    own = props.get('emissive')
    held = gs.layouts(thing)
    out = []
    for material, screen in screens.items():
        if not _truthy(own, screen.emissive):
            continue
        layout = held.get(material)
        if not isinstance(layout, dict):
            layout = gui_models.shared_screen(thing)
        if isinstance(layout, dict):
            out.append((material, 'gui', layout, ''))
    return out


class Group:
    """Screens sharing one light."""

    __slots__ = ('members', 'texture', 'table', 'clock_frames', 'colour',
                 'position', 'intensity', 'radius', 'size', 'volume', 'offset')

    def __init__(self, members):
        self.members = members
        self.texture = ''
        self.table = None               # (frames, 3) colours of an animated group
        self.clock_frames = None        # its FrameColours (frame times)
        self.colour = None
        self.position = self.volume = self.offset = None
        self.intensity = self.radius = self.size = 0.0


def group(screens, batch=None):
    """The screens' lights: a list of :class:`Group`. With batching, screens
    facing the same way, showing near the same colour (or the same animated
    picture) and within :data:`BATCH_SPAN` of their reach of each other
    share one; without, each screen is its own."""
    batch = BATCH if batch is None else batch
    if not batch:
        return [Group([s]) for s in screens]
    classes = {}
    for s in screens:
        key = (('texture', s.texture) if s.kind == 'texture' else s.cls,
               _normal_bin(s.normal))
        classes.setdefault(key, []).append(s)
    groups = []
    for members in classes.values():
        members.sort(key=lambda s: (round(float(s.centre[1]), 1), float(s.centre[0]),
                                    float(s.centre[2])))
        open_groups = []                # [lo (3,), hi (3,), span, rise, members]
        for s in members:
            p = s.centre
            span = BATCH_SPAN * s.radius
            rise = BATCH_RISE * s.radius
            for g in open_groups:
                lo = np.minimum(g[0], p)
                hi = np.maximum(g[1], p)
                size = hi - lo
                limit = min(span, g[2])
                if (size[0] <= limit and size[2] <= limit
                        and size[1] <= min(rise, g[3])):
                    g[0], g[1] = lo, hi
                    g[4].append(s)
                    break
            else:
                open_groups.append([p.copy(), p.copy(), span, rise, [s]])
        groups.extend(Group(g[4]) for g in open_groups)
    return groups


def _member_box(s):
    """The world corners (8, 3) of the box one screen lights."""
    r = s.radius
    side = s.width / 2.0 + BOX_SIDE * r
    corners = []
    for a in (-side, side):
        for b in (-BOX_BELOW * r, BOX_ABOVE * r):
            for c in (BOX_NEAR, r):
                corners.append(s.centre + s.right * a + s.up * b + s.normal * c)
    return np.asarray(corners)


def shape(g):
    """Work out *g*'s light: where it stands, its box, reach and strength."""
    from engine.light_volumes import reach
    members = g.members
    weights = np.asarray([max(s.area * s.intensity, 1e-9) for s in members])
    total = float(weights.sum())
    fronts = np.asarray([s.centre + s.normal * STANDOFF for s in members])
    source = (fronts * weights[:, None]).sum(axis=0) / total
    corners = np.concatenate([_member_box(s) for s in members])
    lo, hi = corners.min(axis=0), corners.max(axis=0)
    centre = (lo + hi) / 2.0
    half = (hi - lo) / 2.0
    g.position = source
    g.offset = source - centre
    g.volume = np.asarray((half[0], half[1], half[2], FALLOFF_ROUND), dtype=np.float32)
    g.radius = reach(half, g.offset)
    area = np.asarray([max(s.area, 1e-9) for s in members])
    g.intensity = BASE_INTENSITY * float(total / area.sum())
    g.size = float(np.mean([min(s.width, s.height) for s in members])) / 2.0
    if members[0].kind == 'texture':
        g.texture = members[0].texture
        g.clock_frames = members[0].frames
        tables = [s.frames.colours for s in members]
        if all(len(t) == len(tables[0]) for t in tables):
            area = np.asarray([s.area for s in members])[:, None, None]
            g.table = (np.stack(tables) * area).sum(axis=0) / float(area.sum())
        else:                           # cannot happen for one picture
            g.table = tables[0]
    else:
        g.table = None
        colours = np.asarray([s.colour for s in members], dtype=np.float64)
        g.colour = (colours * weights[:, None]).sum(axis=0) / total


class ScreenLights:
    """The emissive screens of the world and their lights (the logic thread
    owns one, engine.logic_render)."""

    def __init__(self, clock=time.monotonic):
        self._clock = clock
        self.screens = []
        self.groups = []
        self._scan_key = None
        self._scan_at = -1e9
        self._check_at = -1e9
        self._settings = None           # what the last scan found, to compare
        self._looks = {}                # (revision, id(layout)) -> look
        self._colours = {}              # (look, bound values) -> mean colour
        self._waiting = []              # screens whose look is not measured
        self._regroup = False
        self._lights = None             # the tuple handed out
        self._rows = None               # (positions, colours, params, ...)
        self._frame = None              # animated groups' frame indices
        self.measured = 0               # looks measured (bakes), for tests

    # -- what is a screen --------------------------------------------------------
    def _scan(self, brushes, things):
        found = []
        for brush in brushes or ():
            try:
                for key, kind, layout, texture in _brush_screens(brush):
                    found.append((brush, key, kind, layout, texture))
            except Exception:
                continue
        for thing in things or ():
            try:
                for key, kind, layout, texture in _thing_screens(thing):
                    found.append((thing, key, kind, layout, texture))
            except Exception:
                continue
        settings = []
        for carrier, key, kind, layout, texture in found:
            props = (carrier.properties if hasattr(carrier, 'properties') else carrier)
            look = id(layout) if kind == 'gui' else repr(tuple(layout))
            settings.append((id(carrier), key, kind, look, texture,
                             _number(props.get('emissive_intensity'), 1.0),
                             _number(props.get('emissive_radius'), 0.0),
                             _hidden(carrier),
                             bool(layout.get('enabled', True)) if kind == 'gui' else True))
        if settings == self._settings:
            return
        self._settings = settings
        old = {(id(s.carrier), s.key): s for s in self.screens}
        from engine import texture_light
        screens = []
        for (carrier, key, kind, layout, texture), setting in zip(found, settings):
            if setting[7] or not setting[8]:
                continue                # hidden, or a GUI switched off
            if kind == 'texture':
                material = layout
                frames = texture_light.frame_colours(texture, _face_region(material))
                if frames is None or not len(frames.colours):
                    continue
                s = Screen(carrier, key, kind, frames=frames, texture=texture)
            else:
                s = Screen(carrier, key, kind, layout=layout)
                held = old.get((id(carrier), key))
                if held is not None and held.layout is layout:
                    s.look, s.colour, s.cls = held.look, held.colour, held.cls
            s.intensity = max(0.0, setting[5])
            s.radius_setting = max(0.0, setting[6])
            try:
                if not _place(s):
                    continue
                s.placed = _placement_of(carrier)
            except Exception:
                continue
            if kind == 'texture':
                s.colour = s.frames.colours[0]
            screens.append(s)
        self.screens = screens
        self._regroup = True

    # -- colours -----------------------------------------------------------------
    def _look_key(self, s, lookup_holder):
        from engine import gui_surface as gs
        layout = s.layout
        held_key = (gs.revision, id(layout))
        look = self._looks.get(held_key)
        if look is None:
            look = self._looks[held_key] = look_of(layout)
            if len(self._looks) > 4 * CACHE_LIMIT:
                self._looks.clear()
                self._looks[held_key] = look
        values = ()
        if gs.layout_bindings(layout):
            if lookup_holder[0] is None:
                lookup_holder[0] = lookup_holder[1]()
            values = gs.bound_values(layout, lookup_holder[0])
        return (look, values)

    def _check(self, lookup_factory):
        """Each GUI screen's look now; queue the unmeasured. Each screen's
        placement now."""
        holder = [None, lookup_factory]
        waiting = []
        for s in self.screens:
            try:
                placed = _placement_of(s.carrier)
                if placed != s.placed:
                    s.placed = placed
                    if _place(s):
                        self._regroup = True
            except Exception:
                pass
            if s.kind != 'gui':
                continue
            try:
                key = self._look_key(s, holder)
            except Exception:
                continue
            if key == s.look:
                continue
            colour = self._colours.get(key)
            if colour is None:
                waiting.append((s, key))
                continue
            self._set_colour(s, key, colour)
        self._waiting = waiting
        return holder

    def _set_colour(self, s, key, colour):
        s.look = key
        cls = colour_class(colour)
        if s.colour is None or cls != s.cls:
            self._regroup = True
        s.colour = colour
        s.cls = cls
        if not self._regroup:
            # Same bin: its group's colour moves with it.
            for g in self.groups:
                if s in g.members:
                    colours = np.asarray([m.colour for m in g.members], dtype=np.float64)
                    weights = np.asarray([max(m.area * m.intensity, 1e-9) for m in g.members])
                    g.colour = (colours * weights[:, None]).sum(axis=0) / float(weights.sum())
                    self._rows = None
                    break

    def _measure(self, holder):
        if not self._waiting:
            return
        started = time.perf_counter()
        left = []
        for index, (s, key) in enumerate(self._waiting):
            if index and time.perf_counter() - started > MEASURE_SECONDS:
                left = self._waiting[index:]
                break
            colour = self._colours.get(key)
            if colour is None:
                try:
                    if holder[0] is None and key[1]:
                        holder[0] = holder[1]()
                    colour = measure_layout(s.layout, holder[0])
                except Exception as exc:
                    print(f'[Screen light] measuring a screen failed: {exc}')
                    colour = None
                if colour is None:
                    continue
                self.measured += 1
                if len(self._colours) >= CACHE_LIMIT:
                    self._colours.clear()
                self._colours[key] = colour
            self._set_colour(s, key, colour)
        self._waiting = left

    # -- the frame's lights ------------------------------------------------------
    def lights(self, brushes, things, lookup_factory=None, clock=0.0, structure=None):
        """The screens' lights for this frame, in the arrays
        EntityTable.set_aux_lights takes (with the volume columns), or None.

        *lookup_factory* makes the GUI value lookup (engine.gui_surface.
        store_lookup), called only when a bound screen needs it. *clock*
        is the animation clock. *structure* is anything that changes when
        brushes or things are added, removed or edited (a scan follows within
        :data:`SCAN_SECONDS`; without a change, one every
        :data:`RESCAN_SECONDS`)."""
        now = self._clock()
        if lookup_factory is None:
            from engine import gui_surface as gs

            def lookup_factory():
                return gs.store_lookup(things or (), brushes or ())
        since = now - self._scan_at
        if since >= RESCAN_SECONDS or (structure != self._scan_key and since >= SCAN_SECONDS):
            self._scan_key = structure
            self._scan_at = now
            self._scan(brushes, things)
        if now - self._check_at >= CHECK_SECONDS or self._waiting:
            if now - self._check_at >= CHECK_SECONDS:
                self._check_at = now
                holder = self._check(lookup_factory)
            else:
                holder = [None, lookup_factory]
            self._measure(holder)
        if self._regroup:
            self._regroup = False
            ready = [s for s in self.screens if s.colour is not None]
            self.groups = group(ready)
            for g in self.groups:
                shape(g)
            self._rows = None
        return self._publish(clock)

    def _publish(self, clock):
        groups = self.groups
        if not groups:
            self._rows = None
            self._lights = None
            return None
        frames = tuple(g.clock_frames.index_at(clock) if g.table is not None else -1
                       for g in groups)
        if self._rows is not None and frames == self._frame:
            return self._lights
        self._frame = frames
        k = len(groups)
        positions = np.empty((k, 3), dtype=np.float64)
        colours = np.empty((k, 3), dtype=np.float32)
        params = np.empty((k, 2), dtype=np.float32)
        on = np.ones(k, dtype=bool)
        sizes = np.empty(k, dtype=np.float32)
        volumes = np.empty((k, 4), dtype=np.float32)
        offsets = np.empty((k, 3), dtype=np.float64)
        for row, (g, index) in enumerate(zip(groups, frames)):
            mean = g.table[index] if index >= 0 else g.colour
            positions[row] = g.position
            colours[row] = light_colour(mean)
            params[row] = (g.intensity, g.radius)
            sizes[row] = g.size
            volumes[row] = g.volume
            offsets[row] = g.offset
        rows = (positions, colours, params, on, sizes,
                np.zeros((k, 4), dtype=np.float32), volumes, offsets)
        held = self._lights
        if held is not None and len(held[0]) == k and all(
                np.array_equal(a, b) for a, b in zip(held, rows)):
            self._rows = held
            return held
        self._rows = rows
        self._lights = rows
        return rows


def join(base, screens):
    """*base* (RenderTable.aux_lights: five or six arrays, or None) and the
    screens' lights (eight, or None) as one set of eight, or None."""
    if screens is None:
        return base
    if base is None:
        return screens
    k = len(base[0])
    pad = (np.zeros((k, 4), dtype=np.float32) if len(base) < 6 else base[5],
           np.zeros((k, 4), dtype=np.float32), np.zeros((k, 3), dtype=np.float64))
    full = tuple(base[:5]) + pad
    return tuple(np.concatenate((a, b)) for a, b in zip(full, screens))


class Joiner:
    """:func:`join`, handing back the same tuple while both halves are (for
    each of the last few bases: the two render buffers take turns)."""

    KEEP = 4

    def __init__(self):
        self._held = []

    def __call__(self, base, screens):
        for held in self._held:
            if held[0] is base and held[1] is screens:
                return held[2]
        joined = join(base, screens)
        self._held = [(base, screens, joined)] + self._held[:self.KEEP - 1]
        return joined
