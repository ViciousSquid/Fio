"""The conference room's day-to-evening cycle and the city panoramas it
moves through (tools/make_conference_room_map.py,
tools/make_city_evening_panoramas.py)."""

import json
import os
import sys

import pytest
from PIL import Image

from engine import sky_cycle

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
TOOLS = os.path.join(ROOT, "tools")
MAP = os.path.join(ROOT, "maps", "conference_room.json")
STAGES = ("late_afternoon", "golden_hour", "dusk", "evening")


def _tool(name):
    if TOOLS not in sys.path:
        sys.path.insert(0, TOOLS)
    return __import__(name)


def _start():
    with open(MAP) as handle:
        data = json.load(handle)
    return data, next(t for t in data["things"] if t["type"] == "playerstart")


def test_the_shipped_map_carries_the_tools_cycle():
    _data, start = _start()
    assert start["properties"]["sky_cycle"] == _tool("make_conference_room_map").SKY_CYCLE


def test_the_cycle_goes_from_day_to_evening_a_step_every_few_minutes():
    _data, start = _start()
    value = start["properties"]["sky_cycle"]
    assert sky_cycle.problems(value) == []
    cycle = sky_cycle.parse(value)
    names = [k.name for k in cycle.keyframes]
    assert names == ["Day", "Late afternoon", "Golden hour", "Dusk", "Evening"]
    assert 180 <= cycle.stage_seconds <= 240 and not cycle.loop
    skies = sky_cycle.keyframe_skies(cycle, start["properties"]["sky_image"])
    assert skies[0] == start["properties"]["sky_image"]
    assert skies[1:] == ["assets/backgrounds/city_%s_panorama.webp" % s for s in STAGES]
    for sky in skies:
        assert os.path.isfile(os.path.join(ROOT, sky)), sky


def test_every_keyframe_light_entry_names_lights_of_the_room():
    data, start = _start()
    cycle = sky_cycle.parse(start["properties"]["sky_cycle"])
    names = [t["properties"].get("name", "") for t in data["things"]
             if t["type"] in sky_cycle.LIGHT_TYPES]
    for keyframe in cycle.keyframes:
        for override in keyframe.lights:
            assert any(sky_cycle.matches(sky_cycle.Cycle(
                keyframes=(sky_cycle.Keyframe(lights=(override,)),)), [n])[0][0]
                for n in names), override.pattern


def test_the_evening_is_lit_by_the_room_not_the_daylight():
    _data, start = _start()
    cycle = sky_cycle.parse(start["properties"]["sky_cycle"])
    first, last = cycle.keyframes[0], cycle.keyframes[-1]

    def level(keyframe, pattern):
        return next(o.intensity for o in keyframe.lights if o.pattern == pattern)

    assert level(last, "Rooms/Conf_Daylight_*") < 0.1 * level(first, "Rooms/Conf_Daylight_*")
    assert level(last, "Rooms/Conf_Fill_*") > level(first, "Rooms/Conf_Fill_*")
    assert level(last, "Rooms/LED_Spill_*") > level(first, "Rooms/LED_Spill_*")
    assert last.hd["hd_exposure"] < first.hd["hd_exposure"]


@pytest.mark.parametrize("stage", STAGES)
def test_each_panorama_is_a_webp_the_size_of_the_day_one(stage):
    day = Image.open(os.path.join(ROOT, "assets", "backgrounds", "city_day_panorama.webp"))
    path = _tool("make_city_evening_panoramas").output_path(stage)
    image = Image.open(path)
    assert image.format == "WEBP" and image.size == day.size
    assert os.path.getsize(path) < 2 * os.path.getsize(day.filename)


def test_the_panoramas_darken_through_the_day():
    tool = _tool("make_city_evening_panoramas")
    means = []
    for stage in STAGES:
        image = Image.open(tool.output_path(stage)).convert("L").resize((128, 64))
        means.append(sum(image.getdata()) / (128 * 64))
    assert means == sorted(means, reverse=True)
