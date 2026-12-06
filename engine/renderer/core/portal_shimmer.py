"""A portal's "Shimmer": its aperture's edges feathered into what is around
it (the Portal's ``shimmer`` property, off by default).

Both renderers draw portals before the world's brushes (forward/portals.py,
hd_high/portals.py), so when a portal's view is drawn there is nothing yet
around or behind it to blend into. Shimmer therefore runs once the opaque
world is finished: the portal pass only notes each shimmering aperture
(:func:`note`), and :func:`draw_pending` -- called by the renderer after its
opaque passes, before decals and anything blended -- copies the frame once
and lays a quad over each aperture that mirrors what is just outside its
nearest edge back across it, at an opacity of 1 on the edge falling to 0
inward. The view through the portal melts into the wall it is set in, or
into whatever is around a free-standing one. The quad is depth-tested at
the aperture's plane (as the portal's flattened depth is offset), so
anything standing in front of the portal still covers it.

Cost: a portal without shimmer pays one boolean read from its dense row; a
frame with no shimmering portal in view pays one empty-list test. A frame
with some pays one colour copy of the frame and, per aperture, one quad
whose fragments read the copy once (twice nowhere) and do a few ALU.

:data:`STYLE` picks one of the candidate looks while one is chosen
(:data:`STYLES`).
"""

import math
import time

import glm
import OpenGL.GL as gl

from engine.renderer.core import gl_state
from engine.renderer.core.raw_calls import uniform_matrix4

#: The candidate looks (temporary: one will be kept).
STYLES = {
    1: 'narrow linear feather (8%)',
    2: 'wide smoothstep feather (25%)',
    3: 'noisy heat-shimmer feather',
    4: 'rippling refracting edge',
    5: 'rim glow and feather',
}
#: Which of :data:`STYLES` is drawn.
STYLE = 2

#: glPolygonOffset of the quad: the portal's flattened depth's own
#: (PortalsMixin.PORTAL_FLATTEN_OFFSET), so it passes there and nowhere nearer.
_OFFSET = (-1.0, -4.0)

_VERT = """#version 330 core
layout(location = 0) in vec3 aPos;
uniform mat4 projection;
uniform mat4 view;
out vec2 vQ;
out vec3 vWorld;
void main() {
    // The aperture quad's corners in order round it: q from (-1,-1) to (1,1).
    int i = gl_VertexID;
    vQ = vec2((i == 1 || i == 2) ? 1.0 : -1.0, (i >= 2) ? 1.0 : -1.0);
    vWorld = aPos;
    gl_Position = projection * view * vec4(aPos, 1.0);
}"""

_FRAG = """#version 330 core
in vec2 vQ;
in vec3 vWorld;
out vec4 FragColor;
uniform sampler2D frame;
uniform vec4 viewport_rect;
uniform mat4 projection;
uniform mat4 view;
uniform vec3 axis_x;        // unit, along the aperture's first edge
uniform vec3 axis_y;        // unit, along its second
uniform vec2 half_size;     // world half width and height
uniform float time;
uniform int style;
uniform vec3 rim_color;

float hash(vec2 p) {
    p = fract(p * vec2(123.34, 456.21));
    p += dot(p, p + 45.32);
    return fract(p.x * p.y);
}

vec2 to_screen(vec3 p) {
    vec4 c = projection * view * vec4(p, 1.0);
    vec2 ndc = c.xy / max(c.w, 1e-4);
    return clamp(ndc * 0.5 + 0.5, vec2(0.0), vec2(1.0));
}

void main() {
    // World distance to each pair of edges, and to the nearest.
    vec2 dist = (1.0 - abs(vQ)) * half_size;
    bool on_x = dist.x < dist.y;
    float d = on_x ? dist.x : dist.y;
    vec3 out_dir = on_x ? axis_x * sign(vQ.x) : axis_y * sign(vQ.y);
    float along = on_x ? vQ.y * half_size.y : vQ.x * half_size.x;
    float hs = min(half_size.x, half_size.y);
    float t = d / max(hs, 1e-3);            // 0 on the edge, 1 in the middle
    float a = 0.0;                          // how much of the surroundings shows
    float reach = 2.0 * d + 2.0;            // mirrored across the edge
    vec3 bend = vec3(0.0);
    vec3 glow = vec3(0.0);
    if (style == 1) {
        a = 1.0 - clamp(t / 0.08, 0.0, 1.0);
    } else if (style == 2) {
        a = 1.0 - smoothstep(0.0, 0.25, t);
    } else if (style == 3) {
        float band = 0.18;
        float cell = hash(floor(vec2(along, d) * 0.35) + vec2(17.13, 31.71)
                          + floor(time * 20.0));
        float drift = hash(floor(vec2(along * 0.08, time * 5.0)) + vec2(5.3, 9.1));
        float edge = clamp(t / band + (drift - 0.5) * 0.4, 0.0, 1.0);
        a = (edge < 1.0) ? step(cell + 1e-3, 1.0 - edge) : 0.0;
        a = max(a * (1.0 - edge * 0.4), 1.0 - smoothstep(0.0, band * 0.3, t));
    } else if (style == 4) {
        float wob = sin(along * 0.08 + time * 3.0) * 0.05
                  + sin(along * 0.21 - time * 4.7) * 0.03;
        // The edge itself never moves: the ripple grows inward from it.
        float tt = t + wob * smoothstep(0.0, 0.08, t);
        a = 1.0 - smoothstep(0.03, 0.24, tt);
        // Refraction: the surroundings bent a little along the edge.
        vec3 tangent = on_x ? axis_y : axis_x;
        float k = (1.0 - smoothstep(0.0, 0.3, t)) * hs * 0.1;
        bend = tangent * sin(along * 0.1 + d * 0.3 + time * 2.6) * k;
    } else {
        a = 1.0 - smoothstep(0.0, 0.22, t);
        float g = 1.0 - smoothstep(0.0, 0.06, abs(t - 0.05));
        glow = rim_color * g * g * 0.35;
    }
    if (a <= 0.0 && style != 5) discard;
    vec3 around = texture(frame, to_screen(vWorld + out_dir * reach + bend)).rgb;
    // Premultiplied: the surroundings at a over the view, plus any glow.
    FragColor = vec4(around * a + glow, a);
}"""


