"""Renderer-independent resources: textures, models, effect frames, shaders.

The texture cache behind the public ``load_texture``, the sprite texture table
the host provides, OBJ/GLB model loading, the decoded FIRE/ORB effect frames,
and the shader loading helpers (:class:`ShaderLoader`, :class:`UniformCache`)
with the overlay shader the core overlays draw with.
"""

import io
import os
import time

import numpy as np
import OpenGL.GL as gl
from . import gl_state
from OpenGL.GL.shaders import compileProgram, compileShader
from engine.asset_archives import asset_bytes, asset_exists, asset_source
from engine.asset_paths import (
    companion_path, confined_path, project_asset_path, warn_refused)

from engine import shaders
from engine.shaders import DEFAULT_SHADERS
from engine.fileio import write_text_atomic

# Try to import OBJ and GLB loaders
try:
    from engine.obj_loader import OBJ
except ImportError:
    OBJ = None

try:
    from engine.glb_loader import GLB
except ImportError:
    GLB = None

_RENDERER_PREFIX = "\x1b[38;2;240;128;0m[Renderer]\x1b[0m"


#: Seconds before a model path that failed to load is tried again.
_MODEL_RETRY_S = 5.0


#: GL_TEXTURE_MAX_ANISOTROPY and its limit (EXT and 4.6 core share values).
_TEXTURE_MAX_ANISOTROPY = 0x84FE
_MAX_TEXTURE_MAX_ANISOTROPY = 0x84FF
#: Settings > Advanced > Anisotropy: what surface textures ask for, 2x to
#: 16x, or 0 for the drawing renderer's own default (``ANISOTROPY_DEFAULT``).
SURFACE_ANISOTROPY = 0.0
_anisotropy_limit = None


def driver_anisotropy():
    """The driver's anisotropic filtering limit (0 where it has none),
    measured once per setting change."""
    global _anisotropy_limit
    if _anisotropy_limit is None:
        try:
            value = float(gl.glGetFloatv(_MAX_TEXTURE_MAX_ANISOTROPY))
        except Exception:
            value = 0.0
        while gl.glGetError() != gl.GL_NO_ERROR:
            pass
        _anisotropy_limit = max(0.0, min(16.0, value))
    return _anisotropy_limit


def surface_anisotropy(default=16.0, ceiling=16.0):
    """How much anisotropic filtering surface textures get: the setting
    (*default* when it is the renderer's default), at most *ceiling* and
    the driver's limit; 0 where the driver has none. Without it a floor or a
    long wall seen at a grazing angle drops to a blurred mip level and
    looks stretched along the view."""
    wanted = SURFACE_ANISOTROPY or float(default)
    return max(0.0, min(driver_anisotropy(), wanted, float(ceiling)))


def set_surface_anisotropy_cap(amount):
    """Settings > Advanced > Anisotropy: ask surface textures for *amount*
    anisotropic filtering, 2x to 16x, or the renderer's default for 0 (or
    anything not a number); the renderer's ceiling and the driver's limit
    still bound it. Returns the setting kept."""
    global SURFACE_ANISOTROPY, _anisotropy_limit
    try:
        amount = float(amount)
    except (TypeError, ValueError):
        amount = 0.0
    SURFACE_ANISOTROPY = 0.0 if amount <= 0.0 else max(2.0, min(16.0, amount))
    _anisotropy_limit = None          # measured against the driver again
    return SURFACE_ANISOTROPY


def apply_surface_anisotropy(amount):
    """*amount* anisotropic filtering (``ResourcesMixin._surface_anisotropy``)
    on the bound GL_TEXTURE_2D, if it is more than none."""
    if amount > 1.0:
        gl.glTexParameterf(gl.GL_TEXTURE_2D, _TEXTURE_MAX_ANISOTROPY, float(amount))


def texture_cache_key(subfolder, name):
    """The texture cache's key for *name* in *subfolder*: one per file.

    Keys use '/' throughout. On Windows ``os.path.join`` puts a '\\' beside
    the '/' a name already has, so "monsters/human/idle.png" in "sprites" and
    "idle.png" in "sprites/monsters/human" were two keys -- and two uploads --
    for one file.
    """
    key = os.path.join(subfolder, name)
    return key if os.sep == '/' else key.replace(os.sep, '/')


# ---------- Utility classes ----------
class UniformCache(dict):
    """A program's uniform locations by name, looked up from GL the first
    time each is asked for.

    A dict, so that ``uniforms[name]`` for a location already known is one
    lookup in C: a frame reads a few hundred of them, and each used to be a
    Python method call and a ``dict.get`` beneath it.
    """
    __slots__ = ('program', 'shadow_slots', 'env', 'active_lights',
                 'cookie_unit')
    def __init__(self, shader_program):
        super().__init__()
        self.program = shader_program
        # The last values given to this program's fog/ambient block and its
        # active_lights (M4): uniform values are program state, so they hold
        # until the program is deleted, and a recompiled program, a new
        # context or another renderer comes with a new cache.
        self.env = None
        self.active_lights = None
        # The shadowMaps[i] slots this program samples, once their sampler
        # units are assigned (see Renderer._bind_shadow_maps); None before.
        self.shadow_slots = None
        # Whether the program's light-cookie sampler has its unit (see
        # Renderer._bind_light_cookies).
        self.cookie_unit = False
    def __missing__(self, name):
        loc = self[name] = gl.glGetUniformLocation(self.program, name)
        return loc
    def preload(self, names):
        for name in names:
            if name not in self:
                self[name] = gl.glGetUniformLocation(self.program, name)
    def get(self, name, default=-1):
        """The location if it has been looked up, else *default*; never asks GL."""
        return dict.get(self, name, default)


