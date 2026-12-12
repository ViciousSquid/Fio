"""Draws GUI faces (engine.gui_surface) in the 3D view: the screens themselves.

A host-side pass, run by :class:`engine.qt_game_view.QtGameView` right after
``render_scene`` in both renderers (HD blits the scene's depth back into the
view's framebuffer, so this pass is depth-tested either way) and so leaves
the renderers -- Classic's locked shaders included -- untouched.

Each GUI face is drawn over its brush face, unlit (a screen gives off its own
light), from the face's bake: :func:`engine.gui_surface.bake`, made again only
when the layout or a value it shows changes. What moves every frame costs no
bake: the hover highlight and the cursor are drawn by the shader, and each
animated element is a quad of its own, its picture scrolled or faded by the
shader.

Everything is created lazily on the first draw; any GL error disables the
pass for the session rather than breaking the frame.
"""

from __future__ import annotations

import math
import time

import numpy as np

from engine import gui_surface as gs

_VERT = """#version 330 core
layout(location = 0) in vec3 a_pos;
layout(location = 1) in vec2 a_uv;
uniform mat4 mvp;
out vec2 v_uv;
void main() {
    v_uv = a_uv;
    gl_Position = mvp * vec4(a_pos, 1.0);
}
"""

# v_uv: 0..1 over what is drawn (the face's GUI, or one element).
# offset/alpha: an animated element's scroll and fade.
# hover: the highlighted rectangle in v_uv (x0, y0, x1, y1), z < 0 for none.
# hover_cut: its button's cut corner (gui_surface.CUT_CORNERS index, 0 for
# none) and the cut's size in canvas pixels: that corner is not lit.
# cursor: (u, v, on) in v_uv; canvas: the GUI's size in its own pixels.
_FRAG = """#version 330 core
in vec2 v_uv;
uniform sampler2D tex;
uniform vec2 offset;
uniform float alpha;
uniform vec4 hover;
uniform vec2 hover_cut;
uniform float pressed;
uniform vec3 cursor;
uniform vec2 canvas;
uniform float brightness;
// A terminal: its phosphor (rgb) and whether it is one (a); where its
// glass is (u0, v0, u1, v1); scanlines over the canvas's height.
uniform vec4 term;
uniform vec4 glass;
uniform float lines;
// Where what is drawn lies on the face: (x0, y0, w, h) in face uv.
uniform vec4 quad;
out vec4 frag;
void main() {
    vec4 c = texture(tex, v_uv + offset);
    c.a *= alpha;
    vec2 f = quad.xy + v_uv * quad.zw;
    bool lit = hover.z >= 0.0 && f.x >= hover.x && f.x <= hover.z
            && f.y >= hover.y && f.y <= hover.w;
    if (lit && hover_cut.x > 0.5) {
        vec2 p = f * canvas;
        vec4 h = hover * vec4(canvas, canvas);
        int corner = int(hover_cut.x + 0.5);
        float across = (corner == 1 || corner == 3) ? p.x - h.x : h.z - p.x;
        float down = (corner == 1 || corner == 2) ? p.y - h.y : h.w - p.y;
        lit = across + down >= hover_cut.y;
    }
    if (lit) {
        if (term.a > 0.5) {
            // Inverse video.
            c.rgb = abs(term.rgb - c.rgb);
            if (pressed > 0.5) c.rgb *= 0.6;
        } else {
            c.rgb = pressed > 0.5 ? c.rgb * 0.72 : mix(c.rgb, vec3(1.0), 0.18);
        }
    }
    if (term.a > 0.5 && f.x >= glass.x && f.x <= glass.z
            && f.y >= glass.y && f.y <= glass.w) {
        c.rgb *= 0.84 + 0.16 * cos(f.y * lines * 6.2831853);
    }
    if (cursor.z > 0.5) {
        vec2 d = (v_uv - cursor.xy) * canvas;
        float r = length(d);
        float ring = canvas.x / 96.0;
        vec3 lit = term.a > 0.5 ? term.rgb : vec3(1.0);
        if (r < ring) c = vec4(lit, 1.0);
        else if (r < ring * 1.6) c = vec4(0.0, 0.0, 0.0, max(c.a, 0.8));
    }
    frag = vec4(c.rgb * brightness, c.a);
}
"""


# Split-flap boards (engine.splitflap): each cell's flaps, the falling ones
# turning on their axles in the face's 3D space, shaded by how they face the
# light above.
_FLAP_VERT = """#version 330 core
layout(location = 0) in vec3 a_pos;
layout(location = 1) in vec2 a_uv;
layout(location = 2) in float a_shade;
uniform mat4 mvp;
out vec2 v_uv;
out float v_shade;
void main() {
    v_uv = a_uv;
    v_shade = a_shade;
    gl_Position = mvp * vec4(a_pos, 1.0);
}
"""

