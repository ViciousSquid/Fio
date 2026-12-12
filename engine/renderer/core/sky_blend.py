"""A second sky panorama fading in over the first (a map's sky cycle).

The renderers draw one panorama (``set_background_image``): an
equirectangular texture, which the water reads, and the same sky as a cube
map, which the sky pass reads. A map whose look changes with the time of day
(engine.sky_cycle) fades from one panorama to the next over minutes, so a
renderer holds a few more, ready before they are needed:

* :meth:`SkyBlendMixin.set_background_blend` names the panorama fading in,
  how far (0..1), the ones to have ready next and the one an exposure is
  measured from (a renderer that measures one). Called every frame by the
  host, like ``set_background_image``; it costs nothing while they stand.
* Each panorama is decoded on a worker thread (never on the frame's), then
  uploaded on the GL thread, one a frame: the texture and its cube map, as
  the base panorama is. Nothing is uploaded again while it is held.
* When the fade is over the host makes the next panorama the base
  (``set_background_image``): the renderer takes the textures it holds for
  it instead of loading the file again, and keeps the old base while it is
  still wanted.
* A panorama nothing wants any more is deleted, and :meth:`_sky_cleanup`
  deletes them all with the renderer.

The sky pass draws both cube maps through ``void_background_blend.frag``
while a fade is on; the plain program is untouched otherwise.
"""

from __future__ import annotations

import os
from concurrent.futures import ThreadPoolExecutor

import OpenGL.GL as gl

from . import gl_state


class _Held:
    """One panorama held for a fade: its GL textures and what was measured
    of it (a renderer's own, or None)."""

    __slots__ = ('texture', 'cube', 'measured')

    def __init__(self, texture, cube, measured=None):
        self.texture, self.cube, self.measured = int(texture), int(cube), measured


def sky_source(path, project_root=None):
    """Where the panorama *path* is read from (asset_source), or None.
    A UNC or device path is never probed, as for the base panorama."""
    normal = path.replace('\\', '/')
    if normal[:2] == '//' or '://' in normal:
        return None
    from engine.asset_archives import asset_source
    source = asset_source(path)
    if source is None and project_root:
        source = asset_source(os.path.join(project_root, path))
    return source


