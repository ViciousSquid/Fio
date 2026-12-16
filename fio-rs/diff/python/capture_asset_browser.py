"""Capture the Python editor's window with its Asset Browser on a given tab
(and size), for side-by-side comparison with fio-app's. As
capture_editor.py, plus ``--asset-tab textures|models|maps|audio``,
``--thumb medium|small|smallest`` and ``--tree`` (the folder panel open).

Based on capture_editor.py:

Starts the editor the way main.py does (surface format, Qt style, bundled
fonts, the dark stylesheet), opens a map, sizes the window to WxH at (0,0),
optionally selects a brush row, lets it settle, then screenshots the X
display (the 3D view is a GL widget, so QWidget.grab would miss it).

Run on an X server with GL (Xvfb + Mesa llvmpipe), from the repo root:

    DISPLAY=:99 python fio-rs/diff/python/capture_editor.py \
        --map maps/conference_room.json --select-brush 3 --out py.png
"""
import argparse
import os
import subprocess
import sys
import time

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))))
sys.path.insert(0, ROOT)
os.chdir(ROOT)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--map", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--size", default="1280x800")
    ap.add_argument("--select-brush", type=int)
    ap.add_argument("--settle", type=float, default=4.0)
    ap.add_argument("--tab", default=None, help="top|side|front")
    ap.add_argument("--asset-tab", default="textures")
    ap.add_argument("--thumb", default=None)
    ap.add_argument("--tree", action="store_true")
    a = ap.parse_args()
    w, h = (int(v) for v in a.size.split("x"))

    import main as fio_main  # noqa: F401  (dark_stylesheet, runtime checks)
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
    window.resize(w, h)
    window.show()

    def pump(seconds):
        end = time.time() + seconds
        while time.time() < end:
            app.processEvents()
            time.sleep(0.01)

    pump(1.0)
    window.load_level_file(os.path.abspath(a.map))
    pump(1.0)
    if a.select_brush is not None:
        state = window.state
        brush = state.brushes[a.select_brush]
        window.set_selected_objects([brush])
    if a.tab:
        idx = {"top": 0, "side": 1, "front": 2}[a.tab]
        window.right_tabs.setCurrentIndex(idx)
    browser = window.asset_browser
    index = {"textures": 0, "models": 1, "maps": 2, "audio": 3}[a.asset_tab]
    browser.tabs.setCurrentIndex(index)
    if a.thumb:
        browser.set_thumbnail_size(a.thumb)
    tab = browser.tabs.currentWidget()
    if a.tree and hasattr(tab, "tree_toggle_btn"):
        tab.tree_toggle_btn.setChecked(True)
        tab.toggle_tree_panel(True)
    window.move(0, 0)
    window.resize(w, h)
    pump(a.settle)
    if hasattr(tab, "finish_thumbnails"):
        tab.finish_thumbnails()
    pump(1.0)
    geo = window.frameGeometry()
    print(f"capture: window {geo.x()},{geo.y()} {geo.width()}x{geo.height()}", flush=True)
    subprocess.run(["import", "-window", "root", "-crop", f"{w}x{h}+0+0", "+repage", a.out], check=True)
    print(f"capture: wrote {a.out}", flush=True)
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
