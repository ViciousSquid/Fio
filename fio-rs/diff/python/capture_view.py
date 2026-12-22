"""Capture the Python editor's 3D view alone, for comparison with fio-app's
``--bench 1 --bench-size WxH --screenshot`` (the 3D view from the start
camera) or ``--play --frames N --screenshot``.

Starts the editor as capture_editor.py does, opens a map, fixes the 3D
view's size, picks the renderer (Classic or HD_High) and optionally starts
Play, lets it settle, then reads the GL widget's own framebuffer.

    DISPLAY=:92 python3 fio-rs/diff/python/capture_view.py \
        --map maps/conference_room.json --renderer Classic --size 960x540 --out py.png
"""
import argparse
import os
import sys
import time

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))))
sys.path.insert(0, ROOT)
os.chdir(ROOT)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--map", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--size", default="960x540")
    ap.add_argument("--renderer", default="Classic")
    ap.add_argument("--play", action="store_true")
    ap.add_argument("--hd-preview", action="store_true")
    ap.add_argument("--settle", type=float, default=5.0)
    ap.add_argument("--yaw", type=float, default=None, help="add to the camera's yaw (degrees)")
    ap.add_argument("--pitch", type=float, default=None, help="set the camera's pitch (degrees)")
    ap.add_argument("--camera", default=None, help="x,y,z,yaw,pitch as fio-app's --camera (the editor's view)")
    ap.add_argument("--no-grid", action="store_true", help="without the editor's ground grid, which fio-app has not")
    ap.add_argument("--mode", default="Textured", help="the Display box: Wireframe, Solid Lit, Textured, Overlay")
    a = ap.parse_args()
    w, h = (int(v) for v in a.size.split("x"))

    import main as fio_main  # noqa: F401
    from editor.settings_file import SettingsParser, read_settings
    from editor.user_paths import settings_path
    config = SettingsParser()
    read_settings(config, settings_path(ROOT))
    from engine.gl_format import set_default_surface_format
    set_default_surface_format(0)
    from editor.ui_scale import apply_ui_scale
    apply_ui_scale(config)
    from editor.desktop_style import prepare_qt, install_editor_style, set_editor_font_size
    prepare_qt(config.getboolean('Display', 'high_dpi_scaling', fallback=True),
               config.getboolean('Display', 'macos_native_menu_bar', fallback=True))
    from PyQt5.QtWidgets import QApplication
    app = QApplication(sys.argv)
    install_editor_style(app)
    set_editor_font_size(app, config.getint('Display', 'font_size', fallback=11))
    from engine.asset_archives import prepare_asset_archives
    from engine.asset_qt import portable_stylesheet
    prepare_asset_archives(ROOT)
    app.setStyleSheet(portable_stylesheet(fio_main.dark_stylesheet))
    from editor.main_window import MainWindow
    window = MainWindow(ROOT)
    window.move(0, 0)
    window.resize(1600, 1000)
    window.show()

    def pump(seconds):
        end = time.time() + seconds
        while time.time() < end:
            app.processEvents()
            time.sleep(0.01)

    pump(1.0)
    window.load_level_file(os.path.abspath(a.map))
    pump(1.0)
    view = window.view_3d
    view.setFixedSize(w, h)
    view.switch_renderer(a.renderer)
    if a.hd_preview:
        view.hd_preview = True
    pump(1.0)
    view.brush_display_mode = a.mode
    if a.no_grid:
        type(view.renderer).draw_grid = lambda *args, **kw: None
    if a.play:
        window.enter_play_mode()
    pump(1.0)
    cam = getattr(view, 'camera', None)
    if a.yaw is not None and cam is not None:
        cam.yaw += a.yaw
    if a.pitch is not None and cam is not None:
        cam.pitch = a.pitch
    if a.camera and cam is not None:
        import glm
        x, y, z, yaw, pitch = (float(v) for v in a.camera.split(","))
        cam.pos = glm.vec3(x, y, z)
        cam.yaw, cam.pitch = yaw, pitch
        # The logic thread holds the editor's camera and hands it back.
        view.logic_thread.camera.set_editor_camera(cam.pos, yaw, pitch, cam.fov)
    pump(a.settle)
    image = view.grabFramebuffer()
    image.save(a.out)
    print(f"capture: {image.width()}x{image.height()} -> {a.out}", flush=True)
    window.unsaved_changes = False
    os._exit(0)


if __name__ == "__main__":
    # Loading a map records it in settings.ini's recent files: a capture
    # must leave the project as it found it.
    _ini = os.path.join(ROOT, "settings.ini")
    _saved = open(_ini, "rb").read() if os.path.exists(_ini) else None
    _exit = os._exit

    def _restore_and_exit(code):
        if _saved is not None:
            with open(_ini, "wb") as f:
                f.write(_saved)
        _exit(code)

    os._exit = _restore_and_exit
    main()
