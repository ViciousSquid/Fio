"""TEMPORARY diagnostic for the macOS runner. Removed once read.

1. Which OpenGL renderers macOS offers here, and whether any is hardware
   accelerated (the runner is an Apple-silicon VM; the job's GL context
   reports "Apple Software Renderer").
2. tests/e2e/test_hud_corner_pixels.py's scene: the view's pixel ratio, the
   frame's size, and the before/during frames saved for a look.
"""

import ctypes
import ctypes.util
import os
import sys
import time

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), '..', '..'))
OUT = os.environ.get('PROBE_OUT', os.path.join(ROOT, 'probe_out'))


def renderers():
    print("## OpenGL renderers macOS offers", flush=True)
    path = ctypes.util.find_library('OpenGL')
    if not path:
        print("no OpenGL framework")
        return
    cgl = ctypes.CDLL(path)
    if not hasattr(cgl, 'CGLQueryRendererInfo'):
        print("not macOS's OpenGL")
        return
    info = ctypes.c_void_p()
    count = ctypes.c_int()
    err = cgl.CGLQueryRendererInfo(ctypes.c_uint32(0xFFFFFFFF), ctypes.byref(info),
                                   ctypes.byref(count))
    print(f"CGLQueryRendererInfo: error {err}, {count.value} renderer(s)")
    names = {70: 'rendererID', 73: 'accelerated', 72: 'offScreen', 125: 'online',
             126: 'acceleratedCompute', 128: 'videoMemoryMB', 129: 'textureMemoryMB',
             132: 'majorGLVersion'}
    for i in range(count.value):
        row = {}
        for prop, name in names.items():
            value = ctypes.c_int()
            if cgl.CGLDescribeRenderer(info, i, prop, ctypes.byref(value)) == 0:
                row[name] = hex(value.value) if name == 'rendererID' else value.value
        print(f"  renderer {i}: {row}")
    if info:
        cgl.CGLDestroyRendererInfo(info)


def hud():
    print("## the HUD corner scene", flush=True)
    sys.path.insert(0, ROOT)
    os.chdir(ROOT)
    import numpy as np
    from PIL import Image
    from PyQt5.QtCore import QEvent, Qt
    from PyQt5.QtGui import QKeyEvent
    from PyQt5.QtWidgets import QApplication
    app = QApplication.instance() or QApplication([])
    from editor.things import PlayerStart
    from tests.e2e.test_hud_corner_pixels import QtGameViewTiming, SIZE
    from tests.helpers.session import FioTestSession
    from tests.helpers.worlds import level_data, make_thing, room

    screen = app.primaryScreen()
    print(f"screen {screen.name()} ratio {screen.devicePixelRatio()} "
          f"geometry {screen.geometry().width()}x{screen.geometry().height()}")
    session = FioTestSession(app, level_data(brushes=room(size=2048.0), things=[
        make_thing(PlayerStart, "spawn", (0.0, 40.0, 0.0), angle=270.0)]), size=SIZE)
    try:
        view = session.view
        import OpenGL.GL as gl
        view.makeCurrent()
        print("GL renderer:", gl.glGetString(gl.GL_RENDERER), gl.glGetString(gl.GL_VERSION))
        print(f"view {view.width()}x{view.height()} ratio {view.devicePixelRatioF()}")
        session.view.sysmon.set_active(False)
        session.start_play()
        combat = session.logic.combat_runtime
        combat.give_weapon(combat.items.resolve("gun1"))
        combat.give_weapon(combat.items.resolve("gun2"))
        session.logic.player_runtime.collected_keys.add("blue_key")
        session.step(2)
        session.paint()
        started = time.perf_counter()
        before = session.paint()
        print(f"one paint: {time.perf_counter() - started:.2f} s; frame {before.shape}")
        view.keyPressEvent(QKeyEvent(QEvent.KeyPress, Qt.Key_2, Qt.NoModifier))
        session.step(1)
        session.paint()
        time.sleep(QtGameViewTiming.mid_hold())
        during = session.paint()
        os.makedirs(OUT, exist_ok=True)
        Image.fromarray(before).save(os.path.join(OUT, 'hud_before.png'))
        Image.fromarray(during).save(os.path.join(OUT, 'hud_during.png'))
        diff = np.abs(before.astype(int) - during.astype(int)).sum(axis=2)
        ys, xs = np.nonzero(diff > 24)
        if len(xs):
            print(f"changed pixels: {len(xs)} in x {xs.min()}-{xs.max()}, y {ys.min()}-{ys.max()}")
        else:
            print("no pixel changed between before and during")
        corner = before[-140:, -260:]
        print("distinct colours in the bottom-right corner (before):",
              len(np.unique(corner.reshape(-1, 3), axis=0)))
    finally:
        try:
            session.close()
        except AssertionError as exc:       # the session's own leak check
            print("close:", exc)


if __name__ == '__main__':
    renderers()
    hud()
    sys.stdout.flush()
    os._exit(0)
