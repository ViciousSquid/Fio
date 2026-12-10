"""Watch tools/inside_outside.py work out a map's inside and outside.

Browse for a map, press Trace, and watch, on a plan slice at the height
you choose:

1. the opaque brushes traced in, one by one (the current one in orange);
2. the outside flooding in from the edge of the map, doors shut (navy,
   its wavefront bright blue);
3. the inside flooding out from the PlayerStart and every thing, doors
   open (cream, its wavefront orange);
4. the result: inside edged in orange, outdoor standing ground in green,
   sealed rooms in purple, glass in cyan.

If the outside flood reaches the PlayerStart, the map leaks: LEAK shows in
red and the path from the start to the void is drawn, as qbsp's pointfile
does for Quake. "Slow" paces every stage so it can be watched; untick it to
run at full speed.

    python tools/inside_outside_gui.py [map.json]
    python tools/inside_outside.py --gui [map.json]
"""
import json
import math
import os
import sys
import threading
import time

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import inside_outside as io  # noqa: E402

from PyQt5.QtCore import Qt, QTimer, QPointF  # noqa: E402
from PyQt5.QtGui import QColor, QFont, QImage, QPainter, QPen  # noqa: E402
from PyQt5.QtWidgets import (QApplication, QCheckBox, QFileDialog, QHBoxLayout, QLabel, QLineEdit,  # noqa: E402
                             QMainWindow, QPushButton, QSlider, QVBoxLayout, QWidget)

C = {
    'unknown': (34, 34, 40), 'solid': (78, 78, 84), 'current': (240, 140, 40), 'glass': (90, 210, 230),
    'outside': (22, 38, 84), 'outside_front': (110, 170, 255),
    'inside': (242, 230, 201), 'inside_front': (240, 130, 40),
}
SLOW_BRUSH_SECONDS = 5.0       # tracing every brush takes about this long when slow
SLOW_STEP_SECONDS = 0.02       # each ring of a flood, when slow


