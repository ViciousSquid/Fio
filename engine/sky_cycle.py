"""A map's sky cycle: the time of day passing slowly while the map is played.

A map may give its primary PlayerStart a ``sky_cycle``: a list of keyframes,
each a moment of the day -- the sky panorama seen then, the HD look of the
frame (``hd_*`` values, :mod:`engine.hd_graphics`) and how the map's lights
and light volumes are lit (by name or name pattern: a colour and a
multiplier on the authored intensity). In Play the look moves from each
keyframe to the next over ``stage_seconds`` of real time (210 by default:
a step of the day every three and a half minutes), continuously, then holds
at the last keyframe -- or goes back round to the first, with ``loop``. It
runs only in Play and stops while the game is paused.

The stored shape (the property's value, a dict; a JSON string is read too)::

    "sky_cycle": {
      "stage_seconds": 210,          # transition time to the next keyframe
      "loop": false,                 # after the last keyframe: hold, or go on to the first
      "ease": "smooth",              # "smooth" (eased in and out) or "linear"
      "enabled": true,
      "keyframes": [
        {"name": "Day",
         "sky_image": "assets/backgrounds/city_day_panorama.webp",
         "seconds": 210,             # optional: this keyframe's own transition time
         "hd": {"hd_exposure": 0.0, "hd_tint": [255, 255, 255]},
         "classic": {"tint": [255, 214, 160], "strength": 0.3},
         "lights": [
           {"match": "Rooms/Conf_Daylight_*", "colour": [236, 243, 255], "intensity": 1.0},
           {"match": "Rooms/LED_Spill_0", "intensity": 0.5}]},
        ...
      ]
    }

* A keyframe without a ``sky_image`` keeps the one before it (the first: the
  map's own ``sky_image``).
* ``hd`` holds any ``hd_*`` PlayerStart property. Numbers and colours are
  blended between keyframes; a choice or a switch changes half way. A key a
  keyframe leaves out has the map's own value there.
* ``classic`` is Classic's grade of the moment: the frame multiplied by
  ``tint`` (0-255), ``strength`` of the way (0-1, 1 by default). Blended
  between keyframes like the rest; a keyframe without one is untinted
  there, and a moment with no tint draws nothing more (the frame is exactly
  as without a cycle). HD_High ignores it: its grade is ``hd``.
* ``lights`` are matched against the names of ``light`` and
  ``light_volume`` entities (``fnmatch`` patterns, case-sensitive; the first
  entry that matches a light is the one used). ``colour`` replaces the
  light's colour (0-255); ``intensity`` multiplies its authored intensity.
  A light a keyframe does not match has its authored colour and intensity
  there.

This module is plain data and arithmetic (no OpenGL, no Qt):
:class:`SkyCycleRuntime` is the Play-time part the logic thread owns, and
:class:`Frame` what it publishes to the view each tick -- the two panoramas
to show and how far between them, the HD sky settings and the panoramas to
have ready next. The renderers cross-fade the panoramas
(``set_background_blend``, engine.renderer.api.RendererOptions).
"""

from __future__ import annotations

import fnmatch
import json
import math
from dataclasses import dataclass, field
from typing import Optional

from engine import hd_graphics
from engine.change_journal import touch

#: The PlayerStart property that holds a map's cycle.
PROPERTY = "sky_cycle"
#: Real seconds from one keyframe to the next, unless the map says.
DEFAULT_STAGE_SECONDS = 210.0
#: No transition is shorter than this.
MIN_STAGE_SECONDS = 0.5
EASES = ("smooth", "linear")
#: Real seconds between two updates of what the cycle drives. Its slowest
#: changes take minutes: ten steps a second are a continuous change to the
#: eye, and the lights and the HD look are written ten times a second, not
#: on every tick.
UPDATE_INTERVAL = 0.1
#: The entity types whose lights a keyframe may set.
LIGHT_TYPES = ("light", "light_volume")
#: How far apart two blend values must be for the published frame to change
#: (the sky's cross-fade and the HD look are smooth well below this).
BLEND_STEP = 1.0 / 512.0


