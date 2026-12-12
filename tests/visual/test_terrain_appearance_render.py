"""Visual tier: terrain looks and grass on a real OpenGL context.

Compiles the terrain program both ways the engine builds it (the renderer's
light-UBO build and ``Terrain``'s own fallback) and the grass program, then
renders each appearance preset. Assertions compare renders with each other,
never against a particular GPU's shading.
"""

import numpy as np
import pytest

from tests.helpers import gl as glh
from tests.helpers import terrain_draw

pytestmark = [pytest.mark.gl, pytest.mark.slow]

W, H = 160, 120
SKY = (0.0, 0.0, 1.0)
ENV = {'uFogEnabled': 0, 'uFogColor': (0.5, 0.5, 0.5), 'uFogStart': 1.0e5,
       'uFogEnd': 2.0e5, 'uFogDensity': 0.0, 'uFogCamPos': (0.0, 900.0, 900.0),
       'uAmbient': (0.05, 0.05, 0.05)}


@pytest.fixture
def context():
    glh.reset_texture_cache()
    with glh.GLTestContext(W, H) as ctx:
        yield ctx
    glh.reset_texture_cache()


def _terrain(white):
    from engine.terrain import Terrain
    t = Terrain(seed=7)
    t.set_bounds(-1, 0, -1, 0)
    t.grass_tex = t.rock_tex = t.sand_tex = t.snow_tex = white
    t.MAX_UPDATES_PER_FRAME = 16
    t.UPDATE_BUDGET_MS = 1.0e6
    return t


def _render(ctx, terrain, eye=(0.0, 380.0, 380.0), target=(0.0, 60.0, -60.0), frames=3):
    import glm
    import OpenGL.GL as gl
    eye_v = glm.vec3(*eye)
    proj = glm.perspective(glm.radians(60.0), W / H, 1.0, 20000.0)
    view = glm.lookAt(eye_v, glm.vec3(*target), glm.vec3(0, 1, 0))
    env = dict(ENV, uFogCamPos=tuple(eye))
    for _ in range(frames):
        ctx.bind()
        gl.glClearColor(*SKY, 1.0)
        gl.glClear(gl.GL_COLOR_BUFFER_BIT | gl.GL_DEPTH_BUFFER_BIT)
        gl.glEnable(gl.GL_DEPTH_TEST)
        terrain_draw.draw(terrain, proj, view, eye_v, env_uniforms=env)
    assert glh.drain_gl_errors() == []
    return ctx.read_pixels().astype(np.float64)


def _ground(image):
    """Pixels that are not the clear colour."""
    sky = np.array(SKY) * 255.0
    return np.abs(image - sky).sum(axis=-1) > 30.0


def test_terrain_program_links_with_the_light_block(context):
    renderer = glh.make_renderer()
    try:
        assert renderer.shaders.get('terrain')
    finally:
        renderer.cleanup()


def test_every_look_renders_and_differs(context):
    white = glh._white_texture()
    images = {}
    from engine import terrain_style as ts
    for name in ts.PRESETS:
        t = _terrain(white)
        t.apply_appearance_preset(name)
        images[name] = _render(context, t)
        assert terrain_draw.gl_for(t).shader_program, "terrain fallback program failed to link"
        assert _ground(images[name]).mean() > 0.2, name
    names = list(images)
    for i, a in enumerate(names):
        for b in names[i + 1:]:
            diff = np.abs(images[a] - images[b]).mean()
            assert diff > 3.0, f"{a} and {b} render the same"


def test_textured_terrain_blends_height_layers(context):
    """With textures on, each layer's texture shows where its layer is."""
    import OpenGL.GL as gl

    def solid(rgb):
        tex = gl.glGenTextures(1)
        gl.glBindTexture(gl.GL_TEXTURE_2D, tex)
        gl.glTexImage2D(gl.GL_TEXTURE_2D, 0, gl.GL_RGBA8, 1, 1, 0, gl.GL_RGBA,
                        gl.GL_UNSIGNED_BYTE, bytes(list(rgb) + [255]))
        gl.glTexParameteri(gl.GL_TEXTURE_2D, gl.GL_TEXTURE_MIN_FILTER, gl.GL_NEAREST)
        gl.glTexParameteri(gl.GL_TEXTURE_2D, gl.GL_TEXTURE_MAG_FILTER, gl.GL_NEAREST)
        return tex

    t = _terrain(glh._white_texture())
    t.grass_tex = solid((0, 255, 0))
    t.rock_tex = solid((255, 0, 0))
    t.sand_tex = solid((255, 255, 0))
    t.snow_tex = solid((255, 255, 255))
    t.use_textures = True
    # Drawn with no lights: the terrain's fixed sun shows the layers (lit as
    # brushes are, by the ambient alone, they would be too dark to tell).
    t.set_appearance(layer_heights=(0.25, 0.5, 0.75), slope_rock=0.0, fixed_lighting=True)
    image = _render(context, t)
    ground = image[_ground(image)]
    r, g, b = ground[:, 0], ground[:, 1], ground[:, 2]
    greenish = (g > r * 1.3) & (g > b * 1.3)
    reddish = (r > g * 1.3) & (r > b * 1.3)
    whitish = (b > 0.6 * r) & (b > 0.6 * g) & (r > 120)
    # Several layers are visible at once, not a single texture.
    assert greenish.mean() > 0.05
    assert reddish.mean() > 0.05
    assert whitish.mean() > 0.01