class ShaderLoader:
    def __init__(self, shader_dir='assets/shaders'):
        self.shader_dir = shader_dir
        #: Whether lit programs carry water caustics (shaders.CAUSTIC_GLSL).
        #: Off until a map has caustic water: a map without pays nothing for
        #: them, not even the code compiled in (ResourcesMixin.
        #: _match_caustic_shaders).
        self.caustics = False
        #: Whether they carry light volumes (shaders.LIGHT_VOLUME_GLSL): off
        #: until a map has a light volume, likewise.
        self.volumes = False
        if not os.path.exists(self.shader_dir):
            try:
                os.makedirs(self.shader_dir)
            except OSError:
                if os.path.exists('shaders'):
                    self.shader_dir = 'shaders'
        self._ensure_defaults()

    def _ensure_defaults(self):
        # A copy for reading and editing by hand; the renderer compiles from
        # DEFAULT_SHADERS itself, so a read-only install simply goes without.
        # Only a file that is missing or differs is written, and atomically:
        # rewriting all of them on every launch cost about fifty file writes
        # at start-up, and one interrupted part way left a truncated shader
        # behind to be compiled next time.
        if not os.access(self.shader_dir, os.W_OK):
            return
        for filename, source in DEFAULT_SHADERS.items():
            filepath = os.path.join(self.shader_dir, filename)
            try:
                with open(filepath, 'r') as f:
                    if f.read() == source:
                        continue
            except (OSError, UnicodeDecodeError):
                pass
            try:
                write_text_atomic(filepath, source, encoding=None)
            except Exception as e:
                print(f"Error generating shader {filename}: {e}")

    def _read_source(self, filename):
        filepath = os.path.join(self.shader_dir, filename)
        if not os.path.exists(filepath):
            if os.path.exists(filename):
                filepath = filename
            else:
                raise FileNotFoundError(f"Shader file not found: {filename}")
        with open(filepath, 'r') as f:
            return f.read()

    def compile_shader_program(self, vertex_file, fragment_file, geometry_file=None):
        try:
            vertex_src = self._read_source(vertex_file)
            fragment_src = shaders.light_ubo_source(self._read_source(fragment_file),
                                                   caustics=self.caustics,
                                                   volumes=self.volumes)
            vs = compileShader(vertex_src, gl.GL_VERTEX_SHADER)
            fs = compileShader(fragment_src, gl.GL_FRAGMENT_SHADER)
            if geometry_file:
                geometry_src = self._read_source(geometry_file)
                gs = compileShader(geometry_src, gl.GL_GEOMETRY_SHADER)
                program = compileProgram(vs, fs, gs, validate=False)
            else:
                program = compileProgram(vs, fs, validate=False)
            return program
        except Exception as e:
            print(f"Error compiling shader ({vertex_file}, {fragment_file}): {e}")
            raise

    def compile_from_source(self, vertex_src, fragment_src):
        if not vertex_src:
            raise ValueError("empty vertex shader source")
        if not fragment_src:
            raise ValueError("empty fragment shader source")
        try:
            fragment_src = shaders.light_ubo_source(fragment_src, caustics=self.caustics,
                                                    volumes=self.volumes)
            vs = compileShader(vertex_src, gl.GL_VERTEX_SHADER)
            fs = compileShader(fragment_src, gl.GL_FRAGMENT_SHADER)
            return compileProgram(vs, fs, validate=False)
        except Exception as e:
            print(f"Error compiling shader from source: {e}")
            raise


class ModelDrawGroup:
    """One draw of a loaded model, as the model pass submits it: the vertex
    or index range and the material's values, with its texture already a GL
    name. Built by :meth:`ResourcesMixin._model_draw_groups`."""

    __slots__ = ('start', 'count', 'indexed', 'alpha', 'colour', 'textured',
                 'texture', 'emissive')

    def __init__(self, start, count, indexed, alpha, colour, textured, texture,
                 emissive):
        self.start = start
        self.count = count
        self.indexed = indexed
        self.alpha = alpha
        self.colour = colour
        self.textured = textured
        self.texture = texture
        self.emissive = emissive


