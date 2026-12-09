"""A portal's Shimmer on a real GL context (engine.renderer.core.portal_shimmer).

It puts back the GL state it changes (the sprites and fire effects after it
draw blended with depth writes off as the renderer left them), it is drawn
at the portal's fade, and in HD it composites the frame's own scene values:
the copy it reads keeps them unclipped and its output is not run through
the display-to-scene rewrite.
"""

import configparser

import glm
import numpy as np
import pytest

pytest.importorskip("PyQt5", reason="renderer tests need the production Qt/OpenGL runtime")
pytest.importorskip("OpenGL")

from engine.entity_table import SHIMMER_FEATHER, SHIMMER_RIM   # noqa: E402
from engine.renderer.core import portal_shimmer               # noqa: E402
from tests.helpers import gl as glh                           # noqa: E402

pytestmark = pytest.mark.gl

SIZE = 64
#: The aperture: a 200 x 200 square facing +z at the origin; the camera
#: 150 in front of it with a 90 degree view sees it fill the middle.
QUAD = [(-100.0, -100.0, 0.0), (100.0, -100.0, 0.0),
        (100.0, 100.0, 0.0), (-100.0, 100.0, 0.0)]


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
        renderer._init_portal_gl()
        try:
            yield context, renderer
        finally:
            renderer.cleanup()
            glh.reset_texture_cache()


def _matrices():
    projection = glm.perspective(glm.radians(90.0), 1.0, 1.0, 5000.0)
    view = glm.lookAt(glm.vec3(0.0, 0.0, 150.0), glm.vec3(0.0), glm.vec3(0, 1, 0))
    return projection, view


def _flat(renderer, corners, rgb):
    """Fill *corners* with *rgb*, writing no depth (the rim program)."""
    import OpenGL.GL as gl
    projection, view = _matrices()
    renderer._portal_upload_quad(corners)
    gl.glUseProgram(renderer._portal_rim_shader)
    gl.glUniformMatrix4fv(renderer._portal_rim_proj_loc, 1, gl.GL_FALSE, glm.value_ptr(projection))
    gl.glUniformMatrix4fv(renderer._portal_rim_view_loc, 1, gl.GL_FALSE, glm.value_ptr(view))
    gl.glUniform4f(renderer._portal_rim_color_loc, *rgb, 1.0)
    gl.glBindVertexArray(renderer._portal_quad_vao)
    gl.glDrawArrays(gl.GL_TRIANGLE_FAN, 0, 4)


def _shimmer_frame(ctx, fade):
    """Red all round, the view through the aperture blue; one Feather noted
    at *fade* and drawn. Returns the pixels."""
    import OpenGL.GL as gl
    context, renderer = ctx
    context.bind()
    gl.glClearColor(1.0, 0.0, 0.0, 1.0)
    gl.glClear(gl.GL_COLOR_BUFFER_BIT | gl.GL_DEPTH_BUFFER_BIT | gl.GL_STENCIL_BUFFER_BIT)
    gl.glDisable(gl.GL_DEPTH_TEST)
    gl.glDisable(gl.GL_BLEND)
    _flat(renderer, QUAD, (0.0, 0.0, 1.0))
    gl.glEnable(gl.GL_DEPTH_TEST)
    renderer._frame_viewport = (0, 0, SIZE, SIZE)
    portal_shimmer.note(renderer, QUAD, (1.0, 1.0, 1.0), SHIMMER_FEATHER, False, fade)
    projection, view = _matrices()
    portal_shimmer.draw_pending(renderer, projection, view)
    gl.glFinish()
    return context.read_pixels().astype(int)


