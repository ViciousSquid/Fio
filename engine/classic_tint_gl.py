"""Classic's sky-cycle grade: the frame multiplied by a colour.

A map's sky cycle can give each time of day a Classic tint
(engine.sky_cycle, a keyframe's ``classic``): warm amber at golden hour, a
cool blue at night. Classic has no grading of its own, so the view draws
this after the scene, as GUI screens are drawn (engine.gui_surface_gl): one
full-screen triangle whose colour multiplies what is there (blend
``DST_COLOR, ZERO``). It leaves the renderer -- Classic's locked shaders
included -- untouched, and is drawn only while a tint is set: a frame
without one is exactly what it was.

Created lazily on first use; any GL error disables it for the session.
"""

from __future__ import annotations

_VERT = """#version 330 core
void main() {
    vec2 p = vec2((gl_VertexID << 1) & 2, gl_VertexID & 2);
    gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}
"""

_FRAG = """#version 330 core
uniform vec3 tint;
out vec4 frag;
void main() {
    frag = vec4(tint, 1.0);
}
"""


class ClassicTint:
    """Multiplies the bound framebuffer by a colour."""

    def __init__(self):
        self._ok = None            # None untried, True ready, False disabled
        self._prog = 0
        self._vao = 0
        self._tint = -1

    def _init_gl(self):
        from OpenGL import GL as gl

        def compile_shader(source, kind):
            shader = gl.glCreateShader(kind)
            gl.glShaderSource(shader, source)
            gl.glCompileShader(shader)
            if not gl.glGetShaderiv(shader, gl.GL_COMPILE_STATUS):
                raise RuntimeError(gl.glGetShaderInfoLog(shader))
            return shader

        vert = compile_shader(_VERT, gl.GL_VERTEX_SHADER)
        frag = compile_shader(_FRAG, gl.GL_FRAGMENT_SHADER)
        prog = gl.glCreateProgram()
        gl.glAttachShader(prog, vert)
        gl.glAttachShader(prog, frag)
        gl.glLinkProgram(prog)
        if not gl.glGetProgramiv(prog, gl.GL_LINK_STATUS):
            raise RuntimeError(gl.glGetProgramInfoLog(prog))
        gl.glDeleteShader(vert)
        gl.glDeleteShader(frag)
        self._prog = prog
        self._tint = gl.glGetUniformLocation(prog, 'tint')
        self._vao = gl.glGenVertexArrays(1)
        return True

    def draw(self, tint):
        """Multiply the frame by *tint* (r, g, b, 0..1)."""
        if self._ok is False or tint is None:
            return
        from OpenGL import GL as gl
        from engine.renderer.core import gl_state
        try:
            if self._ok is None:
                self._ok = self._init_gl()
            gl_state.glUseProgram(self._prog)
            gl.glUniform3f(self._tint, float(tint[0]), float(tint[1]), float(tint[2]))
            gl_state.glDisable(gl.GL_DEPTH_TEST)
            gl_state.glDepthMask(gl.GL_FALSE)
            gl_state.glDisable(gl.GL_CULL_FACE)
            gl_state.glEnable(gl.GL_BLEND)
            gl_state.glBlendFunc(gl.GL_DST_COLOR, gl.GL_ZERO)
            gl_state.glBindVertexArray(self._vao)
            gl.glDrawArrays(gl.GL_TRIANGLES, 0, 3)
            gl_state.glBindVertexArray(0)
            gl_state.glBlendFunc(gl.GL_SRC_ALPHA, gl.GL_ONE_MINUS_SRC_ALPHA)
            gl_state.glDisable(gl.GL_BLEND)
            gl_state.glDepthMask(gl.GL_TRUE)
            gl_state.glEnable(gl.GL_DEPTH_TEST)
            gl_state.glUseProgram(0)
        except Exception as exc:
            print(f'[Classic tint] disabled: {exc}')
            self._ok = False
