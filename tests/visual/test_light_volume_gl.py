"""Light volumes light their box, from their source, in both renderers
(engine.light_volumes, shaders.LIGHT_VOLUME_GLSL).

Looking straight down on a floor, a light volume over part of it:

* lights the floor inside its box and leaves the floor outside exactly as it
  was, wherever its source is -- inside the box or not;
* Flat lights the box evenly; Round brightest at its centre;
* with Casts Shadows, a pillar in the box throws its shadow away from the
  source;
* a map without light volumes compiles none of their code, and draws as a
  renderer that never had them;
* two volumes side by side, VOLUME_EDGE apart, light the gap between them as
  brightly as their insides (HD_High decodes a lamp's colour to linear light:
  its fade at a box's edge is undone first, or the two halves would add to
  0.44 -- a dark line).
"""

import numpy as np
import pytest

from tests.helpers import gl as glh

pytestmark = [pytest.mark.gl, pytest.mark.slow]

W, H = 200, 200
EYE = (0.0, 1400.0, 0.001)
#: The box: x -300..100, z -200..200, y -32..300 (the floor's top, y 0, is in it).
LO, HI = (-300.0, -32.0, -200.0), (100.0, 300.0, 200.0)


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


def _world(volume=True, pillar=False, **props):
    from editor.things import LightVolume
    from tests.helpers.worlds import box_brush
    brushes = [box_brush('floor', (0, -16, 0), (3000, 32, 3000))]
    if pillar:
        brushes.append(box_brush('pillar', (-100, 60, 0), (40, 120, 40)))
    things = []
    if volume:
        props.setdefault('intensity', 1.5)
        things.append(LightVolume.from_bounds(LO, HI, **props))
    return brushes, things


def _matrices():
    import glm
    projection = glm.perspective(glm.radians(60.0), W / H, 1.0, 6000.0)
    view = glm.lookAt(glm.vec3(*EYE), glm.vec3(0.0, 0.0, 0.0), glm.vec3(0, 0, -1))
    return projection, view


def _frame(context, renderer, world):
    import glm
    import OpenGL.GL as gl
    from engine.view_distance import ViewDistance
    renderer.view_distance = ViewDistance(6000.0)
    if getattr(renderer, "hd", False):
        renderer.depth_prepass = "on"
        # Bloom glows past a bright area's edge: light is what is measured.
        renderer.hd_preset['bloom'] = 0.0
    projection, view = _matrices()
    brushes, things = world
    config = glh.render_config(all_brushes=brushes, all_things=things, all_lights=things,
                               play_mode=True, time=3.0)
    context.bind()
    gl.glClearColor(0.0, 0.0, 0.0, 1.0)
    with glh.no_gl_errors("light volume"):
        renderer.render_scene(projection, view, glm.vec3(*EYE), None, config,
                              brush_slots=config["all_brush_slots"])
        gl.glFinish()
    return context.read_pixels().astype(np.int16)


def _pixel(x, z):
    """The (row, column) of floor point (x, 0, z) in a frame."""
    import glm
    projection, view = _matrices()
    p = glm.project(glm.vec3(x, 0.0, z), view, projection, glm.vec4(0, 0, W, H))
    return H - 1 - int(round(p.y)), int(round(p.x))


def _region(x0, x1, z0, z1):
    (r0, c0), (r1, c1) = _pixel(x0, z0), _pixel(x1, z1)
    return slice(min(r0, r1), max(r0, r1) + 1), slice(min(c0, c1), max(c0, c1) + 1)


@pytest.mark.parametrize("name", ["Forward", "HD_High"])
@pytest.mark.parametrize("source", [(0.0, 150.0, 0.0), (500.0, 600.0, 0.0)],
                         ids=["source inside", "source outside"])
def test_the_box_is_lit_and_nothing_outside_it(context, name, source):
    renderer = glh.make_renderer(name=name)
    try:
        dark = _frame(context, renderer, _world(volume=False))
        lit = _frame(context, renderer, _world(falloff='flat', source_offset=list(source)))
    finally:
        renderer.cleanup()
    gain = (lit - dark).max(axis=2)
    inside = gain[_region(-260, 60, -160, 160)]
    assert inside.mean() > 20, inside.mean()
    # Outside, past the soft edge (16 units): untouched -- in HD_High but
    # for its exposure, which adapts to the brighter frame and takes the
    # rest of it down a level or three.
    outside = np.ones(gain.shape, bool)
    outside[_region(-330, 130, -230, 230)] = False
    allowed = 4 if name == "HD_High" else 2
    assert int(np.abs(gain[outside]).max()) <= allowed, int(np.abs(gain[outside]).max())


