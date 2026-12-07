"""The I/O wires of the entity the console's ``pick`` selected, drawn over
the play view.

When ``pick`` selects something, every I/O connection between it and another
entity is drawn as a dotted line whose dots scroll from the output's source to
its target (a trigger's line runs *into* the door it opens), labelled with the
output and input it joins.

Zero cost when unused: nothing exists to draw, and no timer runs, until a pick
selects an entity that has wires. The wires are resolved once, when the pick
target is set (:meth:`IOLinkOverlay.show_links`); a frame only re-projects
their endpoints. The world is frozen while ``pick`` waits, so the scroll runs
on the real clock and a timer of its own asks for repaints -- only while
there is something to animate.
"""

from __future__ import annotations

import time

import glm
from PyQt5.QtCore import QPointF, QRectF, Qt, QTimer
from PyQt5.QtGui import QColor, QFont, QFontMetrics, QPen, QPolygonF

#: Repaint interval while wires are shown, ms (about 30 Hz: smooth enough for
#: a scrolling dash, cheap enough to leave running while the user types).
FRAME_MS = 33
#: How fast the dots travel along a wire, pixels per second.
SCROLL_SPEED = 60.0
#: The dash pattern, in pen widths (dash, gap).
DASH = (2.0, 2.0)
PEN_WIDTH = 4.0
#: Wires out of the picked entity, and wires into it.
OUT_COLOUR = QColor(255, 170, 40)
IN_COLOUR = QColor(70, 210, 255)
SHADOW = QColor(0, 0, 0, 170)
LABEL_BACK = QColor(10, 12, 16, 200)
#: Clip-space w below which a point counts as at or behind the eye.
NEAR_W = 1e-3


def entity_position(entity):
    """Where *entity* is now, in world space: a thing's ``pos``; a brush's
    centre where it is now (a door or mover moved by its runtime
    transform)."""
    if isinstance(entity, dict):
        from engine.brush_placement import world_box
        return world_box(entity)[:3]
    pos = getattr(entity, 'pos', None)
    if pos is None:
        return None
    return (float(pos[0]), float(pos[1]), float(pos[2]))


