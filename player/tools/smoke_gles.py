"""Real ES 3 (or desktop GL 3.3) context and pixel checks, without a window
or an Android device: the player's frame -- Classic's world, the HUD, the
pause menu and the touch controls -- on Mesa.

Run from the staged runtime (``python -m player.tools.stage_runtime DIR``;
the engine finds its assets from the working directory, as on Android) with
PYOPENGL_PLATFORM=egl EGL_PLATFORM=surfaceless python -m player.tools.smoke_gles.
Requires Mesa EGL/GLES (software rendering is sufficient).
"""
import ctypes
import io
import json
import zipfile

SIZE = 128

#: Every face of the room's brushes: one red texture from the package.
RED = {face: 'red.png' for face in ('north', 'south', 'east', 'west', 'top', 'down')}


def red_room(path):
    """A closed red room around a player start, lit, as a package file:
    Classic reads a package's assets in place, by path."""
    from PIL import Image
    texture = io.BytesIO()
    Image.new('RGB', (8, 8), (255, 0, 0)).save(texture, format='PNG')
    walls = [([0, -8, 0], [512, 16, 512]), ([0, 264, 0], [512, 16, 512]),
             ([0, 128, -256], [512, 256, 16]), ([0, 128, 256], [512, 256, 16]),
             ([-256, 128, 0], [16, 256, 512]), ([256, 128, 0], [16, 256, 512])]
    data = {'brushes': [{'pos': pos, 'size': size, 'textures': dict(RED)} for pos, size in walls],
            'things': [{'type': 'PlayerStart', 'pos': [0, 40, 0], 'properties': {'angle': 90}},
                       {'type': 'Light', 'pos': [0, 128, 0],
                        'properties': {'radius': 900, 'intensity': 1.5}}]}
    with zipfile.ZipFile(path, 'w') as archive:
        archive.writestr('metadata.json', json.dumps({'map_path': 'maps/room.json'}))
        archive.writestr('maps/room.json', json.dumps(data))
        archive.writestr('assets/textures/red.png', texture.getvalue())


class _NoQt:
    """The APK ships no Qt: nothing the player draws with may import it,
    whatever the machine running this check has installed."""
    def find_spec(self, name, path=None, target=None):
        if name.split('.')[0] == 'PyQt5':
            raise ModuleNotFoundError(f"No module named '{name}' (the Android player has no Qt)")
        return None


