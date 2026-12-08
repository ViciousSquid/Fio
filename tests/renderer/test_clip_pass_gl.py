"""Clip brushes drawn see-through while editing, on a real GL context
(engine.renderer.core.clip_pass, through ``draw_clip_faces``).

A clip face is drawn at half opacity over what is behind it, from either
side, writing no depth; the GL state it changes is put back as found.
"""

import configparser

import glm
import numpy as np
import pytest

pytest.importorskip("PyQt5", reason="renderer tests need the production Qt/OpenGL runtime")
pytest.importorskip("OpenGL")

from engine.overlay_geometry import clip_triangles   # noqa: E402
from engine.renderer.core.clip_pass import ALPHA     # noqa: E402
from tests.helpers import gl as glh                  # noqa: E402

pytestmark = pytest.mark.gl

SIZE = 64
FACES = ('north', 'south', 'east', 'west', 'top', 'down')


def _config():
    config = configparser.ConfigParser()
    config.add_section("Renderer")
    config.set("Renderer", "lowpower_mode", "False")
    return config


@pytest.fixture(params=["Forward", "HD_High"])
def ctx(request):
    glh.reset_texture_cache()
    with glh.GLTestContext(SIZE, SIZE) as context:
        renderer = glh.make_renderer(_config(), name=request.param)
        try:
            yield context, renderer
        finally:
            renderer.cleanup()
            glh.reset_texture_cache()


def _wall():
    """A thin clip brush 200 x 200 across the view, at z = 0."""
    return {'pos': [0.0, 0.0, 0.0], 'size': [200.0, 200.0, 4.0],
            'textures': {face: 'clip.jpg' for face in FACES}}


def _matrices(eye_z):
    projection = glm.perspective(glm.radians(90.0), 1.0, 1.0, 5000.0)
    view = glm.lookAt(glm.vec3(0.0, 0.0, eye_z), glm.vec3(0.0), glm.vec3(0, 1, 0))
    return projection, view


def _frame(ctx, eye_z, both_sides=False):
    import OpenGL.GL as gl
    context, renderer = ctx
    context.bind()
    gl.glClearColor(0.0, 0.0, 0.0, 1.0)
    gl.glClear(gl.GL_COLOR_BUFFER_BIT | gl.GL_DEPTH_BUFFER_BIT)
    gl.glEnable(gl.GL_DEPTH_TEST)
    projection, view = _matrices(eye_z)
    vertices = clip_triangles([_wall()])
    assert vertices.shape[1] == 5 and len(vertices) % 3 == 0
    renderer.draw_clip_faces(projection, view, vertices, version=('wall', eye_z),
                             both_sides=both_sides)
    gl.glFinish()
    glh.no_gl_errors("clip pass")
    return context.read_pixels().astype(int)


@pytest.mark.parametrize('eye_z', [150.0, -150.0])
@pytest.mark.parametrize('both_sides', [False, True])
def test_a_clip_face_is_half_seen_from_either_side(ctx, eye_z, both_sides):
    pixels = _frame(ctx, eye_z, both_sides)
    centre = pixels[SIZE // 2, SIZE // 2, :3]
    # The clip texture's red (assets/textures/clip.jpg, about 204, 32, 32
    # away from its lettering) at ALPHA over black: the near face alone
    # (the far one culled, its lettering not doubled), or with both_sides
    # (the eye inside a clip brush) the thin brush's two faces in line, no
    # depth written between them: 1 - (1 - ALPHA)^2 of it.
    share = 1.0 - (1.0 - ALPHA) ** (2 if both_sides else 1)
    red = 204 * share
    assert abs(centre[0] - red) <= 12, centre
    assert centre[1] < centre[0] / 3 and centre[2] < centre[0] / 3, centre
    assert centre[0] < 200, centre                          # see-through
    corner = pixels[1, 1, :3]
    assert corner.max() <= 2                                # nothing outside


def test_triangles_are_wound_outward():
    rows = clip_triangles([_wall()])[:, :3].astype(np.float64)
    centre = rows.mean(axis=0)
    for a, b, c in rows.reshape(-1, 3, 3):
        normal = np.cross(b - a, c - a)
        assert np.dot(normal, (a + b + c) / 3 - centre) > 0


def test_the_pass_puts_back_the_state_it_found(ctx):
    import OpenGL.GL as gl
    context, renderer = ctx
    context.bind()
    for blend, cull, write in ((False, True, True), (True, False, False)):
        gl.glCullFace(gl.GL_FRONT)
        (gl.glEnable if blend else gl.glDisable)(gl.GL_BLEND)
        gl.glBlendFunc(gl.GL_ONE, gl.GL_ONE)
        (gl.glEnable if cull else gl.glDisable)(gl.GL_CULL_FACE)
        gl.glDepthMask(gl.GL_TRUE if write else gl.GL_FALSE)
        projection, view = _matrices(150.0)
        renderer.draw_clip_faces(projection, view, clip_triangles([_wall()]))
        assert bool(gl.glIsEnabled(gl.GL_BLEND)) is blend
        assert bool(gl.glIsEnabled(gl.GL_CULL_FACE)) is cull
        assert int(gl.glGetIntegerv(gl.GL_CULL_FACE_MODE)) == gl.GL_FRONT
        assert bool(gl.glGetBooleanv(gl.GL_DEPTH_WRITEMASK)) is write
        assert int(gl.glGetIntegerv(gl.GL_BLEND_SRC_RGB)) == gl.GL_ONE
        assert int(gl.glGetIntegerv(gl.GL_BLEND_DST_RGB)) == gl.GL_ONE


def test_no_depth_is_written(ctx):
    import OpenGL.GL as gl
    context, _renderer = ctx
    _frame(ctx, 150.0)
    depth = gl.glReadPixels(SIZE // 2, SIZE // 2, 1, 1, gl.GL_DEPTH_COMPONENT, gl.GL_FLOAT)
    assert float(np.asarray(depth).ravel()[0]) == pytest.approx(1.0)
