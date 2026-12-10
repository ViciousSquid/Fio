"""A map's sky cycle (engine.sky_cycle): the data, the time, the blend and
the Play runtime against stand-in lights."""

import json

import pytest

from engine import hd_graphics
from engine import sky_cycle as sc

DAY = "assets/backgrounds/city_day_panorama.webp"
DUSK = "assets/backgrounds/city_dusk_panorama.webp"
NIGHT = "assets/backgrounds/city_evening_panorama.webp"


def _value(**extra):
    value = {
        "stage_seconds": 100,
        "keyframes": [
            {"name": "Day", "sky_image": DAY,
             "hd": {"hd_exposure": 0.0, "hd_tint": [255, 255, 255], "hd_sky": "panorama"},
             "lights": [{"match": "Sun_*", "colour": [200, 220, 255], "intensity": 1.0},
                        {"match": "Lamp", "intensity": 0.5}]},
            {"name": "Dusk", "sky_image": DUSK,
             "hd": {"hd_exposure": -1.0, "hd_tint": [255, 155, 55]},
             "lights": [{"match": "Sun_*", "colour": [255, 120, 80], "intensity": 0.5}]},
            {"name": "Night",
             "hd": {"hd_exposure": -2.0, "hd_sky": "none"},
             "lights": [{"match": "Sun_*", "intensity": 0.0},
                        {"match": "Lamp", "colour": [255, 200, 150], "intensity": 2.0}]},
        ],
    }
    value.update(extra)
    return value


# -- the data ---------------------------------------------------------------

def test_parse_reads_a_dict_or_its_json_text():
    for value in (_value(), json.dumps(_value())):
        cycle = sc.parse(value)
        assert [k.name for k in cycle.keyframes] == ["Day", "Dusk", "Night"]
        assert cycle.stage_seconds == 100 and cycle.loop is False and cycle.ease == "smooth"
    assert cycle.keyframes[0].lights[0] == sc.LightOverride("Sun_*", (200.0, 220.0, 255.0), 1.0)


@pytest.mark.parametrize("value", [None, "", "{not json", {"keyframes": []}, [],
                                   _value(enabled=False)])
def test_parse_gives_none_for_nothing_to_run(value):
    assert sc.parse(value) is None


def test_parse_defaults_the_stage_time_and_keeps_only_hd_keys():
    value = _value()
    del value["stage_seconds"]
    value["keyframes"][0]["hd"]["not_hd"] = 3
    cycle = sc.parse(value)
    assert cycle.stage_seconds == sc.DEFAULT_STAGE_SECONDS
    assert "not_hd" not in cycle.keyframes[0].hd


def test_problems_names_what_is_wrong_and_nothing_for_a_good_cycle():
    assert sc.problems(_value()) == []
    assert sc.problems("{") and "JSON" in sc.problems("{")[0]
    bad = _value(ease="bouncy")
    bad["keyframes"][1]["hd"]["exposure"] = 1
    bad["keyframes"][1]["lights"].append({"match": "X"})
    found = " ".join(sc.problems(bad))
    assert "exposure" in found and "light entry" in found and "ease" in found


# -- time -------------------------------------------------------------------

def test_the_clock_runs_from_keyframe_to_keyframe_then_holds():
    cycle = sc.parse(_value())
    assert sc.duration(cycle) == 200
    assert sc.position(cycle, 0) == (0, 1, 0.0)
    a, b, t = sc.position(cycle, 50)
    assert (a, b) == (0, 1) and t == pytest.approx(0.5)
    a, b, t = sc.position(cycle, 150)
    assert (a, b) == (1, 2) and t == pytest.approx(0.5)
    assert sc.position(cycle, 10_000) == (2, 2, 0.0)


def test_smooth_eases_in_and_out_and_linear_does_not():
    smooth = sc.parse(_value())
    linear = sc.parse(_value(ease="linear"))
    assert sc.position(smooth, 10)[2] < 0.1 < sc.position(linear, 10)[2] + 1e-9
    assert sc.position(linear, 10)[2] == pytest.approx(0.1)
    assert sc.ease(0.25) + sc.ease(0.75) == pytest.approx(1.0)