class ResourcesMixin:
    """Textures, models, effect frames and shader helpers."""

    #: Anisotropic filtering on this renderer's surfaces when Settings >
    #: Advanced > Anisotropy is Default, and the most it takes whatever the
    #: setting asks: Classic (engine.renderer.forward) has 2x and 4x, for
    #: its low-power targets.
    ANISOTROPY_DEFAULT = 8.0
    ANISOTROPY_CEILING = 16.0

    def _surface_anisotropy(self):
        """The anisotropic filtering this renderer's surfaces get now."""
        return surface_anisotropy(self.ANISOTROPY_DEFAULT, self.ANISOTROPY_CEILING)

    def _upload_volume_ubo(self, table, active_lights):
        """The light volumes' boxes for the lights the light block holds, in
        its order (shaders.LIGHT_VOLUME_GLSL), bound to their slot: only
        while the lit programs carry light volumes. Sent when what is packed
        differs from what the buffer holds."""
        loader = getattr(self, 'shader_loader', None)
        if not getattr(loader, 'volumes', False):
            return
        size = shaders.MAX_LIGHTS
        data = self.__dict__.get('_volume_ubo_data')
        if data is None:
            data = self._volume_ubo_data = np.zeros((2 * size, 4), dtype=np.float32)
        data.fill(0.0)
        column = getattr(table, 'light_volume', None)
        k = min(len(active_lights), size)
        if column is not None and k:
            slots = np.asarray(active_lights[:k])
            shapes = column[slots]
            rows = np.flatnonzero(shapes[:, 0] > 0.0)
            if len(rows):
                # The row's position is the source; the box's centre is
                # that less the source's offset from it.
                centres = np.asarray(table.pos[slots[rows]], dtype=np.float64)
                offsets = getattr(table, 'light_offset', None)
                if offsets is not None:
                    centres = centres - offsets[slots[rows]]
                data[rows, :3] = centres
                data[rows, 3] = 1.0
                data[size + rows] = shapes[rows]
        buffer = self.__dict__.get('_volume_ubo')
        if buffer is None:
            buffer = self._volume_ubo = gl.glGenBuffers(1)
            self._volume_ubo_sent = None
        packed = data.tobytes()
        if packed != self.__dict__.get('_volume_ubo_sent'):
            gl.glBindBuffer(gl.GL_UNIFORM_BUFFER, buffer)
            gl.glBufferData(gl.GL_UNIFORM_BUFFER, data.nbytes, data, gl.GL_DYNAMIC_DRAW)
            self._volume_ubo_sent = packed
        gl.glBindBufferBase(gl.GL_UNIFORM_BUFFER, shaders.LIGHT_VOLUME_UBO_BINDING, buffer)

    def _release_volume_ubo(self):
        buffer = self.__dict__.pop('_volume_ubo', None)
        self.__dict__.pop('_volume_ubo_sent', None)
        if buffer:
            try:
                gl.glDeleteBuffers(1, [buffer])
            except Exception:
                pass

    def _configure_volume_blocks(self):
        """Point every program's light-volume block, where it has one, at
        its slot."""
        invalid = getattr(gl, 'GL_INVALID_INDEX', 0xFFFFFFFF)
        for program in set(p for p in self.shaders.values() if p):
            index = gl.glGetUniformBlockIndex(int(program), 'FioVolumeBlock')
            if index != invalid:
                gl.glUniformBlockBinding(int(program), index,
                                         shaders.LIGHT_VOLUME_UBO_BINDING)

    def _match_caustic_shaders(self, wanted):
        """:meth:`_match_light_shaders` for caustics alone (light volumes as
        they are)."""
        loader = getattr(self, 'shader_loader', None)
        return self._match_light_shaders(
            wanted, bool(getattr(loader, 'volumes', False)))

    def _match_light_shaders(self, caustics, volumes):
        """Have the lit programs carry water caustics while *caustics* (a
        caustic light is in the frame's list: EntityTable.has_caustics) and
        light volumes while *volumes* (EntityTable.has_light_volumes), and
        neither otherwise, so a map without them draws with the shaders it
        had before they existed. Changing over compiles the shaders again
        (once, when the first appears or the last goes); the programs
        replaced are freed. Returns whether it changed over."""
        loader = getattr(self, 'shader_loader', None)
        caustics, volumes = bool(caustics), bool(volumes)
        if (loader is None or getattr(self, '_shader_init_failed', False)
                or (bool(getattr(loader, 'caustics', False)) == caustics
                    and bool(getattr(loader, 'volumes', False)) == volumes)):
            return False
        wanted = caustics
        before = {program for program in self.shaders.values() if program}
        # Classic -- and so every low-power GPU, which draws Classic -- draws
        # the simpler pattern (shaders.CAUSTIC_LOW_GLSL); the HD renderer the full one.
        full = bool(getattr(self, 'hd', False)) and not getattr(self, 'lowpower_mode', False)
        loader.caustics = (True if full else 'low') if wanted else False
        loader.volumes = volumes
        # The recompile frees some programs it replaces itself (the instanced
        # ones): those are not freed again below.
        with gl_state.deleted_programs() as freed:
            self._compile_common_shaders()
            if getattr(self, '_shader_init_failed', False):
                return True
            # The terrain draws the same way (its block meshes compile their own).
            held = getattr(self, '_terrain_gl_state', None)
            if held is not None and hasattr(held[1], 'set_lighting'):
                held[1].set_lighting(loader.caustics, loader.volumes)
            # And the map's other terrains (engine.terrain_set).
            for terrain_gl in (self.__dict__.get('_more_terrain_gl_state') or {}).values():
                if hasattr(terrain_gl, 'set_lighting'):
                    terrain_gl.set_lighting(loader.caustics, loader.volumes)
            # HD: the surface programs' samplers get their own units again.
            if getattr(self, 'hd', False) and hasattr(self, '_configure_surface_programs'):
                self._configure_surface_programs()
        kept = {program for program in self.shaders.values() if program}
        gone = before - kept - freed
        gl_state.glUseProgram(0)
        for program in gone:
            try:
                gl_state.glDeleteProgram(program)
            except Exception:
                pass
        if hasattr(self, '_hd_programs'):
            self._hd_programs[:] = [p for p in self._hd_programs if p not in gone]
        self._current_shader = None
        self._light_ubo_key = None
        if hasattr(self, 'shadow_units_changed'):
            self.shadow_units_changed()
        return True

    # --------------------------------------------------------------------------
    # Shader compilation helpers
    # --------------------------------------------------------------------------
    def _shader_source(self, name):
        """Return an embedded shader or its loose asset-file fallback.

        A few larger shaders intentionally live only in assets/shaders rather
        than being duplicated in DEFAULT_SHADERS.  Never pass an empty string
        to the GL compiler just because a default entry is absent.
        """
        source = DEFAULT_SHADERS.get(name)
        if source:
            return source
        try:
            return self.shader_loader._read_source(name)
        except (FileNotFoundError, OSError):
            return ''

    # --------------------------------------------------------------------------
    # Texture management
    # --------------------------------------------------------------------------
    def load_texture(self, texture_name, subfolder):
        tex_cache_name = texture_cache_key(subfolder, texture_name)
        if tex_cache_name in self.texture_manager:
            return self.texture_manager[tex_cache_name]

        # Initialize texture dimensions storage
        if not hasattr(self, '_texture_dimensions'):
            self._texture_dimensions = {}

        if texture_name == 'default.png':
            tex_id = gl.glGenTextures(1)
            self.texture_manager[tex_cache_name] = tex_id
            self._texture_dimensions[tex_cache_name] = (1, 1)
            gl_state.glBindTexture(gl.GL_TEXTURE_2D, tex_id)
            gl.glTexImage2D(gl.GL_TEXTURE_2D, 0, gl.GL_RGBA, 1, 1, 0, gl.GL_RGBA, gl.GL_UNSIGNED_BYTE,
                           (gl.GLubyte * 4)(255, 255, 255, 255))
            gl.glTexParameteri(gl.GL_TEXTURE_2D, gl.GL_TEXTURE_MIN_FILTER, gl.GL_NEAREST)
            gl.glTexParameteri(gl.GL_TEXTURE_2D, gl.GL_TEXTURE_MAG_FILTER, gl.GL_NEAREST)
            gl.glTexParameteri(gl.GL_TEXTURE_2D, gl.GL_TEXTURE_WRAP_S, gl.GL_REPEAT)
            gl.glTexParameteri(gl.GL_TEXTURE_2D, gl.GL_TEXTURE_WRAP_T, gl.GL_REPEAT)
            return tex_id

        if texture_name == 'caulk':
            tex_id = gl.glGenTextures(1)
            self.texture_manager[tex_cache_name] = tex_id
            self._texture_dimensions[tex_cache_name] = (2, 2)
            gl_state.glBindTexture(gl.GL_TEXTURE_2D, tex_id)
            gl.glTexImage2D(gl.GL_TEXTURE_2D, 0, gl.GL_RGBA, 2, 2, 0, gl.GL_RGBA, gl.GL_UNSIGNED_BYTE,
                           (gl.GLubyte * 16)(255, 0, 255, 255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 0, 255, 255))
            gl.glTexParameteri(gl.GL_TEXTURE_2D, gl.GL_TEXTURE_MIN_FILTER, gl.GL_NEAREST)
            gl.glTexParameteri(gl.GL_TEXTURE_2D, gl.GL_TEXTURE_MAG_FILTER, gl.GL_NEAREST)
            return tex_id

        # Both names can come from a map: never leave the assets folder --
        # or, for a plugin's own picture (``plugins/<name>/assets/...``, a
        # plugin entity's sprite), the project's plugins folder.
        folder = str(subfolder or '').replace('\\', '/')
        if folder.startswith('plugins/') or os.path.isabs(folder):
            texture_path = project_asset_path(folder + '/' + str(texture_name))
        else:
            texture_path = confined_path('assets', subfolder, texture_name)
        if texture_path is None:
            if not str(texture_name).startswith('data:'):
                warn_refused(os.path.join(str(subfolder), str(texture_name)), 'texture')
            return self.load_texture('default.png', 'textures')
        if not asset_exists(texture_path):
            from engine.missing_files import report_missing, texture_kind
            report_missing(texture_path, texture_kind(subfolder))
            return self.load_texture('default.png', 'textures')

        try:
            from PIL import Image
            from engine.animated_texture import (
                cumulative, decode_gif_frames, is_animated_gif, open_still_rgba)
            frames = None
            if is_animated_gif(texture_path):
                # Size-capped: an over-budget GIF comes back as one frame.
                images, seconds = decode_gif_frames(texture_path)
                img = images[0].transpose(Image.FLIP_TOP_BOTTOM)
                if len(images) > 1:
                    frames = [img.tobytes()]
                    for index in range(1, len(images)):
                        frames.append(images[index].transpose(Image.FLIP_TOP_BOTTOM).tobytes())
                        images[index] = None      # one copy of a frame at a time
            else:
                img = open_still_rgba(texture_path)
                img = img.transpose(Image.FLIP_TOP_BOTTOM)
            tex_id = gl.glGenTextures(1)
            self.texture_manager[tex_cache_name] = tex_id
            self._texture_dimensions[tex_cache_name] = (img.width, img.height)
            gl_state.glBindTexture(gl.GL_TEXTURE_2D, tex_id)
            gl.glTexParameteri(gl.GL_TEXTURE_2D, gl.GL_TEXTURE_WRAP_S, gl.GL_REPEAT)
            gl.glTexParameteri(gl.GL_TEXTURE_2D, gl.GL_TEXTURE_WRAP_T, gl.GL_REPEAT)
            gl.glTexParameteri(gl.GL_TEXTURE_2D, gl.GL_TEXTURE_MIN_FILTER, gl.GL_LINEAR_MIPMAP_LINEAR)
            gl.glTexParameteri(gl.GL_TEXTURE_2D, gl.GL_TEXTURE_MAG_FILTER, gl.GL_LINEAR)
            apply_surface_anisotropy(self._surface_anisotropy())
            gl.glTexImage2D(gl.GL_TEXTURE_2D, 0, gl.GL_RGBA, img.width, img.height, 0,
                           gl.GL_RGBA, gl.GL_UNSIGNED_BYTE, img.tobytes())
            gl.glGenerateMipmap(gl.GL_TEXTURE_2D)
            if frames and len(frames) > 1:
                self._animated_textures()[int(tex_id)] = {
                    'size': (img.width, img.height), 'frames': frames,
                    'ends': cumulative(seconds), 'shown': 0}
            return tex_id
        except Exception as e:
            print(f"Error loading texture '{texture_name}': {e}")
            return self.load_texture('default.png', 'textures')

    # --------------------------------------------------------------------------
    # Animated (GIF) textures
    # --------------------------------------------------------------------------
    def _animated_textures(self):
        """``{GL texture name: animation}`` for every animated texture loaded."""
        table = getattr(self, '_animated_texture_table', None)
        if table is None:
            table = self._animated_texture_table = {}
        return table

    def animate_textures(self, clock: float) -> None:
        """Show each animated texture's frame for *clock* seconds of play.

        Optional for renderers; the host calls it before drawing a frame,
        with 0 outside Play (the first frame). A frame change re-uploads into
        the same texture, so nothing that holds the texture name notices.
        """
        table = getattr(self, '_animated_texture_table', None)
        if not table:
            return
        from engine.animated_texture import frame_at
        changed = False
        for tex_id, anim in table.items():
            index = frame_at(anim['ends'], clock)
            if index == anim['shown']:
                continue
            anim['shown'] = index
            width, height = anim['size']
            gl_state.glBindTexture(gl.GL_TEXTURE_2D, tex_id)
            gl.glTexSubImage2D(gl.GL_TEXTURE_2D, 0, 0, 0, width, height,
                               gl.GL_RGBA, gl.GL_UNSIGNED_BYTE, anim['frames'][index])
            gl.glGenerateMipmap(gl.GL_TEXTURE_2D)
            changed = True
        if changed:
            gl_state.glBindTexture(gl.GL_TEXTURE_2D, 0)

    def _load_3d_texture(self, filepath, size=32):
        data = asset_bytes(filepath)
        if data is None:
            print(f"{_RENDERER_PREFIX} Could not read 3D texture '{filepath}'")
            return 0

        expected_size = size ** 3
        if len(data) != expected_size:
            print(
                f"{_RENDERER_PREFIX} Invalid 3D texture '{filepath}': "
                f"expected {expected_size} bytes, got {len(data)}"
            )
            return 0

        texture_id = 0
        try:
            texture_id = gl.glGenTextures(1)
            gl_state.glBindTexture(gl.GL_TEXTURE_3D, texture_id)
            for param in [(gl.GL_TEXTURE_WRAP_S, gl.GL_REPEAT), (gl.GL_TEXTURE_WRAP_T, gl.GL_REPEAT),
                          (gl.GL_TEXTURE_WRAP_R, gl.GL_REPEAT), (gl.GL_TEXTURE_MIN_FILTER, gl.GL_LINEAR),
                          (gl.GL_TEXTURE_MAG_FILTER, gl.GL_LINEAR)]:
                gl.glTexParameteri(gl.GL_TEXTURE_3D, *param)
            gl.glTexImage3D(gl.GL_TEXTURE_3D, 0, gl.GL_R8, size, size, size, 0,
                            gl.GL_RED, gl.GL_UNSIGNED_BYTE, data)
            return texture_id
        except Exception as exc:
            if texture_id:
                try:
                    gl_state.glDeleteTextures([texture_id])
                except Exception:
                    pass
            print(f"{_RENDERER_PREFIX} Could not upload 3D texture '{filepath}': {exc}")
            return 0

    # ------------------------------------------------------------------
    def _tex_cache_path(self, tex_name):
        """Return the ``textures/<name>`` cache key for *tex_name*, memoizing the
        join. Called for every drawn face every frame in play mode, so the join
        is done once per unique texture name and reused thereafter."""
        path = self._tex_path_cache.get(tex_name)
        if path is None:
            path = texture_cache_key('textures', tex_name)
            self._tex_path_cache[tex_name] = path
        return path

    def set_sprite_textures(self, textures):
        self.sprite_textures = textures

    def _texture_pixel_size(self, tex_name):
        """Pixel dimensions of a loaded texture, with the usual 128 fallback."""
        cache_name = texture_cache_key('textures', tex_name)
        return getattr(self, '_texture_dimensions', {}).get(cache_name, (128, 128))

    # --------------------------------------------------------------------------
    # FIRE animation textures
    # --------------------------------------------------------------------------
    def _fire_asset_bytes(self, asset_path):
        """Read an effect asset's bytes: the loose file, or the archive's."""
        # A custom effect GIF is a path from the map: project assets only.
        safe_path = project_asset_path(asset_path)
        if safe_path is None:
            warn_refused(asset_path, 'effect texture')
            return None
        return asset_bytes(os.path.join(os.getcwd(), safe_path))

    def _upload_fire_frame(self, cache_key, image):
        """Upload one already-decoded FIRE frame and return its GL texture id."""
        cached = self.texture_manager.get(cache_key)
        if cached:
            return int(cached)

        if hasattr(image, 'tobytes'):
            # A Pillow frame (the usual path; Qt-free, so it also runs in
            # the Android player, which ships no Qt).
            from PIL import Image
            image = image.convert('RGBA').transpose(Image.Transpose.FLIP_TOP_BOTTOM)
            width, height = image.width, image.height
            pixels = image.tobytes()
        else:
            from PyQt5.QtGui import QImage
            image = image.convertToFormat(QImage.Format_RGBA8888)
            image = image.mirrored(False, True)
            width, height = image.width(), image.height()
            bits = image.constBits()
            try:
                bits.setsize(image.sizeInBytes())
                pixels = bytes(bits)
            except AttributeError:
                pixels = image.bits().asstring(image.byteCount())

        tex_id = gl.glGenTextures(1)
        self.texture_manager[cache_key] = tex_id
        gl_state.glBindTexture(gl.GL_TEXTURE_2D, tex_id)
        gl.glTexParameteri(
            gl.GL_TEXTURE_2D, gl.GL_TEXTURE_WRAP_S, gl.GL_CLAMP_TO_EDGE
        )
        gl.glTexParameteri(
            gl.GL_TEXTURE_2D, gl.GL_TEXTURE_WRAP_T, gl.GL_CLAMP_TO_EDGE
        )
        gl.glTexParameteri(
            gl.GL_TEXTURE_2D, gl.GL_TEXTURE_MIN_FILTER, gl.GL_LINEAR
        )
        gl.glTexParameteri(
            gl.GL_TEXTURE_2D, gl.GL_TEXTURE_MAG_FILTER, gl.GL_LINEAR
        )

        gl.glPixelStorei(gl.GL_UNPACK_ALIGNMENT, 1)
        try:
            gl.glTexImage2D(
                gl.GL_TEXTURE_2D, 0, gl.GL_RGBA, width, height, 0,
                gl.GL_RGBA, gl.GL_UNSIGNED_BYTE, pixels
            )
        finally:
            gl.glPixelStorei(gl.GL_UNPACK_ALIGNMENT, 4)
        return int(tex_id)

    def _load_fire_gif(self, asset_path):
        """Decode one FIRE GIF into persistent GL textures and frame timings.

        Pillow is already a Fio texture dependency and gives us the decoded
        animation frame sequence directly, including per-frame GIF durations.
        Qt's QImageReader remains the fallback for a malformed/unusual asset.
        """
        data = self._fire_asset_bytes(asset_path)
        if not data:
            if project_asset_path(asset_path) is not None:   # not refused
                from engine.missing_files import report_missing
                report_missing(asset_path, 'effect texture')
            return [], np.empty(0, dtype=np.float32)

        frames = []
        durations = []

        # Primary animated-GIF path. ImageSequence.Iterator handles GIF
        # disposal/compositing, so each uploaded texture is the complete frame
        # the player should actually display.
        from engine.animated_texture import (
            TextureTooLarge, frame_budget, frames_allowed)
        try:
            from PIL import Image, ImageSequence

            with Image.open(io.BytesIO(data)) as gif:
                # Every frame becomes a full-canvas GL texture: budgeted.
                allowed = frame_budget(gif, asset_path)
                if getattr(gif, 'is_animated', False):
                    for frame_index, frame in enumerate(ImageSequence.Iterator(gif)):
                        if frame_index >= allowed:
                            break
                        rgba = frame.convert("RGBA")
                        frames.append(
                            self._upload_fire_frame(
                                f"{asset_path}#frame={frame_index}",
                                rgba,
                            )
                        )
                        try:
                            delay_seconds = max(
                                float(frame.info.get("duration", 100)) / 1000.0,
                                0.01,
                            )
                        except (TypeError, ValueError):
                            delay_seconds = 0.1
                        durations.append(delay_seconds)
                else:
                    rgba = gif.convert("RGBA")
                    frames.append(
                        self._upload_fire_frame(
                            f"{asset_path}#frame=0",
                            rgba,
                        )
                    )
                    durations.append(0.1)

            if frames:
                return frames, np.cumsum(
                    np.asarray(durations, dtype=np.float32),
                    dtype=np.float32,
                )
        except TextureTooLarge as exc:
            print(f"{_RENDERER_PREFIX} FIRE texture refused: {exc}")
            return [], np.empty(0, dtype=np.float32)
        except Exception as exc:
            print(
                f"{_RENDERER_PREFIX} Error decoding FIRE GIF "
                f"with Pillow '{asset_path}': {exc}"
            )

        # Qt fallback for assets Pillow cannot decode.
        try:
            from PyQt5.QtCore import QByteArray, QBuffer, QIODevice
            from PyQt5.QtGui import QImageReader
            payload = QByteArray(data)
            buffer = QBuffer()
            buffer.setData(payload)
            buffer.open(QIODevice.ReadOnly)
            reader = QImageReader(buffer, b"gif")
            reader.setDecideFormatFromContent(True)

            image_count = reader.imageCount()
            if image_count < 0:
                image_count = 0
            size = reader.size()
            image_count = min(image_count, frames_allowed(
                size.width(), size.height(), image_count, asset_path))

            for frame_index in range(image_count):
                if not reader.jumpToImage(frame_index):
                    continue
                image = reader.read()
                if image.isNull():
                    continue
                frames.append(
                    self._upload_fire_frame(
                        f"{asset_path}#qt-frame={frame_index}",
                        image,
                    )
                )
                try:
                    delay_seconds = max(
                        float(reader.nextImageDelay()) / 1000.0,
                        0.01,
                    )
                except (TypeError, ValueError):
                    delay_seconds = 0.1
                durations.append(delay_seconds)

            buffer.close()

            if frames:
                return frames, np.cumsum(
                    np.asarray(durations, dtype=np.float32),
                    dtype=np.float32,
                )
        except Exception as exc:
            print(
                f"{_RENDERER_PREFIX} FIRE Qt fallback failed "
                f"'{asset_path}': {exc}"
            )

        return [], np.empty(0, dtype=np.float32)

    def _effect_frames(self, kind, variant):
        """``(frames, cumulative)`` of the FIRE (*kind* 0) or ORB (*kind* 2)
        animation *variant* (0-4), decoded and uploaded the first time an
        effect needs it.

        Nothing is loaded at start-up: the ten authored GIFs are ~150 MB of
        RGBA textures (shared system memory on an integrated GPU) and half a
        second of decoding, and most maps use one variant or none.
        """
        if kind == 0:
            store, timings, family = (self.effect_fire_frames,
                                      self.effect_fire_cumulative, 'fire')
        else:
            store, timings, family = (self.effect_orb_frames,
                                      self.effect_orb_cumulative, 'orb')
        frames = store.get(variant)
        if frames is None:
            frames, cumulative = self._load_fire_gif(
                f"assets/textures/effects/{family}{variant + 1:02d}.gif")
            # Optional variants may not exist yet.  Keep the selector usable
            # without inventing an asset: an absent variant falls back to 01.
            if not frames and variant != 0:
                frames, cumulative = self._effect_frames(kind, 0)
            store[variant] = frames = tuple(frames)
            timings[variant] = cumulative
        return frames, timings[variant]

    def ensure_effect_frames(self, table):
        """Load the FIRE and ORB variants the effects in *table* (an
        EntityTable) use, the first time any of them is in the map -- so an
        effect coming into view later in play does not stall a frame decoding
        its animation. A map without effects loads none."""
        slots = table.effect_slots
        if not len(slots):
            return
        kinds = table.effect_type[slots]
        variants = table.effect_fire_variant[slots]
        for kind, store in ((0, self.effect_fire_frames), (2, self.effect_orb_frames)):
            chosen = kinds == kind
            if chosen.any():
                for variant in np.unique(variants[chosen]).tolist():
                    if 0 <= variant < 5 and variant not in store:
                        self._effect_frames(kind, variant)

    # --------------------------------------------------------------------------
    # Models
    # --------------------------------------------------------------------------
    def load_model(self, filename):
        """Load a 3D model (OBJ or GLB).

        The normal render-time case is an already-loaded model. Keep that path
        to a single dictionary lookup; path normalisation and filesystem work
        belong exclusively to cache misses.
        """
        if not filename:
            return None

        # HOT PATH: model_path values are normally identical strings frame to
        # frame, so this is the entire lookup on the common render path.
        model = self.loaded_models.get(filename)
        if model is not None:
            return model

        # A path that failed a moment ago is not retried every frame: every
        # draw, cull and shadow pass asks for it, and each retry was a
        # filesystem probe, a parse attempt and a log line. Retried after
        # _MODEL_RETRY_S, so a model added while Fio runs still appears.
        failed = self.__dict__.setdefault('_failed_models', {}).get(filename)
        if failed is not None and time.perf_counter() - failed < _MODEL_RETRY_S:
            return None

        # Cache miss only: normalise alternate slash/absolute-path spellings
        # so editor/package/file-dialog paths still collapse to one resource.
        original_filename = str(filename)
        normalized_filename = os.path.normpath(
            original_filename.replace('/', os.sep).replace('\\', os.sep)
        )
        model = self.loaded_models.get(os.path.normcase(normalized_filename))
        if model is not None:
            self.loaded_models[filename] = model
            return model
        budget = self.__dict__.get('_model_load_budget')
        if budget is not None:
            # A frame with a load budget (begin_model_loads): once it is
            # spent, what is not loaded yet waits for the next frame, which
            # every caller already allows for (a model still loading).
            if budget[1] >= budget[0]:
                budget[2] += 1
                return None
            started = time.perf_counter()
            try:
                return self._load_model_file(filename, original_filename)
            finally:
                budget[1] += time.perf_counter() - started
        return self._load_model_file(filename, original_filename)

    def set_surface_anisotropy(self, amount):
        """Settings > Advanced > Anisotropy: *amount* anisotropic filtering
        on surface textures (2x to 16x; 0: this renderer's default), at most
        its ceiling, for those loaded from now on and, with the GL context
        current, every one already loaded."""
        set_surface_anisotropy_cap(amount)
        limit = self._surface_anisotropy()
        if not getattr(self, 'texture_manager', None):
            return
        try:
            driver_has_it = float(gl.glGetFloatv(_MAX_TEXTURE_MAX_ANISOTROPY)) > 0.0
        except Exception:
            driver_has_it = False
        while gl.glGetError() != gl.GL_NO_ERROR:
            pass
        if not driver_has_it:
            return
        value = limit if limit > 1.0 else 1.0       # 1.0: the driver has none
        targets = [(gl.GL_TEXTURE_2D, name, value)
                   for name in set(self.texture_manager.values())]
        # A renderer's own textures (HD_High's normal/material maps) follow
        # the setting too; an amount of None takes the surfaces'.
        extra = getattr(self, '_extra_anisotropic_textures', None)
        if extra is not None:
            try:
                targets.extend((t, n, value if v is None else max(1.0, min(v, value)))
                               for t, n, v in extra())
            except Exception:
                pass
        for target, name, amount in targets:
            try:
                gl_state.glBindTexture(target, int(name))
                gl.glTexParameterf(target, _TEXTURE_MAX_ANISOTROPY, float(amount))
            except Exception:
                pass
        gl_state.glBindTexture(gl.GL_TEXTURE_2D, 0)
        while gl.glGetError() != gl.GL_NO_ERROR:
            pass

    def begin_model_loads(self, seconds):
        """Limit the model files this frame reads to about *seconds* of
        loading (one at least): the play view, where a Big World crossing can
        bring a hundred new models in sight at once. Those left are read on
        the frames that follow (end_model_loads says how many waited)."""
        self._model_load_budget = [float(seconds), 0.0, 0]

    def end_model_loads(self):
        """End the frame's load budget; how many model loads it put off."""
        budget = self.__dict__.pop('_model_load_budget', None)
        return budget[2] if budget is not None else 0

    def _load_model_file(self, filename, original_filename):
        """load_model past its cache: find the file and read it."""
        normalized_filename = os.path.normpath(
            original_filename.replace('/', os.sep).replace('\\', os.sep)
        )
        cache_key = os.path.normcase(normalized_filename)

        # A model path is map data: a bare name is looked up in
        # assets/models, anything else must be a project asset path. An
        # absolute path is taken only when it lies inside the project.
        bare = (None if os.path.isabs(normalized_filename)
                else confined_path('assets', 'models', original_filename))
        if bare and asset_exists(bare):
            full_path = bare
        else:
            full_path = project_asset_path(original_filename)
            if full_path is None:
                if not bare:
                    warn_refused(original_filename, 'model')
                else:
                    from engine.missing_files import report_missing
                    report_missing(bare, 'model')
                return self._model_load_failed(filename)

        if not asset_exists(full_path):
            from engine.missing_files import report_missing
            report_missing(full_path, 'model')
            return self._model_load_failed(filename)

        # Determine format by extension
        ext = os.path.splitext(full_path)[1].lower()

        if ext == '.glb':
            if GLB is None:
                print(f"[Renderer] GLB support not available (glb_loader not found)")
                return None
            model = GLB(full_path)
        elif ext in ('.obj', ''):
            if OBJ is None:
                print(f"[Renderer] OBJ support not available (obj_loader not found)")
                return None
            model = OBJ(full_path)
        else:
            print(f"[Renderer] Unsupported model format: {ext}")
            return None

        if model.is_loaded:
            self.loaded_models[cache_key] = model
            self.loaded_models[filename] = model
            self.__dict__.setdefault('_failed_models', {}).pop(filename, None)
            return model

        return self._model_load_failed(filename)

    def _model_load_failed(self, filename):
        """Remember a failed model path; report it the first time only."""
        failed = self.__dict__.setdefault('_failed_models', {})
        if filename not in failed:
            print(f"Failed to load model: {filename}")
        failed[filename] = time.perf_counter()
        return None

    def get_loaded_model(self, filename):
        """Return a model already loaded by this renderer without touching GL."""
        if not filename:
            return None

        model = self.loaded_models.get(filename)
        if model is not None:
            return model

        normalized_filename = os.path.normpath(
            str(filename).replace('/', os.sep).replace('\\', os.sep)
        )
        cache_key = os.path.normcase(normalized_filename)
        model = self.loaded_models.get(cache_key)
        if model is not None:
            self.loaded_models[filename] = model
        return model

    # --------------------------------------------------------------------------
    # Model and sprite textures
    # --------------------------------------------------------------------------
    def _model_draw_groups(self, obj):
        """*obj*'s draw groups as the model pass submits them, resolved once.

        A loaded model's groups and MTL/GLB materials are dictionaries; the
        pass used to walk them every frame (sort the groups by material
        alpha, look each material up, resolve its texture path with two
        file probes). They are resolved here on the first draw of a model
        -- a GL resource miss, like the model's own load -- into a tuple of
        :class:`ModelDrawGroup`, opaque groups first, and the frame reads
        only that. Keyed by the model object: a reloaded model is a new one.
        """
        entry = self._model_draw_group_cache.get(id(obj))
        if entry is not None and entry[0] is obj:
            return entry[1]
        materials = obj.materials or {}
        has_ebo = getattr(obj, 'ebo', None) is not None
        resolved = []
        for group in obj.groups or ():
            material = materials.get(
                group['material'], {'color': [0.8, 0.8, 0.8], 'texture': None})
            texture = material.get('texture')
            colour = material.get('color', [0.8, 0.8, 0.8])
            emissive = material.get('emissive', (0.0, 0.0, 0.0))
            resolved.append(ModelDrawGroup(
                int(group['start']), int(group['count']),
                bool(group.get('indexed', False)) and has_ebo,
                float(material.get('alpha', 1.0)),
                (float(colour[0]), float(colour[1]), float(colour[2])),
                bool(texture),
                int(self._model_texture_id(texture, material, manual=False))
                if texture else 0,
                (float(emissive[0]), float(emissive[1]), float(emissive[2]))))
        # Ink and edge geometry must establish depth before the acrylic
        # surfaces (a stable sort: authored order within each half).
        resolved.sort(key=lambda g: g.alpha < 1.0)
        groups = tuple(resolved)
        self._model_draw_group_cache[id(obj)] = (obj, groups)
        return groups

    def _manual_model_texture_id(self, tex_name):
        """The GL name of a model row's manual texture, resolved once a name."""
        tex_id = self._manual_model_textures.get(tex_name)
        if tex_id is None:
            tex_id = int(self._model_texture_id(tex_name, manual=True))
            self._manual_model_textures[tex_name] = tex_id
        return tex_id

    def _model_texture_id(self, tex_name, material=None, manual=False):
        if not tex_name:
            return 0
        resolved_path = self._resolve_model_texture_path(
            material or {'texture': tex_name}, tex_name)
        use_direct = bool(
            resolved_path and asset_exists(resolved_path) and
            (not manual or not resolved_path.startswith('assets'))
        )
        if not use_direct:
            return self.load_texture(tex_name, 'textures')
        tex_cache_name = f'model_tex:{resolved_path}'
        tex_id = self.texture_manager.get(tex_cache_name)
        if tex_id is not None:
            return tex_id
        try:
            from PIL import Image
            from engine.animated_texture import open_still_rgba
            img = open_still_rgba(resolved_path)
            img = img.transpose(Image.FLIP_TOP_BOTTOM)
            tex_id = gl.glGenTextures(1)
            self.texture_manager[tex_cache_name] = tex_id
            gl_state.glBindTexture(gl.GL_TEXTURE_2D, tex_id)
            gl.glTexParameteri(gl.GL_TEXTURE_2D, gl.GL_TEXTURE_WRAP_S, gl.GL_REPEAT)
            gl.glTexParameteri(gl.GL_TEXTURE_2D, gl.GL_TEXTURE_WRAP_T, gl.GL_REPEAT)
            gl.glTexParameteri(gl.GL_TEXTURE_2D, gl.GL_TEXTURE_MIN_FILTER, gl.GL_LINEAR_MIPMAP_LINEAR)
            gl.glTexParameteri(gl.GL_TEXTURE_2D, gl.GL_TEXTURE_MAG_FILTER, gl.GL_LINEAR)
            apply_surface_anisotropy(self._surface_anisotropy())
            gl.glTexImage2D(
                gl.GL_TEXTURE_2D, 0, gl.GL_RGBA, img.width, img.height, 0,
                gl.GL_RGBA, gl.GL_UNSIGNED_BYTE, img.tobytes())
            gl.glGenerateMipmap(gl.GL_TEXTURE_2D)
            return tex_id
        except Exception as exc:
            print(f'[Renderer] Model texture load failed for {resolved_path}: {exc}')
            return self.load_texture(tex_name, 'textures')

    def _resolve_model_texture_path(self, material, texture_name):
        """
        Resolve a texture path from an MTL material.
        Checks in order:
          1. Relative to the MTL file's directory (correct for MTL references)
          2. assets/textures/ (global fallback)
          3. assets/models/ (legacy fallback)
        Returns the resolved path or None if not found.
        """
        if not texture_name:
            return None

        # The name comes from a model file (or a map's manual texture): it
        # is resolved only inside the model's own assets folder or the
        # project's, never as an absolute, drive, UNC or '..'-escaping path.
        texture_name = str(texture_name).strip().strip('"')

        # 1. Try relative to the MTL file's directory (most correct for MTL refs)
        mtl_dir = material.get('mtl_dir', '')
        if mtl_dir:
            resolved = companion_path(os.path.join(str(mtl_dir), '_'), texture_name)
            if resolved and asset_exists(resolved):
                return os.path.normpath(resolved)

        # 2. assets/textures/ (global fallback), 3. assets/models/ (legacy)
        for folder in ('textures', 'models'):
            resolved = confined_path('assets', folder, texture_name)
            if resolved and asset_exists(resolved):
                return os.path.normpath(resolved)

        # 4. A project path as authored (assets/..., plugins/<name>/assets/...)
        resolved = project_asset_path(texture_name)
        return os.path.normpath(resolved) if resolved else None

    def _compile_overlay_shader(self):
        """Compile the ``simple`` program the core overlays draw with.

        Raises on failure, so a renderer can treat it like any other required
        program; ForwardRenderer compiles it first in ``_compile_common_shaders``.
        """
        # simple (for grid, outlines, lines)
        vs_src = self._shader_source('simple.vert')
        fs_src = self._shader_source('simple.frag')
        self.shaders['simple'] = self.shader_loader.compile_from_source(vs_src, fs_src)
        self.uniforms['simple'] = UniformCache(self.shaders['simple'])
        self.uniforms['simple'].preload(['projection', 'view', 'model', 'color', 'alpha'])
