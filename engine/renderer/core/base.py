"""RendererCore: optional, reusable infrastructure for renderer implementations.

A renderer satisfies :class:`engine.renderer.api.Renderer` by implementing the
protocol; it never has to inherit from this class. ``RendererCore`` exists for
implementations that want Fio's renderer-independent pieces:

* texture, model, effect-frame and shader-loading resources (``resources``)
* the cube and sprite primitives and the angled-brush mesh cache (``geometry``)
* dense-table lookups: transforms, texture ids, sprite recipes (``tables``)
* culling, pass classification, light/shadow-caster selection and portal
  camera maths over the tables (``visibility``)
* editor and debug overlays (``overlays``)

None of it assumes a lighting model or pass structure. A subclass calls
``RendererCore.__init__`` first, then, with its GL context current, compiles
the overlay program (:meth:`_compile_overlay_shader`) and creates the shared
primitives (``vaos['cube']``, ``vaos['sprite']``, :meth:`_create_gizmo_buffers`)
at the point in its own start-up where it wants them.
"""

import glm
import numpy as np
import OpenGL.GL as gl
from . import gl_state

from engine.view_distance import ViewDistance
from ..api import RenderStats
from .geometry import GeometryMixin
from .overlays import OverlaysMixin
from .resources import ResourcesMixin, ShaderLoader
from .sky_blend import SkyBlendMixin
from .tables import TablesMixin
from .visibility import VisibilityMixin


