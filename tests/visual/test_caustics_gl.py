"""Water caustics in both renderers (engine.water_caustics, shaders.CAUSTIC_GLSL).

* A map without caustic water pays nothing for them: the lit programs are
  compiled without the caustic code, and draw exactly as before caustics.
* Caustic water compiles them with it (once), and its light takes the
  water's tint.
* The side of a beam over the water catches the caustics, though it is
  turned away from the middle of the water.
* Sideways caustics fall on the floor in front of a tank standing in it:
  the nearest point of the water is level with that floor, but the light
  comes down onto it from the water's side.
"""

import numpy as np
import pytest

from tests.helpers import gl as glh

pytestmark = [pytest.mark.gl, pytest.mark.slow]

W, H = 240, 160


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


def _world(caustics, tint=(0.1, 0.7, 0.2)):
    from editor.things import Light
    from tests.helpers.worlds import box_brush, make_thing
    pool = box_brush('pool', (0, -40, 0), (600, 80, 400))
    pool.update(shader='Water', is_water=True, water_tint=list(tint), water_opacity=0.8,
                water_wave_enabled=False)
    if caustics:
        pool.update(water_caustics='top', caustic_strength=2.0, caustic_reach=600.0)
    brushes = [box_brush('floor', (0, -96, 0), (2000, 32, 2000)),
               box_brush('ceiling', (0, 416, 0), (2000, 32, 2000)),
               # A beam over the water's +z half: its +z side looks away from
               # the middle of the water, towards the eye.
               box_brush('beam', (0, 360, 120), (700, 60, 40)),
               pool]
    lamp = make_thing(Light, 'lamp', (0.0, 300.0, 600.0), color=[255, 255, 255],
                      intensity=0.05, radius=2000.0, state='on', casts_shadows=False)
    return brushes, [lamp]


def _frame(context, renderer, world, eye=(0.0, 120.0, 700.0), target=(0.0, 330.0, 0.0)):
    import glm
    import OpenGL.GL as gl
    from engine.view_distance import ViewDistance
    brushes, things = world
    renderer.view_distance = ViewDistance(6000.0)
    if getattr(renderer, "hd", False):
        renderer.depth_prepass = "on"
    eye = glm.vec3(*eye)
    projection = glm.perspective(glm.radians(70.0), W / H, 1.0, 6000.0)
    view = glm.lookAt(eye, glm.vec3(*target), glm.vec3(0, 1, 0))
    config = glh.render_config(all_brushes=brushes, all_things=things, all_lights=things,
                               play_mode=True, time=3.0)
    config['entity_table'].set_aux_lights(config['render_table'].aux_lights())
    context.bind()
    gl.glClearColor(0.0, 0.0, 0.0, 1.0)
    with glh.no_gl_errors("caustics"):
        renderer.render_scene(projection, view, eye, None, config,
                              brush_slots=config["all_brush_slots"])
        gl.glFinish()
    return context.read_pixels().astype(np.int16)


def _fragment_sources(program):
    import OpenGL.GL as gl
    out = []
    for shader in gl.glGetAttachedShaders(program):
        if gl.glGetShaderiv(shader, gl.GL_SHADER_TYPE) == gl.GL_FRAGMENT_SHADER:
            source = gl.glGetShaderSource(shader)
            out.append(source.decode() if isinstance(source, bytes) else str(source))
    return out


def _carries_caustics(renderer):
    return any('#define FIO_CAUSTICS' in s for s in _fragment_sources(renderer.shaders['textured']))


@pytest.mark.parametrize("name", ["Forward", "HD_High"])
def test_no_caustic_water_no_caustic_code_and_the_same_frame(context, name):
    plain = _world(False)
    fresh = glh.make_renderer(name=name)
    try:
        before = _frame(context, fresh, plain)
        assert not fresh.shader_loader.caustics and not _carries_caustics(fresh)
    finally:
        fresh.cleanup()
    renderer = glh.make_renderer(name=name)
    try:
        lit = _frame(context, renderer, _world(True))
        assert renderer.shader_loader.caustics and _carries_caustics(renderer)
        assert (np.abs(lit - before).max(axis=2) > 24).sum() > 500
        # The caustic water gone: back to the shaders without them, and the
        # frame a renderer that never had them draws.
        after = _frame(context, renderer, plain)
        assert not renderer.shader_loader.caustics and not _carries_caustics(renderer)
        assert int(np.abs(after - before).max()) <= 2
    finally:
        renderer.cleanup()


