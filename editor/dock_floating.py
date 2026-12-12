"""Floating panels stay floating; Shift docks them.

Qt docks a dragged panel wherever it is let go over a dock area, and Fio's
window is dock areas from edge to edge (it has no central widget): a panel
that was meant to float snapped back into the layout on nearly every drop,
and a floating one docked itself again the moment it was moved across the
window.

Here a panel that is being dragged, or floats, may dock only while **Shift**
is held: without it the panel goes, and stays, where it is put; with it Qt
shows where it would dock, as always, and docks it there on release. A
double click on a floating panel's title bar puts it back where it was
docked (Qt's own). Everything else that docks a panel -- a saved layout,
Reset Layout, the hierarchy collapsing -- is unchanged.

Qt asks a dock's ``allowedAreas`` on every mouse move of a drag, so the rule
is that property: set from the dock's own move events (which come first),
and given back a moment after the panel stops moving, because Qt also
refuses to dock a panel with no allowed area when its float button or its
title bar is used, or when the editor docks it itself.
"""

from PyQt5.QtCore import QEvent, QObject, Qt, QTimer
from PyQt5.QtWidgets import QApplication, QDockWidget

#: The key that lets a dragged or floating panel dock.
DOCK_MODIFIER = Qt.ShiftModifier

HINT = ("Floating — hold Shift while dragging to dock it; "
        "double-click its title bar to put it back")


class FloatingDockGuard(QObject):
    """Keeps every dock of one main window to the Shift-to-dock rule."""

    #: How long after a floating panel last moved it may be docked again by
    #: something other than a drag (its float button, a double click on its
    #: title bar, the editor itself): Qt refuses all of those too while the
    #: panel is allowed no area.
    SETTLE_MS = 200

    def __init__(self, window):
        super().__init__(window)
        self.window = window
        self._guarded = {}
        self._hinted = False
        self._settle = QTimer(self)
        self._settle.setSingleShot(True)
        self._settle.setInterval(self.SETTLE_MS)
        self._settle.timeout.connect(self.release)
        self.adopt()

    def adopt(self):
        """Guard the window's docks, including any made since last time."""
        for dock in self.window.findChildren(QDockWidget):
            if id(dock) not in self._guarded:
                self._guarded[id(dock)] = dock
                dock.destroyed.connect(
                    lambda _=None, key=id(dock): self._guarded.pop(key, None))
                dock.installEventFilter(self)
                dock.topLevelChanged.connect(
                    lambda floating, d=dock: self._floated(d, floating))
            self.allow(dock)

    @staticmethod
    def allow(dock):
        """*dock* may dock anywhere (it is not being dragged)."""
        if dock.allowedAreas() != Qt.AllDockWidgetAreas:
            dock.setAllowedAreas(Qt.AllDockWidgetAreas)

    def release(self):
        """No panel is moving any more: each may be docked again."""
        for dock in list(self._guarded.values()):
            self.allow(dock)

    @staticmethod
    def may_dock(dock, modifiers=None):
        """Whether *dock*, being moved, may dock where it is let go."""
        if not dock.isFloating():
            return True         # docked: Qt floats it as the drag starts
        if modifiers is None:
            modifiers = QApplication.keyboardModifiers()
        return bool(modifiers & DOCK_MODIFIER)

    def moving(self, dock, modifiers=None):
        """*dock* moved (a drag, most likely): settle where it may dock
        before Qt asks, and let go of that once it has stopped."""
        wanted = (Qt.AllDockWidgetAreas if self.may_dock(dock, modifiers)
                  else Qt.NoDockWidgetArea)
        if dock.allowedAreas() != wanted:
            dock.setAllowedAreas(wanted)
        self._settle.start()

    def _floated(self, dock, floating):
        if floating:
            self.moving(dock)   # floated by a drag that is still going on
        else:
            self.allow(dock)
        # Said once, the first time a panel is floated in a window that is
        # up (a saved layout restoring a floating panel says nothing).
        if floating and not self._hinted and self.window.isVisible():
            self._hinted = True
            toast = getattr(self.window, 'show_toast', None)
            if toast is not None:
                toast(HINT, level='info')

    def eventFilter(self, watched, event):
        if not isinstance(watched, QDockWidget):
            return False
        kind = event.type()
        if kind == QEvent.Move:
            # A drag moves the panel before Qt asks where it may dock.
            self.moving(watched)
        elif kind in (QEvent.MouseButtonDblClick, QEvent.NonClientAreaMouseButtonDblClick):
            # A double click on the title bar puts the panel back: allowed
            # before Qt acts on it.
            self._settle.stop()
            self.allow(watched)
        return False