def test_grass_draws_in_both_detail_levels(context):
    t = _terrain(glh._white_texture())
    bare = _render(context, t, eye=(40.0, 0.0, 120.0), target=(40.0, 0.0, 0.0))
    t.set_grass(True, density=0.06)
    t.set_appearance(layer_heights=(0.0, 1.0, 1.0))
    t.GRASS_MIN_NORMAL_Y = 0.0
    y = t._get_height_scalar(40.0, 80.0)
    eye = (40.0, y + 12.0, 120.0)
    target = (40.0, t._get_height_scalar(40.0, 0.0), 0.0)
    bare = _render(context, _terrain(glh._white_texture()), eye=eye, target=target)
    near = _render(context, t, eye=eye, target=target)
    assert terrain_draw.gl_for(t).grass_shader_program, "grass program failed to link"
    assert np.abs(near - bare).mean() > 2.0

    # Far blades: push the detail distance in so every chunk draws the
    # single-triangle blade.
    t.GRASS_LOD_START, t.GRASS_LOD_DISTANCE = 1.0, 2.0
    far = _render(context, t, eye=eye, target=target)
    assert np.abs(far - bare).mean() > 2.0


def test_block_terrain_draws_through_the_block_mesh_program(context):
    """'blocks' terrace mode draws CPU-built block meshes, not the heightfield.

    Regression: ``terrain_mesh.vert`` wrote ``PaintCoords`` without declaring
    it, so the block program never linked. ``update_and_render`` then fell back
    to the smooth heightfield (the look was silently wrong) and recompiled the
    failing program on every frame (~3x the terrain pass's CPU time).
    """
    white = glh._white_texture()
    blocks = _terrain(white)
    blocks.apply_appearance_preset('voxel_blocks')
    assert blocks.appearance.terrace_mode == 'blocks'
    image = _render(context, blocks)

    assert terrain_draw.gl_for(blocks).block_program, "terrain_mesh.vert + terrain.frag failed to link"
    drawn = [int(s) for s in blocks.drawn_slots]
    assert drawn, "no terrain chunk was drawn"
    # Independent of the renderer's own counter: the triangles drawn are the
    # vertex counts uploaded to the block VBOs, not a heightfield grid.
    block_triangles = sum(int(terrain_draw.gl_for(blocks)._block_count[s]) // 3 for s in drawn)
    assert block_triangles > 0
    assert blocks.total_triangles == block_triangles
    assert _ground(image).mean() > 0.2

    # The same ground drawn as a heightfield looks different: block walls.
    smooth = _terrain(white)
    smooth.apply_appearance_preset('voxel_blocks')
    smooth.set_appearance(terrace_mode='sharp')
    assert np.abs(_render(context, smooth) - image).mean() > 1.0


def test_a_terrain_program_that_fails_to_compile_is_not_retried_every_frame(
        context, monkeypatch):
    """A genuine compile error is reported once, then the frame goes on."""
    from engine import shaders
    from engine.renderer.core import terrain_gl as terrain_module

    broken = shaders.DEFAULT_SHADERS['terrain_mesh.vert'].replace(
        'void main() {', 'void main() { undeclared_identifier = 1.0;')
    monkeypatch.setitem(shaders.DEFAULT_SHADERS, 'terrain_mesh.vert', broken)
    compiles = []
    real_compile = terrain_module.compileShader

    def counting(source, kind):
        compiles.append(source)
        return real_compile(source, kind)

    monkeypatch.setattr(terrain_module, 'compileShader', counting)
    t = _terrain(glh._white_texture())
    t.apply_appearance_preset('voxel_blocks')
    _render(context, t, frames=5)
    assert not terrain_draw.gl_for(t).block_program
    # One compile attempt for the broken program, not one per frame.
    assert compiles.count(broken) == 1