@pytest.mark.parametrize("name", ["Forward", "HD_High"])
def test_the_caustic_light_takes_the_water_tint(context, name):
    renderer = glh.make_renderer(name=name)
    try:
        plain = _frame(context, renderer, _world(False))
        green = _frame(context, renderer, _world(True, tint=(0.1, 0.7, 0.2)))
        blue = _frame(context, renderer, _world(True, tint=(0.05, 0.3, 0.7)))
    finally:
        renderer.cleanup()
    # The upper half of the frame: the ceiling and the beam, over the water.
    top = slice(0, H // 2)
    gain_green = (green[top] - plain[top]).clip(0).reshape(-1, 3).sum(axis=0)
    gain_blue = (blue[top] - plain[top]).clip(0).reshape(-1, 3).sum(axis=0)
    assert gain_green[1] > 1.5 * gain_green[0] and gain_green[1] > 1.5 * gain_green[2]
    assert gain_blue[2] > 1.5 * gain_blue[0] and gain_blue[2] > gain_blue[1]


#: Level with the beam, looking along -z: only its +z side is seen of it.
SIDE_ON = dict(eye=(0.0, 360.0, 600.0), target=(0.0, 360.0, 0.0))


@pytest.mark.parametrize("name", ["Forward", "HD_High"])
def test_a_beams_side_turned_from_the_waters_middle_catches_caustics(context, name):
    # The water's middle is behind that side (z 0 < its z 140): from one
    # point there it would get no light at all. Caustics come from all the
    # water, and the water under and in front of it reaches it.
    brushes, things = _world(False)
    renderer = glh.make_renderer(name=name)
    try:
        plain = _frame(context, renderer, (brushes, things), **SIDE_ON)
        lit = _frame(context, renderer, _world(True), **SIDE_ON)
        bare = _frame(context, renderer,
                      ([b for b in brushes if b.get('name') != 'beam'], things), **SIDE_ON)
    finally:
        renderer.cleanup()
    side = (np.abs(plain - bare).max(axis=2) > 0)
    assert side.sum() > 500, "the beam is not in view"
    gain = (lit - plain).clip(0).max(axis=2)
    assert gain[side].mean() > 4.0


def _tank_world(mode):
    from editor.things import Light
    from tests.helpers.worlds import box_brush, make_thing
    # A tank sunk a little into the floor at its far edge (the DevTest map's).
    tank = box_brush('tank', (0, 96, -360), (768, 320, 208))
    tank.update(shader='Water', is_water=True, water_tint=[0.0, 0.4, 0.6], water_opacity=0.5,
                water_wave_enabled=False)
    if mode:
        tank.update(water_caustics=mode)
    floor = box_brush('floor', (-80, -152, -16), (1184, 272, 896))
    lamp = make_thing(Light, 'lamp', (0.0, 300.0, 300.0), color=[255, 255, 255],
                      intensity=0.05, radius=2000.0, state='on', casts_shadows=False)
    return [floor, tank], [lamp]


#: Over the floor in front of the tank, looking down at it.
FLOOR_VIEW = dict(eye=(0.0, 200.0, 300.0), target=(0.0, -16.0, -100.0))


@pytest.mark.parametrize("name", ["Forward", "HD_High"])
@pytest.mark.parametrize("mode", ["side", "both"])
def test_sideways_caustics_fall_on_the_floor_in_front_of_a_tank(context, name, mode):
    renderer = glh.make_renderer(name=name)
    try:
        plain = _frame(context, renderer, _tank_world(None), **FLOOR_VIEW)
        lit = _frame(context, renderer, _tank_world(mode), **FLOOR_VIEW)
    finally:
        renderer.cleanup()
    # The lower half of the frame: the floor in front of the tank.
    gain = (lit - plain).clip(0).max(axis=2)[H // 2:]
    assert (gain > 8).sum() > 1000
    assert gain.mean() > 3.0


@pytest.mark.parametrize("name,pattern", [("Forward", 'low'), ("HD_High", True)])
def test_classic_draws_the_simpler_pattern_and_hd_high_the_full_one(context, name, pattern):
    renderer = glh.make_renderer(name=name)
    try:
        _frame(context, renderer, _world(True))
        assert renderer.shader_loader.caustics == pattern
        sources = _fragment_sources(renderer.shaders['textured'])
        assert any('#define FIO_CAUSTICS_LOW' in s for s in sources) == (pattern == 'low')
    finally:
        renderer.cleanup()


def test_low_power_gpus_draw_the_cheaper_caustics(context):
    import configparser
    config = configparser.ConfigParser()
    config['Renderer'] = {'lowpower_mode': 'true'}
    renderer = glh.make_renderer(config)
    try:
        assert renderer.lowpower_mode
        plain = _frame(context, renderer, _world(False))
        lit = _frame(context, renderer, _world(True))
        assert renderer.shader_loader.caustics == 'low'
        sources = _fragment_sources(renderer.shaders['textured'])
        assert any('#define FIO_CAUSTICS_LOW' in s for s in sources)
        # Still caustics: the ceiling over the water lit in a pattern.
        assert (np.abs(lit - plain).max(axis=2) > 24).sum() > 300
        _frame(context, renderer, _world(False))
        assert renderer.shader_loader.caustics is False
    finally:
        renderer.cleanup()
