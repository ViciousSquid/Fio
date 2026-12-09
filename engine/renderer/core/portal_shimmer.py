"""A portal's "Shimmer": its aperture's edges feathered into what is around
it (the Portal's ``shimmer`` property, Feather by default).

Both renderers draw portals before the world's brushes (each one's
portals.py), so when a portal's view is drawn there is nothing yet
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

Two looks (the property's choices, ``entity_table.SHIMMER_CHOICES``):
``feather``, a wide smoothstep fade, and ``rim``, the same fade with a faint
rim of the portal's colour (its ``color`` property) along the edge.

With ``shimmer_pulse`` a feathered edge lives: its width breathes slowly,
and flickers -- quick, uneven, and different along the edge, like a
flame's (Feather only: a Rim stays still). The fade's strength still comes from one quad per
aperture; the motion is a few more ALU in it, on the renderers' own clock.
"""

import math
import time

import glm
import OpenGL.GL as gl

from engine.entity_table import (_CLOCK_ORIGIN, SHIMMER_FEATHER as FEATHER,  # noqa: F401
                                 SHIMMER_RIM as RIM)
from engine.renderer.core import gl_state
from engine.renderer.core.raw_calls import uniform_matrix4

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
// The copy of the frame (the picture a fading portal is laid over, the
// same texture): what is drawn here is that frame's own pixels.
uniform sampler2D behind;
uniform vec4 viewport_rect;
uniform mat4 projection;
uniform mat4 view;
uniform vec3 axis_x;        // unit, along the aperture's first edge
uniform vec3 axis_y;        // unit, along its second
uniform vec2 half_size;     // world half width and height
uniform int style;
uniform vec3 rim_color;
uniform float pulse;        // 1: the edge pulses and flickers, 0: still
uniform float time;
uniform float fade;         // the portal's own fade: 1 shown, towards 0 going

float hash(vec2 p) {
    p = fract(p * vec2(123.34, 456.21));
    p += dot(p, p + 45.32);
    return fract(p.x * p.y);
}

