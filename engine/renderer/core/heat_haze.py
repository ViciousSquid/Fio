"""Heat haze: the shimmer over a FIRE Effect and where an explosion goes off.

Both bend what is behind them: each pixel they cover shows the frame a little
off from straight through. So a frame with any haze in it is copied once
(the glass pass's copy, ``_capture_glass_scene``), and then drawn over in at
most two instanced draws, whatever the number of fires and explosions:

* the explosions' haze, from the EXPLOSION rows already uploaded for the
  fireballs (``explosion_haze`` in engine/shaders.py; the vertex shader drops
  a row without haze, or whose haze has died away);
* every fire's column of rising haze, one row each (``heat_haze``), built
  here by NumPy alone, from fires near enough for it to show.

The copy is read through a sampler named ``sceneColor``, so an HD frame's
scene light is turned back into the display colour the program works in
(the HD renderer's classic-program conversion) and nothing changes where nothing bends.

Shared by the forward and HD renderers; GL state is put back as found.
"""

import ctypes
import time

import glm
import numpy as np
import OpenGL.GL as gl

from engine.effect_table import FAMILY_FIRE
from engine.entity_table import _CLOCK_ORIGIN
from engine.shaders import EXPLOSION_TIME_WRAP, HEAT_HAZE_FLOATS

from . import gl_state
from .raw_calls import buffer_sub_data, uniform_matrix4

#: Fires further than this (in the ground plane) from the camera have no
#: haze: it would be a few pixels moving a fraction of one.
HAZE_DISTANCE = 2400.0


def haze_rows(table, slots, camera_xz=None, distance=HAZE_DISTANCE):
    """The heat-haze rows (``HEAT_HAZE_FLOATS`` float32 each: the flame's
    centre, its seed, its width and height) of the live FIRE Effects among
    *slots* whose haze is on, nearer than *distance* to *camera_xz*.
    None when there are none."""
    if not len(slots):
        return None
    slots = slots[(table.effect_type[slots] == FAMILY_FIRE)
                  & table.effect_alive[slots] & table.effect_haze[slots]]
    if not len(slots):
        return None
    if camera_xz is not None:
        dx = table.pos[slots, 0] - camera_xz[0]
        dz = table.pos[slots, 2] - camera_xz[1]
        slots = slots[dx * dx + dz * dz < distance * distance]
        if not len(slots):
            return None
    rows = np.empty((len(slots), HEAT_HAZE_FLOATS), dtype=np.float32)
    rows[:, 0:3] = table.pos[slots]
    rows[:, 3] = table.effect_seed[slots]
    rows[:, 4:6] = table.sprite_size[slots]
    return rows


def _haze_vao(renderer, count):
    """The heat-haze VAO, its instance buffer grown to *count* rows."""
    if getattr(renderer, '_haze_vbo', None) is None:
        renderer._haze_vbo = int(gl.glGenBuffers(1))
        renderer._haze_capacity = 0
    if count > renderer._haze_capacity:
        capacity = max(count, 16, renderer._haze_capacity * 2)
        gl.glBindBuffer(gl.GL_ARRAY_BUFFER, renderer._haze_vbo)
        gl.glBufferData(gl.GL_ARRAY_BUFFER, capacity * HEAT_HAZE_FLOATS * 4,
                        None, gl.GL_DYNAMIC_DRAW)
        renderer._haze_capacity = capacity
    if getattr(renderer, '_haze_vao', None) is None:
        vao = int(gl.glGenVertexArrays(1))
        gl_state.glBindVertexArray(vao)
        gl.glBindBuffer(gl.GL_ARRAY_BUFFER, renderer._sprite_vbo)
        gl.glVertexAttribPointer(0, 2, gl.GL_FLOAT, gl.GL_FALSE, 0, None)
        gl.glEnableVertexAttribArray(0)
        gl.glBindBuffer(gl.GL_ARRAY_BUFFER, renderer._haze_vbo)
        stride = HEAT_HAZE_FLOATS * 4
        gl.glVertexAttribPointer(1, 4, gl.GL_FLOAT, gl.GL_FALSE, stride, ctypes.c_void_p(0))
        gl.glVertexAttribPointer(2, 2, gl.GL_FLOAT, gl.GL_FALSE, stride, ctypes.c_void_p(16))
        for location in (1, 2):
            gl.glEnableVertexAttribArray(location)
            gl.glVertexAttribDivisor(location, 1)
        gl_state.glBindVertexArray(0)
        renderer._haze_vao = vao
    return renderer._haze_vao


def release_heat_haze(renderer):
    """Free the heat-haze VAO and buffer (the renderer's GL teardown)."""
    vao = getattr(renderer, '_haze_vao', None)
    if vao:
        gl_state.glDeleteVertexArrays(1, [vao])
    vbo = getattr(renderer, '_haze_vbo', None)
    if vbo:
        gl.glDeleteBuffers(1, [vbo])
    renderer._haze_vao = None
    renderer._haze_vbo = None
    renderer._haze_capacity = 0


def _capture(renderer):
    """Copy the frame drawn so far for the haze to look through: the colour
    attachment of a target that has more (HD's normals and roughness beside
    it), over the target's own viewport. Its viewport, or None."""
    read_fbo = int(gl.glGetIntegerv(gl.GL_READ_FRAMEBUFFER_BINDING))
    read_buffer = int(gl.glGetIntegerv(gl.GL_READ_BUFFER)) if read_fbo else None
    if read_fbo:
        gl.glReadBuffer(gl.GL_COLOR_ATTACHMENT0)
    viewport = tuple(int(v) for v in gl.glGetIntegerv(gl.GL_VIEWPORT))
    frame_viewport = getattr(renderer, '_frame_viewport', None)
    renderer._frame_viewport = viewport
    try:
        captured = renderer._capture_glass_scene()
    finally:
        renderer._frame_viewport = frame_viewport
        if read_fbo:
            gl.glReadBuffer(read_buffer)
    return None if captured is None else viewport


