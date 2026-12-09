"""Run Classic (engine.renderer.forward) on OpenGL ES 3.2.

Classic is written for desktop OpenGL 3.3 core and is locked (its files are
checked against recorded digests, its pictures against stored goldens), so
it is not edited for the phone. Instead the player installs this layer once,
before Classic is created, on an ES context only:

* every shader Classic compiles is translated from GLSL 3.30 to GLSL ES 3.20
  as it is handed to the driver (:func:`translate`);

Desktop drawing never passes through here.
"""

from __future__ import annotations

import re
import sys

from player.gles_shaders import _has_precision, _uses_type

ES_VERSION = '#version 320 es'

_VERSION_RE = re.compile(r'^[ \t]*#version[^\n]*\n?', re.MULTILINE)

#: Sampler and image types with no default precision in GLSL ES 3.20 (only
#: sampler2D and samplerCube have one, and that is lowp).
_PRECISION_TYPES = (
    'sampler2D', 'samplerCube',
    'sampler3D', 'sampler2DArray', 'sampler2DShadow', 'samplerCubeShadow',
    'sampler2DArrayShadow', 'samplerBuffer', 'samplerCubeArray',
    'samplerCubeArrayShadow', 'sampler2DMS', 'sampler2DMSArray',
    'isampler2D', 'isampler3D', 'isamplerCube', 'isampler2DArray', 'isamplerBuffer',
    'usampler2D', 'usampler3D', 'usamplerCube', 'usampler2DArray', 'usamplerBuffer',
)

VERTEX, FRAGMENT, GEOMETRY = 'vertex', 'fragment', 'geometry'


_ES_SOURCE = re.compile(r'^[ \t]*#version[ \t]+\d+[ \t]+es\b', re.MULTILINE)


def translate(source: str, stage: str) -> str:
    """One desktop GLSL 3.30 stage as GLSL ES 3.20 (ES source unchanged)."""
    if _ES_SOURCE.search(source):
        return source
    body = source.replace('\r\n', '\n').replace('\r', '\n')
    body = _VERSION_RE.sub('', body, count=1)
    header = [ES_VERSION]
    if stage == FRAGMENT and not _has_precision(body, 'float'):
        header.append('precision highp float;')
    if not _has_precision(body, 'int'):
        header.append('precision highp int;')
    for name in _PRECISION_TYPES:
        if _uses_type(body, name) and not _has_precision(body, name):
            header.append(f'precision highp {name};')
    return '\n'.join(header) + '\n' + body


_installed = False


def install():
    """Translate Classic's shaders from here on (call on an ES context, before
    the renderer modules are imported). Safe to call more than once."""
    global _installed
    if _installed:
        return
    import OpenGL.GL as gl
    from OpenGL.GL import shaders

    original = shaders.compileShader
    stages = {int(gl.GL_VERTEX_SHADER): VERTEX, int(gl.GL_FRAGMENT_SHADER): FRAGMENT,
              int(gl.GL_GEOMETRY_SHADER): GEOMETRY}

    def compile_es(source, shader_type):
        if isinstance(source, (list, tuple)):
            source = ''.join(s.decode() if isinstance(s, bytes) else s for s in source)
        elif isinstance(source, bytes):
            source = source.decode()
        stage = stages.get(int(shader_type), VERTEX)
        return original(translate(source, stage), shader_type)

    compile_es.original = original
    shaders.compileShader = compile_es
    # A module that bound the name before this ran keeps the original.
    for module in list(sys.modules.values()):
        if getattr(module, 'compileShader', None) is original and module is not shaders:
            module.compileShader = compile_es
    # Code that hands sources to the driver itself (the GUI screens' pass).
    shader_source = gl.glShaderSource

    def gl_shader_source(shader, source, *args):
        if isinstance(source, (list, tuple)) and not args:
            source = ''.join(s.decode() if isinstance(s, bytes) else s for s in source)
        if isinstance(source, bytes):
            source = source.decode()
        if isinstance(source, str):
            kind = int(gl.glGetShaderiv(shader, gl.GL_SHADER_TYPE))
            return shader_source(shader, translate(source, stages.get(kind, VERTEX)))
        return shader_source(shader, source, *args)

    gl.glShaderSource = gl_shader_source
    _install_calls(gl)
    _installed = True


