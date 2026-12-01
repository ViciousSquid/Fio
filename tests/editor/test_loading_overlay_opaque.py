"""The loading overlay says it paints everything, when it does.

With its blurred backdrop the overlay covers the whole window and draws
every pixel of it. Each ``step`` repaints it at once, and Qt first painted
every widget underneath -- only for the backdrop to be drawn over all of
them. Declared opaque, it is painted alone, and the window is the same
picture. Without a backdrop it floats over the live window and stays
see-through.
"""

import hashlib

import pytest
from PyQt5.QtCore import Qt
from PyQt5.QtGui import QColor, QLinearGradient, QPainter, QPixmap
from PyQt5.QtWidgets import QApplication

pytestmark = pytest.mark.qt


def _overlay(window):
    from editor.loading_overlay import LoadingOverlay
    overlay = getattr(window, '_loading_overlay', None)
    if not isinstance(overlay, LoadingOverlay):
        overlay = LoadingOverlay(window)
    overlay.clock = lambda: 100.0           # the throbber stands still
    return overlay


def _picture(window):
    for _ in range(4):
        QApplication.processEvents()
    image = window.grab().toImage()
    bits = image.constBits()
    bits.setsize(image.byteCount())
    return hashlib.sha256(bytes(bits)).hexdigest()


def _backdrop(window):
    pixmap = QPixmap(window.size())
    painter = QPainter(pixmap)
    gradient = QLinearGradient(0, 0, window.width(), window.height())
    gradient.setColorAt(0, QColor(200, 80, 20))
    gradient.setColorAt(1, QColor(10, 40, 160))
    painter.fillRect(pixmap.rect(), gradient)
    painter.end()
    return pixmap


def test_with_a_backdrop_the_overlay_is_opaque(main_window):
    overlay = _overlay(main_window)
    overlay.begin("Loading", "a stage")
    try:
        overlay.backdrop = _backdrop(main_window)
        assert overlay.testAttribute(Qt.WA_OpaquePaintEvent)
    finally:
        overlay.end()
    assert not overlay.testAttribute(Qt.WA_OpaquePaintEvent)


def test_without_one_it_stays_see_through(main_window):
    overlay = _overlay(main_window)
    overlay.begin("Loading", "a stage")
    try:
        overlay.backdrop = None
        assert not overlay.testAttribute(Qt.WA_OpaquePaintEvent)
    finally:
        overlay.end()


def test_a_backdrop_with_transparency_is_not_called_opaque(main_window):
    overlay = _overlay(main_window)
    clear = QPixmap(main_window.size())
    clear.fill(Qt.transparent)
    overlay.begin("Loading", "a stage")
    try:
        overlay.backdrop = clear
        assert not overlay.testAttribute(Qt.WA_OpaquePaintEvent)
    finally:
        overlay.end()


def test_the_window_is_the_same_picture_either_way(main_window):
    overlay = _overlay(main_window)
    backdrop = _backdrop(main_window)
    pictures = []
    for opaque in (False, True, False):
        overlay.begin("Loading", "a stage", 40)
        try:
            overlay.backdrop = backdrop
            overlay.setAttribute(Qt.WA_OpaquePaintEvent, opaque)
            pictures.append(_picture(main_window))
        finally:
            overlay.end()
    assert pictures[0] == pictures[2]           # the picture is repeatable
    assert pictures[1] == pictures[0]