_FLAP_FRAG = """#version 330 core
in vec2 v_uv;
in float v_shade;
uniform sampler2D tex;
out vec4 frag;
void main() {
    vec4 c = texture(tex, v_uv);
    if (c.a < 0.02) discard;
    // A glint on a flap that turns up into the light.
    vec3 lit = c.rgb * v_shade + max(v_shade - 1.0, 0.0) * 0.10;
    frag = vec4(lit, c.a);
}
"""


def _upload(gl, gl_state, image, texture=None, repeat=False):
    """Upload a PIL image into *texture* (made if None); returns its id."""
    data = np.asarray(image.convert('RGBA'), dtype=np.uint8)
    if texture is None:
        texture = int(gl.glGenTextures(1))
    gl_state.glBindTexture(gl.GL_TEXTURE_2D, texture)
    wrap = gl.GL_REPEAT if repeat else gl.GL_CLAMP_TO_EDGE
    gl.glTexParameteri(gl.GL_TEXTURE_2D, gl.GL_TEXTURE_MIN_FILTER, gl.GL_LINEAR_MIPMAP_LINEAR)
    gl.glTexParameteri(gl.GL_TEXTURE_2D, gl.GL_TEXTURE_MAG_FILTER, gl.GL_LINEAR)
    gl.glTexParameteri(gl.GL_TEXTURE_2D, gl.GL_TEXTURE_WRAP_S, wrap)
    gl.glTexParameteri(gl.GL_TEXTURE_2D, gl.GL_TEXTURE_WRAP_T, wrap)
    gl.glPixelStorei(gl.GL_UNPACK_ALIGNMENT, 1)
    gl.glTexImage2D(gl.GL_TEXTURE_2D, 0, gl.GL_RGBA, image.width, image.height,
                    0, gl.GL_RGBA, gl.GL_UNSIGNED_BYTE, data)
    gl.glGenerateMipmap(gl.GL_TEXTURE_2D)
    gl_state.glBindTexture(gl.GL_TEXTURE_2D, 0)
    return texture


def _quad(out, corners, uv, shade):
    """Two triangles of quad *corners* (top left, top right, bottom right,
    bottom left) over atlas rectangle *uv* (u0, v0, u1, v1), into *out*."""
    u0, v0, u1, v1 = uv
    a, b, c, d = corners
    ta, tb, tc, td = (u0, v0), (u1, v0), (u1, v1), (u0, v1)
    for p, t in ((a, ta), (b, tb), (c, tc), (a, ta), (c, tc), (d, td)):
        out.append((p[0], p[1], p[2], t[0], t[1], shade))


class GuiFace:
    """One GUI face to draw this frame."""

    __slots__ = ('key', 'brush', 'face', 'layout', 'frame', 'shared')

    def __init__(self, key, brush, face, layout, frame, shared=False):
        self.key = key
        self.brush = brush
        self.face = face
        self.layout = layout
        self.frame = frame
        #: Drawn with a picture every such face shares (a far screen's blank
        #: one, :func:`collect`'s *near_distance*), not one of its own.
        self.shared = shared


#: How far a Prop's screen may lie from the Prop's origin, for the coarse
#: distance test of :func:`collect` (generous: a model may be scaled).
THING_SCREEN_SLACK = 512.0


def _far(centre, slack, eye, max_distance):
    """Whether a carrier at *centre*, its faces within *slack* of it, is
    wholly beyond *max_distance* of *eye*."""
    d = np.asarray(centre, dtype=np.float64) - eye
    limit = max_distance + slack
    return float(d @ d) > limit * limit