# -- desktop-only calls --------------------------------------------------------
# Classic calls ``gl.glX`` through the module at call time, so replacing a
# name on OpenGL.GL reaches every call site.

GL_DEPTH_CLAMP = 0x864F             # EXT_depth_clamp uses the same value
#: Capabilities ES has no switch for: seamless cube maps are always on in
#: ES 3.x; point size comes from gl_PointSize; there is no line offset,
#: line smoothing or sRGB-write switch.
_DESKTOP_CAPS = frozenset((
    0x884F,     # GL_TEXTURE_CUBE_MAP_SEAMLESS
    0x8642,     # GL_PROGRAM_POINT_SIZE
    0x2A02,     # GL_POLYGON_OFFSET_LINE
    0x2A01,     # GL_POLYGON_OFFSET_POINT
    0x0B20,     # GL_LINE_SMOOTH
    0x8DB9,     # GL_FRAMEBUFFER_SRGB
    0x809D,     # GL_MULTISAMPLE
))


# -- texture formats -------------------------------------------------------------
# ES accepts only the (internal format, format, type) triples of its table
# (ES 3.2 section 8.4.2); desktop GL converts anything. These are the
# desktop triples Classic uses, made the nearest ES ones.

_FLOAT, _UNSIGNED_INT, _UNSIGNED_SHORT, _UNSIGNED_BYTE = 0x1406, 0x1405, 0x1403, 0x1401
_HALF_FLOAT = 0x140B
_DEPTH_COMPONENT, _DEPTH16, _DEPTH24, _DEPTH32, _DEPTH32F = 0x1902, 0x81A5, 0x81A6, 0x81A7, 0x8CAC
_RED, _RG, _RGB, _RGBA = 0x1903, 0x8227, 0x1907, 0x1908
_R8, _RG8 = 0x8229, 0x822B
_R16F, _RG16F, _RGB16F, _RGBA16F = 0x822D, 0x822F, 0x881B, 0x881A
_R32F, _RG32F, _RGB32F, _RGBA32F = 0x822E, 0x8230, 0x8815, 0x8814

#: Unsized internal formats ES has no float version of: the half-float one
#: (filterable everywhere, and renderable with EXT_color_buffer_half_float).
_FLOAT_SIZED = {_RED: _R16F, _RG: _RG16F, _RGB: _RGB16F, _RGBA: _RGBA16F}
#: Unsized formats ES only knows sized.
_BYTE_SIZED = {_RED: _R8, _RG: _RG8}


def es_format(internal, fmt, kind):
    """``(internal format, type)`` ES accepts for a desktop upload."""
    internal, fmt, kind = int(internal), int(fmt), int(kind)
    if fmt == _DEPTH_COMPONENT:
        # Classic allocates its depth textures empty, so the type only has
        # to be one ES pairs with the internal format.
        if internal == _DEPTH32F or (kind == _FLOAT and internal in (_DEPTH_COMPONENT, _DEPTH32)):
            return _DEPTH32F, _FLOAT
        if internal == _DEPTH16:
            return _DEPTH16, (_UNSIGNED_SHORT if kind == _UNSIGNED_SHORT else _UNSIGNED_INT)
        return _DEPTH24, _UNSIGNED_INT
    if kind == _FLOAT and internal in _FLOAT_SIZED:
        return _FLOAT_SIZED[internal], kind
    if kind == _UNSIGNED_BYTE and internal in _BYTE_SIZED:
        return _BYTE_SIZED[internal], kind
    return internal, kind


def es_renderbuffer_format(internal):
    """Renderbuffers must be sized in ES."""
    internal = int(internal)
    return {_DEPTH_COMPONENT: _DEPTH24, _DEPTH32: _DEPTH24, _RGBA: 0x8058,  # GL_RGBA8
            _RGB: 0x8051}.get(internal, internal)                              # GL_RGB8


def extensions(gl):
    count = int(gl.glGetIntegerv(gl.GL_NUM_EXTENSIONS))
    names = set()
    for index in range(count):
        name = gl.glGetStringi(gl.GL_EXTENSIONS, index)
        names.add(name.decode() if isinstance(name, bytes) else str(name))
    return names


