"""Visual tier: terrains that touch are one surface on the GPU (engine.
terrain_set.weld_terrains).

* Two different terrains welded edge to edge: the vertex shader puts their
  shared edge's vertices at the same heights, with the same smooth normals.
* A terrain cut in two along a chunk line and welded draws as the whole one
  does: no step, no crease, no wall at the join.
"""

import numpy as np
import pytest

from tests.helpers import gl as glh
from tests.helpers import terrain_draw
from tests.visual.test_terrain_heightfield_parity import Capture, build
from tests.visual.test_terrain_seamless_normals import edge_normals

pytestmark = [pytest.mark.gl, pytest.mark.slow]

W, H = 200, 150
SKY = (0.0, 0.0, 1.0)
ENV = {'uFogEnabled': 0, 'uFogColor': (0.5, 0.5, 0.5), 'uFogStart': 1.0e5,
       'uFogEnd': 2.0e5, 'uFogDensity': 0.0, 'uFogCamPos': (0.0, 0.0, 0.0),
       'uAmbient': (0.05, 0.05, 0.05)}


@pytest.fixture
def context():
    glh.reset_texture_cache()
    with glh.GLTestContext(W, H) as ctx:
        yield ctx
    glh.reset_texture_cache()


#: What a test tunes on each terrain _terrain makes (set on the terrain
#: itself; the Terrain class is never patched).
_TUNING = {}


def _terrain(seed, bounds, white=None):
    from engine.terrain import Terrain
    t = Terrain(seed=seed)
    for name, value in _TUNING.items():
        setattr(t, name, value)
    t.set_bounds(*bounds)
    t.MAX_UPDATES_PER_FRAME = 64
    t.UPDATE_BUDGET_MS = 1.0e6
    if white is not None:
        t.grass_tex = t.rock_tex = t.sand_tex = t.snow_tex = white
    return t


def test_welded_terrains_share_their_edge_on_the_gpu(context):
    from engine.terrain_set import weld_terrains
    a = _terrain(3, (0, 0, 0, 0))
    b = _terrain(11, (1, 1, 0, 0))                  # a different surface
    assert weld_terrains([a, b])
    capture = Capture()
    slot_a = build(a, 0, 0, 48)
    slot_b = build(b, 1, 0, 48)
    edge_x = float(b.table.world[slot_b, 0])
    got_a, got_b = capture.run(a, slot_a), capture.run(b, slot_b)
    na, nb = edge_normals(a, slot_a, got_a, edge_x), edge_normals(b, slot_b, got_b, edge_x)
    shared = sorted(set(na) & set(nb))
    assert len(shared) == 49
    angles = [np.degrees(np.arccos(np.clip(float(na[z] @ nb[z]), -1.0, 1.0)))
              for z in shared]
    assert max(angles) < 0.1, f"the normals kink {max(angles):.3f} degrees at the join"
    ya = {round(float(p[2]), 2): float(p[1]) for p in got_a if abs(p[0] - edge_x) < 1e-2}
    yb = {round(float(p[2]), 2): float(p[1]) for p in got_b if abs(p[0] - edge_x) < 1e-2}
    assert max(abs(ya[z] - yb[z]) for z in shared) < 1e-3


def _render(ctx, terrains, eye, target, frames=3):
    import glm
    import OpenGL.GL as gl
    eye_v = glm.vec3(*eye)
    proj = glm.perspective(glm.radians(60.0), W / H, 1.0, 20000.0)
    view = glm.lookAt(eye_v, glm.vec3(*target), glm.vec3(0, 1, 0))
    planes = terrain_draw.frustum_planes(proj * view)
    env = dict(ENV, uFogCamPos=tuple(eye))
    for _ in range(frames):
        ctx.bind()
        gl.glClearColor(*SKY, 1.0)
        gl.glClear(gl.GL_COLOR_BUFFER_BIT | gl.GL_DEPTH_BUFFER_BIT)
        gl.glEnable(gl.GL_DEPTH_TEST)
        for terrain in terrains:
            terrain_draw.draw(terrain, proj, view, eye_v, planes, env_uniforms=env)
    assert glh.drain_gl_errors() == []
    return ctx.read_pixels().astype(np.float64)


