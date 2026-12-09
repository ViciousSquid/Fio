"""The hamburger (three bars) of the editor's menu toggles: the Asset
Browser's folder panel and the Debug Console's filters.

Drawn rather than the "☰" character, so the mark can be large while the
button stays its size: a glyph only grows with the font, and the font grows
the button.
"""

from PyQt5.QtCore import QRectF, Qt
from PyQt5.QtGui import QColor, QIcon, QPainter, QPixmap

#: The bars' share of the icon's width, each bar's thickness and the gap
#: between them as shares of its height. Square ends, as Fio's buttons are.
_BAR_WIDTH = 0.78
_BAR_THICKNESS = 0.14
_BAR_GAP = 0.16


def hamburger_icon(color='#FFFFFF'):
    """Three bars, drawn at several sizes so they stay crisp at any button
    size."""
    icon = QIcon()
    for size in (16, 24, 32, 48, 64, 96):
        pixmap = QPixmap(size, size)
        pixmap.fill(Qt.transparent)
        painter = QPainter(pixmap)
        painter.setRenderHint(QPainter.Antialiasing)
        painter.setPen(Qt.NoPen)
        painter.setBrush(QColor(color))
        width = size * _BAR_WIDTH
        thick = size * _BAR_THICKNESS
        step = thick + size * _BAR_GAP
        left = (size - width) / 2
        top = (size - (3 * thick + 2 * size * _BAR_GAP)) / 2
        for bar in range(3):
            painter.drawRect(QRectF(left, top + bar * step, width, thick))
        painter.end()
        icon.addPixmap(pixmap)
    return icon