# ---------------------------------------------------------------------------
# The authored data
# ---------------------------------------------------------------------------

@dataclass(frozen=True)
class LightOverride:
    """One entry of a keyframe's ``lights``."""
    pattern: str
    colour: Optional[tuple] = None        # (r, g, b) 0..255, or None: authored
    intensity: Optional[float] = None     # multiplier, or None: 1


@dataclass(frozen=True)
class Keyframe:
    name: str = ""
    sky_image: str = ""
    seconds: Optional[float] = None
    hd: dict = field(default_factory=dict)
    lights: tuple = ()
    #: Classic's tint: the multiplier (r, g, b, 0..1) it makes, or None.
    classic: Optional[tuple] = None


@dataclass(frozen=True)
class Cycle:
    keyframes: tuple
    stage_seconds: float = DEFAULT_STAGE_SECONDS
    loop: bool = False
    ease: str = "smooth"


def _finite(value, default=None):
    try:
        number = float(value)
    except (TypeError, ValueError):
        return default
    return number if math.isfinite(number) else default


def _truth(value, default):
    if isinstance(value, bool):
        return value
    if isinstance(value, (int, float)):
        return bool(value)
    if isinstance(value, str):
        text = value.strip().lower()
        if text in ("true", "1", "yes", "on"):
            return True
        if text in ("false", "0", "no", "off"):
            return False
    return default


def display_colour(value):
    """An authored colour -- ``[r, g, b]`` 0..255 or ``#rrggbb`` -- as an
    ``(r, g, b)`` of 0..255 floats, or None."""
    if isinstance(value, str):
        text = value.strip().lstrip("#")
        if len(text) == 6:
            try:
                return tuple(float(int(text[i:i + 2], 16)) for i in (0, 2, 4))
            except ValueError:
                return None
        return None
    try:
        rgb = [float(v) for v in value[:3]]
    except (TypeError, ValueError, IndexError):
        return None
    if len(rgb) != 3 or not all(math.isfinite(v) for v in rgb):
        return None
    return tuple(max(0.0, min(255.0, v)) for v in rgb)


def _light_override(entry):
    if not isinstance(entry, dict):
        return None
    pattern = str(entry.get("match") or entry.get("name") or "").strip()
    if not pattern:
        return None
    colour = display_colour(entry.get("colour", entry.get("color")))
    intensity = _finite(entry.get("intensity"))
    if intensity is not None:
        intensity = max(0.0, min(100.0, intensity))
    if colour is None and intensity is None:
        return None
    return LightOverride(pattern, colour, intensity)


def _classic(entry):
    """A keyframe's ``classic`` value as the frame multiplier it makes
    (r, g, b, 0..1), or None for none (or an unreadable one)."""
    if not isinstance(entry, dict):
        return None
    tint = display_colour(entry.get("tint"))
    if tint is None:
        return None
    strength = max(0.0, min(1.0, _finite(entry.get("strength"), 1.0)))
    return tuple(1.0 + (c / 255.0 - 1.0) * strength for c in tint)


def blend_classic(cycle, a, b, t):
    """Classic's frame multiplier between keyframes *a* and *b*, *t* of the
    way, or None where it would change nothing."""
    first, second = cycle.keyframes[a].classic, cycle.keyframes[b].classic
    if first is None and second is None:
        return None
    first = first or (1.0, 1.0, 1.0)
    second = second or (1.0, 1.0, 1.0)
    out = tuple(round(_lerp(x, y, t), 4) for x, y in zip(first, second))
    return None if all(c >= 1.0 for c in out) and all(c <= 1.0 for c in out) else out


