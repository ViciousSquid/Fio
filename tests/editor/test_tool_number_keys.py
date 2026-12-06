"""1-5 pick the orange tool buttons in the editor (Select, Brush, Vertex,
Edge, Face); in Play they are left to the game (weapon slots)."""

import pytest

pytest.importorskip('PyQt5')
from PyQt5.QtCore import QEvent, Qt
from PyQt5.QtGui import QKeyEvent
from PyQt5.QtTest import QTest
from PyQt5.QtWidgets import QApplication

from editor.component_edit import MODE_EDGE, MODE_FACE, MODE_OBJECT, MODE_VERTEX
from editor.things import PlayerStart
from tests.helpers.worlds import level_data, make_thing, room

pytestmark = pytest.mark.qt


@pytest.fixture
def session(fio_session):
    return fio_session(level_data(
        brushes=room(), things=[make_thing(PlayerStart, 'start', (0, 8, 0))]))


def press(window, key, modifiers=Qt.NoModifier, repeat=False):
    QApplication.sendEvent(window, QKeyEvent(QEvent.KeyPress, key, modifiers, '', repeat))


def state(window):
    mode = window.components.mode
    return window.tool_mode if mode == MODE_OBJECT else mode


@pytest.mark.parametrize('key, wanted, button', [
    (Qt.Key_1, 'select', 'select_tool_btn'),
    (Qt.Key_2, 'brush', 'brush_tool_btn'),
    (Qt.Key_3, MODE_VERTEX, 'vertex_mode_btn'),
    (Qt.Key_4, MODE_EDGE, 'edge_mode_btn'),
    (Qt.Key_5, MODE_FACE, 'face_mode_btn'),
])
def test_each_number_is_its_orange_button(session, key, wanted, button):
    window = session.window
    window.set_tool_mode('select' if wanted != 'select' else 'brush')
    press(window, key)
    assert state(window) == wanted
    assert getattr(window, button).isChecked()
    press(window, key)                      # again: stays, not a toggle
    assert state(window) == wanted


def test_keypad_numbers_work_and_modified_ones_do_not(session):
    window = session.window
    window.set_tool_mode('brush')
    press(window, Qt.Key_1, Qt.KeypadModifier)
    assert state(window) == 'select'
    QTest.keyPress(window, Qt.Key_Control, Qt.ControlModifier)
    press(window, Qt.Key_3, Qt.ControlModifier)
    QTest.keyRelease(window, Qt.Key_Control, Qt.NoModifier)
    assert state(window) == 'select'


def test_a_held_number_does_not_repeat(session):
    window = session.window
    window.set_tool_mode('brush')
    press(window, Qt.Key_3, repeat=True)
    assert state(window) == 'brush'


def test_numbers_are_left_to_play(session):
    window = session.window
    window.set_tool_mode('brush')
    session.start_play()
    for key in (Qt.Key_1, Qt.Key_3, Qt.Key_5):
        press(window, key)
    assert state(window) == 'brush'
    session.stop_play()
