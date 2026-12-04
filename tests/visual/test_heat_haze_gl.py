"""Visual tier: heat haze over a fire, in Classic and in HD_High.

A FIRE Effect bends what is seen through the hot air over it (``heat_haze``,
on unless turned off; engine/renderer/core/heat_haze.py). Drawn on a real GL
context, in both renderers:

* with the bend at nothing, the haze draws the frame it copied back over
  itself: the picture is the one drawn with the haze off. (HD_High once
  turned its floating-point frame into a lighter, tinted disc here: the copy
  was read as display colour and converted to scene light a second time.)
* with the bend, the picture moves above the flame and nowhere below it.

Both compare frames pixel for pixel, so everything else in them is held
still: the clock (the flame's GIF frame, the ripples and the particles all
run on time since ``_CLOCK_ORIGIN``, the real clock at import, so a constant
clock alone still drew a different moment on every run), the flame's
animation phase (random per Effect), and in HD_High its FXAA. FXAA decides
per pixel whether an edge is blurred; the bent flame tip changes the bloom
around it a little, and that tipped a flame edge pixel well below the haze
over the threshold now and then (one CI run in about twenty).
"""

import configparser
import time

import glm
import numpy as np
import pytest

from tests.helpers import gl as glh

pytestmark = [pytest.mark.gl]

SIZE = (200, 150)
FIRE_AT = (0.0, 90.0, 200.0)


def _config():
    config = configparser.ConfigParser()
    config.add_section("Renderer")
    config.set("Renderer", "lowpower_mode", "False")
    return config


def _scene(haze):
    from editor.things import Effect
    from tests.helpers.worlds import make_thing
    brushes, things = glh.lit_cube_scene(shadows=False)
    fire = make_thing(Effect, "fire", FIRE_AT, effect_type="FIRE", width=80.0,
                      height=110.0, heat_haze=haze, light_enabled=False)
    # The same GIF frame on every run (an Effect starts at a random one).
    fire._effect_animation_phase = 0.0
    return brushes, things + [fire]


def _draw(renderer_name, monkeypatch):
    """The scene with the haze off, on, and on with no bend: one renderer,
    one entity table and the clock held still, so only the haze changes."""
    from engine import shaders
    from engine.entity_table import _CLOCK_ORIGIN
    # The same moment on every run: the render clock counts from the origin.
    monkeypatch.setattr(time, "perf_counter", lambda: _CLOCK_ORIGIN + 1000.0)
    glh.reset_texture_cache()
    brushes, things = _scene(True)
    with glh.GLTestContext(*SIZE) as context:
        renderer = glh.make_renderer(_config(), name=renderer_name)
        if hasattr(renderer, "hd_preset"):
            # HD_High's look less its FXAA (see the module docstring).
            renderer.hd_preset = dict(renderer.hd_preset, fxaa=False)
        try:
            assert "heat_haze" in renderer.shaders
            projection, view, eye = glh.camera_matrices(aspect=SIZE[0] / SIZE[1])
            config = glh.render_config(all_brushes=brushes, all_things=things, play_mode=True)
            table = config["entity_table"]
            assert table.effect_haze[table.effect_slots].all()

            def frame():
                for _ in range(2):
                    context.bind()
                    with glh.no_gl_errors("frame"):
                        renderer.render_scene(projection, view, eye, None, config,
                                              brush_slots=config["all_brush_slots"])
                return context.read_pixels().astype(int)

            table.effect_haze[:] = False
            off = frame()
            table.effect_haze[table.effect_slots] = True
            on = frame()
            source = shaders.DEFAULT_SHADERS["heat_haze.vert"].replace(
                "const float BEND = %.4f;" % shaders.HEAT_HAZE_BEND, "const float BEND = 0.0;")
            assert renderer._register_instanced_shader(
                "heat_haze", source, shaders.DEFAULT_SHADERS["heat_haze.frag"],
                extra_uniforms=["projection", "view", "uTime", "sceneColor", "uViewport"])
            still = frame()
            return off, on, still
        finally:
            renderer.cleanup()
            glh.reset_texture_cache()


def _fire_row():
    """The image row (from the top) of the flame's centre."""
    projection, view, _eye = glh.camera_matrices(aspect=SIZE[0] / SIZE[1])
    clip = projection * view * glm.vec4(*FIRE_AT, 1.0)
    return int((1.0 - (clip.y / clip.w * 0.5 + 0.5)) * SIZE[1])


@pytest.mark.parametrize("renderer_name", ["Classic", "HD_High"])
def test_haze_that_does_not_bend_leaves_the_picture_as_it_was(renderer_name, monkeypatch):
    off, on, still = _draw(renderer_name, monkeypatch)
    assert np.abs(off - still).max() <= 3, renderer_name


@pytest.mark.parametrize("renderer_name", ["Classic", "HD_High"])
def test_the_haze_bends_what_is_above_the_flame(renderer_name, monkeypatch):
    off, on, still = _draw(renderer_name, monkeypatch)
    moved = np.abs(off - on).max(axis=-1) > 6
    rows = np.nonzero(moved.any(axis=1))[0]
    assert moved.sum() > 20, renderer_name
    # Heat rises: nothing below the flame's middle moves.
    assert rows.max() <= _fire_row() + 2, (renderer_name, rows.max(), _fire_row())
