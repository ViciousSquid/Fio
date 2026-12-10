"""Tools-menu access to Fio's GUI Editor."""

import os

import pytest

pytest.importorskip("PyQt5", reason="the editor tier requires Qt")

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
pytestmark = pytest.mark.qt


@pytest.fixture
def main_window(qt_app):
    from editor.main_window import MainWindow
    editor = MainWindow(ROOT)
    yield editor
    for window in list(getattr(editor, "_gui_editors", {}).values()):
        try:
            window.close()
            window.deleteLater()
        except (RuntimeError, AttributeError):
            pass
    editor.unsaved_changes = False
    editor.close()
    editor.deleteLater()
    qt_app.processEvents()


def _gui_brush():
    return {
        "id": "tools-menu-gui-screen",
        "name": "GUI screen",
        "pos": [0.0, 0.0, 0.0],
        "size": [512.0, 128.0, 64.0],
        "textures": {
            "north": "tools/gui.png",
            "south": "stone.png",
            "east": "stone.png",
            "west": "stone.png",
            "top": "stone.png",
            "down": "stone.png",
        },
    }


def _gui_action(editor):
    return next(action for action in editor.tools_menu.actions()
                if action.text().replace("&", "") == "GUI Editor")


def test_tools_menu_opens_gui_editor_for_the_inspector_face(main_window):
    editor = main_window
    brush = _gui_brush()
    editor.state.brushes.append(brush)
    editor.state.ensure_entity_ids()
    editor.show_surface_inspector(brush, "north")

    assert editor.surface_inspector.gui_btn.isEnabled()
    _gui_action(editor).trigger()

    windows = [window for window in editor._gui_editors.values()
               if window.isVisible()]
    assert len(windows) == 1
    assert windows[0].brush is brush
    assert windows[0].face_key == "north"


def test_tools_menu_opens_the_hovered_gui_face_without_an_inspector(main_window):
    editor = main_window
    brush = _gui_brush()
    editor.state.brushes.append(brush)
    editor.state.ensure_entity_ids()
    editor.view_3d.face_under_cursor = lambda: (brush, "north")

    _gui_action(editor).trigger()

    windows = [window for window in editor._gui_editors.values()
               if window.isVisible()]
    assert len(windows) == 1
    assert windows[0].brush is brush
    assert windows[0].face_key == "north"


def test_tools_menu_raises_an_existing_gui_editor_instead_of_opening_another(
        main_window):
    editor = main_window

    class ExistingWindow:
        def __init__(self):
            self.raised = False
            self.activated = False

        def isVisible(self):
            return True

        def raise_(self):
            self.raised = True

        def activateWindow(self):
            self.activated = True

    existing = ExistingWindow()
    editor._gui_editors = {("already-open", "north"): existing}

    _gui_action(editor).trigger()

    assert existing.raised
    assert existing.activated
    assert editor._gui_editors == {("already-open", "north"): existing}


def test_tools_menu_requires_a_gui_surface_when_no_editor_is_open(main_window):
    editor = main_window
    brush = _gui_brush()
    brush["textures"]["north"] = "stone.png"
    editor.state.brushes.append(brush)
    editor.state.ensure_entity_ids()
    editor.show_surface_inspector(brush, "north")
    dialogs = []
    editor._refuse_gui_editor = lambda title, detail: dialogs.append(title)

    result = editor.open_gui_editor_from_tools()

    assert result is None
    assert getattr(editor, "_gui_editors", {}) == {}
    assert dialogs == ["Not a GUI face"]


def test_tools_menu_with_no_face_says_no_face_selected_in_a_dialog(main_window, monkeypatch):
    from PyQt5.QtWidgets import QMessageBox
    editor = main_window
    editor.selected_face_target = lambda: None
    editor.face_texture_target = None
    monkeypatch.setattr(editor.view_3d, "face_under_cursor", lambda: None, raising=False)
    monkeypatch.setattr(editor, "_selected_brushes", lambda: [])
    shown = []
    monkeypatch.setattr(QMessageBox, "exec_", lambda box: shown.append(
        (box.windowTitle(), box.text(), box.informativeText())) or QMessageBox.Ok)
    toasts = []
    editor.show_toast = lambda message, *args, **kwargs: toasts.append(message)

    assert editor.open_gui_editor_from_tools() is None
    assert len(shown) == 1 and shown[0][:2] == ("No face selected", "No face selected")
    assert "tools/gui" in shown[0][2]
    assert toasts == [], "a dialog, not a Debug Console toast"
