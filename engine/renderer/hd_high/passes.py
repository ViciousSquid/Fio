"""HDHighRenderer's draw passes shared by every display mode.

Glow brushes, terrain, models, sprites, glasses, billboards, effects, the
transparent water/glass/fog passes, and the instanced run submission the
brush passes use. Each display mode's own brush drawing is in its subfolder:
``textured/``, ``solid_lit/``, ``wireframe/`` and ``overlay/``.
"""

import ctypes
import time
import weakref
from contextlib import contextmanager

import glm
import numpy as np
import OpenGL.GL as gl
from engine.renderer.core import gl_state

from engine import change_detection, render_table
from engine import shaders
from engine.effect_table import FAMILY_EXPLOSION, FAMILY_PARTICLES
from engine.entity_table import _CLOCK_ORIGIN
from engine.render_keys import runs_in_order, sort_into_runs
from engine.shaders import EXPLOSION_TIME_WRAP
from ..api import WATER_QUALITIES
from ..core.terrain_gl import TerrainGL
from .core_ext import HDTerrainGL, model_draw_groups
from ..core.diagnostics import timed_pass
from ..core.uniform_rows import uniform_rows
from .explosion_rows import any_haze, as_float32, explosion_rows, same_rows
from .instancing import ModelPlan, _entity_versions
from ..core.heat_haze import draw_heat_haze, haze_rows
from ..core.pickup_pass import PickupPassMixin
from ..core.raw_calls import (
    buffer_sub_data, draw_elements, draw_elements_instanced, uniform_matrix4)


def _tinted(colour, tint):
    """A flat model colour multiplied by the Prop's tint (None: unchanged)."""
    if not tint:
        return tuple(colour)
    return (colour[0] * tint[0], colour[1] * tint[1], colour[2] * tint[2])


def _set_model_tint(uniforms, tint):
    """Set a textured model shader's tint, or clear it for the next draw.

    Brushes draw with the same program and never set it, so a model that sets
    a tint clears it again once drawn.
    """
    location = uniforms['model_tint']
    if location != -1:
        if tint:
            gl_state.glUniform4f(location, tint[0], tint[1], tint[2], 1.0)
        else:
            gl_state.glUniform4f(location, 0.0, 0.0, 0.0, 0.0)


def _set_model_emissive(uniforms, emissive):
    """Set the glTF material's linear emissiveFactor for this model draw."""
    location = uniforms['emissive_factor']
    if location is not None and location != -1:
        gl_state.glUniform3f(location, emissive[0], emissive[1], emissive[2])



#: A draw of the model plan that sets no surface (a whole-model draw).
_NO_SURFACE = object()


class _ModelSends:
    """What one model pass has sent each program, so that a material group
    sends only what differs from the group before it.

    A model's groups mostly share their emissive factor, opacity and often
    their colour: five reel models are 135 groups a frame, and every group
    sent all three whether or not they had changed (320 of the frame's 719
    GL calls). A uniform is program state, so what a program was last sent
    in this pass is what it holds; nothing is assumed of what it held before
    the pass, whose first send to each program always goes out.

    The blend state a clear material puts back is asked of GL once a pass
    rather than once a group: each group restores it, so it is the same for
    the next.
    """

    __slots__ = ('_sent', '_blend_state')

    def __init__(self):
        self._sent = {}
        self._blend_state = None

    def _changed(self, uniforms, name, value):
        key = (id(uniforms), name)
        if self._sent.get(key) == value:
            return False
        self._sent[key] = value
        return True

    def emissive(self, uniforms, emissive):
        location = uniforms['emissive_factor']
        if location is None or location == -1:
            return
        value = (float(emissive[0]), float(emissive[1]), float(emissive[2]))
        if self._changed(uniforms, 'emissive_factor', value):
            gl_state.glUniform3f(location, *value)

    def colour(self, uniforms, colour):
        value = (float(colour[0]), float(colour[1]), float(colour[2]))
        if self._changed(uniforms, 'object_color', value):
            gl_state.glUniform3f(uniforms['object_color'], *value)

    def alpha(self, uniforms, alpha):
        value = float(alpha)
        if self._changed(uniforms, 'alpha', value):
            gl_state.glUniform1f(uniforms['alpha'], value)

    @contextmanager
    def material(self, uniforms, alpha):
        """Blend clear model surfaces without writing their depth over the ink.

        Opaque materials retain the caller's state, including respawn fades.
        """
        self.alpha(uniforms, alpha)
        if alpha >= 1.0:
            yield
            return
        state = self._blend_state
        if state is None:
            state = self._blend_state = (
                gl_state.is_enabled(gl.GL_BLEND),
                gl_state.depth_mask(),
                list(gl_state.blend_func()))
        blend, depth_write, blend_func = state
        gl_state.glEnable(gl.GL_BLEND)
        gl_state.glBlendFunc(gl.GL_SRC_ALPHA, gl.GL_ONE_MINUS_SRC_ALPHA)
        gl_state.glDepthMask(gl.GL_FALSE)
        try:
            yield
        finally:
            gl_state.glDepthMask(depth_write)
            gl_state.glBlendFuncSeparate(*blend_func)
            if not blend:
                gl_state.glDisable(gl.GL_BLEND)



class _SpriteBatch:
    """One sprite pass's packed instance rows (per view and use), and what
    they were packed from. See ``PassesMixin._sprite_batch``."""

    __slots__ = ('known', 'count', 'layered', 'data', 'textures')

    def __init__(self):
        #: id(table) -> (weakref(table), its versions, the rows it was
        #: handed, its texture ids, the view's state): the tables for which
        #: these rows are known to be what packing would give.
        self.known = {}
        self.count = 0
        self.layered = False
        self.data = None
        self.textures = None


