"""Touching water brushes meet without a seam, in both renderers.

Two water brushes side by side used to meet in a flat, foam-lined strip with
their inner walls showing: each pinned its waves to zero at its own edges,
put shore foam along them and drew its side walls. Now a shared side lets
the waves run on (engine.water_joins, water.vert Joins): two touching
brushes with the same settings draw as one brush covering both would.
"""

import numpy as np
import pytest

from tests.helpers import gl as glh

pytestmark = [pytest.mark.gl, pytest.mark.slow]

W, H = 320, 200


def _water(name, pos, size, **extra):
    from tests.helpers.worlds import box_brush
    brush = box_brush(name, pos, size)
    brush.update(shader='Water', is_water=True, water_tint=[0.05, 0.35, 0.45],
                 water_opacity=0.85, water_fresnel=0.6, water_wave_height=0.35,
                 water_wave_enabled=True)
    brush.update(extra)
    return brush


def _scene(*waters):
    from editor.things import Light
    from tests.helpers.worlds import box_brush, make_thing
    light = make_thing(Light, 'sun', (0.0, 3000.0, 1500.0), color=[255, 255, 255],
                       intensity=1.0, radius=20000.0, state='on', casts_shadows=False)
    return [box_brush('floor', (0, -300, 0), (6000, 64, 6000)), *waters], [light]


class _StoppedClock:
    @staticmethod
    def perf_counter():
        return 3.0


@pytest.fixture(autouse=True)
def _hd_clock_stopped(monkeypatch):
    import engine.renderer.hd_high.environment as environment
    monkeypatch.setattr(environment, "time", _StoppedClock)


@pytest.fixture
def context():
    glh.reset_texture_cache()
    with glh.GLTestContext(W, H) as ctx:
        yield ctx
    glh.reset_texture_cache()


def _frame(context, name, brushes, things):
    import glm
    import OpenGL.GL as gl
    from engine.view_distance import ViewDistance

    renderer = glh.make_renderer(name=name)
    try:
        renderer.view_distance = ViewDistance(9000.0)
        if getattr(renderer, "hd", False):
            renderer.depth_prepass = "on"
        eye = glm.vec3(0.0, 700.0, 900.0)
        projection = glm.perspective(glm.radians(55.0), W / H, 1.0,
                                     renderer.view_distance.far_plane)
        view = glm.lookAt(eye, glm.vec3(0.0, -40.0, 0.0), glm.vec3(0, 1, 0))
        config = glh.render_config(all_brushes=brushes, all_things=things,
                                   all_lights=things, play_mode=True, time=3.0)
        context.bind()
        gl.glClearColor(0.55, 0.7, 0.85, 1.0)
        with glh.no_gl_errors(f"{name} water joins"):
            renderer.render_scene(projection, view, eye, None, config,
                                  brush_slots=config["all_brush_slots"])
            gl.glFinish()
        return context.read_pixels().astype(np.int16)
    finally:
        renderer.cleanup()


def _changed(a, b, step=24):
    return int((np.abs(a - b).max(axis=2) > step).sum())


@pytest.mark.parametrize("name", ["Forward", "HD_High"])
def test_two_touching_pools_draw_as_one(context, name):
    one = _frame(context, name, *_scene(_water('pool', (0, -130, 0), (1200, 260, 600))))
    two = _frame(context, name, *_scene(_water('west', (-300, -130, 0), (600, 260, 600)),
                                        _water('east', (300, -130, 0), (600, 260, 600))))
    # The surface is cut into vertices differently either side of the join,
    # so a few pixels of wave differ (9 in Classic, 18 in HD_High); but there
    # is no seam: no foam line, no flat strip, no wall. With pinned waves,
    # shore foam and walls along the join, 389 and 430 pixels changed.
    assert _changed(one, two) < 60


@pytest.mark.parametrize("name", ["Forward", "HD_High"])
def test_pools_apart_keep_their_walls_and_shores(context, name):
    # 40 units apart: not touching, so each keeps its edges as before.
    apart = _frame(context, name, *_scene(_water('west', (-320, -130, 0), (600, 260, 600)),
                                          _water('east', (320, -130, 0), (600, 260, 600))))
    one = _frame(context, name, *_scene(_water('pool', (0, -130, 0), (1280, 260, 600))))
    assert _changed(one, apart) > 1000