def es_function(gl, name, restype, *argtypes):
    """*name* from the ES library itself when PyOpenGL will not call it.

    PyOpenGL gates a function on the desktop version that introduced it,
    read from the context's version string; on "OpenGL ES 3.2" that leaves
    ES 3.0 core calls desktop added later (``glDepthRangef`` is GL 4.1) as
    undefined, although the driver has them. Classic's portals call it.
    """
    import ctypes
    function = getattr(gl, name, None)
    if function is not None and bool(function):
        return function
    prototype = ctypes.CFUNCTYPE(restype, *argtypes)
    from OpenGL import platform
    library = getattr(platform.PLATFORM, 'GL', None)
    try:
        return prototype((name, library))
    except (AttributeError, TypeError):
        pass
    from OpenGL import EGL
    address = EGL.eglGetProcAddress(name.encode())
    if not address:
        raise RuntimeError(f'{name} is not in this OpenGL ES driver')
    return prototype(ctypes.cast(address, ctypes.c_void_p).value)


def _install_calls(gl):
    import ctypes

    available = extensions(gl)
    ignored = set(_DESKTOP_CAPS)
    if 'GL_EXT_depth_clamp' not in available:
        ignored.add(GL_DEPTH_CLAMP)
    enable, disable = gl.glEnable, gl.glDisable

    def gl_enable(cap):
        if int(cap) not in ignored:
            enable(cap)

    def gl_disable(cap):
        if int(cap) not in ignored:
            disable(cap)

    def gl_polygon_mode(face, mode):
        """ES fills polygons; only the editor's wireframe views ask for lines."""

    def gl_point_size(size):
        """ES points take their size from gl_PointSize."""

    def gl_draw_buffer(buffer):
        gl.glDrawBuffers(1, (ctypes.c_uint * 1)(int(buffer)))

    depth_range_f = es_function(gl, 'glDepthRangef', None, ctypes.c_float, ctypes.c_float)

    def gl_depth_range(near, far):
        depth_range_f(float(near), float(far))

    def gl_get_buffer_sub_data(target, offset, size, data=None):
        """Read a buffer the ES way: map it for reading."""
        if data is None:
            data = (ctypes.c_ubyte * int(size))()
        pointer = gl.glMapBufferRange(target, offset, size, gl.GL_MAP_READ_BIT)
        try:
            ctypes.memmove(data, pointer, int(size))
        finally:
            gl.glUnmapBuffer(target)
        return data

    draw_arrays = gl.glDrawArrays

    def gl_multi_draw_arrays(mode, first, count, drawcount):
        for index in range(int(drawcount)):
            draw_arrays(mode, int(first[index]), int(count[index]))

    tex_image_2d, tex_image_3d = gl.glTexImage2D, gl.glTexImage3D
    renderbuffer_storage = gl.glRenderbufferStorage
    renderbuffer_storage_ms = gl.glRenderbufferStorageMultisample

    def gl_tex_image_2d(target, level, internal, width, height, border, fmt, kind, pixels):
        internal, kind = es_format(internal, fmt, kind)
        tex_image_2d(target, level, internal, width, height, border, fmt, kind, pixels)

    def gl_tex_image_3d(target, level, internal, width, height, depth, border, fmt, kind, pixels):
        internal, kind = es_format(internal, fmt, kind)
        tex_image_3d(target, level, internal, width, height, depth, border, fmt, kind, pixels)

    def gl_renderbuffer_storage(target, internal, width, height):
        renderbuffer_storage(target, es_renderbuffer_format(internal), width, height)

    def gl_renderbuffer_storage_ms(target, samples, internal, width, height):
        renderbuffer_storage_ms(target, samples, es_renderbuffer_format(internal), width, height)

    gl.glTexImage2D, gl.glTexImage3D = gl_tex_image_2d, gl_tex_image_3d
    gl.glRenderbufferStorage = gl_renderbuffer_storage
    gl.glRenderbufferStorageMultisample = gl_renderbuffer_storage_ms
    gl.glEnable, gl.glDisable = gl_enable, gl_disable
    gl.glPolygonMode = gl_polygon_mode
    gl.glPointSize = gl_point_size
    gl.glDrawBuffer = gl_draw_buffer
    gl.glDepthRange = gl_depth_range
    gl.glGetBufferSubData = gl_get_buffer_sub_data
    gl.glMultiDrawArrays = gl_multi_draw_arrays