class IOLinkOverlay:
    """The picked entity's wires: resolved once, projected each frame."""

    def __init__(self, view):
        self.view = view
        #: ``[(IOLink, outgoing), ...]`` for the current pick; empty otherwise.
        self.links = []
        self._started = 0.0
        self._timer = None
        self._font = self._metrics = None

    @property
    def active(self):
        return bool(self.links)

    @property
    def animating(self):
        return self._timer is not None and self._timer.isActive()

    def show_links(self, entity, links):
        """Show *links* (:class:`editor.io_system.IOLink`) for the picked
        *entity*; an empty list clears the overlay."""
        self.links = [(link, link.source is entity) for link in links]
        if not self.links:
            self.clear()
            return
        self._started = time.perf_counter()
        if self._timer is None:
            self._timer = QTimer(self.view)
            self._timer.setInterval(FRAME_MS)
            self._timer.timeout.connect(self.view.update)
        self._timer.start()
        self.view.update()

    def clear(self):
        """Nothing picked: no wires, no timer."""
        self.links = []
        if self._timer is not None:
            self._timer.stop()

    # -- drawing ------------------------------------------------------------

    def _project(self, mvp, point):
        clip = mvp * glm.vec4(float(point[0]), float(point[1]), float(point[2]), 1.0)
        return clip

    def _to_screen(self, clip, width, height):
        """Clip-space point -> pixel, as ``ViewPicking._world_to_screen``."""
        w = float(clip.w)
        return QPointF((float(clip.x) / w + 1.0) * 0.5 * width,
                       (1.0 - float(clip.y) / w) * 0.5 * height)

    def _segment(self, mvp, a, b, width, height):
        """The on-screen segment from world *a* to world *b*, cut at the eye's
        plane so a wire running behind the camera is drawn up to the edge of
        view rather than mirrored; None when all of it is behind."""
        ca, cb = self._project(mvp, a), self._project(mvp, b)
        wa, wb = float(ca.w), float(cb.w)
        if wa < NEAR_W and wb < NEAR_W:
            return None
        if wa < NEAR_W:
            ca = ca + (cb - ca) * ((NEAR_W - wa) / (wb - wa))
        elif wb < NEAR_W:
            cb = ca + (cb - ca) * ((NEAR_W - wa) / (wb - wa))
        return self._to_screen(ca, width, height), self._to_screen(cb, width, height)

    def paint(self, painter):
        if not self.links:
            return
        view = self.view
        width, height = view.width(), view.height()
        mvp = view.projection_matrix * view.view_matrix
        # Dots move from the start of the line to its end: the dash pattern
        # is shifted back along the line as time goes on (offset in pen
        # widths, negative moves the pattern towards the end).
        period = (DASH[0] + DASH[1]) * PEN_WIDTH
        travelled = (time.perf_counter() - self._started) * SCROLL_SPEED
        offset = -((travelled % period) / PEN_WIDTH)
        if self._font is None:          # built once, at the first wire drawn
            self._font = QFont("Fio UI", 12)
            self._font.setBold(True)
            self._metrics = QFontMetrics(self._font)
        font, metrics = self._font, self._metrics
        painter.save()
        try:
            painter.setRenderHint(painter.Antialiasing, True)
            painter.setFont(font)
            labels = {}
            for link, outgoing in self.links:
                a = entity_position(link.source)
                b = entity_position(link.target)
                if a is None or b is None:
                    continue
                seg = self._segment(mvp, a, b, width, height)
                if seg is None:
                    continue
                p0, p1 = seg
                colour = OUT_COLOUR if outgoing else IN_COLOUR
                self._draw_wire(painter, p0, p1, colour, offset)
                # One label per pair of screen points; stacked if several
                # wires share a line.
                key = (round(p0.x()), round(p0.y()), round(p1.x()), round(p1.y()))
                text = f"{link.output_name} → {link.input_name}" if link.input_name \
                    else link.output_name
                labels.setdefault(key, (p0, p1, colour, []))[3].append(text)
            for p0, p1, colour, texts in labels.values():
                self._draw_label(painter, metrics, p0, p1, colour, texts)
        finally:
            painter.restore()

    @staticmethod
    def _draw_wire(painter, p0, p1, colour, offset):
        shadow = QPen(SHADOW, PEN_WIDTH + 3.0)
        shadow.setCapStyle(Qt.RoundCap)
        painter.setPen(shadow)
        painter.drawLine(p0, p1)
        pen = QPen(colour, PEN_WIDTH)
        pen.setCapStyle(Qt.FlatCap)
        pen.setDashPattern(list(DASH))
        pen.setDashOffset(offset)
        painter.setPen(pen)
        painter.drawLine(p0, p1)
        # An arrowhead short of the target, pointing at it.
        dx, dy = p1.x() - p0.x(), p1.y() - p0.y()
        length = (dx * dx + dy * dy) ** 0.5
        if length < 24.0:
            return
        ux, uy = dx / length, dy / length
        tip = QPointF(p1.x() - ux * 10.0, p1.y() - uy * 10.0)
        size = 11.0
        left = QPointF(tip.x() - ux * size - uy * size * 0.6,
                       tip.y() - uy * size + ux * size * 0.6)
        right = QPointF(tip.x() - ux * size + uy * size * 0.6,
                        tip.y() - uy * size - ux * size * 0.6)
        painter.setPen(QPen(SHADOW, 1.5))
        painter.setBrush(colour)
        painter.drawPolygon(QPolygonF([tip, left, right]))
        painter.setBrush(Qt.NoBrush)
        # The source end: a dot.
        painter.setBrush(colour)
        painter.drawEllipse(p0, 4.0, 4.0)
        painter.setBrush(Qt.NoBrush)

    @staticmethod
    def _draw_label(painter, metrics, p0, p1, colour, texts):
        """The wire's ``output -> input`` names on a dark tab at its middle."""
        mid = QPointF((p0.x() + p1.x()) * 0.5, (p0.y() + p1.y()) * 0.5)
        line = metrics.height()
        pad = 5
        width = max(metrics.horizontalAdvance(t) for t in texts) + 2 * pad
        height = line * len(texts) + pad
        box = QRectF(mid.x() - width * 0.5, mid.y() - height * 0.5, width, height)
        painter.setPen(QPen(colour, 1.0))
        painter.setBrush(LABEL_BACK)
        painter.drawRoundedRect(box, 4.0, 4.0)
        painter.setBrush(Qt.NoBrush)
        painter.setPen(colour.lighter(130))
        y = box.top() + pad * 0.5 + metrics.ascent()
        for text in texts:
            x = mid.x() - metrics.horizontalAdvance(text) * 0.5
            painter.drawText(QPointF(x, y), text)
            y += line