def test_a_looping_cycle_goes_back_round_to_the_first():
    cycle = sc.parse(_value(loop=True))
    assert sc.duration(cycle) == 300
    a, b, _t = sc.position(cycle, 250)
    assert (a, b) == (2, 0)
    assert sc.position(cycle, 300 + 50)[:2] == (0, 1)


def test_a_keyframes_own_seconds_set_its_transition():
    value = _value()
    value["keyframes"][0]["seconds"] = 20
    cycle = sc.parse(value)
    assert sc.duration(cycle) == 120
    assert sc.position(cycle, 20)[:2] == (1, 2)


def test_stage_and_clock_are_inverse():
    cycle = sc.parse(_value())
    for stage in (0.0, 0.25, 1.0, 1.5, 2.0):
        assert sc.stage_of(cycle, sc.clock_at_stage(cycle, stage)) == pytest.approx(stage)


# -- the blend ----------------------------------------------------------------

def test_keyframe_skies_inherit_the_one_before_and_the_maps():
    cycle = sc.parse(_value())
    assert sc.keyframe_skies(cycle) == [DAY, DUSK, DUSK]
    value = _value()
    del value["keyframes"][0]["sky_image"]
    assert sc.keyframe_skies(sc.parse(value), "map.webp")[0] == "map.webp"


def test_hd_numbers_and_colours_blend_and_choices_switch_half_way():
    cycle = sc.parse(_value())
    half = sc.blend_hd(cycle, 0, 1, 0.5)
    assert half["hd_exposure"] == pytest.approx(-0.5)
    assert half["hd_tint"] == pytest.approx([255, 205, 155])
    assert sc.blend_hd(cycle, 0, 2, 0.4)["hd_sky"] == hd_graphics.SKY_PANORAMA
    assert sc.blend_hd(cycle, 0, 2, 0.6)["hd_sky"] == hd_graphics.SKY_NONE


def test_a_key_one_keyframe_leaves_out_blends_with_the_maps_own_value():
    cycle = sc.parse(_value())
    out = sc.blend_hd(cycle, 1, 2, 0.5, base={"hd_tint": [255, 255, 255]})
    assert out["hd_tint"] == pytest.approx([255, 205, 155])


def test_lights_match_by_pattern_first_entry_wins_and_unmatched_are_authored():
    cycle = sc.parse(_value())
    rows = sc.matches(cycle, ["Sun_1", "Lamp", "Other"])
    assert rows[0][0].pattern == "Sun_*" and rows[0][1].pattern == "Lamp" and rows[0][2] is None
    assert rows[1][1] is None
    colour, intensity = sc.light_at((255, 255, 255), 2.0, rows[0][0], rows[1][0], 0.5)
    assert colour == pytest.approx((227.5, 170.0, 167.5))
    assert intensity == pytest.approx(1.5)
    colour, intensity = sc.light_at((10, 20, 30), 2.0, rows[1][1], rows[2][1], 0.5)
    assert colour == pytest.approx((132.5, 110.0, 90.0)) and intensity == pytest.approx(3.0)


# -- the runtime --------------------------------------------------------------

class _Thing:
    def __init__(self, kind, name, colour=(255, 255, 255), intensity=1.0, **props):
        self.properties = {"type": kind, "name": name, "id": name.lower(),
                           "colour": list(colour), "intensity": intensity, **props}


def _runtime(value=None, sky=DAY):
    sun = _Thing("light_volume", "Sun_1", (236, 243, 255), 1.0)
    lamp = _Thing("light", "Lamp", (255, 236, 214), 0.4)
    other = _Thing("light", "Other", (1, 2, 3), 0.7)
    start = {"type": "playerstart", "sky_image": sky,
             "sky_cycle": value if value is not None else _value()}
    runtime = sc.SkyCycleRuntime()
    assert runtime.start(things=[sun, lamp, other], primary_properties=start)
    return runtime, sun, lamp, other


def test_play_starts_at_the_first_keyframe():
    runtime, sun, lamp, other = _runtime()
    assert sun.properties["colour"] == [200, 220, 255]
    assert lamp.properties["intensity"] == pytest.approx(0.2)
    assert other.properties["colour"] == [1, 2, 3]
    frame = runtime.frame
    assert frame.sky == DAY and frame.blend == 0.0
    assert DUSK in frame.preload and frame.exposure_sky == DAY
    assert frame.hd_sky["sky"] == "panorama"


