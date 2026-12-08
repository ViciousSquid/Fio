"""Clip brushes, drawn see-through while editing.

A clip brush (``engine.brush_faces.is_clip``: the clip texture on every face)
is solid and invisible in Play. While editing it is drawn by this pass alone
-- never by a brush pass (``render_table.CLASS_CLIP`` keeps it out of them) --
textured with the clip texture at :data:`ALPHA`, depth-tested and writing no
depth, the faces toward the eye (every face when the eye is inside one):
what is inside or behind it, the model a Prop's collision pieces wrap
included, shows through.

The host hands over world-space triangles with their texture coordinates,
``(n, 5)`` float32 rows ``x, y, z, u, v`` three per triangle
(:func:`engine.overlay_geometry.clip_triangles`), and a version: the upload
is skipped while the version is unchanged.
"""

from __future__ import annotations

import ctypes

import numpy as np
import OpenGL.GL as gl

from . import gl_state

#: How opaque a clip face is drawn.
ALPHA = 0.5
#: The texture, from the textures folder.
TEXTURE = 'tools/clip.jpg'                 # engine.tool_textures.CLIP

_VERT = """#version 330 core
layout(location = 0) in vec3 position;
layout(location = 1) in vec2 texcoord;
uniform mat4 projection;
uniform mat4 view;
out vec2 uv;
void main() {
    uv = texcoord;
    gl_Position = projection * view * vec4(position, 1.0);
}"""

_FRAG = """#version 330 core
in vec2 uv;
uniform sampler2D clipTexture;
uniform float alpha;
out vec4 frag;
void main() {
    frag = vec4(texture(clipTexture, uv).rgb, alpha);
}"""


class ClipPass:
    """The program, buffer and upload state of the clip overlay."""

    def __init__(self):
        self.program = None
        self.locations = {}
        self.vao = None
        self.vbo = None
        self.count = 0
        self.version = None
        self.failed = False

    def _ensure(self, renderer):
        if self.program is not None or self.failed:
            return self.program is not None
        try:
            self.program = renderer.shader_loader.compile_from_source(_VERT, _FRAG)
        except Exception as exc:                 # reported once; nothing drawn
            print(f"[Renderer] Clip overlay unavailable: {exc}")
            self.failed = True
            return False
        for name in ('projection', 'view', 'clipTexture', 'alpha'):
            self.locations[name] = gl.glGetUniformLocation(self.program, name)
        self.vao = gl.glGenVertexArrays(1)
        self.vbo = gl.glGenBuffers(1)
        gl_state.glBindVertexArray(self.vao)
        gl.glBindBuffer(gl.GL_ARRAY_BUFFER, self.vbo)
        stride = 5 * 4
        gl.glVertexAttribPointer(0, 3, gl.GL_FLOAT, gl.GL_FALSE, stride, None)
        gl.glEnableVertexAttribArray(0)
        gl.glVertexAttribPointer(1, 2, gl.GL_FLOAT, gl.GL_FALSE, stride, ctypes.c_void_p(12))
        gl.glEnableVertexAttribArray(1)
        gl_state.glBindVertexArray(0)
        return True

    def draw(self, renderer, projection, view, vertices, version=None,
             both_sides=False, alpha=None):
        """Draw *vertices* (``(n, 5)`` float32, see the module notes): the
        faces toward the eye alone -- one see-through layer, its lettering
        not doubled by the far side's -- or, with *both_sides* (the eye in
        a clip brush, which then shows only its far side), every face."""
        if vertices is None or not len(vertices):
            return
        if not self._ensure(renderer):
            return
        if version is None or version != self.version:
            data = np.ascontiguousarray(vertices, dtype=np.float32)
            gl.glBindBuffer(gl.GL_ARRAY_BUFFER, self.vbo)
            gl.glBufferData(gl.GL_ARRAY_BUFFER, data.nbytes, data, gl.GL_DYNAMIC_DRAW)
            self.count = len(data)
            self.version = version
        import glm
        from .raw_calls import uniform_matrix4
        texture = renderer.load_texture(TEXTURE, 'textures')
        gl_state.glUseProgram(self.program)
        uniform_matrix4(self.locations['projection'], glm.value_ptr(projection))
        uniform_matrix4(self.locations['view'], glm.value_ptr(view))
        gl_state.glActiveTexture(gl.GL_TEXTURE0)
        gl_state.glBindTexture(gl.GL_TEXTURE_2D, texture)
        gl_state.glUniform1i(self.locations['clipTexture'], 0)
        gl_state.glUniform1f(self.locations['alpha'],
                             ALPHA if alpha is None else float(alpha))
        # What it changes is put back as it found it, for what draws after.
        blending = bool(gl_state.is_enabled(gl.GL_BLEND))
        blend = gl_state.blend_func()
        culling = bool(gl_state.is_enabled(gl.GL_CULL_FACE))
        writing = bool(gl_state.depth_mask())
        gl_state.glEnable(gl.GL_BLEND)
        gl_state.glBlendFunc(gl.GL_SRC_ALPHA, gl.GL_ONE_MINUS_SRC_ALPHA)
        cull_mode = int(gl.glGetIntegerv(gl.GL_CULL_FACE_MODE))
        front = int(gl.glGetIntegerv(gl.GL_FRONT_FACE))
        if both_sides:
            gl_state.glDisable(gl.GL_CULL_FACE)
        else:
            gl_state.glEnable(gl.GL_CULL_FACE)
            gl_state.glCullFace(gl.GL_BACK)
            gl.glFrontFace(gl.GL_CCW)
        gl_state.glDepthMask(False)
        gl_state.glBindVertexArray(self.vao)
        gl.glDrawArrays(gl.GL_TRIANGLES, 0, self.count)
        gl_state.glBindVertexArray(0)
        gl_state.glDepthMask(writing)
        gl_state.glCullFace(cull_mode)
        gl.glFrontFace(front)
        if culling:
            gl_state.glEnable(gl.GL_CULL_FACE)
        else:
            gl_state.glDisable(gl.GL_CULL_FACE)
        gl_state.glBlendFuncSeparate(*blend)
        if not blending:
            gl_state.glDisable(gl.GL_BLEND)
        gl_state.glUseProgram(0)
