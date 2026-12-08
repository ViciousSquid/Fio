"""A floating Curves or Terrain Editor panel is a tool window of the editor's,
as the Surface Inspector is: while it has the focus the editor's shortcuts
still work -- X, the Scissor, above all. As a window of its own it took them
all away until the main window was clicked."""

import pytest

pytest.importorskip("PyQt5", reason="editor-tier")

from PyQt5.QtCore import Qt                        # noqa: E402
from PyQt5.QtTest import QTest                     # noqa: E402

pytestmark = pytest.mark.qt


def _press_x_in(window, qt_app, panel):
    panel.raise_()
    panel.activateWindow()
    panel.setFocus()
    qt_app.processEvents()
    QTest.keyClick(qt_app.focusWidget() or panel, Qt.Key_X)
    # A button's shortcut clicks it a moment later (animateClick).
    QTest.qWait(250)
    return window.clip_mode


def _assert_tool_window(panel):
    assert panel.isWindow()
    assert (panel.windowFlags() & Qt.WindowType_Mask) == Qt.Tool


def test_x_works_from_the_floating_curves_panel(main_window, qt_app):
    window = main_window
    window.open_curves_panel()
    window.set_curves_panel_floating(True)
    panel = window.curves_panel
    _assert_tool_window(panel)
    assert not window.clip_mode
    assert _press_x_in(window, qt_app, panel)
    window.set_clip_mode(False)
    window.close_curves_panel()


def test_the_floating_terrain_editor_is_a_tool_window(main_window, qt_app):
    from engine.terrain import Terrain

    window = main_window
    window.terrain = Terrain(seed=42)
    window.state.terrain_data = window.terrain.to_dict()
    window._show_terrain_editor_panel()
    panel = window.terrain_editor_window
    panel.float_btn.click()
    _assert_tool_window(panel)
    assert _press_x_in(window, qt_app, panel)
    window.set_clip_mode(False)
