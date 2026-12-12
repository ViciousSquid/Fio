"""Water caustics light the terrain as they light brushes: the heightfield
draws with the renderer's terrain program, compiled with caustics while the
map has caustic water (ResourcesMixin._match_caustic_shaders, TerrainGL.
set_caustics), and without them otherwise."""

import numpy as np
import pytest

from tests.helpers import gl as glh
from tests.helpers import terrain_draw

pytestmark = [pytest.mark.gl, pytest.mark.slow]

W, H = 200, 150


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


def _terrain():
    from engine.terrain import Terrain
    t = Terrain(seed=7)
    t.set_bounds(-1, 0, -1, 0)
    t.MAX_UPDATES_PER_FRAME = 100000
    t.UPDATE_BUDGET_MS = 1.0e9
    return t


def _pool(caustics):
    from tests.helpers.worlds import box_brush
    # A slab of water over the middle of the terrain, its bed the ground
    # under it: Top caustics light the bed within its reach.
    pool = box_brush('pool', (-128.0, 420.0, -128.0), (300.0, 40.0, 300.0))
    pool.update(shader='Water', is_water=True, water_tint=[0.1, 0.7, 0.2],
                water_opacity=0.0, water_wave_enabled=False, water_plane=True)
    if caustics:
        pool.update(water_caustics='top', caustic_strength=3.0, caustic_reach=2000.0)
    return pool


def _frames(context, name, caustics_frames):
    import glm
    import OpenGL.GL as gl
    from engine.view_distance import ViewDistance
    renderer = glh.make_renderer(name=name)
    out = []
    try:
        renderer.view_distance = ViewDistance(8000.0)
        if getattr(renderer, "hd", False):
            renderer.depth_prepass = "on"
        eye = glm.vec3(-128.0, 900.0, 500.0)
        projection = glm.perspective(glm.radians(60.0), W / H, 1.0, 8000.0)
        view = glm.lookAt(eye, glm.vec3(-128.0, 100.0, -128.0), glm.vec3(0, 1, 0))
        t = _terrain()
        for caustics in caustics_frames:
            config = glh.render_config(all_brushes=[_pool(caustics)], all_things=[],
                                       play_mode=True, time=3.0, shadows_enabled=False)
            config['entity_table'].set_aux_lights(config['render_table'].aux_lights())
            for _ in range(2):                    # stream and build, then draw
                context.bind()
                gl.glClearColor(0.0, 0.0, 0.0, 1.0)
                terrain_draw.scene(renderer, t, projection, view, eye, config,
                                   brush_slots=config["all_brush_slots"])
                gl.glFinish()
            assert bool(renderer.shader_loader.caustics) == caustics
            out.append(context.read_pixels().astype(np.int16))
    finally:
        renderer.cleanup()
    return out


@pytest.mark.parametrize("name", ["Forward", "HD_High"])
def test_caustic_water_lights_the_terrain_under_it_in_its_tint(context, name):
    # The first frames stream the terrain in; it is settled by the second.
    _, plain, lit, again = _frames(context, name, (False, False, True, False))
    assert not glh.is_blank(plain)
    gain = (lit - plain).clip(0)
    changed = gain.max(axis=2) > 12
    assert changed.sum() > 300, changed.sum()
    total = gain[changed].sum(axis=0)
    assert total[1] > 1.3 * total[0] and total[1] > 1.3 * total[2]   # green water
    # Without caustic water again, the terrain is as it was -- but for the
    # few pixels a still terrain changes by from frame to frame anyway as its
    # chunks finish streaming (3 to 10 of these 30000 in a run of plain
    # frames), against the thousands the caustics lit.
    diff = np.abs(again - plain).max(axis=2)
    assert int((diff > 2).sum()) < 80, int((diff > 2).sum())