class Trace:
    """One run over one map, in a worker thread; the window reads its
    arrays as they fill."""

    def __init__(self, data, slow):
        self.data = data
        self.slow = slow            # a callable: read live, so the box works mid-run
        self.stage = 'Loading'
        self.space = None
        self.current = None         # (lo, hi) of the brush being traced
        self.dist_out = self.dist_in = None
        self.step = 0
        self.active = None          # 'out' or 'in': the flood running now
        self.leak = False
        self.path = []
        self.done = False
        self.error = None
        self.stop = False
        self.thread = threading.Thread(target=self._run, daemon=True)

    def _pause(self, seconds):
        if self.slow() and seconds > 0:
            time.sleep(seconds)

    def _run(self):
        try:
            self._work()
        except Exception as exc:          # shown in the window, not lost in a thread
            self.error = repr(exc)
        self.done = True

    def _work(self):
        self.stage = 'Tracing brushes'

        def on_space(space):
            self.space = space

        def on_brush(n, total, brush):
            if self.stop:
                raise KeyboardInterrupt
            self.current = io.bounds(brush)
            self.stage = 'Tracing brushes  %d / %d' % (n + 1, total)
            every = max(1, total // 400)
            if n % every == 0:
                self._pause(SLOW_BRUSH_SECONDS / min(total, 400))

        try:
            space = io.prepare(self.data, on_brush=on_brush, on_space=on_space)
        except KeyboardInterrupt:
            self.stage = 'Stopped'
            return
        if space is None:
            self.stage = 'No brushes in this map'
            return
        self.space = space
        self.current = None
        start = space.cell(space.start) if space.start is not None else None

        self.dist_out = np.full(space.dims, -1, dtype=np.int32)

        self.active = 'out'

        def on_out(step, frontier):
            self.step = step
            self.stage = 'Finding the outside: ring %d' % step
            if start is not None and not self.leak and self.dist_out[start] >= 0:
                self.leak = True
            self._pause(SLOW_STEP_SECONDS)
            return not self.stop
        outdoors = io.wave(space.walk & ~space.doors, space.ring, self.dist_out, on_out)
        if self.stop:
            self.stage = 'Stopped'
            return
        if self.leak:
            self.path = io.leak_path(space, self.dist_out)

        self.dist_in = np.full(space.dims, -1, dtype=np.int32)

        self.active = 'in'

        def on_in(step, frontier):
            self.step = step
            self.stage = 'Finding the inside: ring %d' % step
            self._pause(SLOW_STEP_SECONDS)
            return not self.stop
        inside = io.wave(space.walk & ~outdoors, space.seed, self.dist_in, on_in)
        if self.stop:
            self.stage = 'Stopped'
            return
        self.active = None
        self.stage = 'Standing ground, panes'
        io.finish(space, outdoors, inside)
        self.stage = 'Done: %d inside cells, %d outside%s' % (
            int(inside.sum()), int(outdoors.sum()), ', LEAK' if space.leak else '')


class Canvas(QWidget):
    def __init__(self, window):
        super().__init__()
        self.window = window
        self.setMinimumSize(640, 480)
        self.image = None
        self.rect_info = None

    def paintEvent(self, event):
        p = QPainter(self)
        p.fillRect(self.rect(), QColor(20, 20, 24))
        trace = self.window.trace
        rgb = self.window.render()
        if rgb is not None:
            h, w = rgb.shape[:2]
            self.image = QImage(rgb.data, w, h, 3 * w, QImage.Format_RGB888).copy()
            scale = min(self.width() / w, self.height() / h)
            dw, dh = w * scale, h * scale
            x0, y0 = (self.width() - dw) / 2, (self.height() - dh) / 2
            p.drawImage(self.rect().adjusted(int(x0), int(y0), -int(x0), -int(y0)), self.image)
            space = trace.space

            def to_screen(cx, cz):
                return QPointF(x0 + (cx + 0.5) * scale, y0 + (space.dims[2] - 1 - cz + 0.5) * scale)
            if trace.path:
                p.setPen(QPen(QColor(230, 30, 40), max(2.0, scale * 0.8)))
                pts = [to_screen(c[0], c[2]) for c in trace.path]
                for a, b in zip(pts, pts[1:]):
                    p.drawLine(a, b)
                # Where it leaves the map; a leak straight up or down is
                # only this ring on a plan.
                end, first = trace.path[-1], trace.path[0]
                e = pts[-1]
                p.drawEllipse(e, 12.0, 12.0)
                way = ('up' if end[1] > first[1] else 'down') if (end[0], end[2]) == (first[0], first[2]) else 'out'
                p.setFont(QFont('DejaVu Sans', 11, QFont.Bold))
                p.drawText(QPointF(e.x() + 16, e.y() - 14), 'leak exits %s (%d cells)' % (way, len(trace.path)))
            if space.start is not None:
                c = space.cell(space.start)
                s = to_screen(c[0], c[2])
                r = 7
                p.setPen(QPen(QColor(230, 30, 40), 3))
                p.drawLine(QPointF(s.x() - r, s.y() - r), QPointF(s.x() + r, s.y() + r))
                p.drawLine(QPointF(s.x() - r, s.y() + r), QPointF(s.x() + r, s.y() - r))
        if trace is not None and trace.leak:
            p.setFont(QFont('DejaVu Sans', 28, QFont.Bold))
            p.setPen(QColor(230, 30, 40))
            p.drawText(self.rect().adjusted(0, 12, 0, 0), Qt.AlignHCenter | Qt.AlignTop,
                       'LEAK: the PlayerStart reaches the void')
        p.end()


class Window(QMainWindow):
    def __init__(self, path=None):
        super().__init__()
        self.setWindowTitle('Inside / outside')
        self.trace = None
        self.data = None
        root = QWidget()
        layout = QVBoxLayout(root)
        bar = QHBoxLayout()
        self.path_edit = QLineEdit()
        self.path_edit.setReadOnly(True)
        self.path_edit.setPlaceholderText('No map loaded')
        browse = QPushButton('Browse...')
        browse.clicked.connect(self.browse)
        self.trace_button = QPushButton('Trace')
        self.trace_button.clicked.connect(self.start)
        self.stop_button = QPushButton('Stop')
        self.stop_button.clicked.connect(self.halt)
        self.slow_box = QCheckBox('Slow')
        self.slow_box.setChecked(True)
        for w in (browse, self.path_edit, self.trace_button, self.stop_button, self.slow_box):
            bar.addWidget(w)
        layout.addLayout(bar)
        height = QHBoxLayout()
        height.addWidget(QLabel('Height'))
        self.slider = QSlider(Qt.Horizontal)
        self.slider.valueChanged.connect(lambda v: (self.height_label.setText('y = %d' % v), self.canvas.update()))
        self.height_label = QLabel('y = 0')
        self.height_label.setMinimumWidth(70)
        height.addWidget(self.slider)
        height.addWidget(self.height_label)
        layout.addLayout(height)
        self.canvas = Canvas(self)
        layout.addWidget(self.canvas, 1)
        self.legend = QLabel(self._legend())
        layout.addWidget(self.legend)
        self.status = QLabel('Browse for a map, then Trace.')
        layout.addWidget(self.status)
        self.setCentralWidget(root)
        self.resize(1100, 860)
        self.timer = QTimer(self)
        self.timer.timeout.connect(self.tick)
        self.timer.start(33)
        if path:
            self.load(path)

    @staticmethod
    def _legend():
        def chip(rgb, text):
            return ('<span style="background:rgb(%d,%d,%d)">&nbsp;&nbsp;&nbsp;&nbsp;</span>&nbsp;%s&nbsp;&nbsp;&nbsp;'
                    % (rgb + (text,)))
        return (chip(C['solid'], 'solid') + chip(C['current'], 'brush being traced') + chip(C['outside'], 'outside')
                + chip(C['outside_front'], 'outside wavefront') + chip(C['inside'], 'inside')
                + chip(C['inside_front'], 'inside wavefront / edge') + chip(io.COLOURS['outdoor'], 'standable outside')
                + chip(io.COLOURS['sealed'], 'sealed') + chip(C['glass'], 'glass')
                + chip((230, 30, 40), 'PlayerStart, leak path'))

    def browse(self):
        start = os.path.join(os.path.dirname(HERE), 'maps')
        path, _ = QFileDialog.getOpenFileName(self, 'Load a map', start, 'Maps (*.json)')
        if path:
            self.load(path)

    def load(self, path):
        self.halt()
        with open(path) as handle:
            self.data = json.load(handle)
        self.path_edit.setText(path)
        brushes = self.data.get('brushes') or []
        if brushes:
            lo = min(io.bounds(b)[0][1] for b in brushes)
            hi = max(io.bounds(b)[1][1] for b in brushes)
            self.slider.setRange(int(lo), int(hi))
            start = next((t.get('pos') for t in self.data.get('things') or [] if t.get('type') == 'playerstart'), None)
            self.slider.setValue(int(start[1]) if start else int((lo + hi) / 2))
        self.trace = None
        self.status.setText('%s: %d brushes. Press Trace.' % (os.path.basename(path), len(brushes)))
        self.canvas.update()

    def start(self):
        if self.data is None:
            self.browse()
            if self.data is None:
                return
        self.halt()
        self.trace = Trace(self.data, self.slow_box.isChecked)
        self.trace.thread.start()

    def halt(self):
        if self.trace is not None and not self.trace.done:
            self.trace.stop = True
            self.trace.thread.join(timeout=5)

    def tick(self):
        t = self.trace
        if t is None:
            return
        text = t.stage if not t.error else 'Error: ' + t.error
        if t.leak and 'LEAK' not in text:
            text += '   LEAK'
        self.status.setText(text)
        self.canvas.update()

    def render(self):
        """The plan slice at the slider's height, as it stands now."""
        t = self.trace
        if t is None or t.space is None or t.space.air is None:
            return None
        space = t.space
        y = self.slider.value()
        if t.done and space.inside is not None and space.near_inside is not None:
            return io.plan(space, y)
        k = min(max(int(math.floor(y / io.CELL)) - space.origin[1], 0), space.dims[1] - 1)
        air = space.air[:, k, :]
        img = np.empty(air.shape + (3,), dtype=np.uint8)
        img[:] = C['unknown']
        img[~air] = C['solid']
        if t.current is not None:
            lo, hi = t.current
            if lo[1] <= y <= hi[1]:
                sl = space.touching(lo, hi)
                img[sl[0], sl[2]] = C['current']
        for lo, hi in space.glass:
            if lo[1] <= y <= hi[1]:
                sl = space.touching(lo, hi)
                img[sl[0], sl[2]] = C['glass']
        for name, dist, body, front in (('out', t.dist_out, 'outside', 'outside_front'),
                                        ('in', t.dist_in, 'inside', 'inside_front')):
            if dist is None:
                continue
            d = dist[:, k, :]
            reached = d >= 0
            img[reached] = C[body]
            if t.active == name:
                img[reached & (d >= t.step - 2)] = C[front]
        return np.ascontiguousarray(np.flip(img.transpose(1, 0, 2), axis=0))


def main(argv):
    app = QApplication.instance() or QApplication(argv[:1])
    window = Window(argv[1] if len(argv) > 1 else None)
    window.show()
    return app.exec_()


if __name__ == '__main__':
    sys.exit(main(sys.argv))