def main():
    import sys
    sys.meta_path.insert(0, _NoQt())
    import argparse
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--desktop', action='store_true')
    parser.add_argument('--quality', choices=('reference', 'mobile'), default='reference')
    parser.add_argument('--fixture', required=True, help='World exported by the desktop exporter')
    parser.add_argument('--evidence', help='Directory for the frames checked, as PNGs')
    args = parser.parse_args()
    desktop = args.desktop
    import tempfile
    from pathlib import Path
    import numpy as np
    from OpenGL import EGL, GL
    from PIL import Image
    from player.render.quality import resolve
    from player.render.renderer import BACKGROUND, GLESRenderer

    display = EGL.eglGetDisplay(EGL.EGL_DEFAULT_DISPLAY)
    major, minor = ctypes.c_int(), ctypes.c_int()
    EGL.eglInitialize(display, major, minor)
    attributes = (ctypes.c_int * 13)(
        EGL.EGL_SURFACE_TYPE, EGL.EGL_PBUFFER_BIT,
        EGL.EGL_RENDERABLE_TYPE, 8 if desktop else 0x40,  # EGL_OPENGL_ES3_BIT
        EGL.EGL_RED_SIZE, 8, EGL.EGL_GREEN_SIZE, 8, EGL.EGL_BLUE_SIZE, 8,
        EGL.EGL_DEPTH_SIZE, 24, EGL.EGL_NONE)
    config, count = EGL.EGLConfig(), ctypes.c_int()
    EGL.eglChooseConfig(display, attributes, ctypes.byref(config), 1, count)
    if count.value != 1:
        raise RuntimeError("No ES 3 pbuffer configuration")
    EGL.eglBindAPI(EGL.EGL_OPENGL_API if desktop else EGL.EGL_OPENGL_ES_API)
    context_attributes = ((ctypes.c_int * 7)(0x3098, 3, 0x30FB, 3, 0x30FD, 1, EGL.EGL_NONE)
                          if desktop else (ctypes.c_int * 3)(EGL.EGL_CONTEXT_CLIENT_VERSION, 3, EGL.EGL_NONE))
    context = EGL.eglCreateContext(display, config, EGL.EGL_NO_CONTEXT, context_attributes)
    surface = EGL.eglCreatePbufferSurface(display, config,
        (ctypes.c_int * 5)(EGL.EGL_WIDTH, SIZE, EGL.EGL_HEIGHT, SIZE, EGL.EGL_NONE))
    EGL.eglMakeCurrent(display, surface, surface, context)

    def pixels():
        raw = GL.glReadPixels(0, 0, SIZE, SIZE, GL.GL_RGBA, GL.GL_UNSIGNED_BYTE)
        return np.frombuffer(raw, dtype=np.uint8).reshape(SIZE, SIZE, 4).copy()

    def save(name, image):
        if args.evidence:
            Path(args.evidence).mkdir(parents=True, exist_ok=True)
            Image.fromarray(image[::-1]).save(Path(args.evidence) / name)

    def no_gl_error(what):
        error = GL.glGetError()
        assert error == GL.GL_NO_ERROR, f'{what}: GL error {error:#x}'

    try:
        print(GL.glGetString(GL.GL_VERSION).decode())
        renderer = GLESRenderer(gles=not desktop, quality=resolve(args.quality))
        renderer.on_gl_ready()
        renderer.resize(SIZE, SIZE)

        # Every GL call Classic and the host passes make is callable here.
        # PyOpenGL leaves a call undefined when the context's version is older
        # than the desktop GL that added it ("OpenGL ES 3.2" < 4.1 for
        # glDepthRangef, which portals use); the ES layer binds those itself.
        import re
        import OpenGL.GL as gl
        sources = [*Path('engine/renderer/forward').glob('*.py'), *Path('engine/renderer/core').glob('*.py'),
                   Path('engine/play_passes.py'), Path('engine/gui_surface_gl.py')]
        assert len(sources) > 10, 'Run from the staged runtime'
        calls = {name for path in sources
                 for name in re.findall(r'\bgl\.(gl[A-Z]\w*)\(', path.read_text(encoding='utf-8'))}
        undefined = sorted(name for name in calls if not bool(getattr(gl, name, None)))
        assert not undefined, f'GL calls undefined on this context: {undefined}'
        gl.glDepthRange(1.0, 1.0)
        gl.glDepthRange(0.0, 1.0)
        no_gl_error('glDepthRange')

        def recreate_context():
            """Android's lost surface: a new context, every GL name gone."""
            nonlocal context
            EGL.eglMakeCurrent(display, EGL.EGL_NO_SURFACE, EGL.EGL_NO_SURFACE, EGL.EGL_NO_CONTEXT)
            EGL.eglDestroyContext(display, context)
            context = EGL.eglCreateContext(display, config, EGL.EGL_NO_CONTEXT, context_attributes)
            EGL.eglMakeCurrent(display, surface, surface, context)
            renderer.on_gl_ready()
            renderer.resize(SIZE, SIZE)

        # Before any world: the background.
        renderer.render()
        empty = pixels()
        np.testing.assert_allclose(empty[SIZE // 2, SIZE // 2, :3], np.array(BACKGROUND) * 255, atol=2)
        no_gl_error('empty frame')

        from player.app import FioPlayerApp
        from player.input.state import InputState
        from player.input.touch import TouchControls
        from player.runtime.fiopak import FioPackage
        with tempfile.TemporaryDirectory() as directory:
            room = Path(directory) / 'room.fiopak'
            red_room(room)
            app = FioPlayerApp(FioPackage.open(room))
            app.renderer = renderer
            try:
                app._load_level(app.package.start_map_path())
                for reload_context in (False, True):
                    if reload_context:
                        recreate_context()
                    for _ in range(3):
                        app.world.step(1 / 30, InputState(), app.cam_yaw, 0)
                        renderer.render(app._render_state())
                    frame = pixels()
                    save(f'room{"-reloaded" if reload_context else ""}.png', frame)
                    red, green, blue = (int(v) for v in frame[SIZE // 2, SIZE // 2, :3])
                    # Classic drew the package's red texture, lit: not the
                    # background, and red.
                    assert red > 40 and red > green + 25 and red > blue + 25, (red, green, blue)
                    assert renderer.frame_stats['draw_calls'] > 0
                    no_gl_error('Classic world')
                    renderer.render_overlay(TouchControls(), InputState(), SIZE, SIZE)
                    no_gl_error('touch controls')
                    renderer.render_ui({'hud': 'Health 100', 'paused': True}, SIZE, SIZE)
                    menu = pixels()
                    assert not np.array_equal(menu, frame), 'The pause menu drew nothing'
                    no_gl_error('pause menu')
                    renderer.render_ui({'hud': 'Health 100', 'paused': False}, SIZE, SIZE)
                    no_gl_error('HUD')
                    if reload_context:
                        np.testing.assert_allclose(frame[SIZE // 2, SIZE // 2, :3], before, atol=3)
                    before = frame[SIZE // 2, SIZE // 2, :3].astype(int)
            finally:
                app.renderer = None      # the next world draws with it too
                app._on_shutdown()

        # The desktop-exported fixture: a packaged OBJ, and a level change.
        app = FioPlayerApp(FioPackage.open(Path(args.fixture)))
        app.renderer = renderer
        try:
            app._load_level(app.package.start_map_path())
            for _ in range(3):
                app.world.step(1 / 30, InputState(), app.cam_yaw, 0)
                renderer.render(app._render_state())
            models = renderer.classic.renderer.loaded_models
            assert any(str(name).endswith('triangle.obj') for name in models), 'Packaged OBJ not loaded'
            save('fixture.png', pixels())
            app.world.request_level_change('sub/second.json')
            app._advance_level()
            assert app.map_path == 'maps/sub/second.json'
            renderer.render(app._render_state())
            no_gl_error('level change')
        finally:
            app.renderer = None
            app._on_shutdown()
        renderer.close()
        no_gl_error('close')
        print("PASS: Classic world (package texture, lit), lost context, HUD/menu/controls, "
              "packaged OBJ, level change, every GL call defined, GL errors")
    finally:
        EGL.eglMakeCurrent(display, EGL.EGL_NO_SURFACE, EGL.EGL_NO_SURFACE, EGL.EGL_NO_CONTEXT)
        EGL.eglDestroySurface(display, surface)
        EGL.eglDestroyContext(display, context)
        EGL.eglTerminate(display)


if __name__ == "__main__":
    main()