class PassesMixin(PickupPassMixin):
    """HDHighRenderer's draw passes."""

    def _model_draw_groups(self, obj):
        """A model's draw groups, with their surface values (core_ext)."""
        return model_draw_groups(self, obj)

    #: Water rendering tiers. 'cheap': refraction, waves, sky reflection and
    #: foam at the brush edges - no extra copies. 'expensive': additionally
    #: copies the depth buffer once per water pass for depth-based colour,
    #: shoreline foam, caustics and screen-space reflections.
    WATER_QUALITIES = WATER_QUALITIES

    @classmethod
    def normalize_water_quality(cls, value) -> str:
        value = str(value or '').strip().lower()
        return value if value in cls.WATER_QUALITIES else 'expensive'

    def _submit_brush_runs(self, program_name, projection, view, lights,
                           run_starts, run_texture, run_first, vertex_count,
                           fill_mode=gl.GL_FILL, stream=None):
        """Submit sorted brush runs. The one place brush geometry reaches GL.

        A *run* is a stretch of items whose render key is equal, so everything
        it contains shares the GPU state that key encodes.  That state is
        established once here -- the texture bind, and the vertex range the
        cube face occupies -- and everything that differs inside the run
        travels as instance data, already packed into the shared buffer.

        What is left between draws is exactly what changed: a texture bind when
        this run's texture is not the one already bound, and the vertex array
        for the row the run starts at, which stands in for the base-instance
        offset OpenGL 3.3 does not have.

        *run_texture* may be zero for a pass that binds no texture; the lit
        pass is such a pass, and passing zero is how it says so rather than by
        taking a different route to the GPU.
        """
        self._begin_instanced_pass(program_name, projection, view, lights)
        # GL_LINE when the lit pass draws the Wireframe display mode.
        gl_state.glPolygonMode(gl.GL_FRONT_AND_BACK, fill_mode)
        # Each run reads the stream from the row it starts at, through the
        # vertex array kept for that row (_brush_run_vao).
        run_vaos = stream.run_vaos

        current_tex = None
        triangles = vertex_count // 3
        for run in range(len(run_starts) - 1):
            begin = int(run_starts[run])
            length = int(run_starts[run + 1]) - begin
            if length <= 0:
                continue
            tex_id = int(run_texture[run])
            if tex_id and tex_id != current_tex:
                gl_state.glBindTexture(gl.GL_TEXTURE_2D, tex_id)
                current_tex = tex_id
                self.render_stats.batched_draws += 1
                if self._env_active:
                    self._bind_material_maps(program_name, tex_id)
            vao = run_vaos.get(begin)
            if vao is None:
                vao = self._brush_run_vao(stream, begin)
            gl_state.glBindVertexArray(vao)
            gl.glDrawArraysInstanced(gl.GL_TRIANGLES, int(run_first[run]),
                                     vertex_count, length)
            self.render_stats.draw_calls += 1
            self.render_stats.visible_tris += triangles * length
        gl_state.glBindVertexArray(0)

    def _begin_instanced_pass(self, name, projection, view, lights):
        """Bind an instanced brush program and its per-pass uniform state."""
        program = self.shaders[name]
        uniforms = self.uniforms[name]
        gl_state.glUseProgram(program)
        self._current_shader = program
        self._upload_lights_once(name, lights)
        uniform_matrix4(uniforms['projection'], glm.value_ptr(projection))
        uniform_matrix4(uniforms['view'], glm.value_ptr(view))
        return uniforms

    #: How the batched path submits a (texture, page) group of faces:
    #: ``'elements'`` (one glDrawElements over a cached 16-bit index list) or
    #: ``'multidraw'`` (one glMultiDrawArrays over the faces' ranges); ``'off'``
    #: draws every convex face through the per-mesh path. Indexed was faster
    #: on both drivers measured (llvmpipe, softpipe), multi-draw slower than
    #: the per-mesh path on softpipe, so neither is assumed: settings.ini's
    #: ``[Renderer] geo_batching`` chooses.
    GEO_BATCHING = ('elements', 'multidraw', 'off')
    geo_batching = 'elements'

    @timed_pass('glow brushes')
    def draw_glow_brushes(self, projection, view, camera_pos, brushes, lights,
                          config, table):
        """Overbright brushes.

        With *table*, ``brushes`` is an array of slots: the
        overbright colour was resolved into ``glow_colour`` when the brush was
        edited, so the per-brush ``[min(c * intensity, 10.0) for c in base]``
        list comprehension no longer runs per frame.
        """
        if len(brushes) == 0 or 'lit' not in self.shaders:
            return
        shader, uniforms = self.shaders['lit'], self.uniforms['lit']
        gl_state.glUseProgram(shader)
        self._current_shader = shader
        self._upload_lights_once('lit', lights)
        proj_ptr = glm.value_ptr(projection)
        view_ptr = glm.value_ptr(view)
        uniform_matrix4(uniforms['projection'], proj_ptr)
        uniform_matrix4(uniforms['view'], view_ptr)
        _set_model_emissive(uniforms, (0.0, 0.0, 0.0))
        gl_state.glBindVertexArray(self.vaos['cube'])
        gl_state.glPolygonMode(gl.GL_FRONT_AND_BACK, gl.GL_FILL)
        model_loc      = uniforms['model']
        color_loc      = uniforms['object_color']
        alpha_loc      = uniforms['alpha']
        normal_mat_loc = uniforms.get('normalMatrix', -1)
        if normal_mat_loc is None:
            normal_mat_loc = -1
        cube_vao = self.vaos['cube']
        bound_vao = cube_vao

        models, normals = self._frame_transforms(table, brushes)
        colours = table.glow_colour[brushes]
        geometry = (table.class_bits[brushes]
                    & render_table.CLASS_HAS_GEOMETRY) != 0
        geo_meshes = self._prepare_geo_meshes(table, brushes)


        # An emissive brush (neon) is a light source, not a lit surface: it
        # is drawn with no lights, so it is the same brightness end to end
        # instead of brightest next to its own light. Looked at only when the
        # map has one.
        emissive = None
        lights_loc, lights_on, lights_now = -1, 0, 0
        if len(table.emissive_slots):
            emissive = table.is_emissive(brushes)
            if emissive.any():
                # The count _upload_lights_once just set (and remembers).
                lights_loc = uniforms['active_lights']
                if lights_loc is None:
                    lights_loc = -1
                if lights_loc != -1:
                    lights_on = lights_now = int(
                        getattr(uniforms, 'active_lights', 0) or 0)
            else:
                emissive = None

        if (self.batch_lit_geometry and 'lit_geo_batched' in self.shaders
                and 'lit_brush_instanced' in self.shaders
                and self._cube_vbo is not None
                and self._draw_glow_batched(
                    projection, view, lights, table, brushes, colours, geometry,
                    emissive if emissive is not None and lights_loc != -1 else None)):
            # Drawn as table runs; the pass ends as the loop below leaves it.
            gl_state.glUseProgram(shader)
            self._current_shader = shader
            gl_state.glBindVertexArray(0)
            return

        upload_model = uniform_rows('mat4', models)
        upload_normal = uniform_rows('mat3', normals)
        upload_colour = uniform_rows('vec3', colours)
        for index in range(len(brushes)):
            self.render_stats.visible_tris += 12
            upload_model(model_loc, index)
            if normal_mat_loc != -1:
                upload_normal(normal_mat_loc, index)
            upload_colour(color_loc, index)
            if emissive is not None and lights_loc != -1:
                wanted = 0 if emissive[index] else lights_on
                if wanted != lights_now:
                    gl_state.glUniform1i(lights_loc, wanted)
                    lights_now = wanted
            has_geometry = bool(geometry[index])
            gl_state.glUniform1f(alpha_loc, 1.0)
            mesh = None
            if has_geometry:
                mesh = geo_meshes.get(int(table.geometry_id[int(brushes[index])]))
            if mesh is not None:
                if bound_vao != mesh.vao:
                    gl_state.glBindVertexArray(mesh.vao)
                    bound_vao = mesh.vao
                gl.glDrawArrays(gl.GL_TRIANGLES, 0, mesh.count)
            else:
                if bound_vao != cube_vao:
                    gl_state.glBindVertexArray(cube_vao)
                    bound_vao = cube_vao
                gl.glDrawArrays(gl.GL_TRIANGLES, 0, 36)
            self.render_stats.draw_calls += 1
        if lights_now != lights_on:
            gl_state.glUniform1i(lights_loc, lights_on)       # as the pass found it
        gl_state.glBindVertexArray(0)

    # --------------------------------------------------------------------------
    # Terrain
    # --------------------------------------------------------------------------
    @timed_pass('terrain')
    def render_terrain(self, projection, view, camera_pos, terrain, lights, frustum_planes=None,
                       first=True):
        """Draw the published terrain: *terrain* is a ``TerrainFrame`` (the
        dense table, its products and this frame's appearance), never the
        terrain object. Every GL name it is drawn with is this renderer's,
        held in a ``TerrainGL`` under the frame's key."""
        if terrain is None or not terrain.enabled:
            return
        # *first*: the map's first terrain; another (engine.terrain_set) has
        # a GL side of its own, and adds to the stats.
        terrain_gl = self._terrain_gl(terrain.key, first)
        # 'Solid Lit': the ground shaded, not textured.
        terrain_gl.untextured = bool(getattr(self, '_solid_look', False))
        # This renderer's program and ground textures, the first time it
        # draws this terrain.
        if terrain_gl.shader_program != self.shaders.get('terrain'):
            terrain_gl.grass_tex = terrain_gl.rock_tex = 0
            terrain_gl.sand_tex = terrain_gl.snow_tex = 0
            self.setup_terrain_shader(terrain_gl)
        self._ensure_terrain_textures(terrain_gl)
        if not (isinstance(lights, tuple) and len(lights) == 2
                and hasattr(lights[0], 'light_color')):
            raise TypeError("terrain rendering requires (LightTable, slots)")
        light_table, light_slots = lights
        max_terrain_lights = shaders.MAX_LIGHTS_TERRAIN
        terrain_lights = (light_table, light_slots)
        if len(light_slots) > max_terrain_lights:
            cx, cy, cz = self._camera_xyz(camera_pos)
            dx = light_table.pos[light_slots, 0] - cx
            dy = light_table.pos[light_slots, 1] - cy
            dz = light_table.pos[light_slots, 2] - cz
            order = np.argsort(dx * dx + dy * dy + dz * dz, kind='stable')
            terrain_lights = (light_table, light_slots[order[:max_terrain_lights]])

        # _upload_lights_once() writes regular uniforms as well as the shared
        # light UBO, so the terrain program must be current before that call.
        # Without this, glUniform1i/uFogEnabled can raise GL_INVALID_OPERATION
        # when terrain follows a pass that has left another program bound.
        gl_state.glUseProgram(terrain_gl.shader_program)
        self._current_shader = terrain_gl.shader_program
        self._upload_lights_once('terrain', terrain_lights)
        self._bind_terrain_layers(terrain_gl)
        active_lights_count = len(terrain_lights[1])
        gl_state.glDisable(gl.GL_CULL_FACE)
        stats = self.render_stats
        stats.visible_tris += terrain.triangle_count
        terrain_gl.render(
            terrain, projection, view, camera_pos, frustum_planes,
            active_lights_count,
            # HD_High's point shadows are one depth array, bound with the
            # program's other surface state (_bind_shadow_maps).
            shadow_cubemaps=None,
            shadow_filter=self._shadow_filter_array(),
            shadow_unit_base=self.SHADOW_TEXTURE_UNIT_BASE,
            env_uniforms=self.env_uniform_values(),
        )
        # The terrain binds its own cube-maps (or placeholders) on the shadow
        # units: the next lit pass binds the renderer's again.
        self.shadow_units_changed()
        if not first:
            stats.terrain_visible_chunks += terrain_gl.visible_chunks
            stats.terrain_culled_chunks += terrain_gl.culled_chunks
            stats.terrain_triangles += terrain_gl.total_triangles
            return
        stats.terrain_visible_chunks = terrain_gl.visible_chunks
        stats.terrain_culled_chunks = terrain_gl.culled_chunks
        stats.terrain_triangles = terrain_gl.total_triangles
        stats.terrain_drawn_slots = terrain_gl.drawn_slots

    def _terrain_gl(self, key, first=True):
        """The GL side of the terrain published under *key*. One terrain is
        drawn at a time: another key means the map's terrain was replaced,
        and what was built for the old one is freed here, with the context
        current."""
        if not first:
            more = self._more_terrain_gl()
            terrain_gl = more.get(key)
            if terrain_gl is None:
                terrain_gl = more[key] = HDTerrainGL(self._hd_fragment_source, self._hd_program_ready)
                terrain_gl.caustics = getattr(self.shader_loader, 'caustics', False)
                terrain_gl.volumes = bool(getattr(self.shader_loader, 'volumes', False))
            return terrain_gl
        held = self._terrain_gl_state
        if held is None or held[0] != key:
            if held is not None:
                held[1].cleanup()
            promoted = self._more_terrain_gl().pop(key, None)
            if promoted is not None:
                # The map's first terrain went: the next is first now.
                held = self._terrain_gl_state = (key, promoted)
                return promoted
            held = self._terrain_gl_state = (
                key, HDTerrainGL(self._hd_fragment_source, self._hd_program_ready))
            # With caustics if the renderer's programs carry them.
            held[1].caustics = getattr(self.shader_loader, 'caustics', False)
            held[1].volumes = bool(getattr(self.shader_loader, 'volumes', False))
        return held[1]

    def _more_terrain_gl(self):
        """The GL sides of the map's terrains after the first, by key."""
        held = self.__dict__.get('_more_terrain_gl_state')
        if held is None:
            held = self.__dict__['_more_terrain_gl_state'] = {}
        return held

    def _free_unseen_terrains(self, keys):
        """Free the GL side of every terrain after the first not drawn this
        frame (*keys* those drawn), with the context current."""
        held = self._more_terrain_gl()
        for key in [k for k in held if k not in keys]:
            try:
                held.pop(key).cleanup()
            except Exception:
                pass

    # --------------------------------------------------------------------------
    # Models
    # --------------------------------------------------------------------------
    @timed_pass('models')
    def draw_models_instanced(self, projection, view, camera_pos, table, slots,
                              lights, config=None):
        """Render model instances from dense EntityTable columns.

        Entity objects are not touched here. Model resources are resolved once
        per distinct cold recipe; instance transforms and visibility remain
        numeric all the way to the reusable GPU staging buffer.
        """
        if not len(slots):
            return 0
        if not (self.shaders.get('lit_instanced') or self.shaders.get('textured_instanced')):
            return 0

        # Model rendering has always been double-sided at the renderer level.
        # Brush passes are free to leave face culling enabled for their own
        # geometry, but OBJ winding is authored per asset and must not make a
        # valid model vanish in the entity pass.
        cull_was_enabled = gl_state.is_enabled(gl.GL_CULL_FACE)
        gl_state.glDisable(gl.GL_CULL_FACE)

        count = len(slots)
        if count == 1 and float(table.render_alpha[int(slots[0])]) >= 1.0:
            # Opaque singletons do not benefit from instancing. A fading row must
            # stay on the instanced path because opacity is per-instance data.
            drawn = 1 if self._draw_dense_model_single(
                projection, view, table, slots[0], lights) else 0
            if cull_was_enabled:
                gl_state.glEnable(gl.GL_CULL_FACE)
            else:
                gl_state.glDisable(gl.GL_CULL_FACE)
            return drawn
        # Every run's rows in one buffer, uploaded once (or not at all when
        # unchanged); each run reads it through a vertex array of its own.
        stream = self._model_instance_stream(self._stream_key('models'))
        if stream.vbo is None:
            stream.vbo = gl.glGenBuffers(1)         # the runs' vertex arrays name it
        plan = self._model_plan(stream, table, slots)
        self._fill_model_instance_stream(stream, table, plan.slots)

        stats = self.render_stats
        stats.visible_tris += plan.triangles
        uniforms = self.uniforms
        current_shader = None
        u = last = None
        emissive_at = alpha_at = -1
        # What this pass has sent each program: [emissive, colour, alpha].
        # A uniform is program state, so that is what the program holds; the
        # first send to each program in a pass always goes out.
        sent = {}
        blend_state = None
        env_active = self._env_active
        drawn = 0
        for vao, instances, items in plan.runs:
            gl_state.glBindVertexArray(vao)
            for (shader_name, textured, emissive, texture, colour, tint, alpha,
                 indexed, start, vertices, surface, maps) in items:
                if shader_name != current_shader:
                    current_shader = self._prepare_model_shader(
                        shader_name, projection, view, lights, current_shader)
                    if current_shader != shader_name:
                        continue
                    u = uniforms[shader_name]
                    last = sent.get(shader_name)
                    if last is None:
                        last = sent[shader_name] = [None, None, None]
                    emissive_at = u['emissive_factor']
                    if emissive_at is None:
                        emissive_at = -1
                    alpha_at = u['alpha']
                if emissive != last[0] and emissive_at != -1:
                    gl_state.glUniform3f(emissive_at, emissive[0], emissive[1], emissive[2])
                    last[0] = emissive
                if env_active and surface is not _NO_SURFACE:
                    self._model_surface(shader_name, surface)
                if texture:
                    # The material maps' units are used between groups, so
                    # the base map is bound for each group that has one.
                    gl_state.glBindTexture(gl.GL_TEXTURE_2D, texture)
                    if maps and env_active:
                        self._bind_material_maps(shader_name, texture)
                if textured:
                    if tint:
                        _set_model_tint(u, tint)
                elif colour != last[1]:
                    gl_state.glUniform3f(u['object_color'], colour[0], colour[1], colour[2])
                    last[1] = colour
                if alpha != last[2]:
                    gl_state.glUniform1f(alpha_at, alpha)
                    last[2] = alpha
                if alpha < 1.0:
                    # A clear surface: blended, and not written to depth over
                    # the ink. The state put back afterwards is asked of GL
                    # once a pass -- every clear group restores the same.
                    if blend_state is None:
                        blend_state = (
                            gl_state.is_enabled(gl.GL_BLEND),
                            gl_state.depth_mask(),
                            list(gl_state.blend_func()))
                    gl_state.glEnable(gl.GL_BLEND)
                    gl_state.glBlendFunc(gl.GL_SRC_ALPHA, gl.GL_ONE_MINUS_SRC_ALPHA)
                    gl_state.glDepthMask(gl.GL_FALSE)
                if indexed:
                    draw_elements_instanced(gl.GL_TRIANGLES, vertices,
                                            gl.GL_UNSIGNED_INT, start, instances)
                else:
                    gl.glDrawArraysInstanced(gl.GL_TRIANGLES, start, vertices, instances)
                if alpha < 1.0:
                    gl_state.glDepthMask(blend_state[1])
                    gl_state.glBlendFuncSeparate(*blend_state[2])
                    if not blend_state[0]:
                        gl_state.glDisable(gl.GL_BLEND)
                if tint and textured:
                    _set_model_tint(u, None)
                drawn += 1
        stats.draw_calls += drawn
        stats.batched_draws += drawn

        gl_state.glBindVertexArray(0)
        if cull_was_enabled:
            gl_state.glEnable(gl.GL_CULL_FACE)
        else:
            gl_state.glDisable(gl.GL_CULL_FACE)
        return count

    def _model_plan(self, stream, table, slots):
        """What the model pass submits for *slots*: the rows in draw order
        and, for each run of rows sharing a model recipe, its vertex array and
        its draws -- program, material values, texture, vertex range.

        Kept on the stream and used again while it still describes the
        frame: the same rows with the same recipes, the same loaded models
        and their draw groups, the same programs. A frame of a world that has
        not changed then sorts nothing, looks nothing up and aims no pointer;
        it binds each run's vertex array and draws. What moves every frame --
        the rows' transforms -- is the instance buffer's business, not the
        plan's.
        """
        slots = np.asarray(slots)
        recipes = table.model_recipes()
        solid = bool(getattr(self, '_solid_look', False))    # 'Solid Lit'
        programs = (self.shaders.get('lit_instanced'),
                    self.shaders.get('textured_instanced'))
        held = stream.plan
        # The same rows of the same table at the same versions (an array the
        # kept entity rows hand out, told by identity): nothing is read from
        # them. Otherwise their bytes say whether the plan still fits.
        versions = _entity_versions(table)
        recipe_ids = None
        rows_same = False
        if held is not None and versions is not None and not slots.flags.writeable:
            known = held.known.get(id(table))
            rows_same = (known is not None and known[0]() is table
                         and known[1] == versions and known[2] is slots)
        if not rows_same or change_detection.ORACLE:
            started = change_detection.now()
            recipe_ids = np.take(table.model_recipe_id, slots)
            same_bytes = (held is not None
                          and held.slot_bytes == slots.tobytes()
                          and held.recipe_bytes == recipe_ids.tobytes())
            if rows_same:
                if not same_bytes:
                    change_detection.missed(
                        "model rows changed without the entity table's "
                        "draw_version moving")
            else:
                change_detection.DETECT.add('model_plan.rows', len(slots),
                                            change_detection.now() - started)
                rows_same = same_bytes
                if rows_same and versions is not None and not slots.flags.writeable:
                    known = held.known
                    if len(known) >= 4:
                        for key in [k for k, e in known.items() if e[0]() is None]:
                            del known[key]
                    known[id(table)] = (weakref.ref(table), versions, slots)
        if (held is not None and held.solid == solid and held.programs == programs
                and held.vbo == stream.vbo and rows_same):
            models = self.loaded_models
            groups_of = self._model_draw_groups
            for recipe_id, recipe, obj, groups, manual in held.sources:
                if (recipes[recipe_id] != recipe or models.get(recipe[0]) is not obj
                        or groups_of(obj) is not groups
                        or (manual and self._manual_model_texture_id(recipe[1]) != manual)):
                    break
            else:
                return held

        if recipe_ids is None:
            recipe_ids = np.take(table.model_recipe_id, slots)
        order, starts = sort_into_runs(recipe_ids)
        sorted_slots = np.take(slots, order)
        plan = ModelPlan(sorted_slots, slots.tobytes(), recipe_ids.tobytes(),
                         solid, programs, stream.vbo)
        if versions is not None and not slots.flags.writeable:
            plan.known[id(table)] = (weakref.ref(table), versions, slots)
        complete = True
        lit = 'lit_instanced' if programs[0] else None
        tex = 'textured_instanced' if programs[1] else None
        black = (0.0, 0.0, 0.0)
        # Room for every run's vertex array before the first is aimed: the
        # set starting again part way through would delete the arrays of the
        # runs already planned, and the pass would bind deleted names.
        if len(stream.run_vaos) + len(starts) - 1 > self.MODEL_RUN_VAOS:
            self._release_model_run_vaos(stream)
        for start, end in zip(starts[:-1], starts[1:]):
            if start == end:
                continue
            recipe_id = int(recipe_ids[order[start]])
            if recipe_id < 0 or recipe_id >= len(recipes):
                continue
            recipe = recipes[recipe_id]
            model_path, manual_texture, override_color, tint = recipe
            if solid:
                manual_texture = None
            obj = self.load_model(model_path)
            if not obj or not obj.is_loaded:
                complete = False            # not loaded yet: ask again next frame
                continue
            instances = int(end - start)
            plan.triangles += (obj.vertex_count // 3) * instances
            groups = self._model_draw_groups(obj)
            manual = 0
            items = []
            if manual_texture:
                manual = int(self._manual_model_texture_id(manual_texture))
                name = tex or lit
                if name:
                    textured = name is tex
                    items.append((
                        name, textured, black, manual,
                        None if textured else _tinted(override_color or (0.8, 0.8, 0.8), tint),
                        tint, 1.0, False, 0, obj.vertex_count,
                        _NO_SURFACE, False))
            elif not groups:
                if lit:
                    items.append((lit, False, black, 0, _tinted((0.8, 0.8, 0.8), tint),
                                  tint, 1.0, False, 0, obj.vertex_count,
                        _NO_SURFACE, False))
            else:
                for group in groups:
                    name = tex if (group.textured and not solid and tex) else lit
                    if not name:
                        continue
                    textured = name is tex
                    emissive = group.emissive
                    items.append((
                        name, textured,
                        (float(emissive[0]), float(emissive[1]), float(emissive[2])),
                        group.texture if textured else 0,
                        None if textured else _tinted(group.colour, tint),
                        tint, float(group.alpha), group.indexed,
                        group.start * 4 if group.indexed else group.start, group.count,
                        group.surface, textured))
            plan.sources.append((recipe_id, recipe, obj, groups, manual))
            if items:
                plan.runs.append((self._model_run_vao(stream, obj, int(start), room=False),
                                  instances, tuple(items)))
        stream.plan = plan if complete else None
        return plan

    def _draw_dense_model_single(self, projection, view, table, slot, lights):
        """Draw one dense model row through the proven uniform model path.

        A single model does not benefit from instancing. More importantly, this
        keeps the one-model case independent of instanced-attribute driver
        quirks while preserving the dense EntityTable boundary: no Thing is
        materialised just to submit the draw.
        """
        slot = int(slot)
        recipe_id = int(table.model_recipe_id[slot])
        recipes = table.model_recipes()
        if recipe_id < 0 or recipe_id >= len(recipes):
            return 0

        model_path, manual_texture, override_color, tint = recipes[recipe_id]
        solid = bool(getattr(self, '_solid_look', False))   # 'Solid Lit'
        if solid:
            manual_texture = None
        obj = self.load_model(model_path)
        if not obj or not obj.is_loaded:
            return 0

        groups = self._model_draw_groups(obj)
        sends = _ModelSends()
        if manual_texture:
            shader_kind = (
                'textured' if self.shaders.get('textured') else
                'lit' if self.shaders.get('lit') else None)
            if shader_kind is None:
                return 0
            shader_name = shader_kind
            current_shader = self._prepare_model_shader(
                shader_name, projection, view, lights, None)
            if current_shader != shader_name:
                return 0
            u = self.uniforms[shader_name]
            if shader_kind == 'textured':
                gl_state.glBindTexture(
                    gl.GL_TEXTURE_2D,
                    self._manual_model_texture_id(manual_texture))
            else:
                sends.colour(u, _tinted(override_color or (0.8, 0.8, 0.8), tint))
                sends.alpha(u, 1.0)
            groups_to_draw = (None,)
        elif groups:
            groups_to_draw = groups
        else:
            groups_to_draw = (None,)

        base = np.asarray(table.model_base_matrix[slot], dtype=np.float32).copy()
        base[12:15] = np.asarray(table.pos[slot], dtype=np.float32)
        normal = np.asarray(
            table.model_normal_matrix[slot].reshape(3, 4)[:, :3],
            dtype=np.float32,
        ).reshape(-1).copy()

        current_shader = None
        draws = 0
        for group in groups_to_draw:
            # A whole-model draw (no groups, or a manual texture) takes the
            # row's own colour and texture; a group, its material's.
            if group is not None:
                use_texture, colour, alpha = (group.textured and not solid,
                                              group.colour, group.alpha)
            else:
                use_texture = bool(manual_texture)
                colour, alpha = override_color or (0.8, 0.8, 0.8), 1.0
            shader_kind = (
                'textured' if use_texture and self.shaders.get('textured') else
                'lit' if self.shaders.get('lit') else None)
            if shader_kind is None:
                continue

            shader_name = shader_kind
            current_shader = self._prepare_model_shader(
                shader_name, projection, view, lights, current_shader)
            if current_shader != shader_name:
                continue

            u = self.uniforms[shader_name]
            sends.emissive(
                u, group.emissive if group is not None else (0.0, 0.0, 0.0))
            if shader_kind == 'textured':
                gl_state.glBindTexture(
                    gl.GL_TEXTURE_2D,
                    group.texture if group is not None
                    else self._manual_model_texture_id(manual_texture))
                if tint:
                    _set_model_tint(u, tint)
            else:
                sends.colour(u, _tinted(colour, tint))

            gl.glUniformMatrix4fv(
                u['model'], 1, gl.GL_FALSE, base)
            normal_loc = u.get('normalMatrix', -1)
            if normal_loc >= 0:
                gl.glUniformMatrix3fv(
                    normal_loc, 1, gl.GL_FALSE, normal)

            gl_state.glBindVertexArray(obj.vao)
            with sends.material(u, alpha):
                if group is None:
                    gl.glDrawArrays(gl.GL_TRIANGLES, 0, obj.vertex_count)
                elif group.indexed:
                    draw_elements(
                        gl.GL_TRIANGLES, group.count, gl.GL_UNSIGNED_INT,
                        group.start * 4)
                else:
                    gl.glDrawArrays(
                        gl.GL_TRIANGLES, group.start, group.count)
            if tint and shader_kind == 'textured':
                _set_model_tint(u, None)
            self.render_stats.draw_calls += 1
            draws += 1

        gl_state.glBindVertexArray(0)
        return draws

    def _prepare_model_shader(self, shader_name, projection, view, lights, current_shader):
        program = self.shaders.get(shader_name)
        if not program:
            return current_shader
        if current_shader != shader_name:
            gl_state.glUseProgram(program)
            u = self.uniforms[shader_name]
            uniform_matrix4(u['projection'], glm.value_ptr(projection))
            uniform_matrix4(u['view'], glm.value_ptr(view))
            self._upload_lights_once(shader_name, lights)
            if shader_name.startswith('textured'):
                gl_state.glActiveTexture(gl.GL_TEXTURE0)
                gl_state.glUniform1i(u['texture_diffuse'], 0)
                if u.get('tex_scale', -1) != -1:
                    gl_state.glUniform2f(u['tex_scale'], 1.0, 1.0)
                if u.get('tex_angle', -1) != -1:
                    gl_state.glUniform1f(u['tex_angle'], 0.0)
                if u.get('tex_shift', -1) != -1:
                    gl_state.glUniform2f(u['tex_shift'], 0.0, 0.0)
            current_shader = shader_name
        return current_shader

    # --------------------------------------------------------------------------
    # Sprites, billboards and glasses
    # --------------------------------------------------------------------------
    def _water_probe_textures(self, table, brushes):
        """Per water brush, the snapshot of the nearest reflection probe whose
        radius holds the brush's centre (0: none, the sky as usual) -- for
        touching brushes, the one probe their body of water reflects -- or
        None when no water is near a probe, the common case, which changes
        nothing about the pass."""
        frame = self._probe_frame
        if frame is None or self._probe_capture_pass or not len(brushes):
            return None
        positions, radii, textures = frame
        centres = np.asarray(table.bounds[brushes, 0:3], dtype=np.float64)
        d2 = ((centres[:, None, :] - positions[None, :, :]) ** 2).sum(axis=2)
        inside = (d2 <= (radii * radii)[None, :]) & (textures > 0)[None, :]
        nearest = np.where(inside, d2, np.inf).argmin(axis=1)
        chosen = np.where(inside.any(axis=1), textures[nearest], 0)
        # Touching water is one body (engine.water_joins): it reflects one
        # probe, chosen for the whole body, so the brushes it is made of do
        # not change snapshot at their joins.
        from engine.water_joins import body_probes, water_bodies
        body, lows, highs = water_bodies(table)
        if body:
            picks = body_probes(lows, highs, positions, radii, textures > 0)
            for i, slot in enumerate(brushes):
                index = body.get(int(slot))
                if index is not None:
                    pick = int(picks[index])
                    chosen[i] = textures[pick] if pick >= 0 else 0
        if not chosen.any():
            return None
        return chosen

    def _warm_sprite_layers(self, table, slots, play_mode, show_sprites):
        """Put every image the sprite pass may draw for *slots* into the layer
        array (engine.sprite_layers) in one import: each sprite, each of a
        monster's eight facings and the frames a fight switches it to
        (EntityTable._intern_fight_frames), near or far, hidden or not. Done when the
        table's sprite recipes change -- the map loads, Play starts, something
        new appears -- not per frame. Imported one at a time as each sprite
        first came into view, the array grew while it filled and every growth
        re-uploaded every layer: 46 and 130 ms frames into _SHOWCASE's Play."""
        if table is None or not len(slots) or 'sprite_layered' not in self.shaders:
            return
        recipes = table.sprite_recipes()
        seen = self._sprite_warm_seen
        entry = seen.get(id(recipes))
        if entry is not None and entry[0] is recipes and entry[1] == len(recipes):
            return
        if len(seen) >= 4:              # the render buffers' tables, and a spare
            seen.clear()
        seen[id(recipes)] = (recipes, len(recipes))
        from engine.entity_table import classify_slots
        _models, sprites = classify_slots(
            table, slots, np.zeros(len(table.class_bits), dtype=bool),
            play_mode, show_sprites)
        if not len(sprites):
            return
        fight = [sid for sid, recipe in enumerate(recipes)
                 if recipe and str(recipe[0][0]).startswith('msprite_')]
        keys = np.concatenate((table.sprite_key_id[sprites],
                               table.sprite_direction_ids[sprites].ravel(),
                               np.asarray(fight, dtype=table.sprite_key_id.dtype)))
        keys = keys[keys >= 0]
        gl_ids = self._sprite_gl_ids(table)
        if not len(keys) or not len(gl_ids):
            return
        textures = np.unique(gl_ids[keys])
        textures = textures[textures > 0]
        layers = self._sprite_layer_array()
        # Never more than the array can hold: an import that does not fit
        # turns the array off for good (SpriteLayers.layers_for), whereas
        # sprites imported as they are seen may never all be on screen.
        if len(textures) and layers.count + len(textures) <= layers._layer_limit():
            layers.layers_for(textures)

    def _sprite_state(self, gl_ids, eye):
        """What a packed sprite batch depends on beside the table's rows: the
        eye (the order, and a monster's facing), the textures' resolution and
        the layer array."""
        layers = self.__dict__.get('_sprite_layers')
        return (eye, len(gl_ids), self._sprite_gl_resolved,
                'sprite_layered' in self.shaders,
                None if layers is None
                else (layers.texture, layers.count, layers.disabled))

    def _sprite_batch(self, table, slots, gl_ids, camera_pos, key=None):
        """The sprite pass's packed rows for this view and use, in the
        instance buffer.

        Kept while they are still what packing would give: the same rows (an
        array the kept entity rows hand out, told by identity) of a table at
        the same versions, seen from the same eye, with the same textures
        and layers. A frame in which none of that changed gathers nothing,
        sorts nothing and -- unless another pass has used the shared buffer
        since -- uploads nothing. The two render buffers' tables take turns:
        each is packed once, and found to hold the same rows, both are
        known."""
        if key is None:
            key = self._stream_key('sprites')
        batches = self.__dict__.setdefault('_sprite_batches', {})
        batch = batches.get(key)
        versions = _entity_versions(table)
        eye = None if camera_pos is None else self._camera_xyz(camera_pos)
        trusted = (versions is not None and isinstance(slots, np.ndarray)
                   and not slots.flags.writeable)
        if batch is not None and trusted:
            known = batch.known.get(id(table))
            if (known is not None and known[0]() is table and known[1] == versions
                    and known[2] is slots and known[3] is gl_ids
                    and known[4] == self._sprite_state(gl_ids, eye)):
                if change_detection.ORACLE:
                    self._check_sprite_batch(batch, table, slots, gl_ids, camera_pos)
                if self._sprite_buffer_holds is not batch and batch.count:
                    # Another pass has used the shared buffer: the kept rows
                    # go back as they are.
                    self._ensure_sprite_instance_buffer(batch.count)
                    data = self._sprite_instance_data[:batch.count]
                    data[:] = batch.data
                    self._upload_sprite_instances(data)
                    self._sprite_buffer_holds = batch
                return batch
        started = change_detection.now()
        packed = self._pack_sprite_rows(table, slots, gl_ids, camera_pos)
        state = self._sprite_state(gl_ids, eye)     # after any layer import
        if packed is None:
            data = textures = None
            count, layered = 0, False
        else:
            data, textures, layers = packed
            count, layered = len(data), layers is not None
        if (batch is not None and batch.count == count and batch.layered == layered
                and (not count or (np.array_equal(batch.data, data)
                                   and np.array_equal(batch.textures, textures)))):
            # The same rows as it holds (the other table's, or a camera that
            # came back): nothing new to keep.
            if count and self._sprite_buffer_holds is not batch:
                self._upload_sprite_instances(data)
                self._sprite_buffer_holds = batch
        else:
            batch = batches[key] = _SpriteBatch()
            batch.count = count
            batch.layered = layered
            if count:
                batch.data = data.copy()
                batch.textures = np.array(textures, copy=True)
                self._upload_sprite_instances(data)
                self._sprite_buffer_holds = batch
        if not trusted:
            change_detection.DETECT.add('sprite_batch.rows', len(slots),
                                        change_detection.now() - started)
        else:
            known = batch.known
            if len(known) >= 4:
                for dead in [k for k, e in known.items() if e[0]() is None]:
                    del known[dead]
            known[id(table)] = (weakref.ref(table), versions, slots, gl_ids, state)
        return batch

    def _check_sprite_batch(self, batch, table, slots, gl_ids, camera_pos):
        """Oracle: a kept sprite batch is what packing afresh gives."""
        packed = self._pack_sprite_rows(table, slots, gl_ids, camera_pos)
        self._sprite_buffer_holds = None        # the staging rows were rewritten
        if packed is None:
            same = batch.count == 0
        else:
            same = (batch.count == len(packed[0])
                    and np.array_equal(batch.data, packed[0])
                    and np.array_equal(batch.textures, packed[1]))
        if not same:
            change_detection.missed(
                "sprite rows changed without the entity table's draw_version "
                "moving")

    def _pack_sprite_rows(self, table, slots, gl_ids, camera_pos):
        """The sprite pass's instance rows for *slots*, packed into the
        staging array in draw order: ``(rows, ordered textures, layers)``,
        or None when no row has a texture. *layers* is None when the images
        are not all layers of one array."""
        slot_count = len(slots)
        if len(self._sprite_key_scratch) < slot_count:
            grown = max(64, len(self._sprite_key_scratch) * 2, slot_count)
            self._sprite_key_scratch = np.empty(grown, dtype=np.int32)
            self._sprite_texture_scratch = np.empty(grown, dtype=np.int32)
            self._sprite_draw_mask = np.empty(grown, dtype=bool)
            self._sprite_depth_scratch = np.empty(grown, dtype=np.float64)
            self._sprite_depth_aux_scratch = np.empty(grown, dtype=np.float64)
            self._sprite_sorted_slots_scratch = np.empty(grown, dtype=np.int32)

        key_ids = self._sprite_key_scratch[:slot_count]
        textures = self._sprite_texture_scratch[:slot_count]
        drawn = self._sprite_draw_mask[:slot_count]

        from engine.monster_facing import sprite_keys_for_view
        eye = None if camera_pos is None else self._camera_xyz(camera_pos)
        key_ids[:] = sprite_keys_for_view(table, slots, eye)
        drawn[:] = key_ids >= 0
        if len(gl_ids):
            np.maximum(key_ids, 0, out=key_ids)
            np.take(gl_ids, key_ids, out=textures)
            drawn &= textures > 0
        else:
            drawn.fill(False)

        valid_count = int(np.count_nonzero(drawn))
        if valid_count == 0:
            return None
        if valid_count != slot_count:
            slots = slots[drawn]
            textures = textures[drawn]

        # Back-to-front, by the XZ distance the pass has always used. This is
        # the order the pass *must* draw in -- it is blended with depth writes
        # off -- so nothing below is allowed to reorder it.
        count = len(slots)
        if camera_pos is None:
            order = np.argsort(table.sprite_overlay[slots], kind='stable')
        else:
            cx, _, cz = self._camera_xyz(camera_pos)
            depth_sq = self._sprite_depth_scratch[:count]
            depth_aux = self._sprite_depth_aux_scratch[:count]
            np.take(table.pos[:, 0], slots, out=depth_sq)
            np.subtract(depth_sq, cx, out=depth_sq)
            np.square(depth_sq, out=depth_sq)
            np.take(table.pos[:, 2], slots, out=depth_aux)
            np.subtract(depth_aux, cz, out=depth_aux)
            np.square(depth_aux, out=depth_aux)
            np.add(depth_sq, depth_aux, out=depth_sq)
            np.negative(depth_sq, out=depth_aux)
            # A flag attached at its carrier's centre must paint over that
            # body regardless of map entity order. World depth still applies.
            depth_aux += table.sprite_overlay[slots] * 0.001
            order = np.argsort(depth_aux, kind='stable')
        ordered_textures = textures[order]

        # The texture leaves the draw state when every image is a layer of one
        # array: then the whole pass is a single draw in exactly that order.
        layers = None
        if 'sprite_layered' in self.shaders:
            layers = self._sprite_layer_array().layers_for(ordered_textures)

        self._ensure_sprite_instance_buffer(count)
        data = self._sprite_instance_data[:count]
        sorted_slots = self._sprite_sorted_slots_scratch[:count]
        np.take(slots, order, out=sorted_slots)
        # Gather directly into the reusable GPU staging buffer. The explicit
        # out= avoids a temporary (N,3)/(N,2) array on every sprite frame.
        np.take(table.pos, sorted_slots, axis=0, out=data[:, 0:3])
        np.take(table.sprite_size, sorted_slots, axis=0, out=data[:, 3:5])
        np.take(table.sprite_fixed_yaw, sorted_slots, out=data[:, 5])
        np.take(table.render_alpha, sorted_slots, out=data[:, 6])
        # Blood on the sprite rides on the opacity (see EntityTable.sprite_wound).
        data[:, 6] += table.sprite_wound[sorted_slots]
        if layers is not None:
            data[:, 7] = layers
        else:
            data[:, 7] = 0.0
        return data, ordered_textures, layers

    @timed_pass('sprites')
    def draw_sprites_instanced(self, projection, view, table, slots,
                               gl_ids=None, camera_pos=None):
        """The sprite pass over dense columns: one draw, back to front.

        *slots* are rows of an :class:`engine.entity_table.EntityTable`, already
        classified into the sprite pass.  Everything this needs is a column
        read: the centre from ``pos``, the size from ``sprite_size``, the
        texture from ``sprite_key_id`` through :meth:`_sprite_gl_ids`.  No
        entity is touched.

        Rows whose texture resolves to 0 are dropped, which is what the object
        path's ``if tex_id:`` did.  The rest are ordered back to front by XZ
        distance when a camera is supplied -- the pass is blended with depth
        writes off, so that order is part of the picture -- and each sprite's
        image is a layer of one texture array (:mod:`engine.sprite_layers`), so
        the ordered set is a single ``glDrawArraysInstanced``.  Grouping by
        texture instead would draw a far sprite over a near one wherever two
        different images overlap.

        Returns the number of sprites submitted, so a caller can tell an empty
        pass from a skipped one.
        """
        if 'sprite_instanced' not in self.shaders or not len(slots):
            return 0
        if gl_ids is None:
            gl_ids = self._sprite_gl_ids(table)
        # Each kept batch (per view and use) has an instance buffer of its
        # own: in one that flames, billboards and the other views' batches
        # also filled, a kept batch went up again every frame.
        key = self._stream_key('sprites')
        with self._own_sprite_buffer(key):
            return self._draw_sprite_batch(projection, view, table, slots, gl_ids,
                                           camera_pos, key)

    def _draw_sprite_batch(self, projection, view, table, slots, gl_ids, camera_pos, key):
        """:meth:`draw_sprites_instanced` for the batch kept under *key*, in
        its own instance buffer."""
        # Weapon pickups that spin or are lit by the world are drawn in the
        # same back-to-front sequence by a program of their own
        # (core/pickup_pass.py). A frame without one goes on as below.
        pickups = self._pickup_split(table, slots)
        if pickups is not None:
            slots, pickup_rows = pickups
            batch = (self._sprite_batch(table, slots, gl_ids, camera_pos, key)
                     if len(slots) else None)
            return self._draw_sprites_with_pickups(
                projection, view, table, batch, pickup_rows, gl_ids, camera_pos)

        batch = self._sprite_batch(table, slots, gl_ids, camera_pos, key)
        count = batch.count
        if not count:
            return 0
        layered = batch.layered
        ordered_textures = batch.textures

        program = 'sprite_layered' if layered else 'sprite_instanced'
        shader, uniforms = self.shaders[program], self.uniforms[program]
        gl_state.glUseProgram(shader)
        self._current_shader = shader
        # Billboards are unlit, so they never reach _upload_lights_once -- they
        # still need fogging, exactly as the per-sprite path does.
        self._upload_env_uniforms(program)
        uniform_matrix4(uniforms['projection'], glm.value_ptr(projection))
        uniform_matrix4(uniforms['view'], glm.value_ptr(view))
        gl_state.glActiveTexture(gl.GL_TEXTURE0)
        gl_state.glUniform1i(uniforms['use_fixed_facing'], 1)
        gl_state.glBindVertexArray(self._ensure_sprite_instance_vao())
        # The instance attributes are aimed at the bound buffer: a kept
        # batch uploaded nothing this frame, so nothing has bound it.
        gl.glBindBuffer(gl.GL_ARRAY_BUFFER, self._sprite_instance_vbo)

        if layered:
            gl_state.glUniform1i(uniforms['sprite_layers'], 0)
            gl_state.glBindTexture(gl.GL_TEXTURE_2D_ARRAY, self._sprite_layers.texture)
            self._point_sprite_instances_at(0)
            gl.glDrawArraysInstanced(gl.GL_TRIANGLE_STRIP, 0, 4, count)
            gl_state.glBindTexture(gl.GL_TEXTURE_2D_ARRAY, 0)
            self.render_stats.draw_calls += 1
            self.render_stats.batched_draws += 1
        else:
            # No array (a driver without the blit path, or more sprite images
            # than it allows layers): one draw per equal-texture stretch *of
            # the depth-ordered sequence*, which costs draws but never order.
            gl_state.glUniform1i(uniforms['sprite_texture'], 0)
            run_starts = runs_in_order(ordered_textures)
            for run in range(len(run_starts) - 1):
                begin = int(run_starts[run])
                length = int(run_starts[run + 1]) - begin
                gl_state.glBindTexture(gl.GL_TEXTURE_2D, int(ordered_textures[begin]))
                self.render_stats.batched_draws += 1
                self._point_sprite_instances_at(begin)
                gl.glDrawArraysInstanced(gl.GL_TRIANGLE_STRIP, 0, 4, length)
                self.render_stats.draw_calls += 1
        gl_state.glBindVertexArray(0)
        return count

    def draw_billboards(self, projection, view, positions, size, tex_id):
        """Camera-facing billboards sharing one texture and size: one draw.

        For the dense runtime populations that are not entities -- monster
        projectiles -- which used to cost three GL calls each per frame.
        """
        positions = np.asarray(positions, dtype=np.float32).reshape(-1, 3)
        count = len(positions)
        if not count or 'sprite_instanced' not in self.shaders or not tex_id:
            return 0
        self._ensure_sprite_instance_buffer(count)
        data = self._sprite_instance_data[:count]
        data[:, 0:3] = positions
        data[:, 3] = float(size[0])
        data[:, 4] = float(size[1])
        data[:, 5] = -10000.0
        data[:, 6] = 1.0
        data[:, 7] = 0.0
        self._upload_sprite_instances(data)
        shader, uniforms = (self.shaders['sprite_instanced'],
                            self.uniforms['sprite_instanced'])
        gl_state.glUseProgram(shader)
        self._current_shader = shader
        self._upload_env_uniforms('sprite_instanced')
        uniform_matrix4(uniforms['projection'], glm.value_ptr(projection))
        uniform_matrix4(uniforms['view'], glm.value_ptr(view))
        gl_state.glActiveTexture(gl.GL_TEXTURE0)
        gl_state.glUniform1i(uniforms['sprite_texture'], 0)
        gl_state.glUniform1i(uniforms['use_fixed_facing'], 0)
        gl_state.glBindTexture(gl.GL_TEXTURE_2D, int(tex_id))
        gl_state.glBindVertexArray(self._ensure_sprite_instance_vao())
        self._point_sprite_instances_at(0)
        gl.glDrawArraysInstanced(gl.GL_TRIANGLE_STRIP, 0, 4, count)
        gl_state.glBindVertexArray(0)
        self.render_stats.draw_calls += 1
        return count

    def draw_player_glasses(self, projection, view, positions,
                           width=40.0, height=18.0, lift=0.0, sprites=()):
        """Draw the player as the fixed glasses billboard.

        Player bodies are deliberately not EntityTable rows, so this is the
        small non-entity billboard path used only for player representation
        (split-screen and portal virtual scenes). It reuses the existing sprite
        shader/VAO and performs at most two draws in a normal split-screen view.
        *positions* are the published ``player_glasses_positions`` and are
        already at eye height. *lift* is an optional caller-supplied offset;
        the default is zero so portal and split-screen views do not apply a
        second eye-height offset. *sprites*
        holds the ``sprite_textures`` key each position wears (player 1's
        chosen style, see :mod:`engine.glasses`); missing or unloaded keys
        fall back to the default pair.
        """
        if not positions or 'sprite' not in self.shaders:
            return 0
        default_tex = self.sprite_textures.get('Glasses')
        if not default_tex:
            return 0
        vao = self.vaos.get('sprite')
        if not vao:
            return 0

        shader = self.shaders['sprite']
        uniforms = self.uniforms['sprite']
        gl_state.glUseProgram(shader)
        self._current_shader = shader
        uniform_matrix4(uniforms['projection'], glm.value_ptr(projection))
        uniform_matrix4(uniforms['view'], glm.value_ptr(view))
        gl_state.glActiveTexture(gl.GL_TEXTURE0)
        gl_state.glUniform1i(uniforms['sprite_texture'], 0)
        gl_state.glBindVertexArray(vao)

        gl_state.glEnable(gl.GL_DEPTH_TEST)
        gl_state.glDepthFunc(gl.GL_LESS)
        gl_state.glDepthMask(gl.GL_FALSE)
        gl_state.glEnable(gl.GL_BLEND)
        gl_state.glBlendFunc(gl.GL_SRC_ALPHA, gl.GL_ONE_MINUS_SRC_ALPHA)
        pos_loc = uniforms['sprite_pos_world']
        size_loc = uniforms['sprite_size']

        count = 0
        sprites = tuple(sprites or ())
        bound = None
        try:
            for i, pos in enumerate(positions):
                key = sprites[i] if i < len(sprites) else None
                tex_id = int(self.sprite_textures.get(key) or default_tex)
                if tex_id != bound:
                    gl_state.glBindTexture(gl.GL_TEXTURE_2D, tex_id)
                    bound = tex_id
                try:
                    px, py, pz = float(pos.x), float(pos.y), float(pos.z)
                except AttributeError:
                    px, py, pz = float(pos[0]), float(pos[1]), float(pos[2])
                gl_state.glUniform3f(pos_loc, px, py + float(lift), pz)
                gl_state.glUniform2f(size_loc, float(width), float(height))
                gl.glDrawArrays(gl.GL_TRIANGLE_STRIP, 0, 4)
                count += 1
        finally:
            gl_state.glDepthMask(gl.GL_TRUE)
            gl_state.glDisable(gl.GL_BLEND)
            gl_state.glBindVertexArray(0)
        return count

    # --------------------------------------------------------------------------
    # Effects
    # --------------------------------------------------------------------------
    @timed_pass('effects')
    def draw_effects_instanced(
        self, projection, view, table, slots, hidden=None,
        play_mode=True, editor_time=0.0, camera_pos=None,
    ):
        """Draw FIRE/ORB as animated billboards, EXPLOSION through its
        existing shader, then every Effect's particle emitter."""
        if not len(slots):
            return 0

        slots = np.asarray(slots, dtype=np.int32)
        if hidden is not None:
            live = ~np.asarray(hidden, dtype=bool)[slots]
            slots = slots[live]
        if not len(slots):
            return 0

        fire_count = self.draw_fire_effects_instanced(
            projection, view, table, slots, hidden=None, camera_pos=camera_pos
        )

        self._pending_explosion_haze = None
        explosion_count = self._draw_explosions_instanced(
            projection, view, table, slots, camera_pos)
        camera_xz = None
        if camera_pos is not None:
            cx, _, cz = self._camera_xyz(camera_pos)
            camera_xz = (float(cx), float(cz))
        draw_heat_haze(self, projection, view, self._pending_explosion_haze,
                       haze_rows(table, slots, camera_xz))
        self._pending_explosion_haze = None
        particle_count = self.draw_particles_instanced(
            projection, view, table, slots, play_mode=play_mode,
            camera_pos=camera_pos)
        return fire_count + explosion_count + particle_count

    def _draw_explosions_instanced(self, projection, view, table, slots,
                                   camera_pos):
        """Draw the live EXPLOSION Effects among *slots* in one instanced
        draw; their count.

        A row is authored data only (explosion_rows.py), built by a loop for
        the usual handful and by NumPy for many, and uploaded only when the
        rows differ from the last upload; the shader takes the time from a
        uniform. Soft-edged against the opaque scene's depth, which the
        particles drawn next reuse. GL state is put back as it was found.
        """
        explosion = table.effect_type[slots] == FAMILY_EXPLOSION
        slots = slots[explosion & table.effect_alive[slots]]
        if not len(slots) or 'effect_instanced' not in self.shaders:
            return 0

        camera_xz = None
        if camera_pos is not None:
            cx, _, cz = self._camera_xyz(camera_pos)
            camera_xz = (float(cx), float(cz))
        rows = explosion_rows(table, slots, camera_xz, _CLOCK_ORIGIN)
        count = len(rows)
        self._ensure_effect_instance_buffer(count)
        vao = self._ensure_effect_instance_vao()
        gl.glBindBuffer(gl.GL_ARRAY_BUFFER, self._effect_instance_vbo)
        if not same_rows(rows, self._explosion_uploaded):
            buffer_sub_data(gl.GL_ARRAY_BUFFER, 0, as_float32(rows))
            self._explosion_uploaded = rows

        shader = self.shaders['effect_instanced']
        uniforms = self.uniforms['effect_instanced']
        gl_state.glUseProgram(shader)
        self._current_shader = shader
        self._upload_env_uniforms('effect_instanced')
        uniform_matrix4(uniforms['projection'], glm.value_ptr(projection))
        uniform_matrix4(uniforms['view'], glm.value_ptr(view))
        gl_state.glUniform1f(uniforms['uTime'], float(
            (time.perf_counter() - _CLOCK_ORIGIN) % EXPLOSION_TIME_WRAP))

        prev_active_texture = gl_state.active_texture()
        # Explosions write no depth, so a copy made here is still the opaque
        # scene's when the particles draw: _bind_scene_depth leaves it marked
        # current for them.
        self._bind_scene_depth(uniforms, projection)
        gl_state.glActiveTexture(gl.GL_TEXTURE0)
        if self.effect_explosion_texture:
            gl_state.glBindTexture(gl.GL_TEXTURE_2D, self.effect_explosion_texture)
        gl_state.glUniform1i(uniforms['explosion_texture'], 0)

        blend_was = gl_state.is_enabled(gl.GL_BLEND)
        cull_was = gl_state.is_enabled(gl.GL_CULL_FACE)
        depth_test_was = gl_state.is_enabled(gl.GL_DEPTH_TEST)
        depth_mask_was = gl_state.depth_mask()
        blend_func = gl_state.blend_func()
        gl_state.glEnable(gl.GL_BLEND)
        gl_state.glBlendFunc(gl.GL_SRC_ALPHA, gl.GL_ONE_MINUS_SRC_ALPHA)
        gl_state.glDisable(gl.GL_CULL_FACE)
        gl_state.glEnable(gl.GL_DEPTH_TEST)
        gl_state.glDepthMask(gl.GL_FALSE)
        try:
            gl_state.glBindVertexArray(vao)
            gl.glDrawArraysInstanced(gl.GL_TRIANGLE_STRIP, 0, 4, count)
            self.render_stats.draw_calls += 1
            self.render_stats.batched_draws += 1
        finally:
            gl_state.glBindVertexArray(0)
            gl_state.glBlendFuncSeparate(*blend_func)
            if not blend_was:
                gl_state.glDisable(gl.GL_BLEND)
            if cull_was:
                gl_state.glEnable(gl.GL_CULL_FACE)
            if not depth_test_was:
                gl_state.glDisable(gl.GL_DEPTH_TEST)
            gl_state.glDepthMask(gl.GL_TRUE if depth_mask_was else gl.GL_FALSE)
            gl_state.glActiveTexture(prev_active_texture)
        if any_haze(rows):
            # Drawn with the fires' haze, over one copy of the frame.
            self._pending_explosion_haze = (vao, count)
        return count

    def _bind_scene_depth(self, uniforms, projection):
        """Give a soft-edged pass the opaque scene's depth: set its
        ``uSoft``, ``uSceneDepth``, ``uViewport`` and ``uDepthParams``, and
        bind the copy on the scene-depth unit. The decal pass's copy when it
        made one this frame (``_scene_depth_current``), else a copy made now,
        which is then marked current for the passes after. Perspective views
        only. Returns whether the pass is soft."""
        perspective = abs(float(projection[2][3])) > 0.5
        soft = perspective and (
            getattr(self, '_scene_depth_current', False)
            or self._capture_scene_depth())
        if soft:
            self._scene_depth_current = True
        unit = self._water_depth_texture_unit
        gl_state.glUniform1i(uniforms['uSoft'], 1 if soft else 0)
        gl_state.glUniform1i(uniforms['uSceneDepth'], unit)
        if soft:
            gl_state.glActiveTexture(gl.GL_TEXTURE0 + unit)
            gl_state.glBindTexture(gl.GL_TEXTURE_2D, self._water_depth_texture)
            viewport = getattr(self, '_frame_viewport', None) or gl.glGetIntegerv(gl.GL_VIEWPORT)
            gl_state.glUniform4f(uniforms['uViewport'], float(viewport[0]),
                           float(viewport[1]), float(max(int(viewport[2]), 1)),
                           float(max(int(viewport[3]), 1)))
            gl_state.glUniform2f(uniforms['uDepthParams'], float(projection[3][2]),
                           float(projection[2][2]))
        return soft

    # --------------------------------------------------------------------------
    # Particle emitters
    # --------------------------------------------------------------------------
    #: The largest a particle may be drawn, as a fraction of the view's height.
    PARTICLE_MAX_SCREEN = 0.35
    #: View depth over which particles fade in from nothing at the camera.
    PARTICLE_NEAR_FADE = (4.0, 32.0)
    #: How far above a FIRE/ORB/CUSTOM's centre its emitter sits, as a
    #: fraction of the Effect's height (the flame card is centred there).
    PARTICLE_HOST_LIFT = 0.25
    #: The same for an EXPLOSION, whose card grows upward from its base.
    PARTICLE_BURST_LIFT = 0.6
    #: A burst is drawn for this multiple of its preset's particle life after
    #: the trigger (the shader staggers spawns by up to 15% of it).
    PARTICLE_BURST_WINDOW = 1.2

    _PARTICLE_PRESET_TABLE = shaders.particle_preset_table()
    _PARTICLE_PRESET_LIVES = shaders.particle_preset_lives()

    @timed_pass('particles')
    def draw_particles_instanced(
        self, projection, view, table, slots, play_mode=True, camera_pos=None,
    ):
        """Draw every emitter among the Effect *slots* in one instanced draw.

        No particle has CPU state: each emitter is one row of 20 floats that
        feeds ``PARTICLES_PER_EMITTER`` instances, and particle.vert works
        out each particle from (seed, index, time). The rows are built with
        numpy and uploaded only when one of them, or the back-to-front order,
        changes; the clock is a uniform. Returns the emitters drawn.
        """
        if not len(slots) or 'particle_instanced' not in self.shaders:
            return 0
        slots = slots[table.effect_emitter[slots] != 0]
        if not len(slots):
            return 0

        now = time.perf_counter()
        family = table.effect_type[slots]
        burst = family == FAMILY_EXPLOSION
        if burst.any():
            # A looping emitter draws while its Effect is alive (always, for
            # all but EXPLOSION). A burst plays from its trigger until its
            # particles have all died -- past the explosion's own lifetime --
            # in a game or played from the editor's panel; a dormant one
            # shows only as the editor's frozen Preview (alive just then).
            active = table.effect_active[slots]
            lives = self._PARTICLE_PRESET_LIVES[table.effect_emitter[slots]]
            since = now - table.effect_spawn_time[slots]
            playing = (active & (since >= 0.0)
                       & (since < lives * self.PARTICLE_BURST_WINDOW))
            burst_live = np.where(active, playing, table.effect_alive[slots])
            keep = np.where(burst, burst_live, table.effect_alive[slots])
        else:
            keep = table.effect_alive[slots]
        if not keep.all():
            slots, family, burst = slots[keep], family[keep], burst[keep]
        count = len(slots)
        if not count:
            return 0

        if camera_pos is not None and count > 1:
            # Back to front by distance across the floor, as the other
            # effect passes sort.
            cx, _, cz = self._camera_xyz(camera_pos)
            dx = table.pos[slots, 0] - cx
            dz = table.pos[slots, 2] - cz
            order = np.argsort(-(dx * dx + dz * dz), kind='stable')
            slots, family, burst = slots[order], family[order], burst[order]

        vao = self._ensure_particle_instance_vao()
        self._ensure_particle_instance_buffer(count)
        data = self._particle_instance_data[:count]
        params = table.effect_emitter_params[slots]
        wrap = shaders.PARTICLE_TIME_WRAP
        data[:, 0:3] = table.pos[slots]
        data[:, 3] = table.effect_seed[slots]
        data[:, 4] = table.effect_emitter[slots]
        data[:, 5] = np.rint(params[:, 0] * shaders.PARTICLES_PER_EMITTER)
        data[:, 6] = params[:, 1]
        # 0 loops, 1 a burst, 2 a burst frozen for the editor's Preview.
        data[:, 7] = np.where(
            burst,
            np.where(table.effect_preview[slots] & ~table.effect_active[slots],
                     2.0, 1.0),
            0.0)
        data[:, 8:10] = params[:, 2:4]
        # Playback start on the wrapped render clock (0 for a looping
        # Effect, which runs on the shared clock origin).
        data[:, 10] = np.mod(table.effect_spawn_time[slots] - _CLOCK_ORIGIN, wrap)
        data[:, 11] = np.where(
            family == FAMILY_PARTICLES, 0.0,
            np.where(burst, self.PARTICLE_BURST_LIFT, self.PARTICLE_HOST_LIFT))
        data[:, 12:15] = table.effect_emitter_tint[slots]
        data[:, 15] = table.effect_light_enabled[slots]
        data[:, 16:19] = table.effect_light_color[slots]
        data[:, 19] = 0.0

        gl.glBindBuffer(gl.GL_ARRAY_BUFFER, self._particle_instance_vbo)
        uploaded = self._particle_uploaded
        if (uploaded is None or uploaded.shape != data.shape
                or not np.array_equal(uploaded, data)):
            buffer_sub_data(gl.GL_ARRAY_BUFFER, 0, data)
            self._particle_uploaded = data.copy()

        shader = self.shaders['particle_instanced']
        uniforms = self.uniforms['particle_instanced']
        gl_state.glUseProgram(shader)
        self._current_shader = shader
        self._upload_env_uniforms('particle_instanced')
        if self._particle_presets_sent != shader:
            table_rows = self._PARTICLE_PRESET_TABLE
            gl_state.glUniform4fv(uniforms['uPresets'], len(table_rows), table_rows)
            self._particle_presets_sent = shader
        uniform_matrix4(uniforms['projection'], glm.value_ptr(projection))
        uniform_matrix4(uniforms['view'], glm.value_ptr(view))
        gl_state.glUniform1f(uniforms['uTime'], float((now - _CLOCK_ORIGIN) % wrap))
        gl_state.glUniform1f(uniforms['uMaxScreen'], self.PARTICLE_MAX_SCREEN)
        gl_state.glUniform2f(uniforms['uNearFade'], *self.PARTICLE_NEAR_FADE)

        prev_active_texture = gl_state.active_texture()
        # Soft particles read the opaque depth: the decal pass's (or the
        # explosions') copy when there is one this frame, else a copy now.
        self._bind_scene_depth(uniforms, projection)
        # Consumed: a later frame (or a pass outside render_scene) copies
        # its own unless the decal pass has again.
        self._scene_depth_current = False

        # Blended premultiplied, tested against depth but writing none,
        # both faces; every piece of state is put back as it was.
        blend_was = gl_state.is_enabled(gl.GL_BLEND)
        cull_was = gl_state.is_enabled(gl.GL_CULL_FACE)
        depth_test_was = gl_state.is_enabled(gl.GL_DEPTH_TEST)
        depth_mask_was = gl_state.depth_mask()
        blend_func = gl_state.blend_func()
        gl_state.glEnable(gl.GL_BLEND)
        gl_state.glBlendFunc(gl.GL_ONE, gl.GL_ONE_MINUS_SRC_ALPHA)
        gl_state.glDisable(gl.GL_CULL_FACE)
        gl_state.glEnable(gl.GL_DEPTH_TEST)
        gl_state.glDepthMask(gl.GL_FALSE)
        try:
            gl_state.glBindVertexArray(vao)
            gl.glDrawArraysInstanced(
                gl.GL_TRIANGLE_STRIP, 0, 4,
                count * shaders.PARTICLES_PER_EMITTER)
            self.render_stats.draw_calls += 1
            self.render_stats.batched_draws += 1
        finally:
            gl_state.glBindVertexArray(0)
            gl_state.glBlendFuncSeparate(*blend_func)
            if not blend_was:
                gl_state.glDisable(gl.GL_BLEND)
            if cull_was:
                gl_state.glEnable(gl.GL_CULL_FACE)
            if not depth_test_was:
                gl_state.glDisable(gl.GL_DEPTH_TEST)
            gl_state.glDepthMask(gl.GL_TRUE if depth_mask_was else gl.GL_FALSE)
            gl_state.glActiveTexture(prev_active_texture)
        return count

    @timed_pass('fire effects')
    def draw_fire_effects_instanced(
        self, projection, view, table, slots, hidden=None, camera_pos=None,
    ):
        """Draw FIRE and ORB as normal instanced billboards using decoded GIF frames."""
        if 'sprite_instanced' not in self.shaders or not len(slots):
            return 0

        slots = np.asarray(slots, dtype=np.int32)
        if hidden is not None:
            live = ~np.asarray(hidden, dtype=bool)[slots]
            slots = slots[live]
        if not len(slots):
            return 0

        effect_types = table.effect_type[slots]
        alive = table.effect_alive[slots]
        # EXPLOSION has its own shader; PARTICLES is an emitter alone.
        animated = ((effect_types != 1) & (effect_types != FAMILY_PARTICLES)
                    & alive)
        slots = slots[animated]
        effect_types = effect_types[animated]
        if not len(slots):
            return 0

        count = len(slots)
        if len(self._sprite_texture_scratch) < count:
            grown = max(64, len(self._sprite_texture_scratch) * 2, count)
            self._sprite_texture_scratch = np.empty(grown, dtype=np.int32)
            self._sprite_draw_mask = np.empty(grown, dtype=bool)
            self._sprite_depth_scratch = np.empty(grown, dtype=np.float64)
            self._sprite_depth_aux_scratch = np.empty(grown, dtype=np.float64)
            self._sprite_sorted_slots_scratch = np.empty(grown, dtype=np.int32)

        textures = self._sprite_texture_scratch[:count]
        drawn = self._sprite_draw_mask[:count]
        textures.fill(0)

        variants = table.effect_fire_variant[slots]
        custom_ids = table.effect_custom_id[slots]
        custom_loops = table.effect_custom_loop[slots]
        # Animated GIFs are visual-time data. Sample the clock on the render
        # thread rather than consuming the logic thread's per-frame elapsed
        # snapshot. That removes visible frame quantisation when render and
        # logic rates differ, while keeping the dense EntityTable as the source
        # of the animation's spawn timestamps.
        elapsed = np.maximum(
            time.perf_counter() - table.effect_spawn_time[slots], 0.0
        ).astype(np.float32, copy=False)

        # There are only five authored variants per animated Effect family.
        # This bounded 10-way loop replaces an entity-by-entity Python loop
        # while allowing FIRE and ORB to use separate GIF sets.
        for effect_kind in (0, 2):
            kind_mask = effect_types == effect_kind
            if not np.any(kind_mask):
                continue
            kind_variants = variants[kind_mask]
            kind_elapsed = elapsed[kind_mask]
            kind_positions = np.flatnonzero(kind_mask)
            for variant in range(5):
                mask = kind_variants == variant
                if not np.any(mask):
                    continue
                # Loaded already, unless this view saw the effect first.
                frames, cumulative = self._effect_frames(effect_kind, variant)
                if not frames or cumulative is None or not len(cumulative):
                    continue

                local_elapsed = np.mod(
                    kind_elapsed[mask]
                    + table.effect_phase[slots][kind_mask][mask] * cumulative[-1],
                    cumulative[-1]
                )
                frame_indices = np.searchsorted(
                    cumulative, local_elapsed, side='right'
                )
                frame_indices = np.minimum(
                    frame_indices, len(frames) - 1
                ).astype(np.int32, copy=False)
                positions = kind_positions[np.flatnonzero(mask)]
                textures[positions] = np.asarray(
                    frames, dtype=np.int32
                )[frame_indices]

        # CUSTOM can use any GIF path. Iterate only over unique authored GIFs,
        # never over entities; each path is decoded and uploaded once per renderer.
        custom_mask = effect_types == 3
        if np.any(custom_mask):
            custom_positions = np.flatnonzero(custom_mask)
            custom_values = custom_ids[custom_mask]
            custom_elapsed = elapsed[custom_mask]
            for custom_id in np.unique(custom_values):
                custom_id = int(custom_id)
                if custom_id <= 0:
                    continue
                frames = self.effect_custom_frames.get(custom_id)
                cumulative = self.effect_custom_cumulative.get(custom_id)
                if frames is None:
                    path = table.effect_custom_path(custom_id)
                    if path:
                        frames, cumulative = self._load_fire_gif(path)
                    else:
                        frames, cumulative = (), np.empty(0, dtype=np.float32)
                    self.effect_custom_frames[custom_id] = tuple(frames)
                    self.effect_custom_cumulative[custom_id] = cumulative
                if not frames or cumulative is None or not len(cumulative):
                    continue

                mask = custom_values == custom_id
                loop_values = custom_loops[mask]
                raw_elapsed = custom_elapsed[mask]
                # CUSTOM follows its authored Loop flag. When looping is off,
                # hold the final GIF frame instead of wrapping to frame 1.
                phase_values = table.effect_phase[slots][custom_mask][mask]
                local_elapsed = np.where(
                    loop_values,
                    np.mod(raw_elapsed + phase_values * cumulative[-1], cumulative[-1]),
                    np.minimum(raw_elapsed + phase_values * cumulative[-1], cumulative[-1]),
                )
                frame_indices = np.searchsorted(
                    cumulative, local_elapsed, side='right'
                )
                frame_indices = np.minimum(
                    frame_indices, len(frames) - 1
                ).astype(np.int32, copy=False)
                positions = custom_positions[np.flatnonzero(mask)]
                textures[positions] = np.asarray(
                    frames, dtype=np.int32
                )[frame_indices]

        drawn[:] = textures > 0
        valid_count = int(np.count_nonzero(drawn))
        if valid_count == 0:
            return 0
        if valid_count != count:
            slots = slots[drawn]
            textures = textures[drawn]

        if camera_pos is None:
            order, run_starts = sort_into_runs(textures)
            ordered_textures = textures[order]
        else:
            # Blended with depth writes off, like the entity sprites: the
            # draw order is back to front and runs are only the equal-frame
            # stretches that order happens to contain.
            cx, _, cz = self._camera_xyz(camera_pos)
            fire_count = len(slots)
            depth_sq = self._sprite_depth_scratch[:fire_count]
            depth_aux = self._sprite_depth_aux_scratch[:fire_count]
            np.take(table.pos[:, 0], slots, out=depth_sq)
            np.subtract(depth_sq, cx, out=depth_sq)
            np.square(depth_sq, out=depth_sq)
            np.take(table.pos[:, 2], slots, out=depth_aux)
            np.subtract(depth_aux, cz, out=depth_aux)
            np.square(depth_aux, out=depth_aux)
            np.add(depth_sq, depth_aux, out=depth_sq)
            np.negative(depth_sq, out=depth_aux)
            order = np.argsort(depth_aux, kind='stable')
            ordered_textures = textures[order]
            run_starts = runs_in_order(ordered_textures)

        count = len(order)
        self._ensure_sprite_instance_buffer(count)
        data = self._sprite_instance_data[:count]
        sorted_slots = self._sprite_sorted_slots_scratch[:count]
        np.take(slots, order, out=sorted_slots)
        np.take(table.pos, sorted_slots, axis=0, out=data[:, 0:3])
        np.take(table.sprite_size, sorted_slots, axis=0, out=data[:, 3:5])
        # The staging array is shared with the entity sprite pass: columns
        # this pass does not use must still be written, or each flame would
        # inherit whatever yaw and opacity the last sprite at that index had.
        data[:, 5] = -10000.0
        data[:, 6] = 1.0
        data[:, 7] = 0.0

        self._upload_sprite_instances(data)

        shader, uniforms = (
            self.shaders['sprite_instanced'],
            self.uniforms['sprite_instanced'],
        )
        gl_state.glUseProgram(shader)
        self._current_shader = shader
        self._upload_env_uniforms('sprite_instanced')
        gl_state.glUniform1i(uniforms['use_fixed_facing'], 0)
        uniform_matrix4(uniforms['projection'], glm.value_ptr(projection))
        uniform_matrix4(uniforms['view'], glm.value_ptr(view))
        gl_state.glActiveTexture(gl.GL_TEXTURE0)
        gl_state.glUniform1i(uniforms['sprite_texture'], 0)
        gl_state.glBindVertexArray(self._ensure_sprite_instance_vao())

        current_tex = None
        for run in range(len(run_starts) - 1):
            begin = int(run_starts[run])
            length = int(run_starts[run + 1]) - begin
            if length <= 0:
                continue
            tex_id = int(ordered_textures[begin])
            if tex_id != current_tex:
                gl_state.glBindTexture(gl.GL_TEXTURE_2D, tex_id)
                current_tex = tex_id
                self.render_stats.batched_draws += 1
            self._point_sprite_instances_at(begin)
            gl.glDrawArraysInstanced(
                gl.GL_TRIANGLE_STRIP, 0, 4, length
            )
            self.render_stats.draw_calls += 1

        if self._effects_write_depth:
            self._write_effect_depth(uniforms, ordered_textures, run_starts)
            # Centre and size of the nearest few (drawn back to front), for
            # the water pass to reflect: numbers from the instance buffer.
            self._reflected_effects = data[-self.MAX_REFLECTED_EFFECTS:, 0:5].copy()
        gl_state.glBindVertexArray(0)
        return count

    #: An effect's texels at least this opaque count as solid for reflections.
    EFFECT_DEPTH_ALPHA = 0.5
    #: Effects one water pass reflects (water.frag MAX_REFLECTED_EFFECTS).
    MAX_REFLECTED_EFFECTS = 4
    #: How far across the water an effect's reflection is looked for, as a
    #: multiple of its height above the surface.
    EFFECT_REFLECTION_REACH = 4.0

    def _write_effect_depth(self, uniforms, ordered_textures, run_starts):
        """Write the solid part of the effects just drawn into the depth
        buffer (colour untouched), so high-quality water finds them.

        Water reflects by marching the copied depth buffer; effects are
        blended and write no depth, so a reflected ray passed straight
        through an orb floating over a pool. Only texels at least
        EFFECT_DEPTH_ALPHA opaque are written: a flame's soft edge stays
        depthless, as before. Done only in a frame that has high-quality
        water (render_scene sets ``_effects_write_depth``)."""
        cutoff = uniforms.get('alphaCutoff', -1)
        if cutoff is None or cutoff < 0:
            return
        self._scene_depth_held = None           # depth is written below
        depth_write = gl_state.depth_mask()
        gl.glColorMask(gl.GL_FALSE, gl.GL_FALSE, gl.GL_FALSE, gl.GL_FALSE)
        gl_state.glDepthMask(gl.GL_TRUE)
        gl_state.glUniform1f(cutoff, self.EFFECT_DEPTH_ALPHA)
        current_tex = None
        try:
            for run in range(len(run_starts) - 1):
                begin = int(run_starts[run])
                length = int(run_starts[run + 1]) - begin
                if length <= 0:
                    continue
                tex_id = int(ordered_textures[begin])
                if tex_id != current_tex:
                    gl_state.glBindTexture(gl.GL_TEXTURE_2D, tex_id)
                    current_tex = tex_id
                self._point_sprite_instances_at(begin)
                gl.glDrawArraysInstanced(gl.GL_TRIANGLE_STRIP, 0, 4, length)
                self.render_stats.draw_calls += 1
        finally:
            gl_state.glUniform1f(cutoff, 0.0)
            gl_state.glDepthMask(gl.GL_TRUE if depth_write else gl.GL_FALSE)
            gl.glColorMask(gl.GL_TRUE, gl.GL_TRUE, gl.GL_TRUE, gl.GL_TRUE)

    def _create_water_surface_vao(self, subdivisions=64):
        """Tessellated unit-square grid on the cube's top face (y = +0.5).

        The water vertex shader needs real geometry to displace with Gerstner
        waves — the 2-triangle cube top gave it nothing to work with, which is
        why water used to look like a solid slab. Same attribute layout as the
        cube VAO (pos, normal, uv) so both bind to the water shader.
        """
        n = subdivisions
        verts = np.zeros(((n + 1) * (n + 1), 8), dtype=np.float32)
        idx = 0
        for j in range(n + 1):
            z = j / n - 0.5
            for i in range(n + 1):
                x = i / n - 0.5
                verts[idx] = (x, 0.5, z, 0.0, 1.0, 0.0, i / n, j / n)
                idx += 1

        indices = np.zeros(n * n * 6, dtype=np.uint32)
        k = 0
        for j in range(n):
            row = j * (n + 1)
            for i in range(n):
                a = row + i
                c = a + (n + 1)
                indices[k:k + 6] = (a, c, a + 1, a + 1, c, c + 1)
                k += 6

        vao = gl.glGenVertexArrays(1)
        gl_state.glBindVertexArray(vao)
        vbo = gl.glGenBuffers(1)
        gl.glBindBuffer(gl.GL_ARRAY_BUFFER, vbo)
        gl.glBufferData(gl.GL_ARRAY_BUFFER, verts.nbytes, verts, gl.GL_STATIC_DRAW)
        ebo = gl.glGenBuffers(1)
        gl.glBindBuffer(gl.GL_ELEMENT_ARRAY_BUFFER, ebo)
        gl.glBufferData(gl.GL_ELEMENT_ARRAY_BUFFER, indices.nbytes, indices, gl.GL_STATIC_DRAW)
        gl.glVertexAttribPointer(0, 3, gl.GL_FLOAT, gl.GL_FALSE, 32, ctypes.c_void_p(0))
        gl.glEnableVertexAttribArray(0)
        gl.glVertexAttribPointer(1, 3, gl.GL_FLOAT, gl.GL_FALSE, 32, ctypes.c_void_p(12))
        gl.glEnableVertexAttribArray(1)
        gl.glVertexAttribPointer(2, 2, gl.GL_FLOAT, gl.GL_FALSE, 32, ctypes.c_void_p(24))
        gl.glEnableVertexAttribArray(2)
        gl_state.glBindVertexArray(0)
        self._water_surface_vbo = vbo
        self._water_surface_ebo = ebo
        self._water_surface_index_count = len(indices)
        return vao

    # --------------------------------------------------------------------------
    # Water / Glass / Fog
    # --------------------------------------------------------------------------
    @timed_pass('water')
    def draw_water_brushes(self, projection, view, camera_pos, brushes, lights, config,
                           table):
        """Draw water from dense RenderTable state.

        The pass captures the opaque scene once for screen-space transmission.
        Optional environment cubemaps are already rendered by render_scene before
        this method is called; the hot loop consumes only dense columns and GL
        texture handles.
        """
        if len(brushes) == 0 or 'water' not in self.shaders:
            return
        if table is None:
            raise RuntimeError("draw_water_brushes requires RenderTable")
        if not getattr(self, 'water_enabled', True):
            return

        shader, uniforms = self.shaders['water'], self.uniforms['water']
        gl_state.glUseProgram(shader)
        self._current_shader = shader
        self._upload_lights_once('water', lights)
        uniform_matrix4(uniforms['projection'], glm.value_ptr(projection))
        uniform_matrix4(uniforms['view'], glm.value_ptr(view))
        # The water is shaded as seen from the eye, not from *camera_pos* (in
        # Play the middle of the player's hull, 40 below a first-person eye
        # and far below an overhead one). Above or below the surface is
        # decided against it: wading waist-deep, the hull's middle was under
        # the water while the eye was over it, and the surface was drawn as
        # if seen from beneath -- its reflections lost.
        eye_pos = self._view_eye(view, camera_pos)
        gl_state.glUniform3fv(
            uniforms['viewPos'], 1, glm.value_ptr(eye_pos))
        gl_state.glUniform1f(uniforms['time'], config.get('time', 0.0))

        # Water uses the same scene capture as Glass, but captures before any
        # water surface is submitted so transmission never contains the water
        # itself.
        scene_size = self._capture_glass_scene()
        if scene_size is None:
            viewport = getattr(self, '_frame_viewport', None) or gl.glGetIntegerv(gl.GL_VIEWPORT)
            scene_size = (
                max(int(viewport[2]), 1),
                max(int(viewport[3]), 1),
            )
        scene_width, scene_height = scene_size
        # Quality is per brush ("High quality" in the property editor). The
        # depth copy is made once, and only if some brush in the pass wants
        # it; the renderer's water_quality is a session-only debug cap
        # (r_waterquality cheap forces every brush cheap).
        high_quality = table.water_high_quality[brushes]
        if getattr(self, 'water_quality', 'expensive') != 'expensive':
            high_quality = np.zeros_like(high_quality)
        # The decal pass's copy, when nothing has written depth since it,
        # is the copy this would make.
        has_depth = bool(high_quality.any()) and (
            self._scene_depth_still_held() or self._capture_scene_depth())
        depth_unit = self._water_depth_texture_unit
        gl_state.glActiveTexture(gl.GL_TEXTURE0 + depth_unit)
        gl_state.glBindTexture(gl.GL_TEXTURE_2D,
                         self._water_depth_texture if has_depth else 0)
        gl_state.glUniform1i(uniforms['sceneDepth'], depth_unit)
        has_depth_loc = uniforms['hasSceneDepth']
        ssr_loc = uniforms['ssrEnabled']
        # The effects this frame drew, nearest last: high-quality water
        # reflects them directly (water.frag reflectEffects).
        effects = self._reflected_effects if has_depth else None
        if effects is not None and len(effects):
            # Only those that can show in this water: above its surface and
            # near it (a reflection reaches about four times as far across
            # the water as the effect is high). Every water fragment tests
            # each one kept, so the far side of the map is not sent.
            bounds = table.bounds[brushes]
            lo = (bounds[:, 0:3] - bounds[:, 3:6]).min(axis=0)
            hi = (bounds[:, 0:3] + bounds[:, 3:6]).max(axis=0)
            height = effects[:, 1] - hi[1]
            dx = np.maximum(np.maximum(lo[0] - effects[:, 0], effects[:, 0] - hi[0]), 0.0)
            dz = np.maximum(np.maximum(lo[2] - effects[:, 2], effects[:, 2] - hi[2]), 0.0)
            reach = self.EFFECT_REFLECTION_REACH * (height + effects[:, 4])
            effects = effects[(height > -effects[:, 4]) & (dx * dx + dz * dz < reach * reach)]
        count = 0 if effects is None else len(effects)
        gl_state.glUniform1i(uniforms['effectCount'], count)
        if count:
            quads = np.empty((count, 4), dtype=np.float32)
            quads[:, 0:3] = effects[::-1, 0:3]
            quads[:, 3] = effects[::-1, 3] * 0.5
            heights = np.ascontiguousarray(effects[::-1, 4] * 0.5, dtype=np.float32)
            gl_state.glUniform4fv(uniforms['effectQuads'], count, quads)
            gl_state.glUniform1fv(uniforms['effectHalfHeights'], count, heights)
        brush_depth = None
        if not has_depth:
            gl_state.glUniform1i(has_depth_loc, 0)
            gl_state.glUniform1i(ssr_loc, 0)
        # Keep the inverse alive: value_ptr() only borrows its storage.
        inv_projection = glm.inverse(projection)
        uniform_matrix4(uniforms['invProjection'], glm.value_ptr(inv_projection))

        gl_state.glActiveTexture(gl.GL_TEXTURE0)
        gl_state.glBindTexture(gl.GL_TEXTURE_2D, self.water_normal_id)
        gl_state.glUniform1i(uniforms['normalMap'], 0)

        scene_unit = self._glass_scene_texture_unit
        gl_state.glActiveTexture(gl.GL_TEXTURE0 + scene_unit)
        gl_state.glBindTexture(gl.GL_TEXTURE_2D, self._glass_scene_texture)
        gl_state.glUniform1i(uniforms['sceneColor'], scene_unit)
        gl_state.glUniform2f(
            uniforms['screenSize'],
            float(scene_width),
            float(scene_height),
        )

        # The map's sky panorama, when it has one, is what all its water
        # reflects (water.frag skyColor, high quality and cheap alike) -- the
        # texture the sky pass already holds, on a unit of its own. No sky:
        # the procedural sky, exactly as before. Water inside a reflection
        # probe's radius reads the probe's snapshot there instead: the same
        # kind of texture, read the same way.
        panorama = self._background_panorama_texture()
        probe_skies = self._water_probe_textures(table, brushes)
        unit = self._panorama_texture_unit
        if panorama or probe_skies is not None:
            gl_state.glUniform1i(uniforms['skyPanorama'], unit)
        if panorama:
            gl_state.glActiveTexture(gl.GL_TEXTURE0 + unit)
            gl_state.glBindTexture(gl.GL_TEXTURE_2D, panorama)
        sky_loc = uniforms['reflectSky']
        gl_state.glUniform1i(sky_loc, 1 if panorama else 0)
        bound_sky = panorama
        # High-quality box water: side-wall fragments behind the (opaque) top
        # surface are not shaded (water.frag main). The test runs in the
        # box's unit space, so the camera is taken into it per brush.
        skip_loc = uniforms['skipCoveredSides']
        local_eye_loc = uniforms['localEye']
        margin_loc = uniforms['sideSkipMargin']
        gl_state.glUniform1i(skip_loc, 0)
        eye = np.array((*self._camera_xyz(eye_pos), 1.0))

        opacity_loc = uniforms['waterOpacity']
        reflectivity_loc = uniforms['waterReflectivity']
        fresnel_loc = uniforms['fresnelIntensity']
        distortion_loc = uniforms['distortionStrength']
        refraction_loc = uniforms['refractionIndex']
        roughness_loc = uniforms['roughness']
        tint_loc = uniforms['waterTint']
        model_loc = uniforms['model']
        normal_mat_loc = uniforms.get('normalMatrix', -1)
        wave_amp_loc = uniforms['waveAmp']
        brush_size_loc = uniforms['brushSize']

        models, normals = self._frame_transforms(table, brushes)
        sizes = table.half[brushes] * 2.0
        params = table.water_params[brushes]
        spreads = table.water_wave_spread[brushes].tolist()
        spread_loc = uniforms['waveSpread']
        # "Direction": how far each flowing brush's surface has moved (its
        # velocity, world units a second, times the frame's time). Still
        # water is (0, 0), what the uniform holds unless a brush flows, so a
        # map with no flowing water sets it once a frame.
        flows = table.water_flow[brushes]
        flow_loc = uniforms['flowOffset']
        flowing = bool(flows.any())
        if flowing:
            travelled = (np.asarray(flows, dtype=np.float64)
                         * float(config.get('time', 0.0))).tolist()
        flow_now = (0.0, 0.0)
        if flow_loc != -1:
            gl_state.glUniform2f(flow_loc, 0.0, 0.0)
        tints = table.water_tint[brushes]
        # Emissive water glows in its tint. The uniform is touched only when
        # the map has such water, or had and it must be put back.
        emissive = (table.is_emissive(brushes)
                    if len(table.emissive_slots) else None)
        emissive_loc = uniforms['waterEmissive']
        if emissive_loc is None:
            emissive_loc = -1
        glowing = bool(getattr(self, '_water_emissive_on', False))
        planes = table.water_plane[brushes]
        bits = table.class_bits[brushes]
        geo = (bits & render_table.CLASS_HAS_GEOMETRY) != 0
        geo_meshes = self._prepare_geo_meshes(table, brushes)

        surface_vao = self.vaos.get('water_surface')
        cube_vao = self.vaos['cube']

        gl_state.glEnable(gl.GL_BLEND)
        gl_state.glBlendFunc(gl.GL_SRC_ALPHA, gl.GL_ONE_MINUS_SRC_ALPHA)

        upload_model = uniform_rows('mat4', models)
        upload_normal = uniform_rows('mat3', normals)
        upload_tint = uniform_rows('vec3', tints)
        # Touching water brushes (engine.water_joins): the sides they share,
        # where the waves run on across instead of stopping. Every other
        # brush is drawn with none, as water always was.
        from engine.water_joins import JOIN_UNIFORMS, frame_joins
        joins = frame_joins(table, config.get('time', 0.0))
        join_locs = [uniforms[name] for name in JOIN_UNIFORMS]
        no_join = (0.0, 0.0, 0.0, 0.0)
        for loc in join_locs:
            gl_state.glUniform4f(loc, *no_join)
        joins_on = False
        for i, slot_value in enumerate(brushes):
            slot = int(slot_value)
            upload_model(model_loc, i)
            if normal_mat_loc >= 0:
                upload_normal(normal_mat_loc, i)
            if probe_skies is not None:
                sky = int(probe_skies[i]) or panorama
                if sky != bound_sky:
                    gl_state.glActiveTexture(gl.GL_TEXTURE0 + unit)
                    gl_state.glBindTexture(gl.GL_TEXTURE_2D, sky)
                    if bool(sky) != bool(bound_sky):
                        gl_state.glUniform1i(sky_loc, 1 if sky else 0)
                    bound_sky = sky

            opacity = float(params[i, 0])
            fresnel = float(params[i, 1])
            if has_depth:
                wants_depth = bool(high_quality[i])
                if wants_depth != brush_depth:
                    gl_state.glUniform1i(has_depth_loc, 1 if wants_depth else 0)
                    # 'reflections 0' turns the scene reflection off.
                    gl_state.glUniform1i(ssr_loc, 1 if wants_depth and getattr(
                        self, 'reflections_enabled', True) else 0)
                    brush_depth = wants_depth

            gl_state.glUniform1f(opacity_loc, opacity)
            gl_state.glUniform1f(reflectivity_loc, fresnel)
            gl_state.glUniform1f(fresnel_loc, fresnel)
            gl_state.glUniform1f(distortion_loc, float(params[i, 4]))
            gl_state.glUniform1f(refraction_loc, max(float(params[i, 5]), 1.0))
            gl_state.glUniform1f(roughness_loc, min(max(float(params[i, 6]), 0.0), 1.0))
            gl_state.glUniform1f(spread_loc, spreads[i])
            if flowing and flow_loc != -1:
                wanted_flow = tuple(travelled[i])
                if wanted_flow != flow_now:
                    gl_state.glUniform2f(flow_loc, wanted_flow[0], wanted_flow[1])
                    flow_now = wanted_flow
            upload_tint(tint_loc, i)
            if emissive_loc != -1:
                wanted = bool(emissive is not None and emissive[i])
                if wanted != glowing:
                    gl_state.glUniform1f(emissive_loc, 1.0 if wanted else 0.0)
                    glowing = wanted
                    self._water_emissive_on = wanted
            gl_state.glUniform3f(
                brush_size_loc,
                float(sizes[i, 0]),
                float(sizes[i, 1]),
                float(sizes[i, 2]),
            )

            h = float(params[i, 2])
            if h > 2.0:
                h /= 100.0
            amp = h * 30.0 if params[i, 3] != 0.0 else 1.2
            amp = min(amp, float(sizes[i, 1]) * 0.45, 30.0)
            gl_state.glUniform1f(wave_amp_loc, amp)
            joined = joins.get(slot)
            if joined is not None:
                for loc, values in zip(join_locs, joined):
                    gl_state.glUniform4f(loc, *values)
                joins_on = True
            elif joins_on:
                for loc in join_locs:
                    gl_state.glUniform4f(loc, *no_join)
                joins_on = False

            mesh = (
                geo_meshes.get(int(table.geometry_id[slot]))
                if geo[i] else None
            )
            if mesh is not None:
                top_count = mesh.count - mesh.side_count
                gl_state.glBindVertexArray(mesh.vao)
                if not bool(planes[i]):
                    gl.glDrawArrays(gl.GL_TRIANGLES, 0, mesh.side_count)
                if mesh.has_flat_top and surface_vao:
                    gl_state.glBindVertexArray(surface_vao)
                    gl.glDrawElements(
                        gl.GL_TRIANGLES,
                        self._water_surface_index_count,
                        gl.GL_UNSIGNED_INT,
                        None,
                    )
                elif top_count:
                    gl.glDrawArrays(
                        gl.GL_TRIANGLES,
                        mesh.side_count,
                        top_count,
                    )
                elif bool(planes[i]):
                    gl.glDrawArrays(gl.GL_TRIANGLES, 0, mesh.count)
                self.render_stats.draw_calls += 1
                continue

            if not bool(planes[i]):
                # The walls are drawn before the top surface; with depth and
                # high quality that surface is opaque where it covers them.
                skip = has_depth and bool(high_quality[i])
                if skip:
                    local = np.linalg.solve(
                        models[i].reshape(4, 4).T.astype(np.float64), eye)
                    gl_state.glUniform3f(local_eye_loc, float(local[0]),
                                   float(local[1]), float(local[2]))
                    gl_state.glUniform1f(margin_loc,
                                   amp / max(float(sizes[i, 1]), 1.0e-6))
                    gl_state.glUniform1i(skip_loc, 1)
                gl_state.glBindVertexArray(cube_vao)
                gl.glDrawArrays(gl.GL_TRIANGLES, 0, 24)
                if skip:
                    gl_state.glUniform1i(skip_loc, 0)
            if surface_vao:
                gl_state.glBindVertexArray(surface_vao)
                gl.glDrawElements(
                    gl.GL_TRIANGLES,
                    self._water_surface_index_count,
                    gl.GL_UNSIGNED_INT,
                    None,
                )
            else:
                gl_state.glBindVertexArray(cube_vao)
                gl.glDrawArrays(gl.GL_TRIANGLES, 30, 6)
            self.render_stats.draw_calls += 1

        gl_state.glBindVertexArray(0)
        gl_state.glActiveTexture(gl.GL_TEXTURE0)
        return

    def _capture_glass_scene(self):
        """Copy the current framebuffer into the glass transmission texture.

        The copy happens once before the glass pass, so every glass surface
        samples the same scene behind it. GL 3.3 supports this without adding
        another permanent render target to the forward pipeline.
        """
        viewport = getattr(self, '_frame_viewport', None) or gl.glGetIntegerv(gl.GL_VIEWPORT)
        if viewport is None or len(viewport) < 4:
            return None
        x, y, width, height = (int(viewport[0]), int(viewport[1]),
                               int(viewport[2]), int(viewport[3]))
        if width <= 0 or height <= 0:
            return None

        created = not self._glass_scene_texture
        if created:
            self._glass_scene_texture = int(gl.glGenTextures(1))

        unit = gl.GL_TEXTURE0 + self._glass_scene_texture_unit
        gl_state.glActiveTexture(unit)
        gl_state.glBindTexture(gl.GL_TEXTURE_2D, self._glass_scene_texture)
        if created:
            gl.glTexParameteri(gl.GL_TEXTURE_2D, gl.GL_TEXTURE_MIN_FILTER, gl.GL_LINEAR)
            gl.glTexParameteri(gl.GL_TEXTURE_2D, gl.GL_TEXTURE_MAG_FILTER, gl.GL_LINEAR)
            gl.glTexParameteri(gl.GL_TEXTURE_2D, gl.GL_TEXTURE_WRAP_S, gl.GL_CLAMP_TO_EDGE)
            gl.glTexParameteri(gl.GL_TEXTURE_2D, gl.GL_TEXTURE_WRAP_T, gl.GL_CLAMP_TO_EDGE)

        # A floating-point frame (HD, before its exposure) is copied as
        # one: eight bits would round its darks up, lighter and tinted.
        internal = gl.GL_RGBA16F if self._read_buffer_is_float() else gl.GL_RGBA8
        if (self._glass_scene_size != (width, height)
                or getattr(self, '_glass_scene_format', gl.GL_RGBA8) != internal):
            gl.glTexImage2D(
                gl.GL_TEXTURE_2D, 0, internal, width, height, 0,
                gl.GL_RGBA, gl.GL_FLOAT if internal == gl.GL_RGBA16F else gl.GL_UNSIGNED_BYTE,
                None)
            self._glass_scene_size = (width, height)
            self._glass_scene_format = internal

        gl.glCopyTexSubImage2D(
            gl.GL_TEXTURE_2D, 0, 0, 0, x, y, width, height)
        return width, height

    def _read_buffer_is_float(self):
        """Whether the colour the bound read framebuffer reads is floating
        point: asked once per framebuffer and attachment. In an HD frame it
        is the HDR target, whose one colour attachment is RGBA16F."""
        hd_frame = self._postfx_bound() is not None
        if hd_frame and not change_detection.ORACLE:
            return True
        is_float = self._ask_read_buffer_is_float()
        if hd_frame and not is_float:
            change_detection.missed("HD frame target read as not floating point")
        return is_float

    def _ask_read_buffer_is_float(self):
        fbo = int(gl.glGetIntegerv(gl.GL_READ_FRAMEBUFFER_BINDING))
        if not fbo:
            return False
        buffer = int(gl.glGetIntegerv(gl.GL_READ_BUFFER))
        if buffer == gl.GL_NONE:
            return False
        texture = int(gl.glGetFramebufferAttachmentParameteriv(
            gl.GL_READ_FRAMEBUFFER, buffer, gl.GL_FRAMEBUFFER_ATTACHMENT_OBJECT_NAME))
        known = self.__dict__.setdefault('_read_buffer_float', {})
        key = (fbo, buffer, texture)
        is_float = known.get(key)
        if is_float is None:
            if len(known) >= 8:
                known.clear()
            kind = int(gl.glGetFramebufferAttachmentParameteriv(
                gl.GL_READ_FRAMEBUFFER, buffer, gl.GL_FRAMEBUFFER_ATTACHMENT_COMPONENT_TYPE))
            is_float = known[key] = kind == gl.GL_FLOAT
        return is_float

    def _read_framebuffer_has_depth(self):
        """Whether the bound read framebuffer has a single-sampled depth buffer.

        Asked up front rather than by provoking a GL error, so an unrelated
        error already queued by an earlier pass is never swallowed here --
        and asked once per framebuffer and size (four queries every frame,
        before), the read binding being the one render_scene noted at the
        start of the view."""
        fbo = getattr(self, '_frame_read_fbo', None)
        viewport = getattr(self, '_frame_viewport', None)
        if fbo is None or viewport is None:
            return self._query_read_framebuffer_depth()
        key = (fbo, int(viewport[2]), int(viewport[3]))
        known = self.__dict__.setdefault('_read_fbo_depth', {})
        has = known.get(key)
        if has is None:
            if len(known) >= 8:
                known.clear()
            has = known[key] = self._query_read_framebuffer_depth()
        return has

    def _query_read_framebuffer_depth(self):
        try:
            if int(gl.glGetIntegerv(gl.GL_SAMPLE_BUFFERS)) != 0:
                return False
            fbo = int(gl.glGetIntegerv(gl.GL_READ_FRAMEBUFFER_BINDING))
            attachment = gl.GL_DEPTH if fbo == 0 else gl.GL_DEPTH_ATTACHMENT
            kind = gl.glGetFramebufferAttachmentParameteriv(
                gl.GL_READ_FRAMEBUFFER, attachment,
                gl.GL_FRAMEBUFFER_ATTACHMENT_OBJECT_TYPE)
            if int(kind) == gl.GL_NONE:
                return False
            bits = gl.glGetFramebufferAttachmentParameteriv(
                gl.GL_READ_FRAMEBUFFER, attachment,
                gl.GL_FRAMEBUFFER_ATTACHMENT_DEPTH_SIZE)
            return int(bits) > 0
        except Exception:
            return False

    def _capture_scene_depth(self):
        """Copy the current depth buffer into the water depth texture.

        Plain GL 3.3 core: one ``glCopyTexSubImage2D`` into a depth texture,
        like the colour copy in :meth:`_capture_glass_scene`. Returns False
        (and the water keeps its depth-less look) when there is no
        single-sampled depth buffer to copy from.
        """
        viewport = getattr(self, '_frame_viewport', None) or gl.glGetIntegerv(gl.GL_VIEWPORT)
        if viewport is None or len(viewport) < 4:
            return False
        x, y, width, height = (int(viewport[0]), int(viewport[1]),
                               int(viewport[2]), int(viewport[3]))
        if width <= 0 or height <= 0 or not self._read_framebuffer_has_depth():
            return False

        if not self._water_depth_texture:
            self._water_depth_texture = int(gl.glGenTextures(1))
        gl_state.glActiveTexture(gl.GL_TEXTURE0 + self._water_depth_texture_unit)
        gl_state.glBindTexture(gl.GL_TEXTURE_2D, self._water_depth_texture)
        if self._water_depth_size != (width, height):
            gl.glTexParameteri(gl.GL_TEXTURE_2D, gl.GL_TEXTURE_MIN_FILTER, gl.GL_NEAREST)
            gl.glTexParameteri(gl.GL_TEXTURE_2D, gl.GL_TEXTURE_MAG_FILTER, gl.GL_NEAREST)
            gl.glTexParameteri(gl.GL_TEXTURE_2D, gl.GL_TEXTURE_WRAP_S, gl.GL_CLAMP_TO_EDGE)
            gl.glTexParameteri(gl.GL_TEXTURE_2D, gl.GL_TEXTURE_WRAP_T, gl.GL_CLAMP_TO_EDGE)
            gl.glTexParameteri(gl.GL_TEXTURE_2D, gl.GL_TEXTURE_COMPARE_MODE, gl.GL_NONE)
            gl.glTexImage2D(
                gl.GL_TEXTURE_2D, 0, gl.GL_DEPTH_COMPONENT24, width, height, 0,
                gl.GL_DEPTH_COMPONENT, gl.GL_FLOAT, None)
            self._water_depth_size = (width, height)
        gl.glCopyTexSubImage2D(gl.GL_TEXTURE_2D, 0, 0, 0, x, y, width, height)
        self._scene_depth_copies = getattr(self, '_scene_depth_copies', 0) + 1
        # What was copied: the view's framebuffer and rectangle. The copy is
        # its depth until a pass writes depth again (render_scene and the
        # passes that write it set this back to None).
        self._scene_depth_held = (getattr(self, '_frame_read_fbo', None), (x, y, width, height))
        return True

    def _scene_depth_still_held(self):
        """Whether the depth copy holds the bound view's depth as it is: made
        this view, from its framebuffer and rectangle, with nothing writing
        depth since."""
        held = getattr(self, '_scene_depth_held', None)
        viewport = getattr(self, '_frame_viewport', None)
        if held is None or held[0] is None or viewport is None or len(viewport) < 4:
            return False
        return held == (getattr(self, '_frame_read_fbo', None),
                        (int(viewport[0]), int(viewport[1]),
                         int(viewport[2]), int(viewport[3])))

    @timed_pass('glass')
    def draw_glass_brushes(self, projection, view, camera_pos, brushes, lights, config,
                           table):
        if len(brushes) == 0 or 'glass' not in self.shaders:
            return
        if table is None:
            raise RuntimeError("draw_glass_brushes requires RenderTable")
        shader, uniforms = self.shaders['glass'], self.uniforms['glass']
        gl_state.glUseProgram(shader)
        self._upload_env_uniforms('glass')
        uniform_matrix4(uniforms['projection'], glm.value_ptr(projection))
        uniform_matrix4(uniforms['view'], glm.value_ptr(view))
        # Seen from the eye (VisibilityMixin._view_eye), not the player.
        gl_state.glUniform3fv(uniforms['viewPos'], 1,
                              glm.value_ptr(self._view_eye(view, camera_pos)))

        # Capture once, before any glass surface is drawn.
        scene_size = self._capture_glass_scene()
        if scene_size is None:
            return
        scene_width, scene_height = scene_size
        scene_tex_unit = self._glass_scene_texture_unit
        gl_state.glActiveTexture(gl.GL_TEXTURE0 + scene_tex_unit)
        gl_state.glBindTexture(gl.GL_TEXTURE_2D, self._glass_scene_texture)
        gl_state.glUniform1i(uniforms['sceneColor'], scene_tex_unit)
        gl_state.glUniform2f(uniforms['screenSize'],
                       float(scene_width), float(scene_height))
        gl_state.glActiveTexture(gl.GL_TEXTURE0)

        model_loc = uniforms['model']
        water_color_loc = uniforms['waterColor']
        distortion_loc = uniforms['distortionStrength']
        fresnel_loc = uniforms['fresnelIntensity']
        opacity_loc = uniforms['glassOpacity']
        refraction_loc = uniforms['refractionIndex']
        roughness_loc = uniforms['roughness']
        normal_mat_loc = uniforms.get('normalMatrix', -1)
        if normal_mat_loc is None:
            normal_mat_loc = -1
        gl_state.glBindVertexArray(self.vaos['cube'])
        gl_state.glEnable(gl.GL_BLEND)
        gl_state.glBlendFunc(gl.GL_SRC_ALPHA, gl.GL_ONE_MINUS_SRC_ALPHA)
        gl_state.glEnable(gl.GL_CULL_FACE)
        gl_state.glCullFace(gl.GL_BACK)

        models, normals = self._frame_transforms(table, brushes)
        colors = table.glass_color[brushes]
        params = table.glass_params[brushes]
        geo = ((table.class_bits[brushes] & render_table.CLASS_HAS_GEOMETRY) != 0)
        geo_meshes = self._prepare_geo_meshes(table, brushes)
        upload_model = uniform_rows('mat4', models)
        upload_normal = uniform_rows('mat3', normals)
        upload_colour = uniform_rows('vec3', colors)
        for i, slot_value in enumerate(brushes):
            slot = int(slot_value)
            upload_model(model_loc, i)
            if normal_mat_loc != -1:
                upload_normal(normal_mat_loc, i)
            upload_colour(water_color_loc, i)
            gl_state.glUniform1f(distortion_loc, float(params[i, 1]))
            gl_state.glUniform1f(fresnel_loc, float(params[i, 4]))
            gl_state.glUniform1f(opacity_loc, float(params[i, 0]))
            gl_state.glUniform1f(refraction_loc, float(params[i, 2]))
            gl_state.glUniform1f(roughness_loc, float(params[i, 3]))
            mesh = geo_meshes.get(int(table.geometry_id[slot])) if geo[i] else None
            if mesh is not None:
                gl_state.glBindVertexArray(mesh.vao)
                gl.glDrawArrays(gl.GL_TRIANGLES, 0, mesh.count)
                gl_state.glBindVertexArray(self.vaos['cube'])
            else:
                gl.glDrawArrays(gl.GL_TRIANGLES, 0, 36)
            self.render_stats.draw_calls += 1
        gl_state.glDisable(gl.GL_CULL_FACE)
        gl_state.glBindVertexArray(0)
        return

    @timed_pass('fog')
    def draw_fog_volumes(self, projection, view, camera_pos, brushes, lights, config, *, table):
        if len(brushes) == 0 or 'fog' not in self.shaders:
            return
        gl_state.glEnable(gl.GL_BLEND)
        gl_state.glBlendFunc(gl.GL_SRC_ALPHA, gl.GL_ONE_MINUS_SRC_ALPHA)
        shader, uniforms = self.shaders['fog'], self.uniforms['fog']
        gl_state.glUseProgram(shader)
        self._upload_lights_once('fog', lights)
        uniform_matrix4(uniforms['projection'], glm.value_ptr(projection))
        uniform_matrix4(uniforms['view'], glm.value_ptr(view))
        # Seen from the eye (VisibilityMixin._view_eye), not the player.
        gl_state.glUniform3fv(uniforms['viewPos'], 1,
                              glm.value_ptr(self._view_eye(view, camera_pos)))
        gl_state.glUniform1f(uniforms['time'], config.get('time', 0.0))
        gl_state.glActiveTexture(gl.GL_TEXTURE1)
        gl_state.glBindTexture(gl.GL_TEXTURE_3D, self.noise_texture_id)
        gl_state.glUniform1i(uniforms['noiseTexture'], 1)
        gl_state.glBindVertexArray(self.vaos['cube'])
        gl_state.glEnable(gl.GL_CULL_FACE)

        model_loc = uniforms['model']
        inv_model_loc = uniforms['inverseModel']
        density_loc = uniforms['density']
        fog_color_loc = uniforms['fogColor']
        noise_scale_loc = uniforms['noiseScale']
        object_color_loc = uniforms['object_color']
        alpha_loc = uniforms['alpha']

        # A fog volume's faces usually lie exactly on the floor, walls and
        # ceiling that bound it. Pulled a hair towards the camera, they win
        # that depth tie instead of fighting it pixel by pixel; a surface
        # really in front of a face still hides it.
        offset = getattr(self, 'fog_face_offset', True)
        if offset:
            gl_state.glEnable(gl.GL_POLYGON_OFFSET_FILL)
            gl.glPolygonOffset(-1.0, -1.0)

        models, _ = self._frame_transforms(table, brushes)
        # model_matrices is column-major for GL; transpose into conventional
        # matrices, invert the batch, then transpose back for glUniform.
        mats = models.reshape(-1, 4, 4).transpose(0, 2, 1)
        inv = np.linalg.inv(mats).transpose(0, 2, 1).reshape(-1, 16).astype(np.float32)
        colors = table.fog_color[brushes]
        params = table.fog_params[brushes]
        geo = ((table.class_bits[brushes] & render_table.CLASS_HAS_GEOMETRY) != 0)
        geo_meshes = self._prepare_geo_meshes(table, brushes)
        upload_model = uniform_rows('mat4', models)
        upload_inverse = uniform_rows('mat4', inv)
        upload_colour = uniform_rows('vec3', colors)
        for i, slot_value in enumerate(brushes):
            slot = int(slot_value)
            upload_model(model_loc, i)
            upload_inverse(inv_model_loc, i)
            upload_colour(fog_color_loc, i)
            gl_state.glUniform1f(density_loc, float(params[i, 0]))
            gl_state.glUniform1f(noise_scale_loc, float(params[i, 1]))
            upload_colour(object_color_loc, i)
            gl_state.glUniform1f(alpha_loc, 0.4)
            mesh = geo_meshes.get(int(table.geometry_id[slot])) if geo[i] else None
            if mesh is not None:
                gl_state.glBindVertexArray(mesh.vao)
                gl_state.glCullFace(gl.GL_FRONT)
                gl.glDrawArrays(gl.GL_TRIANGLES, 0, mesh.count)
                gl_state.glCullFace(gl.GL_BACK)
                gl.glDrawArrays(gl.GL_TRIANGLES, 0, mesh.count)
                gl_state.glBindVertexArray(self.vaos['cube'])
            else:
                # All six faces. The bottom used to be left out (a pattern
                # copied from the water pass, where the floor hides it), so
                # from inside a fog volume nothing covered the floor and it
                # showed through unfogged while the walls and ceiling fogged.
                gl_state.glCullFace(gl.GL_FRONT)
                gl.glDrawArrays(gl.GL_TRIANGLES, 0, 36)
                gl_state.glCullFace(gl.GL_BACK)
                gl.glDrawArrays(gl.GL_TRIANGLES, 0, 36)
        if offset:
            gl_state.glDisable(gl.GL_POLYGON_OFFSET_FILL)
        gl_state.glDisable(gl.GL_CULL_FACE)
        gl_state.glBindVertexArray(0)
        gl_state.glActiveTexture(gl.GL_TEXTURE0)
        return
