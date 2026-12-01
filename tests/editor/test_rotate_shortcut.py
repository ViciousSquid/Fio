"""The Rotate tool has no toolbar button; Shift+R still switches it."""

import pytest
from PyQt5.QtGui import QKeySequence

pytestmark = pytest.mark.qt


def test_the_toolbar_has_no_rotate_button(main_window):
    assert not hasattr(main_window, 'rotate_btn')


def test_shift_r_switches_the_rotate_tool_on_and_off(main_window):
    window = main_window
    assert window.rotate_shortcut.key() == QKeySequence("Shift+R")
    assert not window.rotate_mode
    window.rotate_shortcut.activated.emit()
    assert window.rotate_mode
    window.rotate_shortcut.activated.emit()
    assert not window.rotate_mode


def test_the_scissor_still_puts_the_rotate_tool_away(main_window):
    window = main_window
    window.set_rotate_mode(True)
    window.set_clip_mode(True)
    assert not window.rotate_mode
