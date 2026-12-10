"""Lights that follow a texture's colour (engine.texture_light): the colours
measured once per frame, the frame chosen as the renderer chooses it, the
tint, the sky cycle on top, and saving."""

import json

import numpy as np
import pytest
from PIL import Image

from engine import animated_texture
from engine import sky_cycle as sc
from engine import texture_light as tl

LED = "led_smoke.gif"


@pytest.fixture(autouse=True)
def fresh_cache():
    tl.clear_cache()
    yield
    tl.clear_cache()


@pytest.fixture
def gif(tmp_path, monkeypatch):
    """A three-frame GIF: red (0.1 s), green (0.2 s), blue on its left half
    and black on its right (0.3 s); texture_path finds it by its name."""
    frames = [Image.new("RGB", (8, 4), (255, 0, 0)), Image.new("RGB", (8, 4), (0, 255, 0))]
    third = Image.new("RGB", (8, 4), (0, 0, 0))
    third.paste((0, 0, 255), (0, 0, 4, 4))
    frames.append(third)
    path = tmp_path / "test.gif"
    frames[0].save(path, save_all=True, append_images=frames[1:], duration=[100, 200, 300],
                   loop=0)
    monkeypatch.setattr(tl, "texture_path",
                        lambda name: str(path) if name == "test.gif" else None)
    return str(path)


# -- measuring ----------------------------------------------------------------

def test_each_frames_mean_colour_is_measured_with_the_renderers_frame_times(gif):
    colours = tl.frame_colours("test.gif")
    images, seconds = animated_texture.decode_gif_frames(gif)
    assert colours.ends == animated_texture.cumulative(seconds)
    assert colours.colours[0] == pytest.approx((255, 0, 0), abs=1)
    assert colours.colours[1] == pytest.approx((0, 255, 0), abs=1)
    # Half blue, half black, averaged as light: not half the display value.
    half = 255 * 0.5 ** (1 / 2.2)
    assert colours.colours[2] == pytest.approx((0, 0, half), abs=1)


def test_a_region_measures_only_its_part_of_the_picture(gif):
    left = tl.frame_colours("test.gif", tl.region_of([0.0, 0.0, 0.5, 1.0]))
    right = tl.frame_colours("test.gif", tl.region_of([0.5, 0.0, 1.0, 1.0]))
    assert left.colours[2] == pytest.approx((0, 0, 255), abs=1)
    assert right.colours[2] == pytest.approx((0, 0, 0), abs=1)


def test_a_picture_is_measured_once(gif, monkeypatch):
    calls = []
    real = animated_texture.decode_gif_frames
    monkeypatch.setattr(animated_texture, "decode_gif_frames",
                        lambda path: calls.append(path) or real(path))
    first = tl.frame_colours("test.gif")
    assert tl.frame_colours("test.gif") is first
    assert len(calls) == 1


def test_an_unreadable_texture_gives_none():
    assert tl.frame_colours("no_such_texture.gif") is None


@pytest.mark.parametrize("clock", [0.0, 0.05, 0.1, 0.25, 0.31, 0.59, 0.6, 0.61, 1.0, 7.33])
def test_the_frame_is_the_one_the_renderer_shows(gif, clock):
    colours = tl.frame_colours("test.gif")
    _images, seconds = animated_texture.decode_gif_frames(gif)
    # ResourcesMixin.animate_textures: frame_at(cumulative(seconds), clock).
    assert colours.index_at(clock) == animated_texture.frame_at(
        animated_texture.cumulative(seconds), clock)


def test_the_shipped_led_wall_is_measured():
    colours = tl.frame_colours(LED)
    _images, seconds = animated_texture.decode_gif_frames(tl.texture_path(LED))
    assert len(colours.colours) == len(seconds) > 1
    assert colours.ends == animated_texture.cumulative(seconds)
    assert np.ptp(colours.colours.sum(axis=1)) > 30         # it changes


# -- the colour written ---------------------------------------------------------

def test_tint_and_gain():
    assert tl.tinted((100, 50, 20), (255, 255, 255), 1.0) == [100, 50, 20]
    assert tl.tinted((100, 50, 20), (255, 127.5, 255), 2.0) == [200, 50, 40]
    # Past full: scaled down as a whole, the hue kept.
    assert tl.tinted((100, 50, 20), (255, 255, 255), 5.1) == [255, 127.5, 51]


def test_region_and_gain_are_read_safely():
    assert tl.region_of(None) is None and tl.region_of([0, 0, 1, 1]) is None
    assert tl.region_of([0.5, 1.0, 0.25, 0.0]) == (0.25, 0.0, 0.5, 1.0)
    assert tl.region_of(["a", 0, 1, 1]) is None
    assert tl.gain_of("x") == 1.0 and tl.gain_of(1e9) == tl.MAX_GAIN and tl.gain_of(-1) == 0


# -- the runtime ------------------------------------------------------------------

class _Thing:
    def __init__(self, kind, name, colour=(255, 255, 255), intensity=1.0, **props):
        self.properties = {"type": kind, "name": name, "id": name.lower(),
                           "colour": list(colour), "intensity": intensity, **props}