def collect(brushes, eye=None, things=(), dark=False, max_distance=None, culled=None,
            near_distance=None):
    """The GUI faces of *brushes* -- and of the screens of the Props in
    *things* (engine.gui_models) -- facing *eye* (an (x, y, z), or None for
    all): a list of :class:`GuiFace`. *dark*: a model screen
    with no GUI is drawn as a screen switched off (Play); otherwise it is left
    as the model draws it, the GUI texture (the editor). A Prop naming a
    built-in picture (engine.gui_models.shared_screen) shows that on such
    screens, in both, as a shared face.

    A hidden carrier -- hidden by I/O, or parked by Big World -- is not drawn,
    so neither is its screen. *max_distance* (with an *eye*): screens wholly
    beyond it (the far plane) are left out, their faces never worked out.
    *culled*: a list given the keys of the faces in range that were left out
    only for facing away, so a view can keep their pictures for when it
    turns back to them.

    *near_distance* (with an *eye*): only the screens within it show their
    GUIs. One further away is a blank screen -- the switched-off picture
    every such face shares, baked once -- so the map's distant screens cost
    no bake, no lookup and no texture of their own."""
    faces = []
    eye = None if eye is None else np.asarray(eye, dtype=np.float64)
    if eye is None:
        max_distance = near_distance = None

    def add(carrier, face, layout, shared=False):
        frame = gs.face_frame(carrier, face, layout)
        if frame is None:
            return
        if eye is not None and float(np.dot(eye - frame.origin, frame.normal)) <= 0.0:
            if culled is not None:
                culled.append((gs.carrier_id(carrier), face))
            return
        if shared:
            # A built-in picture (gui_models.shared_screen): one texture
            # near or far, nothing of its own to bake.
            faces.append(GuiFace((gs.carrier_id(carrier), face), carrier, face,
                                 layout, frame, shared=True))
            return
        if near_distance is not None:
            centre = frame.origin + (frame.right + frame.down) * 0.5
            reach = near_distance + 0.5 * (frame.width + frame.height)
            offset = centre - eye
            if float(offset @ offset) > reach * reach:
                faces.append(GuiFace((gs.carrier_id(carrier), face), carrier, face,
                                     _dark(), frame, shared=True))
                return
        faces.append(GuiFace((gs.carrier_id(carrier), face), carrier, face, layout, frame))

    for brush in brushes:
        if not isinstance(brush, dict) or gs.LAYOUTS_KEY not in brush:
            continue
        if brush.get('hidden'):
            continue
        if max_distance is not None:
            try:
                from engine import brush_placement
                cx, cy, cz, hx, hy, hz = brush_placement.placed_box(brush)
                if _far((cx, cy, cz), math.sqrt(hx * hx + hy * hy + hz * hz),
                        eye, max_distance):
                    continue
            except Exception:
                pass
        for face, layout in gs.gui_faces(brush):
            add(brush, face, layout)
    if things:
        from engine import gui_models
        for thing in things:
            props = getattr(thing, 'properties', None)
            if isinstance(props, dict) and props.get('hidden'):
                continue
            if max_distance is not None:
                try:
                    pos = thing.pos
                    if _far((float(pos[0]), float(pos[1]), float(pos[2])),
                            THING_SCREEN_SLACK, eye, max_distance):
                        continue
                except (TypeError, ValueError, IndexError, AttributeError):
                    pass
            held = gs.layouts(thing)
            picture = None
            for material in gui_models.screen_names(thing):
                layout = held.get(material)
                if not isinstance(layout, dict):
                    picture = picture or gui_models.shared_screen(thing)
                    if picture is not None:
                        add(thing, material, picture, shared=True)
                        continue
                    if not dark:
                        continue
                    layout = _dark()
                add(thing, material, layout)
    return faces


#: The layout a model screen with no GUI shows in Play (engine.gui_models).
_DARK = None


def _dark():
    global _DARK
    if _DARK is None:
        from engine import gui_models
        _DARK = gui_models.dark_layout()
    return _DARK


