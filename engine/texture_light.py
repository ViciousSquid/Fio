"""Lights that take their colour from a (usually animated) texture.

A ``light`` or ``light_volume`` with a ``colour_from_texture`` property is
lit in the colour of that picture: in Play, each time the picture shows a
new frame, the light's colour becomes that frame's mean colour -- of the
whole picture, or of the part ``colour_region`` names -- times
``colour_gain``. A screen showing an animated GIF can so light the room in
front of it with the colours it is showing.

Properties (on the light; absent: the light is an ordinary one)::

    "colour_from_texture": "led_smoke.gif",   # as a brush face names it
    "colour_region": [0.0, 0.0, 0.5, 1.0],    # u0, v0, u1, v1 of the picture
                                              # (0..1, v down from its top);
                                              # absent: all of it
    "colour_gain": 3.0                        # brighter (or dimmer); 1 default

* **In step with the picture.** The frame is chosen exactly as the renderer
  chooses the frame it shows on the brushes (:func:`engine.animated_texture.
  frame_at` over the same decoded frame times) and from the same clock: the
  logic thread's animation clock (:attr:`TextureLights.clock`, unpaused Play
  time), which the render state publishes as ``texture_clock`` and the view
  animates the textures by. A frame drawn shows the picture and the light of
  the same moment, in both renderers.
* **Measured once.** Each frame's mean colour is worked out once per picture
  and region (:func:`frame_colours`, cached for the process), in linear light
  -- a light's colour is the light the picture gives off, so its bright
  parts count for more than its dark ones -- and kept as a display colour.
  Play then only looks a colour up.
* **The light's own colour tints it.** The colour written is ``frame colour x
  gain x (the light's colour / 255)``: an authored white light takes the
  picture's colour as it is, a warm one warms it. A colour brighter than
  full is scaled down as a whole, keeping its hue. The light's intensity is
  its own and is never changed here.
* **With a sky cycle** (engine.sky_cycle) the cycle's entry for such a light
  sets that tint (its ``colour``) and multiplies its intensity, as for any
  light: the cycle dims or brightens it and the picture decides its hue.
* Outside Play nothing changes: the editor shows the light's own colour.
  Leaving Play puts every such light's colour back as authored. A save keeps
  the clock and the lights' own colours (engine.savegame).
"""

from __future__ import annotations

import copy
import threading

import numpy as np

from engine.change_journal import touch

PROPERTY = "colour_from_texture"
REGION = "colour_region"
GAIN = "colour_gain"
#: The entity types that may follow a picture.
LIGHT_TYPES = ("light", "light_volume")
#: A frame is measured at most this many pixels along a side (a mean does
#: not need more).
MEASURE_SIDE = 96
MAX_GAIN = 64.0

_cache = {}
_cache_lock = threading.Lock()


class FrameColours:
    """A picture's mean colour in each frame: ``colours`` (frames, 3), display
    0..255, and ``ends``, each frame's end time in seconds (as the renderer's
    animation table holds them)."""

    __slots__ = ("colours", "ends")

    def __init__(self, colours, ends):
        self.colours = np.asarray(colours, dtype=np.float32).reshape(-1, 3)
        self.ends = list(ends)

    def index_at(self, clock):
        from engine.animated_texture import frame_at
        return frame_at(self.ends, clock) if len(self.ends) > 1 else 0

    def colour_at(self, clock):
        return self.colours[self.index_at(clock)]


def texture_path(name):
    """Where the texture a brush face calls *name* is read from (as the
    renderers resolve it: under ``assets/textures``), or None."""
    from engine.asset_paths import confined_path
    from engine.asset_archives import asset_exists
    name = str(name or "").strip()
    if not name:
        return None
    path = confined_path("assets", "textures", name)
    if path is None or not asset_exists(path):
        return None
    return path