def _keyframe(entry):
    if not isinstance(entry, dict):
        return None
    hd = entry.get("hd") or {}
    hd = {str(k): v for k, v in hd.items() if hd_graphics.is_hd_key(str(k))} \
        if isinstance(hd, dict) else {}
    raw = entry.get("lights")
    lights = tuple(o for o in (_light_override(e) for e in raw) if o is not None) \
        if isinstance(raw, list) else ()
    seconds = _finite(entry.get("seconds"))
    if seconds is not None:
        seconds = max(MIN_STAGE_SECONDS, seconds)
    sky = entry.get("sky_image")
    return Keyframe(name=str(entry.get("name") or ""),
                    sky_image=sky.strip() if isinstance(sky, str) else "",
                    seconds=seconds, hd=hd, lights=lights,
                    classic=_classic(entry.get("classic")))


def parse(value):
    """The :class:`Cycle` a stored ``sky_cycle`` value describes, or None
    (absent, switched off, unreadable or without keyframes)."""
    if isinstance(value, str):
        text = value.strip()
        if not text:
            return None
        try:
            value = json.loads(text)
        except ValueError:
            return None
    if not isinstance(value, dict) or not _truth(value.get("enabled", True), True):
        return None
    frames = value.get("keyframes")
    if not isinstance(frames, list):
        return None
    keyframes = tuple(k for k in (_keyframe(e) for e in frames) if k is not None)
    if not keyframes:
        return None
    seconds = _finite(value.get("stage_seconds"), DEFAULT_STAGE_SECONDS)
    ease = str(value.get("ease") or "smooth").strip().lower()
    return Cycle(keyframes=keyframes,
                 stage_seconds=max(MIN_STAGE_SECONDS, seconds),
                 loop=_truth(value.get("loop", False), False),
                 ease=ease if ease in EASES else "smooth")


def problems(value):
    """What is wrong with a stored ``sky_cycle`` value, as sentences (none
    for a good one), for the editor to show before it stores it."""
    if isinstance(value, str):
        try:
            value = json.loads(value)
        except ValueError as exc:
            return ["Not JSON: %s" % exc]
    if not isinstance(value, dict):
        return ["The cycle is an object with a \"keyframes\" list."]
    out = []
    frames = value.get("keyframes")
    if not isinstance(frames, list) or not frames:
        out.append("\"keyframes\" must be a list of at least one keyframe.")
        return out
    for index, entry in enumerate(frames):
        label = "Keyframe %d" % (index + 1)
        if not isinstance(entry, dict):
            out.append("%s is not an object." % label)
            continue
        for key in (entry.get("hd") or {}):
            if not hd_graphics.is_hd_key(str(key)):
                out.append("%s: \"%s\" is not an hd_* property." % (label, key))
        classic = entry.get("classic")
        if classic is not None and _classic(classic) is None:
            out.append("%s: \"classic\" is {\"tint\": [r, g, b], \"strength\": 0..1}."
                       % label)
        for light in entry.get("lights") or ():
            if _light_override(light) is None:
                out.append("%s: a light entry needs a \"match\" and a colour or "
                           "an intensity." % label)
    if value.get("ease") not in (None,) + EASES:
        out.append("\"ease\" is \"smooth\" or \"linear\".")
    return out


# ---------------------------------------------------------------------------
# Time
# ---------------------------------------------------------------------------

def transition_seconds(cycle, index):
    """How long the change from keyframe *index* to the next takes."""
    own = cycle.keyframes[index].seconds
    return own if own is not None else cycle.stage_seconds


def transitions(cycle):
    """How many transitions the cycle has: one between each two keyframes,
    and one back to the first when it loops."""
    count = len(cycle.keyframes)
    if count < 2:
        return 0
    return count if cycle.loop else count - 1


def duration(cycle):
    """Real seconds from the first keyframe to the last (round to the first
    again, looping)."""
    return sum(transition_seconds(cycle, i) for i in range(transitions(cycle)))