def _use(renderer, name, projection, view, viewport, now):
    shader = renderer.shaders[name]
    uniforms = renderer.uniforms[name]
    gl_state.glUseProgram(shader)
    renderer._current_shader = shader
    uniform_matrix4(uniforms['projection'], glm.value_ptr(projection))
    uniform_matrix4(uniforms['view'], glm.value_ptr(view))
    gl_state.glUniform1f(uniforms['uTime'], now)
    gl_state.glUniform1i(uniforms['sceneColor'], renderer._glass_scene_texture_unit)
    gl_state.glUniform4f(uniforms['uViewport'], float(viewport[0]), float(viewport[1]),
                         float(max(viewport[2], 1)), float(max(viewport[3], 1)))


def draw_heat_haze(renderer, projection, view, explosions=None, hazes=None):
    """Draw the explosions' haze (*explosions*: the explosion VAO and its row
    count) and the fires' haze (*hazes*: :func:`haze_rows`) over one copy of the
    frame. Returns the instances drawn."""
    explosions = explosions if explosions and 'explosion_haze' in renderer.shaders else None
    if hazes is not None and (not len(hazes) or 'heat_haze' not in renderer.shaders):
        hazes = None
    if explosions is None and hazes is None:
        return 0
    prev_active_texture = gl.glGetIntegerv(gl.GL_ACTIVE_TEXTURE)
    viewport = _capture(renderer)
    if viewport is None:
        gl_state.glActiveTexture(prev_active_texture)
        return 0
    if hazes is not None:
        vao = _haze_vao(renderer, len(hazes))
        gl.glBindBuffer(gl.GL_ARRAY_BUFFER, renderer._haze_vbo)
        buffer_sub_data(gl.GL_ARRAY_BUFFER, 0, np.ascontiguousarray(hazes, dtype=np.float32))
    now = float((time.perf_counter() - _CLOCK_ORIGIN) % EXPLOSION_TIME_WRAP)

    blend_was = gl_state.is_enabled(gl.GL_BLEND)
    cull_was = gl_state.is_enabled(gl.GL_CULL_FACE)
    depth_test_was = gl_state.is_enabled(gl.GL_DEPTH_TEST)
    depth_mask_was = bool(gl.glGetBooleanv(gl.GL_DEPTH_WRITEMASK))
    blend_func = tuple(int(gl.glGetIntegerv(name)) for name in (
        gl.GL_BLEND_SRC_RGB, gl.GL_BLEND_DST_RGB,
        gl.GL_BLEND_SRC_ALPHA, gl.GL_BLEND_DST_ALPHA))
    gl_state.glEnable(gl.GL_BLEND)
    # Colour only: the frame's alpha is not this pass's (HD keeps each
    # surface's reflectance there).
    gl_state.glBlendFuncSeparate(gl.GL_SRC_ALPHA, gl.GL_ONE_MINUS_SRC_ALPHA,
                                 gl.GL_ZERO, gl.GL_ONE)
    gl_state.glDisable(gl.GL_CULL_FACE)
    gl_state.glEnable(gl.GL_DEPTH_TEST)
    gl_state.glDepthMask(gl.GL_FALSE)
    # Into the colour alone: a second attachment (HD's normals and
    # roughness) would be blended with what these shaders never write.
    draw_buffers = None
    if int(gl.glGetIntegerv(gl.GL_DRAW_FRAMEBUFFER_BINDING)):
        draw_buffers = []
        for k in range(int(gl.glGetIntegerv(gl.GL_MAX_DRAW_BUFFERS))):
            buf = int(gl.glGetIntegerv(gl.GL_DRAW_BUFFER0 + k))
            if buf == gl.GL_NONE:
                break
            draw_buffers.append(buf)
        gl.glDrawBuffers(1, [gl.GL_COLOR_ATTACHMENT0])
    drawn = 0
    try:
        if explosions is not None:
            _use(renderer, 'explosion_haze', projection, view, viewport, now)
            gl_state.glBindVertexArray(explosions[0])
            gl.glDrawArraysInstanced(gl.GL_TRIANGLE_STRIP, 0, 4, int(explosions[1]))
            renderer.render_stats.draw_calls += 1
            drawn += int(explosions[1])
        if hazes is not None:
            _use(renderer, 'heat_haze', projection, view, viewport, now)
            gl_state.glBindVertexArray(vao)
            gl.glDrawArraysInstanced(gl.GL_TRIANGLE_STRIP, 0, 4, len(hazes))
            renderer.render_stats.draw_calls += 1
            renderer.render_stats.batched_draws += 1
            drawn += len(hazes)
    finally:
        gl_state.glBindVertexArray(0)
        if draw_buffers:
            gl.glDrawBuffers(len(draw_buffers), draw_buffers)
        gl_state.glBlendFuncSeparate(*blend_func)
        if not blend_was:
            gl_state.glDisable(gl.GL_BLEND)
        if cull_was:
            gl_state.glEnable(gl.GL_CULL_FACE)
        if not depth_test_was:
            gl_state.glDisable(gl.GL_DEPTH_TEST)
        gl_state.glDepthMask(gl.GL_TRUE if depth_mask_was else gl.GL_FALSE)
        gl_state.glActiveTexture(prev_active_texture)
    return drawn
