"""The terrain brush: the one place its tool, size, intensity and feather live.

The 3D view owns one :class:`TerrainBrushSettings` (``view.terrain_brush``).
The sculpt and stamp code reads it through the view's ``terrain_sculpt_*``
attributes, the brush bar across the top of the 3D view edits it, and the
Terrain Editor only picks the tool. Every change emits :attr:`changed`, so
whatever shows the values (the bar) follows edits made anywhere else (the
``[`` / ``]`` shortcuts, tests, the panel's tool buttons).
"""

from PyQt5.QtCore import QObject, pyqtSignal

#: Brush size is the visible diameter in world units (the sculpt and stamp
#: APIs take the radius: half of it).
SIZE_RANGE = (8, 512)
DEFAULT_SIZE = 64
#: Sculpt strength: height added per dab (Raise/Lower), or how hard Flatten
#: and Smooth pull (strength / 20, capped at 1).
STRENGTH_RANGE = (1, 200)
DEFAULT_STRENGTH = 20
DEFAULT_OPACITY = 1.0
DEFAULT_FEATHER = 0.25

#: Each ``[`` / ``]`` scales the size by this much.
SIZE_STEP = 1.25

SCULPT_TOOLS = ('raise', 'lower', 'flatten', 'smooth')
TOOL_NAMES = {
    'raise': "Raise", 'lower': "Lower", 'flatten': "Flatten",
    'smooth': "Smooth", 'stamp': "Stamp",
}


def _clamp(value, lo, hi):
    return max(lo, min(hi, value))


class TerrainBrushSettings(QObject):
    """Tool, size, sculpt strength, stamp opacity and stamp feather."""

    changed = pyqtSignal()
    #: The view's terrain brush was switched on (True) or off (False).
    active_changed = pyqtSignal(bool)

    def __init__(self, parent=None):
        super().__init__(parent)
        self.tool = 'raise'
        #: The sculpt tool to go back to from Stamp.
        self.sculpt_tool = 'raise'
        self.size = float(DEFAULT_SIZE)
        self.strength = float(DEFAULT_STRENGTH)
        self.opacity = float(DEFAULT_OPACITY)
        self.feather = float(DEFAULT_FEATHER)

    # -- reading -----------------------------------------------------------

    @property
    def radius(self):
        """World-space radius: half the visible diameter."""
        return self.size * 0.5

    @property
    def is_stamp(self):
        return self.tool == 'stamp'

    def intensity(self):
        """The active tool's intensity, 0..1 of its slider's range."""
        if self.is_stamp:
            return self.opacity
        lo, hi = STRENGTH_RANGE
        return (self.strength - lo) / float(hi - lo)

    # -- writing -----------------------------------------------------------

    def update(self, **values):
        """Set any of tool/size/strength/opacity/feather; emits once if
        anything changed."""
        dirty = False
        for name, value in values.items():
            if name not in ('tool', 'size', 'strength', 'opacity', 'feather'):
                raise AttributeError(name)
            if name != 'tool':
                value = float(value)
            if getattr(self, name) != value:
                setattr(self, name, value)
                dirty = True
            if name == 'tool' and value in SCULPT_TOOLS:
                self.sculpt_tool = value
        if dirty:
            self.changed.emit()
        return dirty

    def set_tool(self, tool):
        return self.update(tool=str(tool))

    def toggle_stamp(self):
        """Sculpt -> Stamp, or Stamp -> the sculpt tool used last."""
        return self.set_tool(self.sculpt_tool if self.is_stamp else 'stamp')

    def set_size(self, size):
        return self.update(size=_clamp(float(size), *SIZE_RANGE))

    def set_radius(self, radius):
        """Raw radius, as the view's ``terrain_sculpt_radius`` is set."""
        return self.update(size=float(radius) * 2.0)

    def set_strength(self, strength):
        return self.update(strength=float(strength))

    def set_opacity(self, opacity):
        return self.update(opacity=_clamp(float(opacity), 0.0, 1.0))

    def set_feather(self, feather):
        return self.update(feather=_clamp(float(feather), 0.0, 1.0))

    def nudge_size(self, direction):
        """``]`` (direction > 0) grows the brush a step, ``[`` shrinks it."""
        size = self.size * SIZE_STEP if direction > 0 else self.size / SIZE_STEP
        return self.set_size(round(size))

    def nudge_intensity(self, direction):
        """Shift+``]`` / Shift+``[``: the active tool's intensity by a tenth
        of its range (sculpt strength, or stamp opacity)."""
        sign = 1 if direction > 0 else -1
        if self.is_stamp:
            return self.set_opacity(round(self.opacity + 0.1 * sign, 2))
        lo, hi = STRENGTH_RANGE
        step = max(1, round(self.strength * 0.25)) if sign > 0 else \
            max(1, round(self.strength * 0.2))
        return self.set_strength(_clamp(self.strength + sign * step, lo, hi))
