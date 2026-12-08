"""TEMPORARY diagnostic: why the clip pass segfaults on Apple's software GL.

tests/renderer/test_clip_pass_gl.py crashes inside glDrawArrays on the macOS
runner (Apple Software Renderer). Each case below runs in its own process (a
segfault ends only that case) and changes one thing from the clip pass as
it draws in the test, so the table shows which one the crash follows.

    python .github/diag/clip_mac.py            # every case, a table
    python .github/diag/clip_mac.py CASE       # one case, in this process

To be removed with the workflow that runs it once the cause is found.
"""

import ctypes
import faulthandler
import os
import subprocess
import sys

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), '..', '..'))
SIZE = 64

# name -> what differs from the clip pass as the test draws it
CASES = {
    'test_forward':        dict(real='Forward'),
    'test_hd_high':        dict(real='HD_High'),
    'test_forward_errchk': dict(real='Forward', errchk=True),
    'test_no_renderer':    dict(real='none'),
    'mirror':              dict(),
    'mirror_with_forward': dict(renderer='Forward'),
    'mirror_white_tex':    dict(tex='white'),
    'mirror_no_mipmaps':   dict(tex='nomip'),
    'mirror_no_texture':   dict(tex='none'),
    'mirror_no_blend':     dict(blend=False),
    'mirror_no_depth':     dict(depth=False),
    'mirror_both_sides':   dict(both=True),
    'mirror_one_triangle': dict(count=3),
    'mirror_raw_matrix':   dict(raw=True),
    'mirror_flat_colour':  dict(flat=True),
    'mirror_no_fbo':       dict(fbo=False),
}


def _errors(gl, where):
    found = []
    while True:
        code = gl.glGetError()
        if not code:
            break
        found.append(hex(code))
        if len(found) > 8:
            break
    if found:
        print(f"  GL errors after {where}: {found}", flush=True)


def _program(gl, vert, frag):
    def shader(kind, source):
        name = gl.glCreateShader(kind)
        gl.glShaderSource(name, source)
        gl.glCompileShader(name)
        if not gl.glGetShaderiv(name, gl.GL_COMPILE_STATUS):
            raise RuntimeError(gl.glGetShaderInfoLog(name))
        return name
    program = gl.glCreateProgram()
    gl.glAttachShader(program, shader(gl.GL_VERTEX_SHADER, vert))
    gl.glAttachShader(program, shader(gl.GL_FRAGMENT_SHADER, frag))
    gl.glLinkProgram(program)
    if not gl.glGetProgramiv(program, gl.GL_LINK_STATUS):
        raise RuntimeError(gl.glGetProgramInfoLog(program))
    return program


def _texture(gl, kind):
    import numpy as np
    if kind == 'white':
        width = height = 1
        data = bytes([255, 255, 255, 255])
    else:
        from engine.animated_texture import open_still_rgba
        from engine.renderer.core.resources import confined_path
        from PIL import Image
        image = open_still_rgba(confined_path('assets', 'textures', 'tools/clip.jpg'))
        image = image.transpose(Image.FLIP_TOP_BOTTOM)
        width, height, data = image.width, image.height, image.tobytes()
    tex = gl.glGenTextures(1)
    gl.glBindTexture(gl.GL_TEXTURE_2D, tex)
    gl.glTexParameteri(gl.GL_TEXTURE_2D, gl.GL_TEXTURE_WRAP_S, gl.GL_REPEAT)
    gl.glTexParameteri(gl.GL_TEXTURE_2D, gl.GL_TEXTURE_WRAP_T, gl.GL_REPEAT)
    mip = kind == 'clip'
    gl.glTexParameteri(gl.GL_TEXTURE_2D, gl.GL_TEXTURE_MIN_FILTER,
                       gl.GL_LINEAR_MIPMAP_LINEAR if mip else gl.GL_LINEAR)
    gl.glTexParameteri(gl.GL_TEXTURE_2D, gl.GL_TEXTURE_MAG_FILTER, gl.GL_LINEAR)
    gl.glTexImage2D(gl.GL_TEXTURE_2D, 0, gl.GL_RGBA, width, height, 0,
                    gl.GL_RGBA, gl.GL_UNSIGNED_BYTE, data)
    if mip:
        gl.glGenerateMipmap(gl.GL_TEXTURE_2D)
    print(f"  texture {kind}: {width}x{height}", flush=True)
    return tex


