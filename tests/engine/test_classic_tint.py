"""Classic's sky-cycle grade (engine.sky_cycle ``classic``, engine.classic_tint_gl)."""

import pytest

from engine import sky_cycle


def _cycle(*classics):
    return sky_cycle.parse({"stage_seconds": 10, "ease": "linear", "keyframes": [
        dict({"name": str(i)}, **({} if c is None else {"classic": c}))
        for i, c in enumerate(classics)]})


def test_a_tint_is_a_multiplier_part_of_the_way_to_its_colour():
    cycle = _cycle({"tint": [255, 127.5, 0], "strength": 0.5})
    assert cycle.keyframes[0].classic == pytest.approx((1.0, 0.75, 0.5))
    full = _cycle({"tint": [255, 0, 0]})
    assert full.keyframes[0].classic == pytest.approx((1.0, 0.0, 0.0))


def test_tints_blend_between_keyframes_and_from_none():
    cycle = _cycle({"tint": [255, 0, 0], "strength": 1.0}, None)
    assert sky_cycle.blend_classic(cycle, 0, 1, 0.5) == pytest.approx((1.0, 0.5, 0.5))
    assert sky_cycle.blend_classic(cycle, 0, 1, 0.0) == pytest.approx((1.0, 0.0, 0.0))
    # Untinted at the untinted keyframe: nothing to draw.
    assert sky_cycle.blend_classic(cycle, 0, 1, 1.0) is None


def test_no_tint_means_nothing_drawn():
    cycle = _cycle(None, None)
    assert all(k.classic is None for k in cycle.keyframes)
    assert sky_cycle.blend_classic(cycle, 0, 1, 0.3) is None
    white = _cycle({"tint": [255, 255, 255]})
    assert sky_cycle.blend_classic(white, 0, 0, 0.0) is None


def test_the_runtime_publishes_the_tint():
    runtime = sky_cycle.SkyCycleRuntime()
    runtime.start(things=[], primary_properties={"sky_cycle": {
        "stage_seconds": 10, "ease": "linear", "keyframes": [
            {"name": "a"}, {"name": "b", "classic": {"tint": [0, 0, 255], "strength": 1}}]}})
    runtime.seek(5.0)
    assert runtime.frame.classic_tint == pytest.approx((0.5, 0.5, 1.0))
    runtime.seek(0.0)
    assert runtime.frame.classic_tint is None


def test_a_bad_tint_is_a_problem():
    problems = sky_cycle.problems({"keyframes": [{"classic": {"tint": "warm"}}]})
    assert any("classic" in p for p in problems)