def region_of(value):
    """``(u0, v0, u1, v1)`` from a stored ``colour_region``, or None for
    the whole picture (absent or unreadable)."""
    if not isinstance(value, (list, tuple)) or len(value) < 4:
        return None
    try:
        u0, v0, u1, v1 = (min(1.0, max(0.0, float(v))) for v in value[:4])
    except (TypeError, ValueError):
        return None
    if u1 < u0:
        u0, u1 = u1, u0
    if v1 < v0:
        v0, v1 = v1, v0
    if (u0, v0, u1, v1) == (0.0, 0.0, 1.0, 1.0):
        return None
    return (round(u0, 4), round(v0, 4), round(u1, 4), round(v1, 4))


def gain_of(value):
    try:
        gain = float(value)
    except (TypeError, ValueError):
        return 1.0
    if gain != gain:
        return 1.0
    return max(0.0, min(MAX_GAIN, gain))


def mean_colour(image, region=None):
    """The mean display colour (0..255) of a PIL *image* (in *region*),
    averaged in linear light. Transparent pixels count as black."""
    width, height = image.size
    if region is not None:
        u0, v0, u1, v1 = region
        box = (int(u0 * width), int(v0 * height),
               max(int(u0 * width) + 1, int(round(u1 * width))),
               max(int(v0 * height) + 1, int(round(v1 * height))))
        image = image.crop(box)
    if max(image.size) > MEASURE_SIDE:
        scale = MEASURE_SIDE / float(max(image.size))
        image = image.resize((max(1, int(image.width * scale)),
                              max(1, int(image.height * scale))))
    rgba = np.asarray(image.convert("RGBA"), dtype=np.float32) / 255.0
    linear = np.power(rgba[..., :3], 2.2) * rgba[..., 3:4]
    mean = linear.reshape(-1, 3).mean(axis=0)
    return np.power(np.clip(mean, 0.0, 1.0), 1.0 / 2.2) * 255.0


def frame_colours(name, region=None):
    """:class:`FrameColours` of the texture *name* (in *region*), measured
    once and cached; None when it cannot be read."""
    key = (str(name or "").strip(), region)
    with _cache_lock:
        if key in _cache:
            return _cache[key]
    result = None
    path = texture_path(key[0])
    if path is not None:
        try:
            from engine.animated_texture import (DEFAULT_FRAME_SECONDS, cumulative,
                                                 decode_gif_frames, is_animated_gif,
                                                 open_still_rgba)
            if is_animated_gif(path):
                images, seconds = decode_gif_frames(path)
            else:
                images, seconds = [open_still_rgba(path)], [DEFAULT_FRAME_SECONDS]
            colours = [mean_colour(image, region) for image in images]
            result = FrameColours(colours, cumulative(seconds))
        except Exception as exc:
            print(f"[Light] Could not read the colours of '{key[0]}': {exc}")
            result = None
    with _cache_lock:
        _cache[key] = result
    return result


def clear_cache():
    with _cache_lock:
        _cache.clear()


def tinted(frame_colour, tint, gain=1.0):
    """The colour a following light is given: *frame_colour* (0..255) times
    *gain* and *tint* / 255, scaled down as a whole (its hue kept) when any
    channel would pass 255. Rounded to 0.1."""
    rgb = [float(c) * gain * float(t) / 255.0 for c, t in zip(frame_colour, tint)]
    top = max(rgb) if rgb else 0.0
    if top > 255.0:
        rgb = [c * 255.0 / top for c in rgb]
    return [round(max(0.0, c), 1) for c in rgb]


def _display_colour(value):
    try:
        rgb = [float(v) for v in value[:3]]
    except (TypeError, ValueError, IndexError):
        return None
    if len(rgb) != 3 or not all(v == v for v in rgb):
        return None
    return tuple(max(0.0, min(255.0, v)) for v in rgb)


class _Follower:
    __slots__ = ("thing", "frames", "gain", "authored", "original", "tint", "written")

    def __init__(self, thing, frames, gain, authored, original=None):
        self.thing, self.frames, self.gain = thing, frames, gain
        self.authored = authored
        #: The ``colour`` value exactly as authored (None: there was none),
        #: put back as it was when Play stops.
        self.original = original
        self.tint = authored
        self.written = None