def _mirror(gl, glh, context, opts):
    """The clip pass's draw, written out, with *opts* changed."""
    import glm
    import numpy as np
    from engine.overlay_geometry import clip_triangles
    from engine.renderer.core import clip_pass

    renderer = None
    if opts.get('renderer'):
        renderer = glh.make_renderer(_config(), name=opts['renderer'])
        _errors(gl, 'making the renderer')
    if opts.get('fbo', True):
        context.bind()
    else:
        gl.glBindFramebuffer(gl.GL_FRAMEBUFFER, 0)
    gl.glClearColor(0, 0, 0, 1)
    gl.glClear(gl.GL_COLOR_BUFFER_BIT | gl.GL_DEPTH_BUFFER_BIT)
    if opts.get('depth', True):
        gl.glEnable(gl.GL_DEPTH_TEST)
    else:
        gl.glDisable(gl.GL_DEPTH_TEST)

    frag = clip_pass._FRAG
    if opts.get('flat'):
        frag = ("#version 330 core\nin vec2 uv;\nuniform float alpha;\nout vec4 frag;\n"
                "void main() { frag = vec4(0.8, 0.1, 0.1, alpha); }")
    program = _program(gl, clip_pass._VERT, frag)
    loc = {name: gl.glGetUniformLocation(program, name)
           for name in ('projection', 'view', 'clipTexture', 'alpha')}
    print(f"  uniform locations: {loc}", flush=True)
    vao = gl.glGenVertexArrays(1)
    vbo = gl.glGenBuffers(1)
    gl.glBindVertexArray(vao)
    gl.glBindBuffer(gl.GL_ARRAY_BUFFER, vbo)
    gl.glVertexAttribPointer(0, 3, gl.GL_FLOAT, gl.GL_FALSE, 20, None)
    gl.glEnableVertexAttribArray(0)
    gl.glVertexAttribPointer(1, 2, gl.GL_FLOAT, gl.GL_FALSE, 20, ctypes.c_void_p(12))
    gl.glEnableVertexAttribArray(1)
    gl.glBindVertexArray(0)
    _errors(gl, 'the vertex array')

    wall = {'pos': [0.0, 0.0, 0.0], 'size': [200.0, 200.0, 4.0],
            'textures': {f: 'clip.jpg' for f in ('north', 'south', 'east', 'west', 'top', 'down')}}
    data = np.ascontiguousarray(clip_triangles([wall]), dtype=np.float32)
    count = opts.get('count') or len(data)
    print(f"  vertices {data.shape}, drawing {count}, uv range "
          f"{data[:, 3:].min():.3f}..{data[:, 3:].max():.3f}", flush=True)
    gl.glBindBuffer(gl.GL_ARRAY_BUFFER, vbo)
    gl.glBufferData(gl.GL_ARRAY_BUFFER, data.nbytes, data, gl.GL_DYNAMIC_DRAW)

    projection = glm.perspective(glm.radians(90.0), 1.0, 1.0, 5000.0)
    view = glm.lookAt(glm.vec3(0, 0, 150.0), glm.vec3(0), glm.vec3(0, 1, 0))
    gl.glUseProgram(program)
    if opts.get('raw'):
        from engine.renderer.core.raw_calls import uniform_matrix4
        uniform_matrix4(loc['projection'], glm.value_ptr(projection))
        uniform_matrix4(loc['view'], glm.value_ptr(view))
    else:
        gl.glUniformMatrix4fv(loc['projection'], 1, gl.GL_FALSE, np.array(projection.to_list(), np.float32))
        gl.glUniformMatrix4fv(loc['view'], 1, gl.GL_FALSE, np.array(view.to_list(), np.float32))
    gl.glActiveTexture(gl.GL_TEXTURE0)
    tex = opts.get('tex', 'clip')
    if tex != 'none':
        gl.glBindTexture(gl.GL_TEXTURE_2D, _texture(gl, tex))
    else:
        gl.glBindTexture(gl.GL_TEXTURE_2D, 0)
    if loc['clipTexture'] >= 0:
        gl.glUniform1i(loc['clipTexture'], 0)
    gl.glUniform1f(loc['alpha'], 0.5)
    if opts.get('blend', True):
        gl.glEnable(gl.GL_BLEND)
        gl.glBlendFunc(gl.GL_SRC_ALPHA, gl.GL_ONE_MINUS_SRC_ALPHA)
    else:
        gl.glDisable(gl.GL_BLEND)
    if opts.get('both'):
        gl.glDisable(gl.GL_CULL_FACE)
    else:
        gl.glEnable(gl.GL_CULL_FACE)
        gl.glCullFace(gl.GL_BACK)
        gl.glFrontFace(gl.GL_CCW)
    gl.glDepthMask(False)
    gl.glBindVertexArray(vao)
    _errors(gl, 'setting up the draw')
    print("  drawing", flush=True)
    gl.glDrawArrays(gl.GL_TRIANGLES, 0, count)
    gl.glFinish()
    print("  drawn", flush=True)
    gl.glBindVertexArray(0)
    gl.glDepthMask(True)
    _errors(gl, 'the draw')
    if renderer is not None:
        renderer.cleanup()