class SkyBlendMixin:
    """A renderer's panoramas for a sky cross-fade; see the module docstring.

    Expects the renderer's ``_background_image_path``,
    ``_background_image_texture``, ``_background_cube_texture`` and
    ``_build_sky_cube`` (the base panorama's), and calls two hooks a
    renderer may override: :meth:`_sky_measure` (worker thread) and
    :meth:`_sky_adopted` (a held panorama became the base)."""

    #: Decode panoramas on a worker thread. A test sets it False to have
    #: each decoded where it is asked for.
    SKY_DECODE_THREAD = True

    def _init_sky_blend(self):
        self._sky_next_path = ""
        self._sky_blend = 0.0
        self._sky_exposure_path = ""
        #: path -> _Held (uploaded, ready to draw).
        self._sky_held = {}
        #: path -> (RGBA PIL image, measured) decoded, not yet uploaded.
        self._sky_decoded = {}
        #: path -> Future of (image, measured).
        self._sky_jobs = {}
        #: Paths that could not be read (not asked for again).
        self._sky_failed = set()
        #: path -> what was measured of it, kept while the renderer lives
        #: (small; an exposure may be measured from a panorama not held).
        self._sky_measured = {}
        self._sky_wanted = frozenset()
        self._sky_pool = None
        self._sky_blend_program = 0
        self._sky_blend_uniforms = None

    # -- hooks ----------------------------------------------------------------
    def _sky_measure(self, image):
        """What a renderer measures of a decoded panorama (an RGBA PIL
        image), on the worker thread; None by default."""
        return None

    def _sky_adopted(self, path, measured):
        """The held panorama *path* (with *measured*) became the base."""

    def _sky_base_measured(self):
        """What was measured of the base panorama, to keep with it when it
        is held again."""
        return self._sky_measured.get(self._background_image_path)

    # -- the host's call ---------------------------------------------------------
    def set_background_blend(self, next_path="", blend=0.0, preload=(), exposure_sky=""):
        """Fade *next_path* in over the base panorama, *blend* of the way
        (0..1; ``""`` or 0: no fade); have *preload* ready; measure an
        exposure from *exposure_sky* (a renderer that does). Call with the
        GL context current, after ``set_background_image``."""
        if not hasattr(self, '_sky_held'):
            self._init_sky_blend()
        next_path = str(next_path or "").strip()
        exposure_sky = str(exposure_sky or "").strip()
        preload = tuple(str(p).strip() for p in (preload or ()) if str(p or "").strip())
        try:
            blend = max(0.0, min(1.0, float(blend)))
        except (TypeError, ValueError):
            blend = 0.0
        wanted = frozenset(p for p in (next_path,) + preload if p)
        base = self._background_image_path
        if wanted != self._sky_wanted:
            self._sky_wanted = wanted
            self._sky_forget(wanted | {base})
        self._sky_exposure_path = exposure_sky
        asked = list(wanted)
        if exposure_sky and exposure_sky not in self._sky_measured:
            asked.append(exposure_sky)
        for path in asked:
            if (path != base and path not in self._sky_held and path not in self._sky_decoded
                    and path not in self._sky_jobs and path not in self._sky_failed):
                self._sky_start(path)
        if self._sky_jobs:
            self._sky_collect()
        if self._sky_decoded:
            # One upload a frame, the panorama wanted soonest first.
            for path in [next_path] + list(preload):
                if path in self._sky_decoded and path in wanted and path != base:
                    self._sky_upload(path)
                    break
            for path in list(self._sky_decoded):
                if path not in wanted:
                    del self._sky_decoded[path]
        ready = next_path and next_path != base and next_path in self._sky_held
        self._sky_next_path = next_path if ready else ""
        self._sky_blend = blend if ready else 0.0

    def set_background_opacity(self, opacity=1.0):
        """How much of the sky is seen over the clear colour (0..1): a host
        fades a sky in from nothing and out to nothing rather than snapping
        it (engine.sky_fade). 1, the default, draws it as ever."""
        try:
            opacity = max(0.0, min(1.0, float(opacity)))
        except (TypeError, ValueError):
            opacity = 1.0
        self._sky_opacity = opacity

    def sky_blend_ready(self):
        """Whether the panorama the last :meth:`set_background_blend` named
        is held, so its fade is drawn (until then it is decoding)."""
        return bool(getattr(self, '_sky_next_path', ''))

    def background_ready(self):
        """Whether the base panorama is uploaded (or there is none to
        load): a fade-in waits for it rather than running on unseen."""
        return bool(getattr(self, '_background_image_texture', 0)) or (
            getattr(self, '_background_failed_path', None)
            == getattr(self, '_background_image_path', ''))

    def _sky_blend_on(self):
        """Set the sky draw's blending for :meth:`set_background_opacity`:
        the panorama mixed over the clear colour by a constant alpha (no
        program change). Returns the opacity; 0 draws nothing."""
        opacity = getattr(self, '_sky_opacity', 1.0)
        if opacity >= 1.0:
            gl_state.glDisable(gl.GL_BLEND)
            return 1.0
        gl_state.glEnable(gl.GL_BLEND)
        gl.glBlendColor(0.0, 0.0, 0.0, opacity)
        gl_state.glBlendFunc(gl.GL_CONSTANT_ALPHA, gl.GL_ONE_MINUS_CONSTANT_ALPHA)
        return opacity

    def _sky_blend_off(self, opacity):
        """Undo :meth:`_sky_blend_on`'s blending."""
        if opacity < 1.0:
            gl_state.glBlendFunc(gl.GL_SRC_ALPHA, gl.GL_ONE_MINUS_SRC_ALPHA)
            gl_state.glDisable(gl.GL_BLEND)

    def _sky_fading(self):
        """The held panorama fading in now and how far, or None."""
        if not getattr(self, '_sky_next_path', '') or self._sky_blend <= 0.0:
            return None
        held = self._sky_held.get(self._sky_next_path)
        if held is None:
            return None
        return held, self._sky_blend

    # -- decoding -----------------------------------------------------------------
    def _sky_start(self, path):
        root = os.path.abspath(os.path.join(os.path.dirname(__file__),
                                            os.pardir, os.pardir, os.pardir))
        source = sky_source(path, root)
        if source is None:
            from engine.missing_files import report_missing
            report_missing(path, 'sky image')
            self._sky_failed.add(path)
            return
        if not self.SKY_DECODE_THREAD:
            self._sky_jobs[path] = _Done(self._sky_decode, source)
            return
        if self._sky_pool is None:
            self._sky_pool = ThreadPoolExecutor(max_workers=1,
                                                thread_name_prefix='fio-sky-decode')
        self._sky_jobs[path] = self._sky_pool.submit(self._sky_decode, source)

    def _sky_decode(self, source):
        from PIL import Image
        with Image.open(source) as image:
            rgba = image.convert("RGBA")
        rgba.load()
        return rgba, self._sky_measure(rgba)

    def _sky_collect(self):
        for path, job in list(self._sky_jobs.items()):
            if not job.done():
                continue
            del self._sky_jobs[path]
            try:
                image, measured = job.result()
            except Exception as exc:
                print(f"[Renderer] Could not load sky panorama '{path}': {exc}")
                self._sky_failed.add(path)
                continue
            if measured is not None:
                self._sky_measured[path] = measured
            self._sky_decoded[path] = (image, measured)

    # -- GL -------------------------------------------------------------------------
    def _sky_upload(self, path):
        image, measured = self._sky_decoded.pop(path)
        texture = 0
        try:
            texture = int(gl.glGenTextures(1))
            gl_state.glBindTexture(gl.GL_TEXTURE_2D, texture)
            gl.glTexParameteri(gl.GL_TEXTURE_2D, gl.GL_TEXTURE_WRAP_S, gl.GL_REPEAT)
            gl.glTexParameteri(gl.GL_TEXTURE_2D, gl.GL_TEXTURE_WRAP_T, gl.GL_CLAMP_TO_EDGE)
            gl.glTexParameteri(gl.GL_TEXTURE_2D, gl.GL_TEXTURE_MIN_FILTER, gl.GL_LINEAR)
            gl.glTexParameteri(gl.GL_TEXTURE_2D, gl.GL_TEXTURE_MAG_FILTER, gl.GL_LINEAR)
            gl.glPixelStorei(gl.GL_UNPACK_ALIGNMENT, 1)
            try:
                gl.glTexImage2D(gl.GL_TEXTURE_2D, 0, gl.GL_RGBA, image.width, image.height, 0,
                                gl.GL_RGBA, gl.GL_UNSIGNED_BYTE, image.tobytes())
            finally:
                gl.glPixelStorei(gl.GL_UNPACK_ALIGNMENT, 4)
            gl_state.glBindTexture(gl.GL_TEXTURE_2D, 0)
            cube = self._build_sky_cube(texture)
        except Exception as exc:
            if texture:
                gl_state.glDeleteTextures([texture])
            gl_state.glBindTexture(gl.GL_TEXTURE_2D, 0)
            print(f"[Renderer] Could not upload sky panorama '{path}': {exc}")
            self._sky_failed.add(path)
            return
        self._sky_held[path] = _Held(texture, cube, measured)

    def _sky_delete(self, held):
        names = [n for n in (held.texture, held.cube) if n]
        if names:
            gl_state.glDeleteTextures(names)

    def _sky_forget(self, keep):
        """Delete every held panorama not in *keep*."""
        for path in [p for p in self._sky_held if p not in keep]:
            self._sky_delete(self._sky_held.pop(path))

    def _sky_swap_base(self, old_path, new_path):
        """``set_background_image`` changed the base from *old_path* to
        *new_path*: hold the old one's textures if a fade still wants it
        (else delete them), and take the new one's if they are held.
        Returns whether the new base is ready (no load needed)."""
        if not hasattr(self, '_sky_held'):
            self._init_sky_blend()
        texture, cube = self._background_image_texture, self._background_cube_texture
        if texture and old_path and old_path in self._sky_wanted \
                and old_path not in self._sky_held:
            self._sky_held[old_path] = _Held(texture, cube, self._sky_base_measured())
        else:
            names = [n for n in (texture, cube) if n]
            if names:
                gl_state.glDeleteTextures(names)
        self._background_image_texture = 0
        self._background_cube_texture = 0
        held = self._sky_held.pop(new_path, None) if new_path else None
        if held is None:
            return False
        self._background_image_texture = held.texture
        self._background_cube_texture = held.cube
        if held.measured is not None:
            self._sky_measured[new_path] = held.measured
        self._sky_adopted(new_path, held.measured)
        return True

    def _sky_blend_program_ready(self, prepare_source=None, ready=None):
        """The fade's sky program and its uniform locations (compiled once):
        ``(program, (inverse projection, inverse view, sky, next sky,
        blend))``. *prepare_source* rewrites its fragment source and *ready*
        is told the linked program, as a renderer does for its own."""
        if not self._sky_blend_program:
            from OpenGL.GL.shaders import compileProgram, compileShader
            from engine import shaders
            fragment = shaders.DEFAULT_SHADERS["void_background_blend.frag"]
            if prepare_source is not None:
                fragment = prepare_source(fragment)
            self._sky_blend_program = compileProgram(
                compileShader(shaders.DEFAULT_SHADERS["void_background.vert"],
                              gl.GL_VERTEX_SHADER),
                compileShader(fragment, gl.GL_FRAGMENT_SHADER), validate=False)
            if ready is not None:
                ready(self._sky_blend_program)
            program = self._sky_blend_program
            self._sky_blend_uniforms = tuple(
                gl.glGetUniformLocation(program, name) for name in (
                    "u_inverse_projection", "u_inverse_view", "u_sky", "u_sky_next",
                    "u_sky_blend"))
        return self._sky_blend_program, self._sky_blend_uniforms

    def _sky_cleanup(self):
        """Release every held panorama and the fade's program (the
        renderer's cleanup)."""
        if not hasattr(self, '_sky_held'):
            return
        for held in self._sky_held.values():
            self._sky_delete(held)
        self._sky_held.clear()
        self._sky_decoded.clear()
        self._sky_jobs.clear()
        if self._sky_pool is not None:
            self._sky_pool.shutdown(wait=False)
            self._sky_pool = None
        if self._sky_blend_program:
            gl_state.glDeleteProgram(self._sky_blend_program)
        self._sky_blend_program = 0
        self._sky_blend_uniforms = None
        self._sky_next_path = ""
        self._sky_blend = 0.0
        self._sky_wanted = frozenset()


class _Done:
    """A job run where it was asked for (``SKY_DECODE_THREAD`` False), with
    the part of a Future's interface :meth:`SkyBlendMixin._sky_collect` reads."""

    def __init__(self, function, *args):
        self._error = None
        self._value = None
        try:
            self._value = function(*args)
        except Exception as exc:
            self._error = exc

    def done(self):
        return True

    def result(self):
        if self._error is not None:
            raise self._error
        return self._value