@pytest.mark.parametrize('view', [
    ((256.0, 700.0, -900.0), (0.0, -100.0, 0.0)),     # across the join
    ((-900.0, 500.0, -900.0), (0.0, -150.0, 0.0)),    # from the corner, walls in view
])
def test_a_terrain_cut_in_two_and_welded_draws_as_the_whole(context, view):
    from engine.terrain_set import weld_terrains
    white = glh._white_texture()
    whole = _terrain(7, (-1, 0, -1, 0), white)
    left = _terrain(7, (-1, -1, -1, 0), white)
    right = _terrain(7, (0, 0, -1, 0), white)
    weld_terrains([left, right])
    # The layers run over the whole either way (the group's height range).
    whole_range = whole._layer_height_range()
    left._height_range = right._height_range = whole_range
    one = _render(context, [whole], *view)
    two = _render(context, [left, right], *view)
    drawn = np.abs(one - np.array(SKY) * 255.0).sum(axis=-1) > 30.0
    assert drawn.mean() > 0.2
    diff = np.abs(one - two).max(axis=-1)
    assert (diff > 24.0).mean() < 0.002, (
        f"{(diff > 24.0).mean():.4f} of the picture differs: a seam or a wall at the join")


def test_no_wall_is_drawn_where_terrains_join(context):
    import glm
    from engine.terrain_set import weld_terrains
    white = glh._white_texture()
    eye, target = (256.0, 700.0, -900.0), (0.0, -100.0, 0.0)

    def walls(welded):
        left = _terrain(3, (-1, -1, -1, 0), white)
        right = _terrain(11, (0, 0, -1, 0), white)
        if welded:
            weld_terrains([left, right])
        proj = glm.perspective(glm.radians(60.0), W / H, 1.0, 20000.0)
        view = glm.lookAt(glm.vec3(*eye), glm.vec3(*target), glm.vec3(0, 1, 0))
        planes = terrain_draw.frustum_planes(proj * view)
        context.bind()
        held = [terrain_draw.draw(t, proj, view, glm.vec3(*eye), planes,
                                  env_uniforms=dict(ENV, uFogCamPos=eye))
                for t in (left, right)]
        return [h.skirt_sides for h in held]

    apart, joined = walls(False), walls(True)
    # Each terrain is two chunks deep in Z: the join is two chunk sides each.
    assert [a - j for a, j in zip(apart, joined)] == [2, 2]


# -- the looks blend across the join ------------------------------------------