def _config():
    import configparser
    config = configparser.ConfigParser()
    config.add_section("Renderer")
    config.set("Renderer", "lowpower_mode", "False")
    return config


def _real(gl, glh, context, name):
    """The draw exactly as the test makes it."""
    import glm
    from engine.overlay_geometry import clip_triangles
    if name == 'none':
        from engine.renderer.core.clip_pass import ClipPass
        from engine.renderer.core.resources import ResourcesMixin

        class Host:
            texture_manager = {}
            shader_loader = type('L', (), {'compile_from_source': staticmethod(
                lambda v, f: _program(gl, v, f))})()
            load_texture = ResourcesMixin.load_texture
        host = Host()
        clip = ClipPass()
        draw = lambda *a, **kw: clip.draw(host, *a, **kw)
        renderer = None
    else:
        renderer = glh.make_renderer(_config(), name=name)
        draw = renderer.draw_clip_faces
    _errors(gl, 'making the renderer')
    context.bind()
    gl.glClearColor(0, 0, 0, 1)
    gl.glClear(gl.GL_COLOR_BUFFER_BIT | gl.GL_DEPTH_BUFFER_BIT)
    gl.glEnable(gl.GL_DEPTH_TEST)
    projection = glm.perspective(glm.radians(90.0), 1.0, 1.0, 5000.0)
    view = glm.lookAt(glm.vec3(0, 0, 150.0), glm.vec3(0), glm.vec3(0, 1, 0))
    wall = {'pos': [0.0, 0.0, 0.0], 'size': [200.0, 200.0, 4.0],
            'textures': {f: 'clip.jpg' for f in ('north', 'south', 'east', 'west', 'top', 'down')}}
    print("  drawing", flush=True)
    draw(projection, view, clip_triangles([wall]), version=('wall', 150.0), both_sides=False)
    gl.glFinish()
    print("  drawn", flush=True)
    _errors(gl, 'the draw')
    if renderer is not None:
        renderer.cleanup()


def run_case(name):
    faulthandler.enable()
    opts = CASES[name]
    if opts.get('errchk'):
        os.environ['PYOPENGL_ERROR_CHECKING'] = '1'
    sys.path.insert(0, ROOT)
    os.chdir(ROOT)
    from PyQt5.QtWidgets import QApplication
    app = QApplication.instance() or QApplication([])   # noqa: F841
    import OpenGL.GL as gl
    from tests.helpers import gl as glh
    glh.reset_texture_cache()
    with glh.GLTestContext(SIZE, SIZE) as context:
        if 'real' in opts:
            _real(gl, glh, context, opts['real'])
        else:
            _mirror(gl, glh, context, opts)
        pixels = context.read_pixels()
        print(f"  centre pixel {pixels[SIZE // 2, SIZE // 2].tolist()}", flush=True)
    sys.stdout.flush()
    os._exit(0)


def main():
    rows = []
    for name in CASES:
        print(f"=== {name} {CASES[name]}", flush=True)
        done = subprocess.run([sys.executable, __file__, name], timeout=300)
        code = done.returncode
        outcome = 'ok' if code == 0 else ('SEGFAULT' if code in (-11, 139) else f'exit {code}')
        rows.append((name, outcome))
    print("\n| case | outcome |\n|---|---|")
    for name, outcome in rows:
        print(f"| {name} | {outcome} |")
    summary = os.environ.get('GITHUB_STEP_SUMMARY')
    if summary:
        with open(summary, 'a') as out:
            out.write("| case | outcome |\n|---|---|\n")
            out.writelines(f"| {n} | {o} |\n" for n, o in rows)


if __name__ == '__main__':
    if len(sys.argv) > 1:
        run_case(sys.argv[1])
    else:
        main()
