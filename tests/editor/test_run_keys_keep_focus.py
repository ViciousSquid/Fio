"""Running (Shift) with WASD / Space / C keeps the 3D view's focus.

Shift+A is the Select tool's shortcut; its button is checkable, and Qt gives
a checkable button fired by its shortcut the keyboard focus -- taken from the
3D view mid-flight, which ended mouse look (editor) and let go of the mouse
(Play). While the camera is driven those keys move it; they are never an
editor shortcut (GameView.drives_camera).
"""

import pytest

pytest.importorskip('PyQt5')
from PyQt5.QtCore import QPoint, Qt
from PyQt5.QtTest import QTest

from editor.things import PlayerStart
from tests.helpers.worlds import level_data, make_thing, room

pytestmark = pytest.mark.qt


class FakeCursor:
    def __init__(self):
        self.pos = QPoint()

    def set_pos(self, *args):
        self.pos = QPoint(*args) if len(args) == 2 else QPoint(args[0])


def _session(fio_session, monkeypatch):
    import engine.qt_game_view as gv
    session = fio_session(level_data(
        brushes=room(), things=[make_thing(PlayerStart, 'start', (0, 8, 0))]))
    cursor = FakeCursor()
    monkeypatch.setattr(gv.QCursor, 'setPos', cursor.set_pos)
    monkeypatch.setattr(gv.QCursor, 'pos', lambda: QPoint(cursor.pos))
    monkeypatch.setattr(type(session.window), 'isActiveWindow', lambda self: True)
    session.view._mac_mouse = None
    session.view.setFocus()
    return session


def shift_down(widget, key):
    """Shift held, then *key* pressed with it (as a keyboard sends them)."""
    QTest.keyPress(widget, Qt.Key_Shift, Qt.ShiftModifier)
    QTest.keyPress(widget, key, Qt.ShiftModifier)


def shift_up(widget, key):
    """*key* let go, then Shift."""
    QTest.keyRelease(widget, key, Qt.ShiftModifier)
    QTest.keyRelease(widget, Qt.Key_Shift, Qt.NoModifier)


@pytest.fixture
def editing(fio_session, monkeypatch):
    return _session(fio_session, monkeypatch)


@pytest.fixture
def playing(fio_session, monkeypatch):
    session = _session(fio_session, monkeypatch)
    session.start_play()
    session.view.setFocus()
    return session


def test_toolbar_buttons_never_take_the_focus(editing):
    window = editing.window
    for button in (window.select_tool_btn, window.brush_tool_btn, window.scissor_btn):
        assert button.focusPolicy() == Qt.NoFocus


def test_buttons_without_a_shortcut_are_reached_by_tab_never_by_a_click(editing):
    """Room, Hollow and Subtract have no shortcut and no menu item: Tab still
    reaches them. A click (or a shortcut) never takes the 3D view's focus."""
    from PyQt5.QtWidgets import QPushButton
    view, window = editing.view, editing.window
    buttons = [b for b in window.findChildren(QPushButton)
               if b.property("toolbar_icon_button")]
    plain = [b for b in buttons if b.shortcut().isEmpty()]
    tips = {b.toolTip() for b in plain}
    assert {"Room (Hollow + Lights)", "Hollow", "Subtract"} <= tips
    for button in buttons:
        policy = button.focusPolicy()
        if button.shortcut().isEmpty():
            assert policy == Qt.TabFocus, button.toolTip()
        else:
            assert policy == Qt.NoFocus, button.toolTip()
    grid = window.grid_btn
    view.setFocus()
    for _ in range(2):                                  # and back as it was
        QTest.mouseClick(grid, Qt.LeftButton)
        assert view.hasFocus()


@pytest.mark.parametrize('key', [Qt.Key_W, Qt.Key_A, Qt.Key_S, Qt.Key_D,
                                 Qt.Key_Space, Qt.Key_C])
def test_running_in_freelook_keeps_the_look_and_moves(editing, key):
    view, window = editing.view, editing.window
    window.set_tool_mode('brush')
    view.set_editor_freelook(True)
    inspector = window.surface_inspector
    shift_down(view, key)
    assert view.hasFocus()
    assert view.editor_freelook_active and view.mouselook_active
    assert key in window.keys_pressed
    assert window.tool_mode == 'brush'                  # not Shift+A's Select
    assert window.surface_inspector is inspector or not window.surface_inspector.isVisible()
    shift_up(view, key)
    assert key not in window.keys_pressed


def test_shift_space_in_freelook_flies_up_rather_than_cloning(editing):
    view, window = editing.view, editing.window
    brushes = len(editing.window.state.brushes)
    window.state.selected_objects = [window.state.brushes[0]]
    view.set_editor_freelook(True)
    shift_down(view, Qt.Key_Space)
    assert len(window.state.brushes) == brushes
    assert Qt.Key_Space in window.keys_pressed
    shift_up(view, Qt.Key_Space)


def test_without_the_look_shift_a_is_still_the_select_tool(editing):
    view, window = editing.view, editing.window
    window.set_tool_mode('brush')
    shift_down(view, Qt.Key_A)
    shift_up(view, Qt.Key_A)
    QTest.qWait(250)                # a button's shortcut clicks it after a beat
    assert window.tool_mode == 'select'
    assert view.hasFocus()


def test_running_left_in_play_keeps_the_focus(playing):
    view, window = playing.view, playing.window
    shift_down(view, Qt.Key_A)
    assert view.hasFocus()
    assert Qt.Key_A in window.keys_pressed
    shift_up(view, Qt.Key_A)
    playing.stop_play()