class RendererCore(ResourcesMixin, GeometryMixin, TablesMixin, VisibilityMixin,
                   OverlaysMixin, SkyBlendMixin):
    """Renderer-independent state and helpers; see the module docstring."""

    def __init__(self, texture_loader=None):
        self.texture_manager = {}
        self.loaded_models = {}
        # id(model) -> (model, its resolved draw groups); manual texture
        # name -> GL name. Both hold GL names: emptied with the textures.
        self._model_draw_group_cache = {}
        self._manual_model_textures = {}
        #: model path -> perf_counter() of its last failed load.
        self._failed_models = {}


        #: Resolves a brush texture name the cache has not seen. Defaults to
        #: this renderer's own loader; the GL tests substitute a fixed texture.
        self.load_texture_callback = (
            texture_loader if texture_loader is not None else self.load_texture)
        self._identity_mat4 = glm.mat4(1.0)
        self._identity_mat3 = glm.mat3(1.0)
        self.render_stats = RenderStats()
        #: Drawn into each portal's view after its scene, under its stencil:
        #: ``overlay(projection, view, eye)`` (the GUI screens,
        #: engine.play_passes.GuiScreens.attach_portals), or None.
        self.portal_scene_overlay = None
        # A second sky panorama fading in over the first (sky_blend).
        self._init_sky_blend()

        # How far this camera draws, and the fog that hides its far plane.
        # A renderer/camera setting, never a world-streaming one: it changes
        # what is on screen and nothing about what is loaded or simulated.
        # The viewport replaces this with the instance it shares with the
        # editor spinbox and the console, so a change there reaches the next
        # frame with no rebuild -- see QtGameView._sync_view_distance.
        self.view_distance = ViewDistance()
        # Camera position for the current frame, cached by render_scene so the
        # passes that do not receive one (sprites) can still fog correctly.
        self._frame_camera_pos = (0.0, 0.0, 0.0)
        self._sprite_gl_by_id = np.zeros(0, dtype=np.int32)
        self._sprite_gl_resolved = 0
        self._sprite_recipes_seen = None
        #: Mesh bounding radius per interned model recipe (entity frustum cull).
        self._model_radius_recipes_seen = None
        self._model_radius_by_recipe = np.zeros(0, dtype=np.float64)
        self._model_radius_pending = ()
        # Decoded animated Effect GIF frames, indexed by dense variant.
        # FIRE and ORB share this normal-instanced billboard path.
        self.effect_fire_frames = {}
        self.effect_fire_cumulative = {}
        self.effect_orb_frames = {}
        self.effect_orb_cumulative = {}
        # Reusable model/normal matrix buffers for the batched transform build.
        self._brush_mat_buf = np.empty((0, 16), dtype=np.float32)
        self._brush_nmat_buf = np.empty((0, 9), dtype=np.float32)
        #: id(RenderTable) -> SlotTransforms: each table's matrices, kept by
        #: change (core/slot_transforms.py).
        self._slot_transform_caches = {}
        #: Per pass, view and use: what it derived from the tables last
        #: frame, kept while they and the visible rows are unchanged
        #: (TablesMixin._pass_memo).
        self._pass_memos = {}
        #: Per lit stream: (kept payload, selected slot, that payload with
        #: the selection applied) -- see _draw_lit_brushes_instanced.
        self._selected_payloads = {}
        #: Per view: the play-mode distance cull's inputs and result.
        self._distance_culls = {}
        #: Reuses and rebuilds of those (counts, for tests and tools).
        self.pass_memo_hits = 0
        self.pass_memo_misses = 0


        # PERF: cache of texture-name -> "textures/<name>" cache-key path.
        # draw_textured_brushes_optimized resolves this for every drawn face
        # every frame in play mode; os.path.join is comparatively expensive,
        # so memoize the join per unique texture name.
        self._tex_path_cache = {}
        # Dense texture ids are local to a RenderTable. With double-buffered
        # projections the two tables may have discovered different names first,
        # so a single name_id -> GL-id array is no longer a valid cache boundary.
        # Cache the resolved arrays per table; each array still grows only when
        # that table interns a new name.
        self._gl_tex_by_table = {}
        self._tex_size_by_table = {}

        # VAOs and buffers (initialised after shaders compile)
        self.vaos = {'cube': None, 'sprite': None, 'grid': None}
        self.grid_indices_count = 0
        self.sprite_textures = {}
        self._edge_vao = None
        self._edge_vbo = None
        self._gizmo_lines_vbo = None
        self._gizmo_cone_vbo = None
        self._portal_outline_vao = None
        self._portal_outline_vbo = None
        self._portal_normal_vao = None
        self._portal_normal_vbo = None
        self._conn_line_vao = None
        self._conn_line_vbo = None
        self._conn_line_capacity = 0
        #: Bullet marks: their cubes in world space, rebuilt only when the
        #: published positions change (OverlaysMixin.draw_bullet_marks).
        self._bullet_mark_vao = None
        self._bullet_mark_vbo = None
        self._bullet_mark_source = None
        self._bullet_mark_count = 0
        #: How many times they were rebuilt and uploaded (a work count).
        self.bullet_mark_uploads = 0
        self.face_highlight_vao = None
        self.face_highlight_vbo = None
        # Component-edit handle overlay (editor only).  The buffer is refilled
        # only when the editor's overlay version changes, never per frame.
        self._component_overlay_vao = None
        self._component_overlay_vbo = None
        self.vao_gizmo_lines = None
        self.vao_gizmo_cone = None
        self._aabb_vao = None
        self._aabb_vbo = None
        self._component_overlay_data = None
        self._component_overlay_counts = None
        self._component_overlay_version = None
        self._component_overlay_dirty = False
        # Driver limits for wide lines / big points, queried once on first use
        # (they need a live context, and glGetFloatv stalls the pipeline).
        self._line_width_range = None
        self._point_size_range = None
        self._cube_vbo = None
        self._sprite_vbo = None
        self._grid_vbo = None

        # Convex geometry meshes, owned by their record's surface key: every
        # authored input of the mesh, exactly, and nothing else -- so it
        # survives a table reconcile, is the same in both render buffers'
        # tables, and survives an undo that restores a brush unchanged as a
        # new dict. Keying by (table generation, geometry id) rebuilt every
        # convex mesh, once per buffer, after any structural edit; keying by
        # the epoch-carrying signature rebuilt every one after an undo.
        self._geo_mesh_cache = {}
        #: id(RenderTable) -> GeoHandles: the per-frame index into the cache,
        #: as arrays indexed by geometry handle. Meshes live while a recently
        #: drawn table refers to them (_begin_geo_frame).
        self._geo_by_table = {}
        self._geo_mesh_frame = 0

        self._shader_init_failed = False

        # Shaders (will be filled by subclasses or base helpers)
        self.shaders = {}
        self.uniforms = {}
        # Cached inverse of the main projection matrix, reused across every
        # oblique-clip computation in a frame (the projection is constant, only
        # the per-portal view changes).
        self._portal_proj_inv_sig = None
        self._portal_proj_inv = None

        self.shader_loader = ShaderLoader()

    @property
    def ready(self):
        """True while the renderer initialised its programs and can draw."""
        return not self._shader_init_failed

    def cleanup(self):
        """Release the GL resources RendererCore owns, including every
        program and VAO a subclass registered in ``shaders`` / ``vaos``."""
        lens = getattr(self, '_lens_water_pass', None)
        if lens is not None:
            lens.cleanup()
            self._lens_water_pass = None
        # Delete VAOs and VBOs
        for name, vao in self.vaos.items():
            if vao:
                gl_state.glDeleteVertexArrays(1, [vao])
        if self._edge_vao:
            gl_state.glDeleteVertexArrays(1, [self._edge_vao])
        if self._edge_vbo:
            gl.glDeleteBuffers(1, [self._edge_vbo])
        if self._gizmo_lines_vbo:
            gl.glDeleteBuffers(1, [self._gizmo_lines_vbo])
        if self._gizmo_cone_vbo:
            gl.glDeleteBuffers(1, [self._gizmo_cone_vbo])
        for vao in (self.vao_gizmo_lines, self.vao_gizmo_cone,
                    self._aabb_vao, self._component_overlay_vao):
            if vao:
                gl_state.glDeleteVertexArrays(1, [vao])
        for vbo in (self._aabb_vbo, self._component_overlay_vbo):
            if vbo:
                gl.glDeleteBuffers(1, [vbo])
        self.vao_gizmo_lines = self.vao_gizmo_cone = None
        self._aabb_vao = self._aabb_vbo = None
        self._component_overlay_vao = self._component_overlay_vbo = None
        if self._portal_outline_vao:
            gl_state.glDeleteVertexArrays(1, [self._portal_outline_vao])
        if self._portal_outline_vbo:
            gl.glDeleteBuffers(1, [self._portal_outline_vbo])
        if self._portal_normal_vao:
            gl_state.glDeleteVertexArrays(1, [self._portal_normal_vao])
        if self._portal_normal_vbo:
            gl.glDeleteBuffers(1, [self._portal_normal_vbo])
        if self._bullet_mark_vao:
            gl_state.glDeleteVertexArrays(1, [self._bullet_mark_vao])
        if self._bullet_mark_vbo:
            gl.glDeleteBuffers(1, [self._bullet_mark_vbo])
        self._bullet_mark_vao = self._bullet_mark_vbo = self._bullet_mark_source = None
        self._bullet_mark_count = 0
        if self._conn_line_vao:
            gl_state.glDeleteVertexArrays(1, [self._conn_line_vao])
        if self._conn_line_vbo:
            gl.glDeleteBuffers(1, [self._conn_line_vbo])
        if self.face_highlight_vao:
            gl_state.glDeleteVertexArrays(1, [self.face_highlight_vao])
        if self.face_highlight_vbo:
            gl.glDeleteBuffers(1, [self.face_highlight_vbo])
        for mesh in self._geo_mesh_cache.values():
            self._delete_geo_mesh(mesh)
        self._geo_mesh_cache.clear()
        self._geo_by_table.clear()
        store = self.__dict__.get('_geo_shared_store')
        if store is not None:
            store.delete()

        if self._cube_vbo:
            gl.glDeleteBuffers(1, [self._cube_vbo])
        if self._sprite_vbo:
            gl.glDeleteBuffers(1, [self._sprite_vbo])
        if self._grid_vbo:
            gl.glDeleteBuffers(1, [self._grid_vbo])
        # Every texture and model this renderer loaded. A retired renderer's
        # resources are nobody's: the host reloads its sprite table through
        # the renderer that replaces this one (QtGameView.switch_renderer).
        textures = sorted({int(t) for t in self.texture_manager.values() if t})
        if textures:
            gl_state.glDeleteTextures(textures)
        self.texture_manager.clear()
        self._model_draw_group_cache.clear()
        self._manual_model_textures.clear()
        self._animated_texture_table = {}
        for model in {id(m): m for m in self.loaded_models.values()}.values():
            model.cleanup()
        self.loaded_models.clear()
        for prog in self.shaders.values():
            if prog:
                try:
                    gl_state.glDeleteProgram(prog)
                except Exception:
                    pass
        self.shaders.clear()
        self.uniforms.clear()
        self._shader_init_failed = True
        print("[Renderer] Cleaned up GL resources.")