@pytest.mark.parametrize("name", ["Forward", "HD_High"])
def test_flat_is_even_and_round_is_brightest_at_the_centre(context, name):
    renderer = glh.make_renderer(name=name)
    try:
        dark = _frame(context, renderer, _world(volume=False))
        # The source high over the centre: the floor faces it nearly alike
        # everywhere, so what differs is the falloff.
        high = [-100.0, 2000.0, 0.0]
        flat = _frame(context, renderer, _world(falloff='flat', source_offset=high))
        round_ = _frame(context, renderer, _world(falloff='round', source_offset=high))
    finally:
        renderer.cleanup()

    def spread(frame):
        gain = (frame - dark).max(axis=2).astype(float)
        centre = gain[_region(-120, -80, -20, 20)].mean()
        corner = gain[_region(-280, -250, 150, 180)].mean()
        return centre, corner

    flat_centre, flat_corner = spread(flat)
    round_centre, round_corner = spread(round_)
    # Within each frame (HD_High's exposure differs from frame to frame).
    assert flat_corner > 0.8 * flat_centre
    assert round_corner < 0.5 * round_centre


@pytest.mark.parametrize("name", ["Forward", "HD_High"])
def test_shadows_fall_away_from_the_source(context, name):
    renderer = glh.make_renderer(name=name)
    try:
        # The source over the box's west end: the pillar's shadow falls east.
        props = dict(falloff='flat', source_offset=[-250.0, 150.0, 0.0])
        plain = _frame(context, renderer, _world(pillar=True, **props))
        shadowed = _frame(context, renderer, _world(pillar=True, casts_shadows=True, **props))
    finally:
        renderer.cleanup()
    darker = (plain - shadowed).max(axis=2)
    east = darker[_region(-60, 90, -30, 30)]
    west = darker[_region(-280, -140, -30, 30)]
    assert (east > 20).sum() > 40, (east > 20).sum()
    assert (west > 20).sum() < 0.2 * (east > 20).sum()


def _fragment_sources(program):
    import OpenGL.GL as gl
    out = []
    for shader in gl.glGetAttachedShaders(program):
        if gl.glGetShaderiv(shader, gl.GL_SHADER_TYPE) == gl.GL_FRAGMENT_SHADER:
            source = gl.glGetShaderSource(shader)
            out.append(source.decode() if isinstance(source, bytes) else str(source))
    return out


def _carries_volumes(renderer):
    return any('#define FIO_LIGHT_VOLUMES' in s
               for s in _fragment_sources(renderer.shaders['textured']))


@pytest.mark.parametrize("name", ["Forward", "HD_High"])
def test_no_light_volume_no_light_volume_code_and_the_same_frame(context, name):
    plain = _world(volume=False)
    fresh = glh.make_renderer(name=name)
    try:
        before = _frame(context, fresh, plain)
        assert not fresh.shader_loader.volumes and not _carries_volumes(fresh)
    finally:
        fresh.cleanup()
    renderer = glh.make_renderer(name=name)
    try:
        _frame(context, renderer, _world())
        assert renderer.shader_loader.volumes and _carries_volumes(renderer)
        after = _frame(context, renderer, plain)
        assert not renderer.shader_loader.volumes and not _carries_volumes(renderer)
        assert int(np.abs(after - before).max()) <= 2
    finally:
        renderer.cleanup()


@pytest.mark.parametrize("name", ["Forward", "HD_High"])
def test_two_volumes_a_gap_apart_leave_no_seam(context, name):
    from editor.things import LightVolume
    from engine.shaders import VOLUME_EDGE
    from tests.helpers.worlds import box_brush
    gap = VOLUME_EDGE / 2.0
    floor = [box_brush('floor', (0, -16, 0), (3000, 32, 3000))]
    # Sources high over the floor: it faces them nearly alike everywhere,
    # so what differs is the boxes' fade.
    volumes = [LightVolume.from_bounds((-300.0, -32.0, -200.0), (-gap, 300.0, 200.0),
                                       falloff='flat', intensity=1.5,
                                       source_offset=[0.0, 1500.0, 0.0]),
               LightVolume.from_bounds((gap, -32.0, -200.0), (300.0, 300.0, 200.0),
                                       falloff='flat', intensity=1.5,
                                       source_offset=[0.0, 1500.0, 0.0])]
    renderer = glh.make_renderer(name=name)
    try:
        dark = _frame(context, renderer, (floor, []))
        lit = _frame(context, renderer, (floor, volumes))
    finally:
        renderer.cleanup()
    gain = (lit - dark).max(axis=2).astype(float)
    inside = np.mean([gain[_region(-200, -120, -60, 60)].mean(),
                      gain[_region(120, 200, -60, 60)].mean()])
    seam = gain[_region(-2, 2, -60, 60)].mean()
    assert inside > 20, inside
    assert seam == pytest.approx(inside, rel=0.03), (seam, inside)


def test_the_falloffs_numpy_reading():
    from engine.light_volumes import FALLOFFS, falloff
    centre, half = (0.0, 0.0, 0.0), (100.0, 50.0, 100.0)
    points = [(0, 0, 0), (100, 0, 0), (100, 50, 100), (120, 0, 0), (200, 0, 0)]
    flat = falloff(points, centre, half, FALLOFFS['flat'])
    round_ = falloff(points, centre, half, FALLOFFS['round'])
    assert flat.tolist()[:3] == [1.0, 1.0, 1.0] and flat[3] == 0.0 and flat[4] == 0.0
    assert round_[0] == 1.0 and round_[1] == pytest.approx((2 / 3) ** 2)
    assert round_[2] == 0.0 and round_[4] == 0.0