class GuiSurfaceRenderer:
    """Draws :class:`GuiFace` lists; owns their textures."""

    #: Pushed off its brush face towards the viewer, in world units, so the
    #: screen wins the depth test against the face it lies on.
    LIFT = 0.05

    def __init__(self):
        self._ok = None            # None untried, True ready, False disabled
        self._gl = None
        self._prog = None
        self._vao = None
        self._vbo = None
        self._loc = {}
        self._faces = {}           # key -> (bake key, texture)
        self._elements = {}        # (key, index) -> (element json, texture)
        self._boards = {}          # (key, index) -> splitflap.BoardMotion
        self._atlases = {}         # (flap, ink) -> texture
        self._flap_prog = None
        self._flap_vao = None
        self._flap_vbo = None
        self._started = time.perf_counter()
        #: Bakes left to the draw running now; unlimited outside a draw.
        self._bakes_left = math.inf
        #: id(layout) -> (bake key, texture) of pictures faces share.
        self._shared = {}

    # -- setup -------------------------------------------------------------------
    def _init_gl(self):
        from engine.renderer.core import gl_state
        try:
            import OpenGL.GL as gl
        except Exception:
            return False
        self._gl = gl

        def compile_shader(source, kind):
            shader = gl.glCreateShader(kind)
            gl.glShaderSource(shader, source)
            gl.glCompileShader(shader)
            if not gl.glGetShaderiv(shader, gl.GL_COMPILE_STATUS):
                raise RuntimeError(gl.glGetShaderInfoLog(shader))
            return shader

        try:
            vs = compile_shader(_VERT, gl.GL_VERTEX_SHADER)
            fs = compile_shader(_FRAG, gl.GL_FRAGMENT_SHADER)
            prog = gl.glCreateProgram()
            gl.glAttachShader(prog, vs)
            gl.glAttachShader(prog, fs)
            gl.glLinkProgram(prog)
            if not gl.glGetProgramiv(prog, gl.GL_LINK_STATUS):
                raise RuntimeError(gl.glGetProgramInfoLog(prog))
            gl.glDeleteShader(vs)
            gl.glDeleteShader(fs)
            self._prog = prog
            for name in ('mvp', 'tex', 'offset', 'alpha', 'hover', 'hover_cut', 'pressed',
                         'cursor', 'canvas', 'brightness', 'term', 'glass',
                         'lines', 'quad'):
                self._loc[name] = gl.glGetUniformLocation(prog, name)
            self._vao = gl.glGenVertexArrays(1)
            self._vbo = gl.glGenBuffers(1)
            gl_state.glBindVertexArray(self._vao)
            gl.glBindBuffer(gl.GL_ARRAY_BUFFER, self._vbo)
            gl.glBufferData(gl.GL_ARRAY_BUFFER, 4 * 5 * 64, None, gl.GL_DYNAMIC_DRAW)
            gl.glEnableVertexAttribArray(0)
            gl.glVertexAttribPointer(0, 3, gl.GL_FLOAT, gl.GL_FALSE, 20, None)
            gl.glEnableVertexAttribArray(1)
            import ctypes
            gl.glVertexAttribPointer(1, 2, gl.GL_FLOAT, gl.GL_FALSE, 20, ctypes.c_void_p(12))
            gl_state.glBindVertexArray(0)
            self._init_flaps(compile_shader)
            return True
        except Exception as exc:
            print(f'[GUI] screens disabled: {exc}')
            return False

    def _init_flaps(self, compile_shader):
        from engine.renderer.core import gl_state
        import ctypes
        gl = self._gl
        vs = compile_shader(_FLAP_VERT, gl.GL_VERTEX_SHADER)
        fs = compile_shader(_FLAP_FRAG, gl.GL_FRAGMENT_SHADER)
        prog = gl.glCreateProgram()
        gl.glAttachShader(prog, vs)
        gl.glAttachShader(prog, fs)
        gl.glLinkProgram(prog)
        if not gl.glGetProgramiv(prog, gl.GL_LINK_STATUS):
            raise RuntimeError(gl.glGetProgramInfoLog(prog))
        gl.glDeleteShader(vs)
        gl.glDeleteShader(fs)
        self._flap_prog = prog
        self._loc['flap_mvp'] = gl.glGetUniformLocation(prog, 'mvp')
        self._loc['flap_tex'] = gl.glGetUniformLocation(prog, 'tex')
        self._flap_vao = gl.glGenVertexArrays(1)
        self._flap_vbo = gl.glGenBuffers(1)
        gl_state.glBindVertexArray(self._flap_vao)
        gl.glBindBuffer(gl.GL_ARRAY_BUFFER, self._flap_vbo)
        gl.glBufferData(gl.GL_ARRAY_BUFFER, 4 * 6 * 1024, None, gl.GL_DYNAMIC_DRAW)
        for index, (count, offset) in enumerate(((3, 0), (2, 12), (1, 20))):
            gl.glEnableVertexAttribArray(index)
            gl.glVertexAttribPointer(index, count, gl.GL_FLOAT, gl.GL_FALSE, 24,
                                     ctypes.c_void_p(offset) if offset else None)
        gl_state.glBindVertexArray(0)

    # -- textures ------------------------------------------------------------------
    def _face_texture(self, face, lookup):
        from engine.renderer.core import gl_state
        layout = face.layout
        if face.shared:
            return self._shared_texture(layout)
        # Every change to a layout goes through gs.touch() (the GUI Editor,
        # the GUI inputs); undo swaps in a new dict.
        static = not gs.is_interactive(layout)
        if static:
            # Nothing on it changes while it is shown: baked once, its
            # animations drawn in as a still, never looked at again.
            bake_key = (gs.revision, id(layout), 'still')
        else:
            bake_key = (gs.revision, id(layout), gs.bound_values(layout, lookup))
        held = self._faces.get(face.key)
        if held is not None and held[0] == bake_key:
            return held[1]
        if self._bakes_left <= 0:
            # This draw has baked its share: the face keeps the picture it
            # has until a later frame's, or waits for one (None: not drawn).
            return held[1] if held is not None else None
        self._bakes_left -= 1
        image = gs.bake(layout, lookup, animated=static)
        texture = _upload(self._gl, gl_state, image, held[1] if held else None)
        self._faces[face.key] = (bake_key, texture)
        return texture

    def _shared_texture(self, layout):
        """The picture every face showing *layout* shares (a far screen's
        blank one): baked once, and again only when the GUIs change."""
        from engine.renderer.core import gl_state
        key = (gs.revision, id(layout))
        held = self._shared.get(id(layout))
        if held is not None and held[0] == key:
            return held[1]
        image = gs.bake(layout, None, animated=True)
        texture = _upload(self._gl, gl_state, image, held[1] if held else None)
        self._shared[id(layout)] = (key, texture)
        return texture

    def _element_texture(self, face, index, element, lookup):
        from engine.renderer.core import gl_state
        key = (face.key, index)
        held_key = (gs.revision, id(element), gs.bound_values(face.layout, lookup))
        held = self._elements.get(key)
        if held is not None and held[0] == held_key:
            return held[1]
        image = gs.bake_element(face.layout, element, lookup)
        if image is None:
            return 0
        texture = _upload(self._gl, gl_state, image, held[1] if held else None, repeat=True)
        self._elements[key] = (held_key, texture)
        return texture

    def forget(self, keep=()):
        """Free the textures of faces not in *keep* (keys)."""
        gl = self._gl
        if gl is None:
            return
        keep = set(keep)
        dead = [k for k in self._faces if k not in keep]
        dead_elements = [k for k in self._elements if k[0] not in keep]
        textures = [self._faces.pop(k)[1] for k in dead]
        textures += [self._elements.pop(k)[1] for k in dead_elements]
        textures = [t for t in textures if t]
        if textures:
            try:
                from engine.renderer.core import gl_state
                gl_state.glDeleteTextures(len(textures), textures)
            except Exception:
                pass

    # -- drawing -------------------------------------------------------------------
    def _polygon(self, frame, uv_rect=None):
        """Vertices (x, y, z, u, v) of the face's fan, or of the sub-rectangle
        *uv_rect* (u0, v0, u1, v1) of it as a quad (its own uv 0..1)."""
        lift = frame.normal * self.LIFT
        if uv_rect is None:
            points = np.asarray(frame.polygon, dtype=np.float64) + lift
            uv = np.asarray(frame.uv, dtype=np.float64)
        else:
            u0, v0, u1, v1 = uv_rect
            points = np.array([frame.point(u0, v0), frame.point(u1, v0),
                               frame.point(u1, v1), frame.point(u0, v1)],
                              dtype=np.float64) + lift * 1.5
            uv = np.array(((0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)))
        return np.hstack([points, uv]).astype(np.float32)

    def _fan(self, vertices):
        gl = self._gl
        gl.glBindBuffer(gl.GL_ARRAY_BUFFER, self._vbo)
        gl.glBufferData(gl.GL_ARRAY_BUFFER, vertices.nbytes, vertices, gl.GL_DYNAMIC_DRAW)
        gl.glDrawArrays(gl.GL_TRIANGLE_FAN, 0, len(vertices))

    #: Pictures one :meth:`draw` bakes at most. A terminal's text is drawn by
    #: PIL in tens of milliseconds; a room of screens coming into view at once
    #: would otherwise stall that frame for all of them. The view hands the
    #: faces nearest first (engine.play_passes.GuiScreens), so the near ones
    #: are baked first and the rest over the next few frames. One: a bake
    #: is a frame's worth of time on its own, and a Big World crossing on
    #: the 1970s office brings a dozen screens into range at once.
    BAKES_PER_DRAW = 1

    def draw(self, projection, view, faces, lookup=None, focus=None, seconds=None,
             forget=True, keep=()):
        """Draw *faces*. *focus*: the aimed-at face's ``(key, u, v, hit,
        pressed)`` (see engine.logic_gui), or None. *forget*: drop the
        pictures of faces not drawn -- the frame's last pass (the main
        view's); a portal view's pass keeps them, and its faces are kept by
        the next pass that forgets."""
        from engine.renderer.core import gl_state
        if self._ok is False:
            return
        if not faces:
            return
        if self._ok is None:
            self._ok = self._init_gl()
            if not self._ok:
                return
        gl = self._gl
        if seconds is None:
            seconds = time.perf_counter() - self._started
        self._bakes_left = self.BAKES_PER_DRAW
        try:
            import glm
            mvp = projection * view
            loc = self._loc
            gl_state.glUseProgram(self._prog)
            gl.glUniformMatrix4fv(loc['mvp'], 1, gl.GL_FALSE, glm.value_ptr(mvp))
            gl_state.glActiveTexture(gl.GL_TEXTURE0)
            gl_state.glUniform1i(loc['tex'], 0)
            gl_state.glEnable(gl.GL_DEPTH_TEST)
            gl_state.glDepthFunc(gl.GL_LEQUAL)
            gl_state.glDepthMask(gl.GL_FALSE)
            gl_state.glDisable(gl.GL_CULL_FACE)
            gl_state.glEnable(gl.GL_POLYGON_OFFSET_FILL)
            gl.glPolygonOffset(-1.0, -4.0)
            gl_state.glEnable(gl.GL_BLEND)
            gl_state.glBlendFunc(gl.GL_SRC_ALPHA, gl.GL_ONE_MINUS_SRC_ALPHA)
            gl_state.glBindVertexArray(self._vao)
            self._mvp = mvp
            # Faces showing one shared picture (a far screen's blank one, a
            # Prop's built-in picture) are one draw between them.
            shared = {}
            for face in faces:
                if face.shared:
                    shared.setdefault(id(face.layout), []).append(face)
                else:
                    self._draw_face(face, lookup, focus, seconds)
            for group in shared.values():
                self._draw_shared(group)
            gl_state.glBindVertexArray(0)
            gl_state.glDisable(gl.GL_POLYGON_OFFSET_FILL)
            gl_state.glDepthMask(gl.GL_TRUE)
            gl_state.glDepthFunc(gl.GL_LESS)
            gl_state.glDisable(gl.GL_BLEND)
            gl_state.glUseProgram(0)
            drawn = getattr(self, '_kept', None)
            if drawn is None:
                drawn = self._kept = set()
            drawn.update(f.key for f in faces)
            # Faces in range that only face away this frame keep their
            # pictures: turning back to them must not bake them all again.
            drawn.update(keep)
            if forget:
                self.forget(keep=list(drawn))
                drawn.clear()
        except Exception as exc:
            print(f'[GUI] screens disabled: {exc}')
            self._ok = False
        finally:
            self._bakes_left = math.inf

    def _layout_uniforms(self, layout, cw, ch):
        """The uniforms a face's whole picture is drawn with that come from
        its layout alone: its canvas and a terminal's phosphor and glass."""
        gl = self._gl
        loc = self._loc
        gl.glUniform2f(loc['canvas'], float(cw), float(ch))
        gl.glUniform1f(loc['brightness'], 1.0)
        if gs.is_terminal(layout):
            ink, _glass = gs.phosphor(layout)
            gx, gy, gw, gh = gs.glass_rect(layout)
            gl.glUniform4f(loc['term'], ink[0] / 255.0, ink[1] / 255.0, ink[2] / 255.0, 1.0)
            gl.glUniform4f(loc['glass'], gx / cw, gy / ch, (gx + gw) / cw, (gy + gh) / ch)
            gl.glUniform1f(loc['lines'], ch / gs.SCANLINE_PERIOD)
        else:
            gl.glUniform4f(loc['term'], 0.0, 0.0, 0.0, 0.0)
        gl.glUniform4f(loc['quad'], 0.0, 0.0, 1.0, 1.0)

    @staticmethod
    def _triangles(fan):
        """A triangle fan's vertices as a triangle list."""
        count = len(fan)
        if count < 3:
            return fan[:0]
        index = np.empty((count - 2, 3), dtype=np.intp)
        index[:, 0] = 0
        index[:, 1] = np.arange(1, count - 1)
        index[:, 2] = np.arange(2, count)
        return fan[index.ravel()]

    def _draw_shared(self, faces):
        """*faces*, all showing the same shared picture: still, with nothing
        to hover, press or animate -- one texture and one draw."""
        from engine.renderer.core import gl_state
        gl = self._gl
        loc = self._loc
        layout = faces[0].layout
        texture = self._face_texture(faces[0], None)
        if texture is None:
            return
        cw, ch = gs.canvas_size(layout)
        gl_state.glBindTexture(gl.GL_TEXTURE_2D, texture)
        gl.glUniform2f(loc['offset'], 0.0, 0.0)
        gl.glUniform1f(loc['alpha'], 1.0)
        gl.glUniform4f(loc['hover'], -1.0, -1.0, -1.0, -1.0)
        gl.glUniform2f(loc['hover_cut'], 0.0, 0.0)
        gl.glUniform1f(loc['pressed'], 0.0)
        gl.glUniform3f(loc['cursor'], 0.0, 0.0, 0.0)
        self._layout_uniforms(layout, cw, ch)
        vertices = np.concatenate([self._triangles(self._polygon(face.frame))
                                   for face in faces])
        gl.glBindBuffer(gl.GL_ARRAY_BUFFER, self._vbo)
        gl.glBufferData(gl.GL_ARRAY_BUFFER, vertices.nbytes, vertices, gl.GL_DYNAMIC_DRAW)
        gl.glDrawArrays(gl.GL_TRIANGLES, 0, len(vertices))

    def _draw_face(self, face, lookup, focus, seconds):
        from engine.renderer.core import gl_state
        gl = self._gl
        loc = self._loc
        layout = face.layout
        cw, ch = gs.canvas_size(layout)
        hover = (-1.0, -1.0, -1.0, -1.0)
        hover_cut = (0.0, 0.0)
        pressed = 0.0
        cursor = (0.0, 0.0, 0.0)
        # A far screen's blank picture, or a GUI nothing on which can change
        # (gs.is_interactive): one baked picture, drawn as it is -- no
        # lookups, hover, cursor or animation this frame.
        still = face.shared or not gs.is_interactive(layout)
        on = layout.get('enabled', True) and not still
        full = None if still else gs.layout_lookup(layout, lookup)
        if focus is not None and focus[0] == face.key and on:
            _, u, v, hit, is_pressed = focus
            rect = gs.highlight_rect(layout, hit, lookup)
            if rect is not None:
                x, y, w, h = rect
                hover = (x / cw, y / ch, (x + w) / cw, (y + h) / ch)
                if hit[1] < 0:
                    code, size = gs.cut_corner_size(gs.elements(layout)[hit[0]])
                    hover_cut = (float(code), float(size))
                pressed = 1.0 if is_pressed else 0.0
            if layout.get('cursor', True):
                cursor = (u, v, 1.0)
        texture = self._face_texture(face, lookup)
        if texture is None:
            return              # not baked yet: a later frame draws it
        gl_state.glBindTexture(gl.GL_TEXTURE_2D, texture)
        gl.glUniform2f(loc['offset'], 0.0, 0.0)
        gl.glUniform1f(loc['alpha'], 1.0)
        gl.glUniform4f(loc['hover'], *hover)
        gl.glUniform2f(loc['hover_cut'], *hover_cut)
        gl.glUniform1f(loc['pressed'], pressed)
        gl.glUniform3f(loc['cursor'], 0.0, 0.0, 0.0)
        self._layout_uniforms(layout, cw, ch)
        self._fan(self._polygon(face.frame))
        if on:
            gl.glUniform4f(loc['hover'], -1.0, -1.0, -1.0, -1.0)
            for index, element in gs.animated_elements(layout, full):
                texture = self._element_texture(face, index, element, lookup)
                if not texture:
                    continue
                du, dv, alpha = gs.animation_offset(element, seconds)
                if alpha <= 0.0:
                    continue
                x, y, w, h = gs.element_rect(element)
                gl_state.glBindTexture(gl.GL_TEXTURE_2D, texture)
                gl.glUniform2f(loc['offset'], du, dv)
                gl.glUniform1f(loc['alpha'], alpha)
                gl.glUniform4f(loc['quad'], x / cw, y / ch, w / cw, h / ch)
                self._fan(self._polygon(face.frame, (x / cw, y / ch, (x + w) / cw, (y + h) / ch)))
            gl.glUniform2f(loc['offset'], 0.0, 0.0)
            gl.glUniform1f(loc['alpha'], 1.0)
            gl.glUniform4f(loc['quad'], 0.0, 0.0, 1.0, 1.0)
        if on:
            self._draw_boards(face, full, seconds)
        if cursor[2] > 0.5:
            # The cursor over everything, the animations included: a clear
            # pass over the whole face with only the cursor drawn.
            gl_state.glBindTexture(gl.GL_TEXTURE_2D, self._clear_texture())
            gl.glUniform3f(loc['cursor'], *cursor)
            self._fan(self._polygon(face.frame))
            gl.glUniform3f(loc['cursor'], 0.0, 0.0, 0.0)

    # -- split-flap boards -----------------------------------------------------------
    def _atlas_texture(self, flap, ink):
        from engine import splitflap
        from engine.renderer.core import gl_state
        key = (flap, ink)
        texture = self._atlases.get(key)
        if texture is None:
            texture = self._atlases[key] = _upload(self._gl, gl_state,
                                                   splitflap.atlas(flap, ink))
        return texture

    def _draw_boards(self, face, lookup, seconds):
        """Every flapboard element of *face* shown now: its cells, the
        falling flaps turning (engine.splitflap)."""
        boards = [(i, e) for i, e in enumerate(gs.elements(face.layout))
                  if e.get('type') == 'flapboard' and gs.element_shown(e, lookup)]
        if not boards or self._flap_prog is None:
            return
        from engine import splitflap
        from engine.renderer.core import gl_state
        import glm
        gl = self._gl
        gl_state.glUseProgram(self._flap_prog)
        gl.glUniformMatrix4fv(self._loc['flap_mvp'], 1, gl.GL_FALSE, glm.value_ptr(self._mvp))
        gl_state.glUniform1i(self._loc['flap_tex'], 0)
        gl_state.glBindVertexArray(self._flap_vao)
        # The flaps write depth among themselves, so a falling flap hides
        # what is behind it and is hidden by what is in front.
        gl_state.glDepthMask(gl.GL_TRUE)
        try:
            for index, element in boards:
                vertices = self._board_vertices(face, index, element, lookup, seconds)
                if vertices is None or not len(vertices):
                    continue
                rows, cols, _a, flap, ink, _h, _r = splitflap.element_values(element)
                gl_state.glBindTexture(gl.GL_TEXTURE_2D, self._atlas_texture(flap, ink))
                gl.glBindBuffer(gl.GL_ARRAY_BUFFER, self._flap_vbo)
                gl.glBufferData(gl.GL_ARRAY_BUFFER, vertices.nbytes, vertices, gl.GL_DYNAMIC_DRAW)
                gl.glDrawArrays(gl.GL_TRIANGLES, 0, len(vertices))
        finally:
            gl_state.glDepthMask(gl.GL_FALSE)
            gl_state.glBindVertexArray(self._vao)
            gl_state.glUseProgram(self._prog)

    def _board_vertices(self, face, index, element, lookup, seconds):
        """The triangles (x, y, z, u, v, shade) of one board's cells now."""
        from engine import splitflap
        rows, cols, _align, _flap, _ink, _housing, rate = splitflap.element_values(element)
        target = gs.flapboard_cells(element, lookup)
        key = (face.key, index)
        motion = self._boards.get(key)
        if motion is None or motion.size != len(target):
            motion = self._boards[key] = splitflap.BoardMotion(target, seconds)
        else:
            motion.update(target, seconds, rate=rate, seed=str(key))
        cw, ch = gs.canvas_size(face.layout)
        frame = face.frame
        normal = np.asarray(frame.normal, dtype=np.float64)
        lift = normal * (self.LIFT * 3.0)
        light = None
        out = []
        for (shown, coming, phase), (x, y, w, h) in zip(
                motion.cells(seconds),
                splitflap.cell_rects(gs.element_rect(element), rows, cols)):
            u0, u1 = x / cw, (x + w) / cw
            v0, v1, vm = y / ch, (y + h) / ch, (y + h / 2.0) / ch
            tl = np.asarray(frame.point(u0, v0)) + lift
            tr = np.asarray(frame.point(u1, v0)) + lift
            ml = np.asarray(frame.point(u0, vm)) + lift
            mr = np.asarray(frame.point(u1, vm)) + lift
            bl = np.asarray(frame.point(u0, v1)) + lift
            br = np.asarray(frame.point(u1, v1)) + lift
            up = tl - ml
            half = float(np.linalg.norm(up))
            if half <= 1e-9:
                continue
            up /= half
            if light is None:
                light = normal * 0.35 + up * 0.94
                light /= np.linalg.norm(light)
                rest = 0.5 + 0.5 * max(0.0, float(normal @ light))
            if phase is None:
                a0, b0, a1, b1 = splitflap.atlas_uv(shown)
                am = (b0 + b1) / 2.0
                _quad(out, (tl, tr, mr, ml), (a0, b0, a1, am), 1.0)
                _quad(out, (ml, mr, br, bl), (a0, am, a1, b1), 1.0)
                continue
            angle = math.radians(splitflap.flap_angle(phase))
            sin, cos = math.sin(angle), math.cos(angle)
            # Behind the falling flap: the coming character's top half, in
            # the flap's shadow at first; below it, the shown character's
            # bottom half until the flap lands on it.
            n0, n1, n2, n3 = splitflap.atlas_uv(coming)
            nm = (n1 + n3) / 2.0
            s0, s1, s2, s3 = splitflap.atlas_uv(shown)
            sm = (s1 + s3) / 2.0
            _quad(out, (tl, tr, mr, ml), (n0, n1, n2, nm), 1.0 - 0.45 * max(0.0, cos))
            _quad(out, (ml, mr, br, bl), (s0, sm, s2, s3), 1.0 - 0.4 * sin)
            edge = (cos * up + sin * normal) * half
            fl, fr = ml + edge, mr + edge
            facing = cos * normal - sin * up
            if cos >= 0.0:
                shade = (0.5 + 0.5 * max(0.0, float(facing @ light))) / rest
                _quad(out, (fl, fr, mr, ml), (s0, s1, s2, sm), min(1.6, shade))
            else:
                shade = (0.5 + 0.5 * max(0.0, float(-facing @ light))) / rest
                _quad(out, (ml, mr, fr, fl), (n0, nm, n2, n3), min(1.6, shade))
        return np.asarray(out, dtype=np.float32) if out else None

    def _clear_texture(self):
        texture = getattr(self, '_clear', None)
        if texture is None:
            from PIL import Image
            from engine.renderer.core import gl_state
            texture = self._clear = _upload(self._gl, gl_state, Image.new('RGBA', (2, 2), (0, 0, 0, 0)))
        return texture