def note(renderer, corners, colour):
    """The portal pass drew a shimmering aperture at *corners*: feather it
    once the world around it is drawn (:func:`draw_pending`)."""
    pending = getattr(renderer, '_shimmer_pending', None)
    if pending is None:
        pending = renderer._shimmer_pending = []
    pending.append((corners, tuple(float(v) for v in colour)))


class _Program:
    __slots__ = ('program', 'locs', 'failed')

    def __init__(self):
        self.program = None
        self.locs = None
        self.failed = False


def _program(renderer):
    prog = getattr(renderer, '_shimmer_program', None)
    if prog is None:
        prog = renderer._shimmer_program = _Program()
    if prog.program is None and not prog.failed:
        try:
            prog.program = renderer.shader_loader.compile_from_source(_VERT, _FRAG)
        except Exception as exc:          # a driver that refuses it: no shimmer
            print(f"[Portal] shimmer shader compile error: {exc}")
            prog.failed = True
            return None
        prog.locs = {name: gl.glGetUniformLocation(prog.program, name) for name in
                     ('projection', 'view', 'frame', 'viewport_rect', 'axis_x', 'axis_y',
                      'half_size', 'time', 'style', 'rim_color')}
    return prog if prog.program is not None else None


def draw_pending(renderer, projection, view):
    """Feather every aperture the portal pass noted this frame, over the
    opaque world now drawn. Nothing noted: nothing done."""
    pending = getattr(renderer, '_shimmer_pending', None)
    if not pending:
        return
    renderer._shimmer_pending = []
    prog = _program(renderer)
    if prog is None:
        return
    viewport = renderer._capture_behind_portal()
    if viewport is None:
        return
    locs = prog.locs
    proj_ptr = glm.value_ptr(projection)
    view_ptr = glm.value_ptr(view)
    depth_test = gl_state.is_enabled(gl.GL_DEPTH_TEST)
    gl_state.glEnable(gl.GL_DEPTH_TEST)
    gl_state.glDepthFunc(gl.GL_LEQUAL)
    gl_state.glDepthMask(gl.GL_FALSE)
    gl_state.glDisable(gl.GL_CULL_FACE)
    gl_state.glEnable(gl.GL_POLYGON_OFFSET_FILL)
    gl.glPolygonOffset(*_OFFSET)
    gl_state.glEnable(gl.GL_BLEND)
    gl_state.glBlendFunc(gl.GL_ONE, gl.GL_ONE_MINUS_SRC_ALPHA)
    gl_state.glUseProgram(prog.program)
    uniform_matrix4(locs['projection'], proj_ptr)
    uniform_matrix4(locs['view'], view_ptr)
    gl_state.glActiveTexture(gl.GL_TEXTURE0)
    gl_state.glBindTexture(gl.GL_TEXTURE_2D, renderer._portal_behind_texture)
    gl_state.glUniform1i(locs['frame'], 0)
    gl_state.glUniform4f(locs['viewport_rect'], *(float(v) for v in viewport))
    gl.glUniform1f(locs['time'], float(time.monotonic() % 3600.0))
    gl.glUniform1i(locs['style'], int(STYLE))
    gl_state.glBindVertexArray(renderer._portal_quad_vao)
    for corners, colour in pending:
        c = [tuple(float(v) for v in p) for p in corners]
        ex = tuple(b - a for a, b in zip(c[0], c[1]))
        ey = tuple(b - a for a, b in zip(c[0], c[3]))
        w, h = math.hypot(*ex), math.hypot(*ey)
        if w <= 1e-6 or h <= 1e-6:
            continue
        gl.glUniform3f(locs['axis_x'], *(v / w for v in ex))
        gl.glUniform3f(locs['axis_y'], *(v / h for v in ey))
        gl.glUniform2f(locs['half_size'], 0.5 * w, 0.5 * h)
        gl.glUniform3f(locs['rim_color'], *colour)
        renderer._portal_upload_quad(corners)
        gl.glDrawArrays(gl.GL_TRIANGLE_FAN, 0, 4)
    gl_state.glBindTexture(gl.GL_TEXTURE_2D, 0)
    gl_state.glBindVertexArray(0)
    gl.glPolygonOffset(0.0, 0.0)
    gl_state.glDisable(gl.GL_POLYGON_OFFSET_FILL)
    gl_state.glBlendFunc(gl.GL_SRC_ALPHA, gl.GL_ONE_MINUS_SRC_ALPHA)
    gl_state.glDisable(gl.GL_BLEND)
    gl_state.glDepthMask(gl.GL_TRUE)
    gl_state.glDepthFunc(gl.GL_LESS)
    if not depth_test:
        gl_state.glDisable(gl.GL_DEPTH_TEST)
