"""The terrain is lit as brushes are, in Classic: by the map's ambient and
its lights, falling off alike -- or, with Fixed Lighting (TerrainAppearance.
fixed_lighting), by its own fixed sun and sky, as it was before."""

import numpy as np
import pytest

from tests.helpers import gl as glh
from tests.helpers import terrain_draw

pytestmark = [pytest.mark.gl, pytest.mark.slow]

W, H = 200, 150


@pytest.fixture
def context():
    glh.reset_texture_cache()
    with glh.GLTestContext(W, H) as ctx:
        yield ctx
    glh.reset_texture_cache()


def _terrain(fixed):
    from engine.terrain import Terrain
    t = Terrain(seed=7)
    t.set_bounds(-1, 0, -1, 0)
    t.MAX_UPDATES_PER_FRAME = 100000
    t.UPDATE_BUDGET_MS = 1.0e9
    t.set_appearance(fixed_lighting=fixed)
    return t


def _frame(context, fixed, lamp=None):
    import glm
    import OpenGL.GL as gl
    from editor.things import Light
    from engine.view_distance import ViewDistance
    from tests.helpers.worlds import make_thing
    renderer = glh.make_renderer(name="Forward")
    things = []
    if lamp is not None:
        light = make_thing(Light, 'lamp', lamp, intensity=2.0, radius=900.0, state='on',
                           casts_shadows=False)
        light.properties['colour'] = [255, 255, 255]
        things.append(light)
    try:
        renderer.view_distance = ViewDistance(8000.0)
        eye = glm.vec3(-128.0, 900.0, 500.0)
        projection = glm.perspective(glm.radians(60.0), W / H, 1.0, 8000.0)
        view = glm.lookAt(eye, glm.vec3(-128.0, 100.0, -128.0), glm.vec3(0, 1, 0))
        config = glh.render_config(all_brushes=[], all_things=things, all_lights=things,
                                   play_mode=True, shadows_enabled=False)
        t = _terrain(fixed)
        for _ in range(3):
            context.bind()
            gl.glClearColor(0.0, 0.0, 0.0, 1.0)
            terrain_draw.scene(renderer, t, projection, view, eye, config,
                               brush_slots=config["all_brush_slots"])
            gl.glFinish()
        return context.read_pixels().astype(np.float64)
    finally:
        renderer.cleanup()


def _ground(image):
    return image.sum(axis=2) > 0.0


def test_without_lights_it_takes_the_ambient_only_and_fixed_lighting_brings_the_sun_back(context):
    unified = _frame(context, fixed=False)
    fixed = _frame(context, fixed=True)
    ground = _ground(fixed)
    assert ground.mean() > 0.2
    # Lit as a brush is with no lamp, the ground is its colour times the
    # ambient (0.1 and the map's, black here): dim. The fixed sun and sky
    # light it several times brighter.
    assert unified[ground].mean() * 3.0 < fixed[ground].mean()
    assert unified[ground].mean() > 0.0


def test_a_lamp_lights_it(context):
    dark = _frame(context, fixed=False)
    lit = _frame(context, fixed=False, lamp=(-128.0, 500.0, -128.0))
    gain = (lit - dark).max(axis=2)
    assert (gain > 30).mean() > 0.05


def test_the_setting_reaches_the_shader():
    from engine import terrain_style
    a = terrain_style.TerrainAppearance()
    assert a.fixed_lighting is False
    assert terrain_style.shader_uniforms(a, (0.0, 1.0), (0.25, 0.5, 0.75), 1.0)['uFixedLight'] == 0
    a = terrain_style.TerrainAppearance.from_dict({'fixed_lighting': 'yes'})
    assert a.fixed_lighting is True
    assert terrain_style.shader_uniforms(a, (0.0, 1.0), (0.25, 0.5, 0.75), 1.0)['uFixedLight'] == 1
    assert 'uFixedLight' in terrain_style.UNIFORM_NAMES


def test_the_strata_walls_take_the_lamps_too(context):
    """The walls at the terrain's edge (terrain_skirt.frag) are lit as the
    ground is: a lamp just outside one lights it."""
    import glm
    import OpenGL.GL as gl
    from editor.things import Light
    from engine.view_distance import ViewDistance
    from tests.helpers.worlds import make_thing
    (x0, x1), (z0, z1) = _terrain(False).get_terrain_bounds()
    mid = (x0 + x1) / 2.0
    frames = []
    for lamp in (False, True):
        things = []
        if lamp:
            light = make_thing(Light, 'lamp', (mid, 0.0, z1 + 120.0), intensity=3.0,
                               radius=600.0, state='on', casts_shadows=False)
            light.properties['colour'] = [255, 255, 255]
            things.append(light)
        renderer = glh.make_renderer(name="Forward")
        try:
            renderer.view_distance = ViewDistance(8000.0)
            eye = glm.vec3(mid, 100.0, z1 + 700.0)
            projection = glm.perspective(glm.radians(60.0), W / H, 1.0, 8000.0)
            view = glm.lookAt(eye, glm.vec3(mid, -50.0, z1), glm.vec3(0, 1, 0))
            config = glh.render_config(all_brushes=[], all_things=things, all_lights=things,
                                       play_mode=True)
            t = _terrain(False)
            for _ in range(3):
                context.bind()
                gl.glClearColor(0.0, 0.0, 0.0, 1.0)
                terrain_draw.scene(renderer, t, projection, view, eye, config,
                                   brush_slots=config["all_brush_slots"])
                gl.glFinish()
            assert terrain_draw.scene_gl(renderer).skirt_sides > 0
            frames.append(context.read_pixels().astype(np.int16))
        finally:
            renderer.cleanup()
    gain = (frames[1] - frames[0]).max(axis=2)
    # The wall fills the lower half of the frame, under the ground's rim.
    assert (gain[H // 2:] > 20).sum() > 500


def test_maps_saved_before_keep_their_fixed_lighting():
    """A map saved before the terrain was lit as brushes are loads with
    Fixed Lighting on, so it looks as it did; a terrain made since saves its
    setting, and a preset keeps it."""
    from engine import terrain_style
    from engine.terrain import Terrain
    old = Terrain(seed=7).to_dict()
    old['appearance'].pop('fixed_lighting')            # as an older map saved it
    loaded = Terrain(seed=7)
    loaded.from_dict(old)
    assert loaded.appearance.fixed_lighting is True
    older = dict(old)
    older.pop('appearance')                            # from before appearance options
    loaded = Terrain(seed=7)
    loaded.from_dict(older)
    assert loaded.appearance.fixed_lighting is True
    fresh = Terrain(seed=7)
    assert fresh.appearance.fixed_lighting is False
    again = Terrain(seed=7)
    again.from_dict(fresh.to_dict())
    assert again.appearance.fixed_lighting is False
    preset = next(iter(terrain_style.PRESETS))
    terrain_style.apply_preset(loaded.appearance, preset)
    assert loaded.appearance.fixed_lighting is True