class TextureLights:
    """The Play-time part (the logic thread owns one).

    Keeps the animation clock -- unpaused Play time, the clock the view
    animates the textures by -- and writes each following light's colour
    when its picture's frame (or its tint) changes."""

    def __init__(self, logic=None):
        self.logic = logic
        #: Seconds of unpaused Play: the frame every animated texture shows.
        self.clock = 0.0
        self._lights = []
        self._by_id = {}

    @property
    def active(self):
        return bool(self._lights)

    def start(self, things=None):
        """Play started: the clock from 0, and the lights that follow a
        picture (their pictures measured now, once). Nothing is written
        until the first :meth:`update`, so that what starts after this (the
        sky cycle) still reads the lights' authored colours."""
        self.stop()
        self.clock = 0.0
        if things is None:
            things = getattr(getattr(self.logic, "editor_state", None), "things", None) or ()
        for thing in things:
            props = getattr(thing, "properties", None) or {}
            if props.get("type") not in LIGHT_TYPES:
                continue
            name = props.get(PROPERTY)
            if not isinstance(name, str) or not name.strip():
                continue
            frames = frame_colours(name, region_of(props.get(REGION)))
            if frames is None or not len(frames.colours):
                continue
            authored = _display_colour(props.get("colour")) or (255.0, 255.0, 255.0)
            original = props.get("colour")
            follower = _Follower(thing, frames, gain_of(props.get(GAIN, 1.0)), authored,
                                 copy.deepcopy(original))
            self._lights.append(follower)
            self._by_id[id(thing)] = follower
        return self.active

    def stop(self):
        """Play stopped: every following light's colour back as authored."""
        for follower in self._lights:
            if follower.original is None:
                follower.thing.properties.pop("colour", None)
            else:
                follower.thing.properties["colour"] = copy.deepcopy(follower.original)
            touch(follower.thing)
        self._lights = []
        self._by_id = {}
        self.clock = 0.0

    def follows(self, thing):
        return id(thing) in self._by_id

    def set_tint(self, thing, colour):
        """Tint *thing*'s picture colour with *colour* (0..255) instead of its
        authored colour (the sky cycle's colour for it). False when *thing*
        follows no picture (then the caller sets its colour itself)."""
        follower = self._by_id.get(id(thing))
        if follower is None:
            return False
        tint = _display_colour(colour)
        if tint is not None:
            follower.tint = tint
        return True

    def update(self, delta):
        """One unpaused Play tick of *delta* seconds."""
        self.clock += max(0.0, float(delta))
        if self._lights:
            self.refresh()

    def refresh(self):
        for follower in self._lights:
            colour = tinted(follower.frames.colour_at(self.clock), follower.tint,
                            follower.gain)
            if colour == follower.written:
                continue
            follower.written = colour
            follower.thing.properties["colour"] = colour
            touch(follower.thing)

    def snapshot(self):
        """The clock and the following lights' own colours (engine.savegame)."""
        lights = {}
        for follower in self._lights:
            lid = str(follower.thing.properties.get("id") or "")
            if lid:
                own = follower.original
                lights[lid] = {"authored": (list(own) if _display_colour(own) is not None
                                            else list(follower.authored)),
                               "tint": list(follower.tint)}
        return {"clock": self.clock, "lights": lights}

    def restore(self, saved):
        """Carry on from :meth:`snapshot`: a loaded level's lights hold the
        colour of the frame they were saved at, not their own."""
        if not isinstance(saved, dict):
            return
        try:
            clock = float(saved.get("clock", self.clock))
        except (TypeError, ValueError):
            clock = self.clock
        self.clock = max(0.0, clock) if clock == clock else self.clock
        bases = saved.get("lights")
        if isinstance(bases, dict):
            for follower in self._lights:
                entry = bases.get(str(follower.thing.properties.get("id") or ""))
                if not isinstance(entry, dict):
                    continue
                saved_own = _display_colour(entry.get("authored"))
                if saved_own is not None:
                    follower.authored = saved_own
                    follower.original = list(entry["authored"])
                follower.tint = _display_colour(entry.get("tint")) or follower.authored
        for follower in self._lights:
            follower.written = None
        self.refresh()