def _strip(context, welded, b_look):
    """Colour along a row of pixels across the join of a red terrain and
    one of *b_look*, seen from straight above."""
    import glm
    import OpenGL.GL as gl
    from engine.terrain_set import weld_terrains
    red = [(0.9, 0.1, 0.1)] * 2
    left = _terrain(7, (-1, -1, -1, 0))
    right = _terrain(7, (0, 0, -1, 0))
    for t, look in ((left, dict(palette='custom', custom_palette=red)), (right, b_look)):
        t.set_appearance(color_mode='palette', fixed_lighting=True, band_height=1.0e4,
                         **look)
    if welded:
        weld_terrains([left, right])
    eye = glm.vec3(0.0, 2500.0, 0.0)
    proj = glm.ortho(-200.0, 200.0, -150.0, 150.0, 1.0, 10000.0)
    view = glm.lookAt(eye, glm.vec3(0.0, 0.0, 0.0), glm.vec3(0, 0, 1))
    planes = terrain_draw.frustum_planes(proj * view)
    for _ in range(3):
        context.bind()
        gl.glClearColor(*SKY, 1.0)
        gl.glClear(gl.GL_COLOR_BUFFER_BIT | gl.GL_DEPTH_BUFFER_BIT)
        gl.glEnable(gl.GL_DEPTH_TEST)
        for t in (left, right):
            terrain_draw.draw(t, proj, view, eye, planes,
                              env_uniforms=dict(ENV, uFogCamPos=(0.0, 2500.0, 0.0)))
    assert glh.drain_gl_errors() == []
    pixels = context.read_pixels().astype(np.float64)
    # Rows in the middle of the picture; x = 0 (the join) is its middle column.
    return pixels[H // 2 - 10:H // 2 + 10].mean(axis=0)


@pytest.mark.parametrize('b_look', [
    dict(palette='custom', custom_palette=[(0.1, 0.8, 0.2)] * 2),     # another colour
    dict(palette='custom', custom_palette=[(0.2, 0.3, 0.9)] * 2),
], ids=['green', 'blue'])
def test_two_looks_blend_across_the_join_with_no_colour_line(context, b_look, monkeypatch):
    """Welded terrains of different looks: across the band either side of
    the join the colour runs smoothly from one to the other, with no line
    (unwelded, the step is the whole difference, in one pixel). A narrow,
    straight blend, so the picture holds all of it."""
    monkeypatch.setitem(_TUNING, 'blend_width', 0.5)
    monkeypatch.setitem(_TUNING, 'WELD_JITTER', 0.0)
    strip = _strip(context, True, b_look)
    left, right = strip[10], strip[-10]
    total = np.abs(left - right).max()
    assert total > 100.0, "the two looks should differ"
    steps = np.abs(np.diff(strip, axis=0)).max(axis=-1)
    assert steps.max() < 0.12 * total, (
        f"a colour step of {steps.max():.0f} of {total:.0f} across the join")
    middle = strip[W // 2]
    # Half way at the join itself.
    assert np.abs(middle - (left + right) / 2.0).max() < 0.15 * total

    apart = _strip(context, False, b_look)
    assert np.abs(np.diff(apart, axis=0)).max() > 0.6 * total   # the line welding removes


def _biome_strip(context, welded):
    """Colour across the join of Rocky Mountains (-X) and Desert (+X) seen
    from straight above, over the whole blend: one column per pixel, the
    picture's middle rows averaged."""
    import glm
    import OpenGL.GL as gl
    from engine.terrain_set import weld_terrains
    mountains = _terrain(1, (-4, -1, -2, 1))
    desert = _terrain(2, (0, 3, -2, 1))
    mountains.set_biome('rocky_mountains')
    desert.set_biome('desert')
    # Fixed ids: the join's meander is seeded by them.
    mountains.id, desert.id = 'm' * 32, 'd' * 32
    for t in (mountains, desert):
        t.set_appearance(fixed_lighting=True)
    if welded:
        weld_terrains([mountains, desert])
    eye = glm.vec3(0.0, 4000.0, 0.0)
    proj = glm.ortho(-1000.0, 1000.0, -750.0, 750.0, 1.0, 10000.0)
    view = glm.lookAt(eye, glm.vec3(0.0, 0.0, 0.0), glm.vec3(0, 0, 1))
    planes = terrain_draw.frustum_planes(proj * view)
    for _ in range(3):
        context.bind()
        gl.glClearColor(*SKY, 1.0)
        gl.glClear(gl.GL_COLOR_BUFFER_BIT | gl.GL_DEPTH_BUFFER_BIT)
        gl.glEnable(gl.GL_DEPTH_TEST)
        for t in (mountains, desert):
            terrain_draw.draw(t, proj, view, eye, planes,
                              env_uniforms=dict(ENV, uFogCamPos=(0.0, 4000.0, 0.0)))
    assert glh.drain_gl_errors() == []
    pixels = context.read_pixels().astype(np.float64)
    return pixels, mountains


def test_two_real_biomes_blend_with_no_colour_line(context):
    """Rocky Mountains beside Desert, welded with the default (wide,
    meandering) blend: no colour line where they meet -- no step there
    bigger than the ground's own texture makes -- and the change from one
    look to the other spread over hundreds of units, not a pixel."""
    pixels, _ = _biome_strip(context, True)
    rows = pixels[H // 2 - 20:H // 2 + 20]
    strip = rows.mean(axis=0)
    # Looking down with +Z up the picture, +X (the desert) is on the left.
    desert, mountains = strip[5:40].mean(axis=0), strip[160:195].mean(axis=0)
    total = np.abs(desert - mountains).max()
    assert total > 30.0, "the two biomes should look different"
    steps = np.abs(np.diff(strip, axis=0)).max(axis=-1)
    own = max(steps[5:50].max(), steps[150:195].max())
    join = steps[W // 2 - 20:W // 2 + 20].max()
    assert join <= max(1.5 * own, 0.2 * total), (
        f"a {join:.0f} step at the join (the biomes' own: {own:.0f}, of {total:.0f})")
    # Wide: a tenth to nine tenths of the way across more than 25 pixels
    # (250 units) of the picture's middle rows (39; the old blend: 12).
    axis = int(np.argmax(np.abs(desert - mountains)))
    share = (strip[:, axis] - desert[axis]) / (mountains[axis] - desert[axis])
    between = np.count_nonzero((share > 0.1) & (share < 0.9))
    assert between > 25, f"the blend is only {between} pixels wide"
    # Each picture row meets the other biome at its own place: a meander.
    halfway = [int(np.argmin(np.abs((row[:, axis] - desert[axis])
                                    / (mountains[axis] - desert[axis]) - 0.5)))
               for row in pixels[30:120:8].astype(np.float64)]       # over the ground
    assert max(halfway) - min(halfway) >= 2

    apart, _ = _biome_strip(context, False)
    apart_steps = np.abs(np.diff(apart[H // 2 - 20:H // 2 + 20].mean(axis=0), axis=0)).max(axis=-1)
    assert apart_steps[W // 2 - 3:W // 2 + 3].max() > join      # the line welding removes
