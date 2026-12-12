"""A floating panel stays floating; Shift docks it (editor/dock_floating.py).

What is checked is the rule Qt consults during a drag -- where a moving
panel may dock -- and that everything else that docks a panel still does.
A drag itself is not simulated: without a window manager (the test display)
Qt docks nothing on a synthetic drag, guard or no guard.
"""

import pytest
from PyQt5.QtCore import QEvent, QPoint, Qt
from PyQt5.QtGui import QMouseEvent
from PyQt5.QtTest import QTest
from PyQt5.QtWidgets import QApplication, QDockWidget

from editor.dock_floating import FloatingDockGuard

pytestmark = pytest.mark.qt


def _settle():
    for _ in range(5):
        QApplication.processEvents()


def _rest(guard):
    """Wait until a moved panel counts as no longer moving."""
    QTest.qWait(guard.SETTLE_MS + 80)
    _settle()


def test_every_dock_is_guarded(main_window):
    guard = main_window._floating_dock_guard
    assert isinstance(guard, FloatingDockGuard)
    docks = main_window.findChildren(QDockWidget)
    assert len(docks) >= 4
    assert all(id(dock) in guard._guarded for dock in docks)


def test_a_docked_panel_may_go_anywhere(main_window):
    dock = main_window.properties_dock
    assert not dock.isFloating()
    assert dock.allowedAreas() == Qt.AllDockWidgetAreas


def test_a_moving_floating_panel_docks_only_with_shift(main_window):
    guard = main_window._floating_dock_guard
    dock = main_window.properties_dock
    dock.setFloating(True)
    _settle()
    guard.moving(dock, Qt.NoModifier)
    assert dock.allowedAreas() == Qt.NoDockWidgetArea
    guard.moving(dock, Qt.ShiftModifier)
    assert dock.allowedAreas() == Qt.AllDockWidgetAreas
    guard.moving(dock, Qt.ControlModifier | Qt.AltModifier)
    assert dock.allowedAreas() == Qt.NoDockWidgetArea


def test_moving_a_floating_panel_across_the_window_leaves_it_floating(main_window):
    dock = main_window.properties_dock
    dock.setFloating(True)
    _settle()
    for offset in range(0, 400, 40):
        dock.move(main_window.mapToGlobal(QPoint(100 + offset, 100 + offset // 2)))
        _settle()
        assert dock.isFloating()
        assert dock.allowedAreas() == Qt.NoDockWidgetArea


def test_a_panel_that_has_stopped_moving_can_be_put_back(main_window):
    window = main_window
    guard = window._floating_dock_guard
    dock = window.properties_dock
    dock.setFloating(True)
    _settle()
    dock.move(window.mapToGlobal(QPoint(200, 200)))
    _rest(guard)
    assert dock.allowedAreas() == Qt.AllDockWidgetAreas
    dock.setFloating(False)                 # its float button, the editor
    _settle()
    assert not dock.isFloating()
    dock.setFloating(True)
    _rest(guard)
    dock.setFloating(False)
    window.addDockWidget(Qt.LeftDockWidgetArea, dock)       # docked somewhere else
    _settle()
    assert not dock.isFloating()
    assert window.dockWidgetArea(dock) == Qt.LeftDockWidgetArea


def test_a_double_click_on_the_title_bar_puts_it_back_at_once(main_window):
    dock = main_window.properties_dock
    dock.setFloating(True)
    _settle()
    dock.move(main_window.mapToGlobal(QPoint(220, 180)))
    _settle()
    assert dock.allowedAreas() == Qt.NoDockWidgetArea       # it has just moved
    if dock.windowFlags() & Qt.FramelessWindowHint:
        # Qt draws the floating panel's title bar (X11): click on it.
        QTest.mouseDClick(dock, Qt.LeftButton, Qt.NoModifier, QPoint(40, 8))
    else:
        # The window manager's title bar (Windows, the offscreen platform):
        # the double click reaches the panel as a non-client event.
        QApplication.sendEvent(dock, QMouseEvent(
            QEvent.NonClientAreaMouseButtonDblClick, QPoint(40, -8),
            Qt.LeftButton, Qt.LeftButton, Qt.NoModifier))
    _settle()
    assert not dock.isFloating()


def test_a_saved_layout_still_restores_docked_and_floating_panels(main_window):
    window = main_window
    dock = window.properties_dock
    docked = window.saveState()
    dock.setFloating(True)
    _settle()
    floating = window.saveState()
    assert window.restoreState(docked)
    _settle()
    assert not dock.isFloating() and dock.allowedAreas() == Qt.AllDockWidgetAreas
    assert window.restoreState(floating)
    _settle()
    window._enforce_layout_constraints()
    assert dock.isFloating()
    assert window.restoreState(docked)
    _settle()
    assert not dock.isFloating()


def test_the_hierarchy_still_docks_itself_left(main_window):
    hierarchy = main_window.scene_hierarchy_dock
    hierarchy.setFloating(True)
    _settle()
    hierarchy.move(main_window.mapToGlobal(QPoint(300, 200)))
    _settle()
    assert hierarchy.allowedAreas() == Qt.NoDockWidgetArea
    hierarchy.dock_left()
    _settle()
    assert not hierarchy.isFloating()
    assert main_window.dockWidgetArea(hierarchy) == Qt.LeftDockWidgetArea


def test_a_dock_made_later_is_guarded_too(main_window):
    window = main_window
    extra = QDockWidget("Extra", window)
    window.addDockWidget(Qt.RightDockWidgetArea, extra)
    window._enforce_layout_constraints()
    extra.setFloating(True)
    _settle()
    extra.move(window.mapToGlobal(QPoint(150, 150)))
    _settle()
    assert extra.allowedAreas() == Qt.NoDockWidgetArea
    _rest(window._floating_dock_guard)
    extra.setFloating(False)
    extra.deleteLater()


def test_the_hint_is_given_once(main_window):
    said = []
    main_window.show_toast = lambda message, **kwargs: said.append(message)
    for dock in (main_window.properties_dock, main_window.asset_browser_dock):
        dock.setFloating(True)
        _settle()
    assert len(said) == 1 and "Shift" in said[0]