// Smooth value noise: 0..1, changing smoothly in both coordinates.
float noise(vec2 p) {
    vec2 i = floor(p), f = fract(p);
    f = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash(i), hash(i + vec2(1.0, 0.0)), f.x),
               mix(hash(i + vec2(0.0, 1.0)), hash(i + vec2(1.0, 1.0)), f.x), f.y);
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
    float hs = min(half_size.x, half_size.y);
    float t = d / max(hs, 1e-3);            // 0 on the edge, 1 in the middle
    // Pulse and flicker: a slow breath for the whole edge, times a quick,
    // uneven flicker that differs along it (in world units, so a big
    // portal flickers in as many places per metre as a small one).
    float width = 1.0;
    if (pulse > 0.5) {
        float along = on_x ? vQ.y * half_size.y : vQ.x * half_size.x;
        float breath = 0.5 + 0.5 * sin(time * 3.4);
        float flick = noise(vec2(along * 0.045 + (on_x ? 0.0 : 37.0), time * 9.0)) * 0.65
                    + noise(vec2(along * 0.11, time * 23.0)) * 0.35;
        width = (0.7 + 0.45 * breath) * (0.75 + 0.5 * flick);
    }
    // How much of the surroundings shows: all of it on the edge, fading
    // to none a quarter of the way in.
    float a = 1.0 - smoothstep(0.0, 0.25 * width, t);
    float reach = 2.0 * d + 2.0;            // mirrored across the edge
    vec3 glow = vec3(0.0);
    if (style == 2) {                       // rim
        a = 1.0 - smoothstep(0.0, 0.22, t);
        float g = 1.0 - smoothstep(0.0, 0.06, abs(t - 0.05));
        glow = rim_color * g * g * 0.35;
    }
    if (a <= 0.0) discard;             // (the rim lies inside the fade)
    vec3 around = texture(behind, to_screen(vWorld + out_dir * reach)).rgb;
    // Premultiplied: the surroundings at a over the view, plus any glow,
    // all of it at the portal's fade (the view is drawn at that opacity).
    FragColor = vec4(around * a + glow, a) * fade;
}"""


def note(renderer, corners, colour, style, pulse=False, fade=1.0):
    """The portal pass drew a shimmering aperture at *corners* (*style*:
    :data:`FEATHER` or :data:`RIM`; *pulse*: a feathered edge pulses and
    flickers; *fade*: the portal's opacity, its fade and distance fade):
    feather it once the world around it is drawn (:func:`draw_pending`)."""
    pending = getattr(renderer, '_shimmer_pending', None)
    if pending is None:
        pending = renderer._shimmer_pending = []
    pending.append((corners, tuple(float(v) for v in colour), int(style),
                    bool(pulse) and int(style) == FEATHER,
                    max(0.0, min(1.0, float(fade)))))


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
                     ('projection', 'view', 'behind', 'viewport_rect', 'axis_x', 'axis_y',
                      'half_size', 'style', 'rim_color', 'pulse', 'time', 'fade')}
    return prog if prog.program is not None else None


def release(renderer):
    """Free the shimmer's program (the renderer's GL teardown); it is
    compiled again if a renderer that is drawing again needs it."""
    prog = getattr(renderer, '_shimmer_program', None)
    if prog is not None and prog.program:
        gl_state.glDeleteProgram(prog.program)
    renderer._shimmer_program = None
    renderer._shimmer_pending = []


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
    # Everything this pass changes is put back as it was: the passes after
    # it (decals, effects, sprites) draw blended with depth writes off as
    # the renderer left them, and set none of that themselves.
    depth_test = gl_state.is_enabled(gl.GL_DEPTH_TEST)
    depth_write = gl_state.depth_mask()
    blend = gl_state.is_enabled(gl.GL_BLEND)
    blend_func = gl_state.blend_func()
    cull = gl_state.is_enabled(gl.GL_CULL_FACE)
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
    gl_state.glUniform1i(locs['behind'], 0)
    gl_state.glUniform4f(locs['viewport_rect'], *(float(v) for v in viewport))
    gl_state.glBindVertexArray(renderer._portal_quad_vao)
    gl.glUniform1f(locs['time'], float((time.perf_counter() - _CLOCK_ORIGIN) % 3600.0))
    for corners, colour, style, pulse, fade in pending:
        c = [tuple(float(v) for v in p) for p in corners]
        ex = tuple(b - a for a, b in zip(c[0], c[1]))
        ey = tuple(b - a for a, b in zip(c[0], c[3]))
        w, h = math.hypot(*ex), math.hypot(*ey)
        if w <= 1e-6 or h <= 1e-6:
            continue
        gl.glUniform3f(locs['axis_x'], *(v / w for v in ex))
        gl.glUniform3f(locs['axis_y'], *(v / h for v in ey))
        gl.glUniform2f(locs['half_size'], 0.5 * w, 0.5 * h)
        gl.glUniform1i(locs['style'], style)
        gl.glUniform1f(locs['pulse'], 1.0 if pulse else 0.0)
        gl.glUniform3f(locs['rim_color'], *colour)
        gl.glUniform1f(locs['fade'], fade)
        renderer._portal_upload_quad(corners)
        gl.glDrawArrays(gl.GL_TRIANGLE_FAN, 0, 4)
    gl_state.glBindTexture(gl.GL_TEXTURE_2D, 0)
    gl_state.glBindVertexArray(0)
    gl.glPolygonOffset(0.0, 0.0)
    gl_state.glDisable(gl.GL_POLYGON_OFFSET_FILL)
    gl_state.glBlendFuncSeparate(*blend_func)
    (gl_state.glEnable if blend else gl_state.glDisable)(gl.GL_BLEND)
    gl_state.glDepthMask(gl.GL_TRUE if depth_write else gl.GL_FALSE)
    gl_state.glDepthFunc(gl.GL_LESS)
    if cull:
        gl_state.glEnable(gl.GL_CULL_FACE)
    if not depth_test:
        gl_state.glDisable(gl.GL_DEPTH_TEST)
