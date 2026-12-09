"""Editor and debug overlays any renderer can reuse.

Grid, gizmo, selection outline and bounds, face highlight, component handles,
PathNode cubes, portal wireframes, connection lines, collision boxes and
bullet marks. They draw with the ``simple`` program from
:meth:`ResourcesMixin._compile_overlay_shader` and the shared cube VAO.
"""

import ctypes

import glm
import numpy as np
import OpenGL.GL as gl
from . import gl_state

from engine.constants import brush_aabb_bounds
from .diagnostics import timed_pass
from .geometry import CUBE_POSITIONS
from .raw_calls import uniform_matrix4



def _driver_point_size_range():
    """The (low, high) point sizes the driver draws; (1, 1) when it will
    not say. The aliased range first, as every driver Fio has met answers
    it; a strict core profile (macOS) does not know that query -- it
    answers INVALID_ENUM and writes nothing -- and gives GL_POINT_SIZE_RANGE,
    which core keeps. A query that raises is not retried."""
    def query(enum):
        values = (gl.GLfloat * 2)()
        gl.glGetFloatv(enum, values)
        return float(values[0]), float(values[1])

    try:
        low, high = query(gl.GL_ALIASED_POINT_SIZE_RANGE)
        if high >= low > 0.0:
            return low, high
        gl.glGetError()                 # the refusal, not left for others
        low, high = query(gl.GL_POINT_SIZE_RANGE)
        if high >= low > 0.0:
            return low, high
    except Exception:
        pass
    return 1.0, 1.0