def _screen_light(**props):
    props.setdefault("colour_from_texture", "test.gif")
    return _Thing("light", "Screen", **props)


def test_play_follows_the_picture_frame_by_frame(gif):
    light = _screen_light(colour_gain=0.5)
    runtime = tl.TextureLights()
    assert runtime.start(things=[light, _Thing("light", "Other")])
    assert light.properties["colour"] == [255, 255, 255]          # nothing until a tick
    seen = []
    for _ in range(40):                                            # 0.66 s at 60 Hz
        runtime.update(1.0 / 60.0)
        seen.append(tuple(light.properties["colour"]))
    assert seen[0] == (127.5, 0.0, 0.0)
    assert (0.0, 127.5, 0.0) in seen
    assert seen[-1] == (127.5, 0.0, 0.0)                           # round again
    assert light.properties["intensity"] == 1.0


def test_the_lights_own_colour_tints_it_and_stop_puts_it_back(gif):
    light = _screen_light(colour=[255, 0, 255])
    volume = _Thing("light_volume", "Wash", colour=[10, 20, 30], colour_from_texture="test.gif")
    runtime = tl.TextureLights()
    runtime.start(things=[light, volume])
    runtime.update(0.0)
    assert light.properties["colour"] == [255, 0, 0]
    assert volume.properties["colour"] == [10, 0, 0]
    runtime.stop()
    assert light.properties["colour"] == [255, 0, 255]
    assert volume.properties["colour"] == [10, 20, 30]
    assert not runtime.active and runtime.clock == 0.0


def test_stop_puts_back_the_colour_value_exactly_as_authored(gif):
    light = _screen_light(colour=[255, 128, 0])
    bare = _Thing("light", "Bare", colour_from_texture="test.gif")
    del bare.properties["colour"]
    runtime = tl.TextureLights()
    runtime.start(things=[light, bare])
    runtime.update(0.0)
    assert "colour" in bare.properties
    runtime.stop()
    assert light.properties["colour"] == [255, 128, 0]
    assert all(type(c) is int for c in light.properties["colour"])
    assert "colour" not in bare.properties


def test_the_clock_runs_without_any_following_light():
    runtime = tl.TextureLights()
    assert not runtime.start(things=[_Thing("light", "Lamp")])
    runtime.update(0.5)
    assert runtime.clock == 0.5


def test_a_snapshot_brings_back_the_clock_and_the_lights_own_colours(gif):
    light = _screen_light(colour=[200, 200, 255])
    runtime = tl.TextureLights()
    runtime.start(things=[light])
    runtime.set_tint(light, (255, 255, 255))
    runtime.update(0.15)
    saved = json.loads(json.dumps(runtime.snapshot()))
    written = list(light.properties["colour"])
    runtime.stop()

    # The loaded level's light holds the frame's colour, not its own.
    light.properties["colour"] = written
    again = tl.TextureLights()
    again.start(things=[light])
    again.restore(saved)
    assert again.clock == pytest.approx(0.15)
    assert light.properties["colour"] == written
    again.stop()
    assert light.properties["colour"] == [200, 200, 255]


# -- with a sky cycle ------------------------------------------------------------

def test_the_sky_cycle_scales_the_intensity_and_tints_the_picture(gif):
    light = _screen_light(intensity=2.0)
    lamp = _Thing("light", "Lamp", colour=(255, 255, 255), intensity=1.0)
    logic = type("Logic", (), {})()
    logic.texture_light_runtime = tl.TextureLights(logic)
    logic.texture_light_runtime.start(things=[light, lamp])
    cycle = {"stage_seconds": 10, "ease": "linear", "keyframes": [
        {"name": "Day", "lights": [{"match": "Screen", "intensity": 0.5},
                                   {"match": "Lamp", "colour": [0, 0, 255]}]},
        {"name": "Night", "lights": [{"match": "Screen", "colour": [255, 0, 0],
                                      "intensity": 2.0}]}]}
    runtime = sc.SkyCycleRuntime(logic)
    assert runtime.start(things=[light, lamp], primary_properties={"sky_cycle": cycle})
    logic.texture_light_runtime.update(0.0)
    # Day: half the intensity, the picture's own red at full.
    assert light.properties["intensity"] == pytest.approx(1.0)
    assert light.properties["colour"] == [255, 0, 0]
    assert lamp.properties["colour"] == [0, 0, 255]                 # an ordinary light
    # Night: the cycle's red tint over the picture's green frame.
    runtime.seek(10.0)
    logic.texture_light_runtime.update(0.15)
    assert light.properties["intensity"] == pytest.approx(4.0)
    assert light.properties["colour"] == [0, 0, 0]                   # red x green
    runtime.seek(5.0)
    logic.texture_light_runtime.update(0.0)
    assert light.properties["colour"] == [0, 127.5, 0]               # tint (255, 127.5, 127.5)
    assert light.properties["intensity"] == pytest.approx(2.5)
    # Leaving Play: both put the light back as authored.
    runtime.stop()
    logic.texture_light_runtime.stop()
    assert light.properties["colour"] == [255, 255, 255]
    assert light.properties["intensity"] == 2.0