def ease(t, kind="smooth"):
    t = max(0.0, min(1.0, float(t)))
    if kind == "linear":
        return t
    return t * t * (3.0 - 2.0 * t)


def position(cycle, clock):
    """``(a, b, t)`` at *clock* real seconds into the cycle: between
    keyframes *a* and *b*, *t* (eased) of the way. Past the end of a cycle
    that does not loop, at its last keyframe."""
    count = len(cycle.keyframes)
    steps = transitions(cycle)
    if steps == 0:
        return 0, 0, 0.0
    clock = max(0.0, float(clock))
    total = duration(cycle)
    if cycle.loop:
        clock = math.fmod(clock, total) if total > 0.0 else 0.0
    elif clock >= total:
        return count - 1, count - 1, 0.0
    for index in range(steps):
        span = transition_seconds(cycle, index)
        if clock < span:
            return index, (index + 1) % count, ease(clock / span, cycle.ease)
        clock -= span
    return count - 1, count - 1, 0.0


def clock_at_stage(cycle, stage):
    """The clock at *stage*: keyframe ``int(stage)``, plus the fraction of
    the transition after it (``2.5``: half way from the third keyframe to
    the fourth, un-eased)."""
    steps = transitions(cycle)
    if steps == 0:
        return 0.0
    stage = max(0.0, float(stage))
    whole = int(stage)
    if not cycle.loop and whole >= steps:
        return duration(cycle)
    laps, index = divmod(whole, steps)
    return (laps * duration(cycle)
            + sum(transition_seconds(cycle, i) for i in range(index))
            + (stage - whole) * transition_seconds(cycle, index))


