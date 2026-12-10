"""A sky never snaps (engine.sky_fade): it fades in from nothing, out to
nothing, and blends into another over FADE_SECONDS."""

from engine.sky_fade import FADE_SECONDS, MAX_STEP, SkyFade


class _Clock:
    def __init__(self):
        self.now = 0.0

    def __call__(self):
        return self.now


def _fade():
    clock = _Clock()
    return SkyFade(clock=clock), clock


def _run(fade, clock, target, seconds, **ready):
    out = fade.update(target, **ready)
    for _ in range(int(round(seconds / MAX_STEP))):
        clock.now += MAX_STEP
        out = fade.update(target, **ready)
    return out


def test_a_chosen_sky_fades_in_from_nothing():
    fade, clock = _fade()
    assert fade.update("a.png") == ("a.png", 0.0, "", 0.0), "not on at once"
    clock.now += MAX_STEP
    base, opacity, _next, _blend = fade.update("a.png")
    assert base == "a.png" and 0.0 < opacity < 0.1
    assert _run(fade, clock, "a.png", FADE_SECONDS) == ("a.png", 1.0, "", 0.0)
    assert fade.steady


def test_a_cleared_sky_fades_out_then_goes():
    fade, clock = _fade()
    fade.snap("a.png")
    clock.now += MAX_STEP
    fade.update("")
    clock.now += MAX_STEP
    base, opacity, _n, _b = fade.update("")
    assert base == "a.png" and 0.9 < opacity < 1.0
    assert _run(fade, clock, "", FADE_SECONDS) == ("", 0.0, "", 0.0)


def test_a_changed_sky_blends_from_the_old_to_the_new():
    fade, clock = _fade()
    fade.snap("a.png")
    fade.update("b.png")
    clock.now += FADE_SECONDS / 2
    base, opacity, nxt, blend = _run(fade, clock, "b.png", FADE_SECONDS / 2)
    assert (base, opacity, nxt) == ("a.png", 1.0, "b.png") and 0.4 < blend < 0.6
    assert _run(fade, clock, "b.png", FADE_SECONDS) == ("b.png", 1.0, "", 0.0)


def test_a_blend_waits_for_its_panorama_to_be_ready():
    fade, clock = _fade()
    fade.snap("a.png")
    _run(fade, clock, "b.png", FADE_SECONDS, next_ready=False)
    assert fade.next == "b.png" and fade.blend == 0.0
    _run(fade, clock, "b.png", FADE_SECONDS / 2)
    assert 0.4 < fade.blend < 0.6


def test_a_fade_in_waits_for_its_panorama_to_load():
    fade, clock = _fade()
    _run(fade, clock, "a.png", FADE_SECONDS, base_ready=False)
    assert (fade.base, fade.opacity) == ("a.png", 0.0)


def test_a_long_frame_moves_a_fade_on_by_at_most_one_step():
    fade, clock = _fade()
    fade.update("a.png")
    clock.now += 10.0                    # a load stalled the frame
    assert fade.update("a.png")[1] <= MAX_STEP / FADE_SECONDS + 1e-9


def test_a_change_of_mind_backs_out_of_the_blend_first():
    fade, clock = _fade()
    fade.snap("a.png")
    _run(fade, clock, "b.png", FADE_SECONDS / 2)
    half = fade.blend
    clock.now += MAX_STEP
    fade.update("c.png")
    assert fade.next == "b.png" and fade.blend < half, "b fades back out"
    _run(fade, clock, "c.png", FADE_SECONDS)
    assert fade.next == "c.png", "then c fades in over a"
    assert _run(fade, clock, "c.png", FADE_SECONDS) == ("c.png", 1.0, "", 0.0)


def test_clearing_part_way_through_a_blend_backs_out_then_fades_out():
    fade, clock = _fade()
    fade.snap("a.png")
    _run(fade, clock, "b.png", FADE_SECONDS / 2)
    clock.now += MAX_STEP
    fade.update("")
    assert fade.opacity == 1.0, "the blend backs out before the sky fades"
    assert _run(fade, clock, "", 2 * FADE_SECONDS) == ("", 0.0, "", 0.0)


def test_a_sky_chosen_while_one_fades_out_blends_in_from_where_it_is():
    fade, clock = _fade()
    fade.snap("a.png")
    _run(fade, clock, "", FADE_SECONDS / 2)
    seen = fade.opacity
    clock.now += MAX_STEP
    base, opacity, nxt, _blend = fade.update("b.png")
    assert base == "a.png" and nxt == "b.png" and opacity >= seen


def test_adopt_takes_a_sky_the_cycle_already_blended_in():
    fade, _clock = _fade()
    fade.snap("a.png")
    fade.adopt("b.png")
    assert fade.update("b.png") == ("b.png", 1.0, "", 0.0)