class OverlaysMixin:
    """Editor and debug overlays."""

    # --------------------------------------------------------------------------
    # Editor helpers (outlines, gizmo, etc.)
    # --------------------------------------------------------------------------
    def _set_line_width(self, width):
        """Set the line width, clamped to what this driver actually supports.

        A core profile only has to support a width of 1.0, and plenty of
        hardware reports exactly ``[1, 1]`` for ``GL_ALIASED_LINE_WIDTH_RANGE``
        — asking for 2.0 there raises ``GL_INVALID_VALUE`` and takes the frame
        with it.  The range is queried once and cached, since ``glGetFloatv``
        stalls the pipeline and the limit never changes for a context.

        Returns the width actually set, so callers can tell when they did not
        get the emphasis they asked for.
        """
        if self._line_width_range is None:
            try:
                values = (gl.GLfloat * 2)()
                gl.glGetFloatv(gl.GL_ALIASED_LINE_WIDTH_RANGE, values)
                low, high = float(values[0]), float(values[1])
                if not (high >= low > 0.0):
                    low = high = 1.0
                # A forward-compatible context (macOS, Mesa's core profile)
                # refuses any width above 1.0 with GL_INVALID_VALUE, whatever
                # range it reports: wide lines are deprecated there.
                flags = gl.glGetIntegerv(gl.GL_CONTEXT_FLAGS)
                if int(np.asarray(flags).ravel()[0]) & gl.GL_CONTEXT_FLAG_FORWARD_COMPATIBLE_BIT:
                    low = high = 1.0
            except Exception:
                low = high = 1.0
            self._line_width_range = (low, high)
        low, high = self._line_width_range
        clamped = max(low, min(high, float(width)))
        try:
            gl.glLineWidth(clamped)
        except Exception:
            # A driver that refuses even the clamped value: keep drawing at
            # whatever width it is already using rather than losing the frame.
            return 1.0
        return clamped

    def _set_point_size(self, size):
        """Set the point size, clamped to the driver's supported range.

        Same story as :meth:`_set_line_width`: the guaranteed range is narrow
        and an out-of-range value is a GL error, not a silent clamp.
        """
        if self._point_size_range is None:
            self._point_size_range = _driver_point_size_range()
        low, high = self._point_size_range
        clamped = max(low, min(high, float(size)))
        try:
            gl.glPointSize(clamped)
        except Exception:
            return 1.0
        return clamped

    # --------------------------------------------------------------------------
    # Grid
    # --------------------------------------------------------------------------
    def set_grid(self, world_size, grid_size):
        """Size the editor grid; a non-positive grid_size removes it."""
        if self.vaos.get('grid') is None and self.vaos.get('cube') is None:
            if grid_size <= 0 or self._shader_init_failed:
                return
        if grid_size <= 0:
            if self.vaos['grid']:
                gl_state.glDeleteVertexArrays(1, [self.vaos['grid']])
                if hasattr(self, '_grid_vbo') and self._grid_vbo:
                    gl.glDeleteBuffers(1, [self._grid_vbo])
                    self._grid_vbo = None
                self.vaos['grid'] = None
            return
        s, g = world_size, grid_size
        lines = [[-s, 0, i, s, 0, i, i, 0, -s, i, 0, s] for i in range(-s, s+1, g)]
        grid_vertices = np.array(lines, dtype=np.float32).flatten()
        self.grid_indices_count = len(grid_vertices) // 3
        if self.vaos['grid']:
            gl_state.glDeleteVertexArrays(1, [self.vaos['grid']])
        if hasattr(self, '_grid_vbo') and self._grid_vbo:
            gl.glDeleteBuffers(1, [self._grid_vbo])
        vao = gl.glGenVertexArrays(1)
        gl_state.glBindVertexArray(vao)
        vbo = gl.glGenBuffers(1)
        gl.glBindBuffer(gl.GL_ARRAY_BUFFER, vbo)
        gl.glBufferData(gl.GL_ARRAY_BUFFER, grid_vertices.nbytes, grid_vertices, gl.GL_STATIC_DRAW)
        gl.glVertexAttribPointer(0, 3, gl.GL_FLOAT, gl.GL_FALSE, 0, None)
        gl.glEnableVertexAttribArray(0)
        gl_state.glBindVertexArray(0)
        self._grid_vbo = vbo
        self.vaos['grid'] = vao

    @timed_pass('grid')
    def draw_grid(self, projection, view, grid_indices_count, play_mode=False, grid_visible=True):
        if not self.vaos['grid'] or play_mode or not grid_visible or 'simple' not in self.shaders:
            return
        shader, uniforms = self.shaders['simple'], self.uniforms['simple']
        gl_state.glUseProgram(shader)
        uniform_matrix4(uniforms['projection'], glm.value_ptr(projection))
        uniform_matrix4(uniforms['view'], glm.value_ptr(view))
        uniform_matrix4(uniforms['model'], glm.value_ptr(self._identity_mat4))
        gl_state.glUniform3f(uniforms['color'], 0.2, 0.2, 0.2)
        gl_state.glUniform1f(uniforms['alpha'], 1.0)
        gl_state.glBindVertexArray(self.vaos['grid'])
        gl.glDrawArrays(gl.GL_LINES, 0, grid_indices_count)
        gl_state.glBindVertexArray(0)

    def _create_gizmo_buffers(self):
        axis_verts = np.array([0,0,0, 1,0,0, 0,0,0, 0,1,0, 0,0,0, 0,0,1], dtype=np.float32)
        self.vao_gizmo_lines = gl.glGenVertexArrays(1)
        vbo = gl.glGenBuffers(1)
        self._gizmo_lines_vbo = vbo
        gl_state.glBindVertexArray(self.vao_gizmo_lines)
        gl.glBindBuffer(gl.GL_ARRAY_BUFFER, vbo)
        gl.glBufferData(gl.GL_ARRAY_BUFFER, axis_verts.nbytes, axis_verts, gl.GL_STATIC_DRAW)
        gl.glVertexAttribPointer(0, 3, gl.GL_FLOAT, gl.GL_FALSE, 12, ctypes.c_void_p(0))
        gl.glEnableVertexAttribArray(0)
        cone_verts = []
        for i in range(12):
            t1, t2 = (i/12)*2*np.pi, ((i+1)/12)*2*np.pi
            cone_verts.extend([0,0,0, np.cos(t2)*0.05,0,np.sin(t2)*0.05, np.cos(t1)*0.05,0,np.sin(t1)*0.05])
            cone_verts.extend([0,0.2,0, np.cos(t1)*0.05,0,np.sin(t1)*0.05, np.cos(t2)*0.05,0,np.sin(t2)*0.05])
        self.gizmo_cone_v_count = len(cone_verts)//3
        cone_verts = np.array(cone_verts, dtype=np.float32)
        self.vao_gizmo_cone = gl.glGenVertexArrays(1)
        vbo2 = gl.glGenBuffers(1)
        self._gizmo_cone_vbo = vbo2
        gl_state.glBindVertexArray(self.vao_gizmo_cone)
        gl.glBindBuffer(gl.GL_ARRAY_BUFFER, vbo2)
        gl.glBufferData(gl.GL_ARRAY_BUFFER, cone_verts.nbytes, cone_verts, gl.GL_STATIC_DRAW)
        gl.glVertexAttribPointer(0, 3, gl.GL_FLOAT, gl.GL_FALSE, 0, None)
        gl.glEnableVertexAttribArray(0)
        gl_state.glBindVertexArray(0)

    def render_gizmo(self, projection, view, position):
        if 'simple' not in self.shaders:
            return
        shader, uniforms = self.shaders['simple'], self.uniforms['simple']
        gl_state.glUseProgram(shader)
        uniform_matrix4(uniforms['projection'], glm.value_ptr(projection))
        uniform_matrix4(uniforms['view'], glm.value_ptr(view))
        pos_vec = glm.vec3(*position) if isinstance(position, (list, tuple)) else position
        base = glm.scale(glm.translate(self._identity_mat4, pos_vec), glm.vec3(32.0))
        model_loc, color_loc = uniforms['model'], uniforms['color']
        gl_state.glUniform1f(uniforms['alpha'], 1.0)
        gl_state.glBindVertexArray(self.vao_gizmo_lines)
        uniform_matrix4(model_loc, glm.value_ptr(base))
        for i,c in enumerate([(1,0,0), (0,1,0), (0,0,1)]):
            gl_state.glUniform3f(color_loc, *c)
            gl.glDrawArrays(gl.GL_LINES, i*2, 2)
        gl_state.glBindVertexArray(self.vao_gizmo_cone)
        for axis, c, rot in [((1,0,0), (1,0,0), glm.rotate(base, glm.radians(-90), glm.vec3(0,0,1))),
                             ((0,1,0), (0,1,0), base),
                             ((0,0,1), (0,0,1), glm.rotate(base, glm.radians(90), glm.vec3(1,0,0)))]:
            m = glm.translate(rot if axis[1] else glm.translate(base, glm.vec3(*axis)), glm.vec3(0,1,0) if axis[1] else glm.vec3(0,0,0))
            if axis[0]: m = glm.translate(glm.rotate(base, glm.radians(-90), glm.vec3(0,0,1)), glm.vec3(0,1,0))
            if axis[2]: m = glm.translate(glm.rotate(base, glm.radians(90), glm.vec3(1,0,0)), glm.vec3(0,1,0))
            if axis[1]: m = glm.translate(base, glm.vec3(0,1,0))
            uniform_matrix4(model_loc, glm.value_ptr(m))
            gl_state.glUniform3f(color_loc, *c)
            gl.glDrawArrays(gl.GL_TRIANGLES, 0, self.gizmo_cone_v_count)
        gl_state.glBindVertexArray(0)

    def draw_selected_brush_outline(self, projection, view, pos, size,
                                    brush_id=None, table=None):
        if 'simple' not in self.shaders:
            return
        shader, uniforms = self.shaders['simple'], self.uniforms['simple']
        gl_state.glUseProgram(shader)
        uniform_matrix4(uniforms['projection'], glm.value_ptr(projection))
        uniform_matrix4(uniforms['view'], glm.value_ptr(view))
        model_matrix = glm.scale(glm.translate(self._identity_mat4, glm.vec3(*pos)), glm.vec3(*size))
        uniform_matrix4(uniforms['model'], glm.value_ptr(model_matrix))
        gl_state.glUniform3f(uniforms['color'], 1.0, 1.0, 0.0)
        gl_state.glUniform1f(uniforms['alpha'], 1.0)
        edge_vao = self._ensure_edge_vao()
        gl.glLineWidth(1.0)
        # The selection is a SelectionOverlay (an id and copied numbers); a
        # convex brush's mesh is the one its geometry handle already resolved
        # for the brush passes -- no geometry record is read here.
        mesh = None
        if table is not None:
            slot = table.slot_of_id.get(brush_id)
            if slot is not None:
                gid = int(table.geometry_id[int(slot)])
                if gid >= 0:
                    meshes = self._geo_handles(table).meshes
                    if gid < len(meshes):
                        mesh = meshes[gid]
        if mesh is not None and mesh.edge_count:
            # Angled brush: outline its real convex edges instead of the AABB.
            gl_state.glBindVertexArray(mesh.edge_vao)
            gl.glDrawArrays(gl.GL_LINES, 0, mesh.edge_count)
        else:
            gl_state.glBindVertexArray(edge_vao)
            gl.glDrawArrays(gl.GL_LINES, 0, 24)
        gl_state.glBindVertexArray(0)

    def _ensure_edge_vao(self):
        """The unit cube's 12 edges as GL_LINES (24 vertices), made once."""
        if self._edge_vao is None:
            edge_vertices = np.array([
                -0.5,-0.5,-0.5,  0.5,-0.5,-0.5,  0.5,-0.5,-0.5,  0.5,-0.5, 0.5,
                 0.5,-0.5, 0.5, -0.5,-0.5, 0.5, -0.5,-0.5, 0.5, -0.5,-0.5,-0.5,
                -0.5, 0.5,-0.5,  0.5, 0.5,-0.5,  0.5, 0.5,-0.5,  0.5, 0.5, 0.5,
                 0.5, 0.5, 0.5, -0.5, 0.5, 0.5, -0.5, 0.5, 0.5, -0.5, 0.5,-0.5,
                -0.5,-0.5,-0.5, -0.5, 0.5,-0.5,  0.5,-0.5,-0.5,  0.5, 0.5,-0.5,
                 0.5,-0.5, 0.5,  0.5, 0.5, 0.5, -0.5,-0.5, 0.5, -0.5, 0.5, 0.5,
            ], dtype=np.float32)
            self._edge_vao = gl.glGenVertexArrays(1)
            gl_state.glBindVertexArray(self._edge_vao)
            vbo = gl.glGenBuffers(1)
            gl.glBindBuffer(gl.GL_ARRAY_BUFFER, vbo)
            gl.glBufferData(gl.GL_ARRAY_BUFFER, edge_vertices.nbytes, edge_vertices, gl.GL_STATIC_DRAW)
            gl.glEnableVertexAttribArray(0)
            gl.glVertexAttribPointer(0, 3, gl.GL_FLOAT, gl.GL_FALSE, 0, None)
            gl_state.glBindVertexArray(0)
            self._edge_vbo = vbo
        return self._edge_vao

    def draw_effect_billboard_aabb(self, projection, view, effect):
        """Draw the selected Effect billboard's editor-only world AABB.

        The bounds are derived from the same width/height and billboard basis
        used by the Effect shaders. EXPLOSION frame 10 uses its current shader
        growth factor so the preview box remains visually accurate.
        """
        width = effect.width
        height = effect.height
        explosion = effect.explosion

        right = np.asarray(
            (float(view[0][0]), float(view[1][0]), float(view[2][0])),
            dtype=np.float32,
        )
        right_norm = float(np.linalg.norm(right))
        if right_norm <= 1e-6:
            right = np.asarray((1.0, 0.0, 0.0), dtype=np.float32)
        else:
            right /= right_norm

        if explosion:
            up = np.asarray((0.0, 1.0, 0.0), dtype=np.float32)
            t = (10.0 - 0.5) / 16.0
            smooth = t * t * (3.0 - 2.0 * t)
            growth = 1.0 + 2.0 * smooth
        else:
            up = np.asarray(
                (float(view[0][1]), float(view[1][1]), float(view[2][1])),
                dtype=np.float32,
            )
            up_norm = float(np.linalg.norm(up))
            if up_norm <= 1e-6:
                up = np.asarray((0.0, 1.0, 0.0), dtype=np.float32)
            else:
                up /= up_norm
            growth = 1.0

        half_width = width * growth * 0.5
        half_height = height * growth * 0.5
        extents = (
            np.abs(right) * half_width
            + np.abs(up) * half_height
        )

        pos = np.asarray(effect.pos, dtype=np.float32)
        center = pos.copy()
        if explosion:
            center += up * half_height

        self.draw_aabb_bounds(
            projection,
            view,
            brush_aabb_bounds({
                'pos': center.tolist(),
                'size': (extents * 2.0).tolist(),
            }),
        )

    def draw_aabb_bounds(self, projection, view, bounds):
        """Draw a world-space AABB ``(lo_x, lo_y, lo_z, hi_x, hi_y, hi_z)``
        as orange dashed lines."""
        if 'simple' not in self.shaders:
            return
        shader, uniforms = self.shaders['simple'], self.uniforms['simple']
        gl_state.glUseProgram(shader)
        uniform_matrix4(uniforms['projection'], glm.value_ptr(projection))
        uniform_matrix4(uniforms['view'], glm.value_ptr(view))

        lo_x, lo_y, lo_z, hi_x, hi_y, hi_z = bounds
        corners = np.array([
            [lo_x, lo_y, lo_z], [hi_x, lo_y, lo_z],
            [hi_x, hi_y, lo_z], [lo_x, hi_y, lo_z],
            [lo_x, lo_y, hi_z], [hi_x, lo_y, hi_z],
            [hi_x, hi_y, hi_z], [lo_x, hi_y, hi_z],
        ], dtype=np.float32)
        edges = ((0,1),(1,2),(2,3),(3,0),(4,5),(5,6),(6,7),(7,4),(0,4),(1,5),(2,6),(3,7))
        dash, gap = 8.0, 5.0
        vertices = []
        for i0, i1 in edges:
            a, b = corners[i0], corners[i1]
            delta = b - a
            length = float(np.linalg.norm(delta))
            if length <= 1e-6:
                continue
            direction = delta / length
            cursor = 0.0
            while cursor < length:
                end = min(cursor + dash, length)
                p0, p1 = a + direction * cursor, a + direction * end
                vertices.extend((float(p0[0]), float(p0[1]), float(p0[2]),
                                 float(p1[0]), float(p1[1]), float(p1[2])))
                cursor += dash + gap
        if not vertices:
            return
        data = np.asarray(vertices, dtype=np.float32)
        vao = self._aabb_vao
        vbo = self._aabb_vbo
        if vao is None:
            vao = self._aabb_vao = gl.glGenVertexArrays(1)
            vbo = self._aabb_vbo = gl.glGenBuffers(1)
            gl_state.glBindVertexArray(vao)
            gl.glBindBuffer(gl.GL_ARRAY_BUFFER, vbo)
            gl.glEnableVertexAttribArray(0)
            gl.glVertexAttribPointer(0, 3, gl.GL_FLOAT, gl.GL_FALSE, 0, None)
            gl_state.glBindVertexArray(0)
        gl_state.glBindVertexArray(vao)
        gl.glBindBuffer(gl.GL_ARRAY_BUFFER, vbo)
        gl.glBufferData(gl.GL_ARRAY_BUFFER, data.nbytes, data, gl.GL_DYNAMIC_DRAW)
        gl_state.glUniform3f(uniforms['color'], 1.0, 140.0 / 255.0, 0.0)
        gl_state.glUniform1f(uniforms['alpha'], 1.0)
        self._set_line_width(1.0)
        gl.glDrawArrays(gl.GL_LINES, 0, len(vertices) // 3)
        gl_state.glBindVertexArray(0)

    def draw_face_highlight(self, projection, view, triangles):
        """Highlight a face: *triangles* is ``(n, 3)`` float32, world space
        (``engine.overlay_geometry.face_highlight_triangles``, built by the
        host from the brush -- the renderer sees no brush). The selected
        face: the Surface Inspector's, or the hovered one in Face Mode."""
        # Fio's accent orange (#F08000), as every other selection is.
        self._face_overlay(projection, view, triangles, (0.94, 0.5, 0.0), 0.4)

    def draw_face_hover(self, projection, view, triangles):
        """A faint highlight for the face under the cursor while another is
        selected (the Surface Inspector's): what a click would pick, drawn
        so it cannot be mistaken for the face being edited. Optional for a
        renderer; the host looks it up with ``getattr``."""
        self._face_overlay(projection, view, triangles, (1.0, 1.0, 1.0), 0.15)

    def _face_overlay(self, projection, view, triangles, colour, alpha):
        if triangles is None or not len(triangles) or 'simple' not in self.shaders:
            return
        shader, uniforms = self.shaders['simple'], self.uniforms['simple']
        gl_state.glUseProgram(shader)
        uniform_matrix4(uniforms['projection'], glm.value_ptr(projection))
        uniform_matrix4(uniforms['view'], glm.value_ptr(view))
        uniform_matrix4(uniforms['model'], glm.value_ptr(self._identity_mat4))
        gl_state.glEnable(gl.GL_BLEND)
        gl_state.glBlendFunc(gl.GL_SRC_ALPHA, gl.GL_ONE_MINUS_SRC_ALPHA)
        gl_state.glUniform3f(uniforms['color'], *colour)
        gl_state.glUniform1f(uniforms['alpha'], alpha)
        self._draw_face_highlight_verts(
            np.ascontiguousarray(triangles, dtype=np.float32).ravel(), uniforms)
        gl_state.glDisable(gl.GL_BLEND)
        gl_state.glUseProgram(0)

    def _draw_face_highlight_verts(self, verts, uniforms):
        """Upload and draw a fill+wire face highlight for arbitrary geometry."""
        v_data = np.asarray(verts, dtype=np.float32)
        n = len(v_data) // 3
        if self.face_highlight_vao is None:
            self.face_highlight_vao = gl.glGenVertexArrays(1)
            self.face_highlight_vbo = gl.glGenBuffers(1)
            gl_state.glBindVertexArray(self.face_highlight_vao)
            gl.glBindBuffer(gl.GL_ARRAY_BUFFER, self.face_highlight_vbo)
            gl.glVertexAttribPointer(0, 3, gl.GL_FLOAT, gl.GL_FALSE, 0, None)
            gl.glEnableVertexAttribArray(0)
            gl_state.glBindVertexArray(0)
        gl_state.glBindVertexArray(self.face_highlight_vao)
        gl.glBindBuffer(gl.GL_ARRAY_BUFFER, self.face_highlight_vbo)
        # Orphan-and-refill so the buffer resizes for any face vertex count.
        gl.glBufferData(gl.GL_ARRAY_BUFFER, v_data.nbytes, v_data, gl.GL_DYNAMIC_DRAW)
        gl.glDrawArrays(gl.GL_TRIANGLES, 0, n)
        gl_state.glUniform3f(uniforms['color'], 1.0, 1.0, 1.0)
        gl_state.glUniform1f(uniforms['alpha'], 1.0)
        gl_state.glPolygonMode(gl.GL_FRONT_AND_BACK, gl.GL_LINE)
        gl.glDrawArrays(gl.GL_TRIANGLES, 0, n)
        gl_state.glPolygonMode(gl.GL_FRONT_AND_BACK, gl.GL_FILL)
        gl_state.glBindVertexArray(0)

    def draw_lens_water(self, drops, viewport) -> int:
        """Water on the camera's lens (engine.lens_water): *drops*
        ``[(x, y, radius, wetness, stretch)]`` (screen fractions, y down) over
        the finished frame in *viewport* ``(x, y, w, h)``; how many were drawn.

        An optional extra, not part of the locked renderer contract: the host
        calls it when a renderer has it (every renderer built on RendererCore
        does). The pass is made on first use; with no drops nothing is done
        (core.lens_water_gl)."""
        lens = getattr(self, '_lens_water_pass', None)
        if not drops:
            return 0
        if lens is None:
            from .lens_water_gl import LensWaterPass
            lens = self._lens_water_pass = LensWaterPass()
        return lens.draw(drops, viewport)

    def draw_clip_faces(self, projection, view, vertices, version=None,
                        both_sides=False, alpha=None):
        """Clip brushes, see-through, while editing (:mod:`.clip_pass`):
        *vertices* ``(n, 5)`` float32 ``x, y, z, u, v`` rows, three per
        triangle (``engine.overlay_geometry.clip_triangles``); the upload is
        kept while *version* is unchanged; *both_sides* when the eye is in
        a clip brush; *alpha* its opacity (None: ``clip_pass.ALPHA``).
        Optional for a renderer; the host looks it up with ``getattr``."""
        clip = getattr(self, '_clip_pass', None)
        if clip is None:
            from .clip_pass import ClipPass
            clip = self._clip_pass = ClipPass()
        clip.draw(self, projection, view, vertices, version, both_sides, alpha)

    def draw_component_overlay(self, projection, view, overlay, version=None):
        """Draw vertex/edge/face handles for the brushes being component-edited.

        ``overlay`` is the dict the editor's ComponentController hands over:
        ``points`` / ``hot_points`` (N, 3) and ``lines`` / ``hot_lines``
        (M, 2, 3), already ``float32``.  Nothing is computed here — the arrays
        are built by the editor when the selection or geometry changes and are
        uploaded again only when ``version`` moves, so hovering costs one
        integer comparison and a draw call rather than a geometry rebuild.
        """
        if 'simple' not in self.shaders or not overlay:
            return
        points = overlay.get('points')
        hot_points = overlay.get('hot_points')
        lines = overlay.get('lines')
        hot_lines = overlay.get('hot_lines')
        if not (len(points) or len(hot_points) or len(lines) or len(hot_lines)):
            return

        if version is None or self._component_overlay_version != version:
            # One interleaved buffer for the whole overlay: four contiguous
            # runs (cold lines, hot lines, cold points, hot points) so the
            # draw below is four glDrawArrays with no per-handle work.
            def _flat(arr):
                return (np.asarray(arr, dtype=np.float32).reshape(-1)
                        if len(arr) else np.zeros(0, dtype=np.float32))
            cold_l, hot_l = _flat(lines), _flat(hot_lines)
            cold_p, hot_p = _flat(points), _flat(hot_points)
            data = np.concatenate((cold_l, hot_l, cold_p, hot_p)) \
                if (len(cold_l) or len(hot_l) or len(cold_p) or len(hot_p)) \
                else np.zeros(0, dtype=np.float32)
            self._component_overlay_data = data
            self._component_overlay_counts = (
                len(cold_l) // 3, len(hot_l) // 3,
                len(cold_p) // 3, len(hot_p) // 3)
            self._component_overlay_version = version
            self._component_overlay_dirty = True

        counts = self._component_overlay_counts
        if not counts or not any(counts):
            return

        shader, uniforms = self.shaders['simple'], self.uniforms['simple']
        gl_state.glUseProgram(shader)
        uniform_matrix4(uniforms['projection'], glm.value_ptr(projection))
        uniform_matrix4(uniforms['view'], glm.value_ptr(view))
        uniform_matrix4(uniforms['model'], glm.value_ptr(self._identity_mat4))
        gl_state.glUniform1f(uniforms['alpha'], 1.0)

        if self._component_overlay_vao is None:
            self._component_overlay_vao = gl.glGenVertexArrays(1)
            self._component_overlay_vbo = gl.glGenBuffers(1)
            gl_state.glBindVertexArray(self._component_overlay_vao)
            gl.glBindBuffer(gl.GL_ARRAY_BUFFER, self._component_overlay_vbo)
            gl.glVertexAttribPointer(0, 3, gl.GL_FLOAT, gl.GL_FALSE, 0, None)
            gl.glEnableVertexAttribArray(0)
            gl_state.glBindVertexArray(0)

        gl_state.glBindVertexArray(self._component_overlay_vao)
        gl.glBindBuffer(gl.GL_ARRAY_BUFFER, self._component_overlay_vbo)
        if self._component_overlay_dirty:
            data = self._component_overlay_data
            gl.glBufferData(gl.GL_ARRAY_BUFFER, data.nbytes, data,
                            gl.GL_DYNAMIC_DRAW)
            self._component_overlay_dirty = False

        cold_lines, hot_lines_n, cold_points, hot_points_n = counts
        # Handles are editor furniture: they must stay visible through the
        # geometry they belong to, so the depth test is off for this pass.
        depth_was_on = gl.glIsEnabled(gl.GL_DEPTH_TEST)
        gl_state.glDisable(gl.GL_DEPTH_TEST)
        offset = 0
        if cold_lines:
            gl_state.glUniform3f(uniforms['color'], 0.45, 0.78, 1.0)
            self._set_line_width(1.0)
            gl.glDrawArrays(gl.GL_LINES, offset, cold_lines)
        offset += cold_lines
        if hot_lines_n:
            gl_state.glUniform3f(uniforms['color'], 1.0, 0.66, 0.16)
            # Hardware that cannot draw a wide line reports a range of [1, 1],
            # and the highlight then reads by colour alone — which is why the
            # hot and cold colours are far apart rather than two shades of one.
            self._set_line_width(2.0)
            gl.glDrawArrays(gl.GL_LINES, offset, hot_lines_n)
        offset += hot_lines_n
        if cold_points:
            gl_state.glUniform3f(uniforms['color'], 0.45, 0.78, 1.0)
            self._set_point_size(6.0)
            gl.glDrawArrays(gl.GL_POINTS, offset, cold_points)
        offset += cold_points
        if hot_points_n:
            gl_state.glUniform3f(uniforms['color'], 1.0, 0.66, 0.16)
            self._set_point_size(9.0)
            gl.glDrawArrays(gl.GL_POINTS, offset, hot_points_n)
        self._set_line_width(1.0)
        self._set_point_size(1.0)
        if depth_was_on:
            gl_state.glEnable(gl.GL_DEPTH_TEST)
        gl_state.glBindVertexArray(0)
        gl_state.glUseProgram(0)

    def draw_path_node_cubes(self, projection, view, table, slots):
        """The editor's PathNode markers for the entity table's node *slots*."""
        if 'simple' not in self.shaders or table is None:
            return
        if not len(slots):
            return

        shader, uniforms = self.shaders['simple'], self.uniforms['simple']
        gl_state.glUseProgram(shader)
        uniform_matrix4(uniforms['projection'], glm.value_ptr(projection))
        uniform_matrix4(uniforms['view'], glm.value_ptr(view))
        gl_state.glUniform3f(uniforms['color'], 1.0, 0.5, 0.0)
        gl_state.glUniform1f(uniforms['alpha'], 1.0)
        cube_size = 16.0
        gl_state.glBindVertexArray(self.vaos['cube'])
        for x, y, z in table.pos[slots].tolist():
            model_matrix = glm.scale(glm.translate(self._identity_mat4,
                                                   glm.vec3(x, y, z)),
                                     glm.vec3(cube_size, cube_size, cube_size))
            uniform_matrix4(uniforms['model'], glm.value_ptr(model_matrix))
            gl.glDrawArrays(gl.GL_TRIANGLES, 0, 36)
            self.render_stats.draw_calls += 1
        gl_state.glBindVertexArray(0)
        gl_state.glUseProgram(0)

    def draw_portal_wireframes(self, projection, view, portal_table,
                               portal_slots, play_mode=False):
        """Draw portal editor wireframes directly from EntityTable columns.

        Portal rendering has one numerical source of truth: topology, aperture
        geometry, active/fade state, colour and rim visibility all live in the
        dense entity projection. This overlay deliberately does not accept a
        Thing collection, so the renderer cannot fall back to the old
        Portal-object walk.
        """
        if 'simple' not in self.shaders or portal_table is None:
            return
        if portal_slots is None:
            return
        portal_slots = np.asarray(portal_slots, dtype=np.int32)
        if not len(portal_slots):
            return

        show = portal_table.portal_show_rim[portal_slots]
        slots = portal_slots[show]
        if not len(slots):
            return

        shader, uniforms = self.shaders['simple'], self.uniforms['simple']
        gl_state.glUseProgram(shader)
        uniform_matrix4(uniforms['projection'], glm.value_ptr(projection))
        uniform_matrix4(uniforms['view'], glm.value_ptr(view))
        gl_state.glUniform1f(uniforms['alpha'], 1.0)

        if self._portal_outline_vao is None:
            self._portal_outline_vao = gl.glGenVertexArrays(1)
            self._portal_outline_vbo = gl.glGenBuffers(1)
            gl_state.glBindVertexArray(self._portal_outline_vao)
            gl.glBindBuffer(gl.GL_ARRAY_BUFFER, self._portal_outline_vbo)
            gl.glBufferData(gl.GL_ARRAY_BUFFER, 4 * 3 * 4,
                            None, gl.GL_DYNAMIC_DRAW)
            gl.glVertexAttribPointer(
                0, 3, gl.GL_FLOAT, gl.GL_FALSE, 12, ctypes.c_void_p(0))
            gl.glEnableVertexAttribArray(0)
            gl_state.glBindVertexArray(0)

        if self._portal_normal_vao is None:
            self._portal_normal_vao = gl.glGenVertexArrays(1)
            self._portal_normal_vbo = gl.glGenBuffers(1)
            gl_state.glBindVertexArray(self._portal_normal_vao)
            gl.glBindBuffer(gl.GL_ARRAY_BUFFER, self._portal_normal_vbo)
            gl.glBufferData(gl.GL_ARRAY_BUFFER, 2 * 3 * 4,
                            None, gl.GL_DYNAMIC_DRAW)
            gl.glVertexAttribPointer(
                0, 3, gl.GL_FLOAT, gl.GL_FALSE, 12, ctypes.c_void_p(0))
            gl.glEnableVertexAttribArray(0)
            gl_state.glBindVertexArray(0)

        gl.glLineWidth(1.0)
        model_loc = uniforms['model']
        color_loc = uniforms['color']
        uniform_matrix4(model_loc, glm.value_ptr(self._identity_mat4))

        for slot_value in slots:
            slot = int(slot_value)
            r, g, b = portal_table.portal_color[slot]
            if not bool(portal_table.portal_active[slot]):
                r, g, b = r * 0.4, g * 0.4, b * 0.4

            # The target link is already resolved to an integer slot. A missing
            # target is one scalar comparison, not a second Portal object scan.
            if int(portal_table.portal_target_slot[slot]) < 0:
                r, g, b = 0.86, 0.24, 0.24

            corners = self._portal_slot_corners(portal_table, slot)
            vdata = np.asarray(corners, dtype=np.float32).reshape(-1)
            gl.glBindBuffer(gl.GL_ARRAY_BUFFER, self._portal_outline_vbo)
            gl.glBufferSubData(gl.GL_ARRAY_BUFFER, 0, vdata.nbytes, vdata)
            gl_state.glUniform3f(color_loc, float(r), float(g), float(b))
            gl_state.glBindVertexArray(self._portal_outline_vao)
            gl.glDrawArrays(gl.GL_LINE_LOOP, 0, 4)

            basis = portal_table.portal_basis[slot]
            normal = basis[2]
            pos = portal_table.pos[slot]
            arrow_len = float(portal_table.portal_width_height[slot, 0]) * 0.4
            nline = np.asarray(
                (
                    float(pos[0]), float(pos[1]), float(pos[2]),
                    float(pos[0] + normal[0] * arrow_len),
                    float(pos[1] + normal[1] * arrow_len),
                    float(pos[2] + normal[2] * arrow_len),
                ),
                dtype=np.float32,
            )
            gl.glBindBuffer(gl.GL_ARRAY_BUFFER, self._portal_normal_vbo)
            gl.glBufferSubData(gl.GL_ARRAY_BUFFER, 0, nline.nbytes, nline)
            gl_state.glUniform3f(
                color_loc,
                min(1.0, float(r) * 1.6),
                min(1.0, float(g) * 1.6),
                min(1.0, float(b) * 1.6),
            )
            gl_state.glBindVertexArray(self._portal_normal_vao)
            gl.glDrawArrays(gl.GL_LINES, 0, 2)

        gl.glLineWidth(1.0)
        gl_state.glBindVertexArray(0)
        gl_state.glUseProgram(0)

    def _line_buffer(self, vertices):
        """Bind the shared dynamic line buffer holding *vertices* (float32,
        flat xyz): one vertex array for every overlay that draws loose lines,
        grown when a frame needs more."""
        if self._conn_line_vao is None:
            self._conn_line_vao = gl.glGenVertexArrays(1)
            self._conn_line_vbo = gl.glGenBuffers(1)
            self._conn_line_capacity = 0
            gl_state.glBindVertexArray(self._conn_line_vao)
            gl.glBindBuffer(gl.GL_ARRAY_BUFFER, self._conn_line_vbo)
            gl.glVertexAttribPointer(0, 3, gl.GL_FLOAT, gl.GL_FALSE, 0, None)
            gl.glEnableVertexAttribArray(0)
        gl_state.glBindVertexArray(self._conn_line_vao)
        gl.glBindBuffer(gl.GL_ARRAY_BUFFER, self._conn_line_vbo)
        if vertices.nbytes > self._conn_line_capacity:
            self._conn_line_capacity = max(vertices.nbytes, 1024 * 1024)
            gl.glBufferData(gl.GL_ARRAY_BUFFER, self._conn_line_capacity, None,
                            gl.GL_DYNAMIC_DRAW)
        gl.glBufferSubData(gl.GL_ARRAY_BUFFER, 0, vertices.nbytes, vertices)

    def draw_connection_lines(self, projection, view, segments, colours):
        """Editor I/O links: *segments* ``(n, 2, 3)`` and *colours* ``(n, 3)``
        float32 (``engine.overlay_geometry.connection_segments``)."""
        if segments is None or not len(segments) or 'simple' not in self.shaders:
            return
        vertices = np.ascontiguousarray(segments, dtype=np.float32).ravel()
        shader, uniforms = self.shaders['simple'], self.uniforms['simple']
        gl_state.glUseProgram(shader)
        uniform_matrix4(uniforms['projection'], glm.value_ptr(projection))
        uniform_matrix4(uniforms['view'], glm.value_ptr(view))
        uniform_matrix4(uniforms['model'], glm.value_ptr(self._identity_mat4))
        gl_state.glUniform1f(uniforms['alpha'], 1.0)
        self._line_buffer(vertices)
        color_loc = uniforms['color']
        for i, (r, g, b) in enumerate(np.asarray(colours, dtype=np.float32).tolist()):
            gl_state.glUniform3f(color_loc, r, g, b)
            gl.glDrawArrays(gl.GL_LINES, i*2, 2)
        gl_state.glBindVertexArray(0)
        gl_state.glUseProgram(0)

    def draw_collision_visualization(self, projection, view, vertices, runs):
        """Debug wireframes of collision shapes: GL_LINES *vertices*
        ``(n, 3)`` float32 and *runs* of ``(first, count, (r, g, b))``, drawn
        in order (``engine.overlay_geometry.collision_wireframes``)."""
        if vertices is None or not len(vertices) or 'simple' not in self.shaders:
            return
        shader, uniforms = self.shaders['simple'], self.uniforms['simple']
        gl_state.glUseProgram(shader)
        uniform_matrix4(uniforms['projection'], glm.value_ptr(projection))
        uniform_matrix4(uniforms['view'], glm.value_ptr(view))
        uniform_matrix4(uniforms['model'], glm.value_ptr(self._identity_mat4))
        gl_state.glUniform1f(uniforms['alpha'], 1.0)
        # Clamped to what the driver supports (a core profile need only
        # offer 1.0); the helper caches the queried range.
        self._set_line_width(2.0)
        self._line_buffer(np.ascontiguousarray(vertices, dtype=np.float32).ravel())
        for first, count, colour in runs:
            gl_state.glUniform3f(uniforms['color'], *colour)
            gl.glDrawArrays(gl.GL_LINES, int(first), int(count))
        gl_state.glBindVertexArray(0)
        gl.glLineWidth(1.0)
        gl_state.glUseProgram(0)

    def _draw_selection_overlays(self, projection, view, selection, table):
        """Outline, dashed bounds, Effect box and gizmo of a SelectionOverlay."""
        if selection.outline is not None:
            pos, size = selection.outline
            self.draw_selected_brush_outline(
                projection, view, pos, size, selection.brush_id, table=table)
        if selection.dashed_bounds is not None:
            self.draw_aabb_bounds(projection, view, selection.dashed_bounds)
        if selection.effect_billboard is not None:
            self.draw_effect_billboard_aabb(
                projection, view, selection.effect_billboard)
        if selection.gizmo_pos is not None:
            self.render_gizmo(projection, view, selection.gizmo_pos)

    def draw_bullet_marks(self, projection, view, marks):
        """Impact marks as small dark cubes (Renderer contract), in one draw.

        *marks* is ``LogicCombat.mark_positions()``: an ``(n, 3)`` array that
        stays the same object until a mark is made or expires, so the cubes
        are built and uploaded only then (``{'pos': ...}`` mappings are
        accepted too). Each mark used to be its own model matrix and draw
        call, every frame.
        """
        if marks is None or not len(marks) or 'simple' not in self.shaders:
            return
        count = self._bullet_mark_buffer(marks)
        if not count:
            gl_state.glBindVertexArray(0)
            return
        gl_state.glEnable(gl.GL_BLEND)
        gl_state.glBlendFunc(gl.GL_SRC_ALPHA, gl.GL_ONE_MINUS_SRC_ALPHA)
        shader = self.shaders['simple']
        uniforms = self.uniforms['simple']
        gl_state.glUseProgram(shader)
        uniform_matrix4(uniforms['projection'], glm.value_ptr(projection))
        uniform_matrix4(uniforms['view'], glm.value_ptr(view))
        uniform_matrix4(uniforms['model'], glm.value_ptr(self._identity_mat4))
        gl_state.glUniform3f(uniforms['color'], 0.0, 0.0, 0.0)
        # Set, not inherited: the program's alpha was whatever the last
        # overlay left (0 -- invisible marks -- if none had run).
        gl_state.glUniform1f(uniforms['alpha'], 1.0)
        gl.glDrawArrays(gl.GL_TRIANGLES, 0, count)
        gl_state.glBindVertexArray(0)
        gl_state.glDisable(gl.GL_BLEND)

    def _bullet_mark_buffer(self, marks):
        """Bind the bullet marks' vertex array, rebuilt only when *marks* is
        a different array from last time; returns its vertex count."""
        if not isinstance(marks, np.ndarray) or marks is not self._bullet_mark_source:
            if isinstance(marks, np.ndarray):
                positions = np.asarray(marks, dtype=np.float32).reshape(-1, 3)
            else:
                positions = np.array(
                    [[float(c) for c in m['pos'][:3]] for m in marks
                     if m.get('pos') is not None],
                    dtype=np.float32).reshape(-1, 3)
            # A 2-unit cube about each mark, already in world space.
            vertices = np.ascontiguousarray(
                (CUBE_POSITIONS * 2.0)[None, :, :] + positions[:, None, :],
                dtype=np.float32)
            if self._bullet_mark_vao is None:
                self._bullet_mark_vao = gl.glGenVertexArrays(1)
                self._bullet_mark_vbo = gl.glGenBuffers(1)
                gl_state.glBindVertexArray(self._bullet_mark_vao)
                gl.glBindBuffer(gl.GL_ARRAY_BUFFER, self._bullet_mark_vbo)
                gl.glVertexAttribPointer(0, 3, gl.GL_FLOAT, gl.GL_FALSE, 0, None)
                gl.glEnableVertexAttribArray(0)
            gl_state.glBindVertexArray(self._bullet_mark_vao)
            gl.glBindBuffer(gl.GL_ARRAY_BUFFER, self._bullet_mark_vbo)
            if vertices.size:
                gl.glBufferData(gl.GL_ARRAY_BUFFER, vertices.nbytes, vertices,
                                gl.GL_DYNAMIC_DRAW)
            self._bullet_mark_source = marks
            self._bullet_mark_count = int(len(positions)) * 36
            self.bullet_mark_uploads += 1
        else:
            gl_state.glBindVertexArray(self._bullet_mark_vao)
        return self._bullet_mark_count