def stage_of(cycle, clock):
    """The inverse of :func:`clock_at_stage`: keyframe index plus the
    (un-eased) fraction of the way to the next."""
    steps = transitions(cycle)
    if steps == 0:
        return 0.0
    clock = max(0.0, float(clock))
    total = duration(cycle)
    laps = 0
    if cycle.loop and total > 0.0:
        laps = int(clock // total)
        clock -= laps * total
    elif clock >= total:
        return float(steps)
    for index in range(steps):
        span = transition_seconds(cycle, index)
        if clock < span:
            return laps * steps + index + clock / span
        clock -= span
    return float(laps * steps + steps)


# ---------------------------------------------------------------------------
# What a moment looks like
# ---------------------------------------------------------------------------

def keyframe_skies(cycle, default_sky=""):
    """Each keyframe's panorama: its own, else the one before it, else the
    map's."""
    out, current = [], str(default_sky or "").strip()
    for keyframe in cycle.keyframes:
        if keyframe.sky_image:
            current = keyframe.sky_image
        out.append(current)
    return out


def _property_default(field_):
    """A field's default in the form a property stores it."""
    if field_.kind == "colour" and field_.default is not None:
        return [float(c) * 255.0 for c in field_.default]
    return field_.default


def _lerp(a, b, t):
    return a + (b - a) * t


def blend_hd(cycle, a, b, t, base=None):
    """The ``hd_*`` property values between keyframes *a* and *b*, *t* of
    the way: every key either names, blended; *base* holds the map's own
    values (where a keyframe leaves a key out)."""
    base = base or {}
    first, second = cycle.keyframes[a].hd, cycle.keyframes[b].hd
    out = {}
    for key in list(first) + [k for k in second if k not in first]:
        field_ = hd_graphics.FIELD_BY_KEY[key]
        fallback = base.get(key, _property_default(field_))
        va, vb = first.get(key, fallback), second.get(key, fallback)
        if field_.kind == "float":
            na = _finite(va, _finite(field_.default, 0.0))
            nb = _finite(vb, _finite(field_.default, 0.0))
            out[key] = _lerp(na, nb, t)
        elif field_.kind == "colour":
            ca, cb = display_colour(va), display_colour(vb)
            if ca is not None and cb is not None:
                out[key] = [round(_lerp(x, y, t), 3) for x, y in zip(ca, cb)]
            else:
                out[key] = va if t < 0.5 else vb
        else:
            out[key] = va if t < 0.5 else vb
    return out


def matches(cycle, names):
    """For each keyframe, for each of *names*: the first of its light
    entries whose pattern matches the name, or None."""
    out = []
    for keyframe in cycle.keyframes:
        row = []
        for name in names:
            found = None
            for override in keyframe.lights:
                if fnmatch.fnmatchcase(name, override.pattern):
                    found = override
                    break
            row.append(found)
        out.append(row)
    return out


def light_at(base_colour, base_intensity, first, second, t):
    """A light's ``(colour, intensity)`` between two keyframes' entries for
    it (each a :class:`LightOverride` or None: as authored)."""
    ca = first.colour if first is not None and first.colour is not None else base_colour
    cb = second.colour if second is not None and second.colour is not None else base_colour
    ma = first.intensity if first is not None and first.intensity is not None else 1.0
    mb = second.intensity if second is not None and second.intensity is not None else 1.0
    colour = tuple(_lerp(x, y, t) for x, y in zip(ca, cb))
    return colour, base_intensity * _lerp(ma, mb, t)


# ---------------------------------------------------------------------------
# Play
# ---------------------------------------------------------------------------

@dataclass(frozen=True)
class Frame:
    """What the cycle shows now, as the view reads it (immutable).

    *sky* is the panorama to draw, *next_sky* the one fading in over it
    (``""``: none) and *blend* how far (0..1). *preload* are panoramas the
    renderer should have ready for what comes after. *exposure_sky* is the
    panorama an HD frame's exposure is measured from: the first keyframe's,
    held for the whole cycle so that the evening is darker than the day
    instead of being exposed back up to it (the keyframes' ``hd_exposure``
    sets how much darker). *hd_sky* is the HD sky settings
    (:func:`engine.hd_graphics.sky_settings`) of this moment."""
    sky: str = ""
    next_sky: str = ""
    blend: float = 0.0
    preload: tuple = ()
    exposure_sky: str = ""
    hd_sky: Optional[dict] = None
    stage: float = 0.0
    clock: float = 0.0
    label: str = ""
    #: Classic's frame multiplier (r, g, b) now, or None: none.
    classic_tint: Optional[tuple] = None


def _base_light(props):
    colour = display_colour(props.get("colour")) or (255.0, 255.0, 255.0)
    intensity = _finite(props.get("intensity"), 1.0)
    return colour, max(0.0, intensity)


class SkyCycleRuntime:
    """The map's sky cycle in a Play session (the logic thread owns one).

    :meth:`start` reads the cycle from the primary PlayerStart and the
    lights it drives, :meth:`update` advances it by each unpaused tick's
    real time, :meth:`stop` puts the lights back as authored. The view
    reads :attr:`frame` (via the render state). ``speed`` and ``held`` are
    for previewing (the ``skycycle`` console command)."""

    def __init__(self, logic=None):
        self.logic = logic
        self.cycle = None
        self.clock = 0.0
        #: How many cycle seconds pass in a real second (preview only).
        self.speed = 1.0
        #: Frozen where it is (preview only; a paused game stops it anyway).
        self.held = False
        self.frame = None
        self._since = 0.0
        self._lights = []          # [(thing, name, base colour, base intensity)]
        self._matches = []
        self._written = {}         # id(thing) -> (colour, intensity) last written
        self._skies = []
        self._hd_base = {}
        self._sky_default = ""

    @property
    def active(self):
        return self.cycle is not None

    # -- lifecycle ----------------------------------------------------------

    def _starts(self):
        logic = self.logic
        things = getattr(getattr(logic, "editor_state", None), "things", None) or ()
        starts = [t for t in things
                  if (getattr(t, "properties", None) or {}).get("type") == "playerstart"]
        primary = None
        session = getattr(logic, "session_runtime", None)
        if session is not None and hasattr(session, "_primary_start"):
            try:
                primary = session._primary_start()
            except Exception:
                primary = None
        if primary is None and starts:
            primary = starts[0]
        return primary, [s for s in starts if s is not primary]

    def start(self, things=None, primary_properties=None, other_properties=()):
        """Play started: read the cycle and the lights it drives, and show
        its first moment. *things* and the start properties default to the
        logic's world and its primary PlayerStart."""
        self.stop()
        if primary_properties is None:
            primary, others = self._starts()
            primary_properties = primary.properties if primary is not None else {}
            other_properties = [s.properties for s in others]
        ordered = [primary_properties] + list(other_properties)
        cycle = None
        for props in ordered:
            cycle = parse(props.get(PROPERTY))
            if cycle is not None:
                break
        if cycle is None:
            return False
        self.cycle = cycle
        self.clock = 0.0
        self.speed = 1.0
        self.held = False
        self._sky_default = ""
        for props in ordered:
            sky = props.get("sky_image")
            if isinstance(sky, str) and sky.strip():
                self._sky_default = sky.strip()
                break
        self._skies = keyframe_skies(cycle, self._sky_default)
        self._hd_base = hd_graphics.resolve_properties(primary_properties,
                                                       list(other_properties))
        if things is None:
            things = getattr(getattr(self.logic, "editor_state", None), "things", None) or ()
        self._lights = []
        for thing in things:
            props = getattr(thing, "properties", None) or {}
            if props.get("type") not in LIGHT_TYPES:
                continue
            name = str(props.get("name") or "")
            colour, intensity = _base_light(props)
            self._lights.append((thing, name, colour, intensity))
        self._matches = matches(cycle, [name for _t, name, _c, _i in self._lights])
        # Only the lights some keyframe names are the cycle's to drive.
        keep = [i for i in range(len(self._lights))
                if any(row[i] is not None for row in self._matches)]
        self._lights = [self._lights[i] for i in keep]
        self._matches = [[row[i] for i in keep] for row in self._matches]
        self.refresh()
        return True

    def stop(self):
        """Play stopped: every light the cycle drove back as authored."""
        for thing, _name, colour, intensity in self._lights:
            thing.properties["colour"] = [round(c, 3) for c in colour]
            thing.properties["intensity"] = intensity
            touch(thing)
        self._lights = []
        self._matches = []
        self._written = {}
        self.cycle = None
        self.frame = None
        self._since = 0.0

    # -- time ---------------------------------------------------------------

    def update(self, delta):
        """One unpaused Play tick of *delta* real seconds."""
        if self.cycle is None:
            return
        if not self.held:
            self.clock += max(0.0, float(delta)) * self.speed
        self._since += max(0.0, float(delta))
        if self._since >= UPDATE_INTERVAL:
            self.refresh()

    def seek(self, clock):
        if self.cycle is None:
            return
        self.clock = max(0.0, float(clock))
        self.refresh()

    def seek_stage(self, stage):
        if self.cycle is None:
            return
        self.seek(clock_at_stage(self.cycle, stage))

    def refresh(self):
        """Work out the moment at :attr:`clock`: write the lights that
        changed and publish a new :attr:`frame`."""
        self._since = 0.0
        cycle = self.cycle
        if cycle is None:
            return
        a, b, t = position(cycle, self.clock)
        # A light that follows a picture's colour (engine.texture_light) is
        # tinted by the cycle's colour; the picture's frame decides its hue.
        textures = getattr(self.logic, "texture_light_runtime", None)
        for index, (thing, _name, colour, intensity) in enumerate(self._lights):
            value = light_at(colour, intensity, self._matches[a][index],
                             self._matches[b][index], t)
            value = (tuple(round(c, 2) for c in value[0]), round(value[1], 4))
            if self._written.get(id(thing)) == value:
                continue
            self._written[id(thing)] = value
            if textures is None or not textures.set_tint(thing, value[0]):
                thing.properties["colour"] = list(value[0])
            thing.properties["intensity"] = value[1]
            touch(thing)
        sky_a, sky_b = self._skies[a], self._skies[b]
        blend = round(t / BLEND_STEP) * BLEND_STEP
        if sky_a == sky_b or blend <= 0.0:
            next_sky, blend = ("", 0.0) if sky_a == sky_b else (sky_b, 0.0)
        else:
            next_sky = sky_b
        count = len(cycle.keyframes)
        after = (b + 1) % count if (cycle.loop or b + 1 < count) else b
        preload = tuple(p for p in dict.fromkeys((sky_b, self._skies[after]))
                        if p and p not in (sky_a,))
        hd = dict(self._hd_base)
        hd.update(blend_hd(cycle, a, b, round(t / BLEND_STEP) * BLEND_STEP, self._hd_base))
        settings = hd_graphics.sky_settings(hd, sky_a)
        names = [k.name or str(i + 1) for i, k in enumerate(cycle.keyframes)]
        label = (names[a] if a == b or t <= 0.0
                 else "%s -> %s %d%%" % (names[a], names[b], int(t * 100)))
        frame = Frame(sky=sky_a, next_sky=next_sky, blend=blend, preload=preload,
                      exposure_sky=self._skies[0], hd_sky=settings,
                      stage=stage_of(cycle, self.clock), clock=self.clock, label=label,
                      classic_tint=blend_classic(
                          cycle, a, b, round(t / BLEND_STEP) * BLEND_STEP))
        if frame != self.frame:
            self.frame = frame

    # -- saving -------------------------------------------------------------

    def snapshot(self):
        """The cycle's clock and the lights' authored values (engine.savegame)."""
        if self.cycle is None:
            return {}
        bases = {}
        for thing, _name, colour, intensity in self._lights:
            lid = str(thing.properties.get("id") or "")
            if lid:
                bases[lid] = {"colour": list(colour), "intensity": intensity}
        return {"clock": self.clock, "speed": self.speed, "held": self.held,
                "lights": bases}

    def restore(self, saved):
        """Carry on from where :meth:`snapshot` was taken. The lights' saved
        authored values replace the ones read at Play (a loaded level's
        lights hold the cycle's values of the moment it was saved)."""
        if self.cycle is None:
            return
        self._written = {}
        if not isinstance(saved, dict):
            self.refresh()          # an older save: the lights as of the clock now
            return
        bases = saved.get("lights")
        if isinstance(bases, dict):
            for index, (thing, name, colour, intensity) in enumerate(self._lights):
                entry = bases.get(str(thing.properties.get("id") or ""))
                if not isinstance(entry, dict):
                    continue
                saved_colour = display_colour(entry.get("colour")) or colour
                saved_intensity = _finite(entry.get("intensity"), intensity)
                self._lights[index] = (thing, name, saved_colour, max(0.0, saved_intensity))
        self.speed = max(0.0, _finite(saved.get("speed"), 1.0))
        self.held = bool(saved.get("held", False))
        self._written = {}
        self.seek(max(0.0, _finite(saved.get("clock"), 0.0)))

    # -- the console --------------------------------------------------------

    def status(self):
        """One line on where the cycle is."""
        if self.cycle is None:
            return "This map has no sky cycle."
        cycle = self.cycle
        names = ", ".join(k.name or str(i + 1) for i, k in enumerate(cycle.keyframes))
        frame = self.frame
        return ("Sky cycle: %s | clock %.1f s of %.1f s (stage %.2f), speed x%g%s%s | "
                "keyframes: %s" % (frame.label if frame else "", self.clock, duration(cycle),
                                   stage_of(cycle, self.clock), self.speed,
                                   ", held" if self.held else "",
                                   ", loops" if cycle.loop else "", names))
