"""The game view's cutscene images: drawn with ``QPainter`` over the scene,
under the cutscene's message lines.

Each image is opened through :func:`engine.cutscene_images.cutscene_image_bytes`,
which asks the assets rule again before reading the file; a refused or
unreadable image is skipped (and not asked again for this cutscene).
"""

from __future__ import annotations

from .cutscene_images import cutscene_image_bytes, image_rect


class CutsceneImageOverlay:
    def __init__(self):
        self._cache = {}            # image -> QImage, or None when refused
        self._cutscene = None

    def paint(self, painter, runtime, width, height):
        visible = runtime.visible_images if runtime is not None else ()
        state = runtime.state if runtime is not None else None
        cutscene = id(state) if state is not None else None
        if cutscene != self._cutscene:  # a new cutscene: files may have changed
            self._cutscene = cutscene
            self._cache.clear()
        if not visible:
            return
        from PyQt5.QtCore import QRectF
        from PyQt5.QtGui import QColor, QImage, QPainter
        root = runtime.image_root()
        package = getattr(runtime.logic, 'package', None)
        painter.save()
        try:
            painter.setRenderHint(QPainter.SmoothPixmapTransform, True)
            for image, placement, size, opacity in visible:
                if image not in self._cache:
                    data = cutscene_image_bytes(image, root, package)
                    qimage = QImage()
                    if data is None or not qimage.loadFromData(data):
                        qimage = None
                    self._cache[image] = qimage
                qimage = self._cache[image]
                if qimage is None or qimage.isNull():
                    continue
                painter.setOpacity(max(0.0, min(1.0, float(opacity))))
                if placement == 'fullscreen':
                    painter.fillRect(0, 0, width, height, QColor(0, 0, 0))
                x, y, w, h = image_rect(placement, size, qimage.width(),
                                        qimage.height(), width, height)
                painter.drawImage(QRectF(x, y, w, h), qimage)
        finally:
            painter.restore()