def test_the_cycle_moves_with_real_time_and_crossfades_the_sky():
    runtime, sun, _lamp, _other = _runtime()
    for _ in range(60 * 50):
        runtime.update(1.0 / 60.0)
    frame = runtime.frame
    assert runtime.clock == pytest.approx(50.0)
    assert frame.sky == DAY and frame.next_sky == DUSK
    assert frame.blend == pytest.approx(0.5, abs=0.01)
    assert sun.properties["intensity"] == pytest.approx(0.75, abs=0.01)
    assert frame.hd_sky["exposure"] == pytest.approx(-0.5, abs=0.01)


def test_updates_are_written_a_few_times_a_second_not_every_tick():
    runtime, sun, _lamp, _other = _runtime()
    runtime.update(sc.UPDATE_INTERVAL / 4)
    assert sun.properties["colour"] == [200, 220, 255] and runtime.clock > 0
    runtime.update(sc.UPDATE_INTERVAL)
    assert runtime.frame.clock == pytest.approx(runtime.clock)


def test_held_and_speed_are_for_previewing():
    runtime, *_ = _runtime()
    runtime.speed = 50.0
    runtime.update(1.0)
    assert runtime.clock == pytest.approx(50.0)
    runtime.held = True
    runtime.update(1.0)
    assert runtime.clock == pytest.approx(50.0)


def test_seek_stage_shows_that_keyframe():
    runtime, sun, lamp, _other = _runtime()
    runtime.seek_stage(2)
    assert runtime.frame.sky == DUSK and runtime.frame.next_sky == ""
    assert sun.properties["intensity"] == 0.0
    assert lamp.properties["colour"] == [255, 200, 150]
    assert lamp.properties["intensity"] == pytest.approx(0.8)


def test_stop_puts_every_light_back_as_authored():
    runtime, sun, lamp, other = _runtime()
    runtime.seek_stage(1.5)
    runtime.stop()
    assert sun.properties["colour"] == [236, 243, 255] and sun.properties["intensity"] == 1.0
    assert lamp.properties["colour"] == [255, 236, 214] and lamp.properties["intensity"] == 0.4
    assert other.properties["colour"] == [1, 2, 3]
    assert runtime.frame is None and not runtime.active


def test_a_map_without_a_cycle_does_nothing():
    runtime = sc.SkyCycleRuntime()
    lamp = _Thing("light", "Lamp")
    assert not runtime.start(things=[lamp], primary_properties={"sky_image": DAY})
    runtime.update(10.0)
    assert runtime.frame is None and lamp.properties["intensity"] == 1.0


def test_a_snapshot_restores_the_clock_and_the_authored_lights():
    runtime, sun, lamp, _other = _runtime()
    runtime.seek(130.0)
    runtime.speed = 4.0
    saved = json.loads(json.dumps(runtime.snapshot()))
    expected = (list(sun.properties["colour"]), lamp.properties["intensity"])
    runtime.stop()

    # A loaded level's lights hold the values of the moment it was saved:
    # the cycle starts from those and is told the authored ones by the save.
    again = sc.SkyCycleRuntime()
    assert again.start(things=[sun, lamp], primary_properties={
        "sky_image": DAY, "sky_cycle": _value()})
    again.restore(saved)
    assert again.clock == pytest.approx(130.0) and again.speed == 4.0
    assert (sun.properties["colour"], lamp.properties["intensity"]) == \
        (expected[0], pytest.approx(expected[1]))
    again.stop()
    assert sun.properties["colour"] == [236, 243, 255] and lamp.properties["intensity"] == 0.4


def test_an_older_save_without_the_cycle_restarts_it_where_it_is():
    runtime, *_ = _runtime()
    runtime.seek(40.0)
    runtime.restore(None)
    assert runtime.clock == pytest.approx(40.0) and runtime.frame is not None


def test_the_status_line_names_the_moment():
    runtime, *_ = _runtime()
    runtime.seek(50.0)
    line = runtime.status()
    assert "Day -> Dusk" in line and "50.0 s of 200.0 s" in line
    assert sc.SkyCycleRuntime().status() == "This map has no sky cycle."