def _edge_pixel(pixels):
    """A pixel just inside the aperture's left edge, half way up."""
    # The aperture spans the middle two thirds of the frame (100 / 150).
    left = int(round(SIZE * (0.5 - 0.5 * 100.0 / 150.0)))
    return pixels[SIZE // 2, left + 1, :3]


def test_shimmer_puts_back_the_blending_and_depth_writes_it_found(ctx):
    import OpenGL.GL as gl
    context, renderer = ctx
    context.bind()
    renderer._frame_viewport = (0, 0, SIZE, SIZE)
    # As both renderers enter it: blended, depth writes off.
    gl.glEnable(gl.GL_DEPTH_TEST)
    gl.glEnable(gl.GL_BLEND)
    gl.glBlendFunc(gl.GL_SRC_ALPHA, gl.GL_ONE_MINUS_SRC_ALPHA)
    gl.glDepthMask(gl.GL_FALSE)
    gl.glEnable(gl.GL_CULL_FACE)
    portal_shimmer.note(renderer, QUAD, (1.0, 1.0, 1.0), SHIMMER_FEATHER, True)
    projection, view = _matrices()
    portal_shimmer.draw_pending(renderer, projection, view)
    assert renderer._shimmer_program.program        # it did draw
    assert gl.glIsEnabled(gl.GL_BLEND)
    assert not gl.glGetBooleanv(gl.GL_DEPTH_WRITEMASK)
    assert gl.glIsEnabled(gl.GL_CULL_FACE)
    assert int(gl.glGetIntegerv(gl.GL_BLEND_SRC_RGB)) == gl.GL_SRC_ALPHA
    assert int(gl.glGetIntegerv(gl.GL_BLEND_DST_RGB)) == gl.GL_ONE_MINUS_SRC_ALPHA

    # And what it found off stays off.
    gl.glDisable(gl.GL_BLEND)
    gl.glDepthMask(gl.GL_TRUE)
    gl.glDisable(gl.GL_CULL_FACE)
    portal_shimmer.note(renderer, QUAD, (1.0, 1.0, 1.0), SHIMMER_FEATHER, True)
    portal_shimmer.draw_pending(renderer, projection, view)
    assert not gl.glIsEnabled(gl.GL_BLEND)
    assert gl.glGetBooleanv(gl.GL_DEPTH_WRITEMASK)
    assert not gl.glIsEnabled(gl.GL_CULL_FACE)


def test_shimmer_is_drawn_at_the_portals_fade(ctx):
    full = _edge_pixel(_shimmer_frame(ctx, 1.0))
    half = _edge_pixel(_shimmer_frame(ctx, 0.5))
    gone = _edge_pixel(_shimmer_frame(ctx, 0.0))
    # At full strength the edge shows the red around it; faded out, only
    # the view (blue); half way, half of what full strength adds.
    assert full[0] > 150 and full[2] < 105, full
    assert gone[0] <= 2 and gone[2] >= 253, gone
    assert abs(half[0] - full[0] / 2.0) <= 3, (half, full)
    assert abs(half[2] - (255 - (255 - full[2]) / 2.0)) <= 3, (half, full)


@pytest.fixture
def hd():
    glh.reset_texture_cache()
    with glh.GLTestContext(SIZE, SIZE) as context:
        renderer = glh.make_renderer(_config(), name="HD_High")
        renderer._init_portal_gl()
        try:
            yield context, renderer
        finally:
            renderer.cleanup()
            glh.reset_texture_cache()


def test_hd_shimmer_writes_the_frames_own_values(hd):
    _context, renderer = hd
    assert renderer.surface_shading
    # The portal fade's program and the shimmer's both put the frame's own
    # pixels back: neither is rewritten from display colours to scene ones.
    assert renderer._hd_fragment_source(portal_shimmer._FRAG) == portal_shimmer._FRAG


def test_hd_rim_colour_is_handed_over_as_a_scene_value(hd):
    from engine.renderer.hd_high import hdr
    _context, renderer = hd
    colour = (1.0, 0.5, 0.25)
    renderer._hdr_state = (False, 2.0)
    assert renderer._shimmer_colour(colour, SHIMMER_RIM) == colour
    renderer._hdr_state = (True, 2.0)
    assert renderer._shimmer_colour(colour, SHIMMER_FEATHER) == colour
    expected = [c ** (1.0 / 2.2) for c in hdr.display_to_scene(colour, 2.0)]
    assert np.allclose(renderer._shimmer_colour(colour, SHIMMER_RIM), expected)


def test_hd_capture_of_a_float_frame_keeps_its_bright_values(hd):
    import OpenGL.GL as gl
    context, renderer = hd
    context.bind()
    tex = int(gl.glGenTextures(1))
    fbo = int(gl.glGenFramebuffers(1))
    try:
        gl.glBindTexture(gl.GL_TEXTURE_2D, tex)
        gl.glTexImage2D(gl.GL_TEXTURE_2D, 0, gl.GL_RGBA16F, SIZE, SIZE, 0,
                        gl.GL_RGBA, gl.GL_FLOAT, None)
        gl.glBindFramebuffer(gl.GL_FRAMEBUFFER, fbo)
        gl.glFramebufferTexture2D(gl.GL_FRAMEBUFFER, gl.GL_COLOR_ATTACHMENT0,
                                  gl.GL_TEXTURE_2D, tex, 0)
        gl.glReadBuffer(gl.GL_COLOR_ATTACHMENT0)
        gl.glDrawBuffer(gl.GL_COLOR_ATTACHMENT0)
        assert gl.glCheckFramebufferStatus(gl.GL_FRAMEBUFFER) == gl.GL_FRAMEBUFFER_COMPLETE
        gl.glViewport(0, 0, SIZE, SIZE)
        gl.glClearColor(4.0, 0.5, 0.0, 1.0)
        gl.glClear(gl.GL_COLOR_BUFFER_BIT)
        renderer._frame_viewport = (0, 0, SIZE, SIZE)
        assert renderer._capture_behind_portal() == (0, 0, SIZE, SIZE)
        gl.glBindTexture(gl.GL_TEXTURE_2D, renderer._portal_behind_texture)
        internal = int(gl.glGetTexLevelParameteriv(gl.GL_TEXTURE_2D, 0,
                                                   gl.GL_TEXTURE_INTERNAL_FORMAT))
        data = np.asarray(gl.glGetTexImage(gl.GL_TEXTURE_2D, 0, gl.GL_RGBA, gl.GL_FLOAT),
                          dtype=np.float32).reshape(SIZE, SIZE, 4)
        # Half floats as asked; Apple's software renderer keeps them as full
        # floats. Either holds a value above 1, which is what this is about.
        assert internal in (gl.GL_RGBA16F, gl.GL_RGBA32F)
        assert abs(float(data[SIZE // 2, SIZE // 2, 0]) - 4.0) < 1e-2
    finally:
        gl.glBindTexture(gl.GL_TEXTURE_2D, 0)
        context.bind()
        gl.glDeleteFramebuffers(1, [fbo])
        gl.glDeleteTextures([tex])
