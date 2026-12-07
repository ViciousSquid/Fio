"""The Renderer boxes: the bottom bar's and Settings > Display > Renderer.

Both list every renderer the registry holds -- Classic and HD_High, then any
renderer added later (a package in engine/renderer that declares itself, or a
plugin's ``register_renderer``) -- by the names in ``engine.hd_graphics``.
They are filled again each time they open, so a renderer registered after
the window was built is there to choose. Choosing one switches to it at once
(``MainWindow.set_renderer_from_bar``); one that cannot start or draw leaves
the current renderer drawing.
"""

from PyQt5.QtWidgets import QComboBox

from engine import hd_graphics


def renderer_choices():
    """``(name, label)`` for every renderer a person can choose; just the
    built-in ones if the registry cannot be read."""
    try:
        names = hd_graphics.renderer_names()
    except Exception:
        names = list(hd_graphics.RENDERERS)
    choices = []
    for name in names:
        try:
            label = hd_graphics.renderer_label(name)
        except Exception:
            label = name
        choices.append((name, label or name))
    return choices


def fill_renderer_box(box, labelled=False):
    """Fill *box* with :func:`renderer_choices` (each item's data is its
    name; its text the name, or with *labelled* its description), keeping
    the current choice. Leaves it alone when the list has not changed.
    Returns whether it changed."""
    choices = renderer_choices()
    wanted = [(label if labelled else name, name) for name, label in choices]
    have = [(box.itemText(i), box.itemData(i)) for i in range(box.count())]
    if wanted == have:
        return False
    current = box.currentData()
    blocked = box.blockSignals(True)
    try:
        box.clear()
        for text, name in wanted:
            box.addItem(text, name)
        box.setCurrentIndex(max(0, box.findData(current)))
    finally:
        box.blockSignals(blocked)
    return True


class RendererComboBox(QComboBox):
    """A Renderer box that lists the renderers registered when it opens."""

    def __init__(self, parent=None, labelled=False, on_refilled=None):
        super().__init__(parent)
        self._labelled = labelled
        self._on_refilled = on_refilled
        fill_renderer_box(self, labelled)

    def refill(self):
        """List the registered renderers again; returns whether that changed."""
        try:
            changed = fill_renderer_box(self, self._labelled)
        except Exception as exc:
            print(f"[Renderer] could not list the renderers: {exc}")
            return False
        if changed and self._on_refilled is not None:
            self._on_refilled(self)
        return changed

    def showPopup(self):
        self.refill()
        super().showPopup()
