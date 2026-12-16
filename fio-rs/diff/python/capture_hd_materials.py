"""Capture Python's HD_High (Rust: Advanced) on a map from fixed editor
cameras, for side-by-side comparison with fio-app's
``--renderer advanced --cam x,y,z,yaw,pitch --bench 1 --screenshot``.

Uses the test harness's real editor session (``tests/helpers/session.py``,
as ``tests/helpers/golden.py`` does), with a temporary settings file naming
the renderer, and paints until the material maps have been decoded and
uploaded (two textures a frame). Optionally sets the environment's parallax
scale (Python has no setting for it: ``HD_HIGH["parallax"]``).

    DISPLAY=:96 PYTHONHASHSEED=0 python3 fio-rs/diff/python/capture_hd_materials.py \
        --map fio-rs/diff/demo/parallax_demo.json --out DIR \
        --shot wall_headon=0,200,-500,-90,0 [--parallax 0] [--size 960x540]
"""
import argparse
import configparser
import os
import random
import sys
import tempfile

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), '..', '..', '..'))
sys.path.insert(0, ROOT)
os.chdir(ROOT)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--map', required=True)
    ap.add_argument('--out', required=True)
    ap.add_argument('--shot', action='append', default=[], help='name=x,y,z,yaw,pitch')
    ap.add_argument('--size', default='960x540')
    ap.add_argument('--parallax', type=float, default=None)
    ap.add_argument('--renderer', default='HD_High')
    ap.add_argument('--paints', type=int, default=40)
    ap.add_argument('--hide', action='append', default=[],
                    help='a view filter group to hide (triggers, gravity, ...)')
    a = ap.parse_args()
    w, h = (int(v) for v in a.size.split('x'))

    import glm
    import numpy as np
    from PIL import Image
    from PyQt5.QtWidgets import QApplication
    app = QApplication.instance() or QApplication(sys.argv[:1])
    from tests.helpers import settings_isolation
    from tests.helpers.session import FioTestSession

    settings_isolation.install()
    handle, settings = tempfile.mkstemp(prefix='fio-hdmat-', suffix='.ini')
    os.close(handle)
    settings_isolation.fresh_copy(settings)
    parser = configparser.ConfigParser()
    parser.read(settings)
    if not parser.has_section('Renderer'):
        parser.add_section('Renderer')
    parser.set('Renderer', 'renderer', a.renderer)
    parser.set('Renderer', 'lowpower_mode', 'False')
    with open(settings, 'w') as out:
        parser.write(out)
    settings_isolation.use(settings)
    random.seed(1234)
    np.random.seed(1234)
    os.makedirs(a.out, exist_ok=True)
    session = FioTestSession(app, a.map, size=(w, h))
    try:
        view = session.view
        view.sysmon.set_active(False)
        renderer = getattr(view, 'renderer', None)
        if renderer is not None:
            renderer.occlusion_culling = False
            if a.parallax is not None and hasattr(renderer, 'hd_preset'):
                renderer.hd_preset['parallax'] = float(a.parallax)
        if a.hide:
            filters = view.editor.state.view_filters
            filters.hidden.update(a.hide)
            filters._changed()
        config = view.editor.config
        if not config.has_section('Display'):
            config.add_section('Display')
        config.set('Display', 'show_fps', 'False')
        for shot in a.shot:
            name, cam = shot.split('=')
            x, y, z, yaw, pitch = (float(v) for v in cam.split(','))
            session.logic.camera.set_editor_camera(glm.vec3(x, y, z), yaw, pitch, 90.0)
            pixels = None
            for _ in range(a.paints):
                session.publish()
                pixels = session.paint()
            Image.fromarray(pixels).save(os.path.join(a.out, name + '.png'))
            print('captured', name, getattr(renderer, 'material_stats', ''))
    finally:
        try:
            session.close()
        except AssertionError:
            pass
        settings_isolation.use(None)
        os.remove(settings)


if __name__ == '__main__':
    main()
