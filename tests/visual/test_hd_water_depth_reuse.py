"""Visual tier: HD high-quality water reuses the decal pass's depth copy.

The decals copy the opaque depth; nothing between them and the water writes
depth when no effect writes it and there are no see-through volumes, so the
water reads that copy instead of making a second one. The frame must be the
same as with a fresh copy.
"""

import numpy as np
import pytest

from tests.helpers import gl as glh
from tests.visual.test_water_quality import pool_scene

pytestmark = [pytest.mark.gl, pytest.mark.slow]

SIZE = 160


class _FixedClock:
    """The HD renderer's clock, held still so two frames can be compared."""

    def __init__(self, real):
        self._real = real

    def perf_counter(self):
        return 100.0

    def monotonic(self):
        return 100.0

    def __getattr__(self, name):
        return getattr(self._real, name)


def _render(fresh, monkeypatch, trigger=False):
    import time
    import glm
    from engine.renderer.hd_high import environment, passes, portals
    import OpenGL.GL as gl
    from engine.decal_table import placed_row
    from engine.view_distance import ViewDistance

    for module in (environment, passes, portals):
        monkeypatch.setattr(module, 'time', _FixedClock(time))
    glh.reset_texture_cache()
    with glh.GLTestContext(SIZE, SIZE) as context:
        renderer = glh.make_renderer(name='HD_High')
        try:
            renderer.view_distance = ViewDistance(8000.0)
            brushes, things = pool_scene()
            if trigger:                         # editing: drawn see-through
                from tests.helpers.worlds import box_brush
                brushes.append(box_brush('trigger', (-100, 0, 0), (200, 200, 200),
                                         is_trigger=True))
            model, params = placed_row((-250.0, 20.0, -440.0),
                                       dict(width=160.0, height=160.0, depth=64.0,
                                            yaw=0.0, pitch=0.0, mirrored=False), 0)
            eye = glm.vec3(-700.0, 160.0, 900.0)
            projection = glm.perspective(glm.radians(65.0), 1.0, 1.0,
                                         renderer.view_distance.far_plane)
            view = glm.lookAt(eye, glm.vec3(100.0, -60.0, -300.0), glm.vec3(0, 1, 0))
            config = glh.render_config(
                all_brushes=brushes, all_things=things, all_lights=things,
                play_mode=not trigger, time=3.0,
                decals=(np.asarray([model], dtype=np.float32),
                        np.asarray([params], dtype=np.float32)))
            calls = []
            real = renderer._capture_scene_depth
            renderer._capture_scene_depth = lambda: calls.append(1) or real()
            if fresh:
                renderer._scene_depth_still_held = lambda: False
            context.bind()
            gl.glClearColor(0.55, 0.7, 0.85, 1.0)
            with glh.no_gl_errors("water depth reuse"):
                for _ in range(2):
                    calls.clear()
                    renderer.render_scene(projection, view, eye, None, config,
                                          brush_slots=config["all_brush_slots"])
                    gl.glFinish()
            return context.read_pixels().astype(np.int32), len(calls)
        finally:
            renderer.cleanup()
            glh.reset_texture_cache()


def test_water_reuses_the_decal_depth_copy_with_the_same_frame(monkeypatch):
    reused, reused_copies = _render(False, monkeypatch)
    fresh, fresh_copies = _render(True, monkeypatch)
    assert fresh_copies == 2                    # decals, then water
    assert reused_copies == 1                   # decals only
    assert reused.std() > 0.0
    assert np.array_equal(reused, fresh)


def test_a_see_through_volume_between_makes_the_water_copy_again(monkeypatch):
    # The volumes write depth after the decals copied it: the water's copy
    # must be its own.
    reused, reused_copies = _render(False, monkeypatch, trigger=True)
    fresh, fresh_copies = _render(True, monkeypatch, trigger=True)
    assert reused_copies == fresh_copies == 2
    assert np.array_equal(reused, fresh)
