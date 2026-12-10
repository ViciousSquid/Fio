"""The 3D view's HUD and screen overlays, delegated from QtGameView.

Draws the play HUD (health, armour, ammo, items, keys, the split-screen
variant), the death and level-complete screens, the underwater tint, the FPS
and sprite counters and the render menu, with the fonts and cached pixmaps
they need. QtGameView calls these from its frame, with the frame's QPainter.
"""

import atexit
from engine.asset_archives import asset_exists, asset_listdir
from engine.asset_qt import add_application_font, load_pixmap
import contextlib
import io
import time
import zipfile
import weakref
import os
import sys
import math
import re
from collections import deque
import numpy as np
import ctypes
from typing import Optional
from PyQt5 import sip
from PyQt5.QtWidgets import QOpenGLWidget, QApplication, QLineEdit
from PyQt5.QtCore import Qt, QTimer, QPoint, QPointF, QRect, QRectF, QEvent, QThread, pyqtSignal
from PyQt5.QtGui import QOpenGLContext, QPainter, QColor, QFont, QCursor, QPen, QBrush, QKeySequence, QPixmap, QSurfaceFormat, QFontMetrics, QImage, QLinearGradient, QFontDatabase, QPainterPath, QConicalGradient, QStaticText, QTransform
import OpenGL.GL as gl
from OpenGL.GL.shaders import compileProgram, compileShader
import glm
from engine.camera import Camera
from editor.things import (
    Thing, Light, PlayerStart, Monster, Prop, Speaker,
    LogicGate, LogicRelay, LogicTimer, LevelChanger, Portal
)
from engine.sdl_runtime import init_input as init_sdl_input
from engine.player import Player
from engine.renderer import DEFAULT_RENDERER, available_renderers, create_renderer
from editor.selection_overlay import describe_selection
_HUD_FONT_FILES = {
    1: "Rushfordclean-rgz89.otf",
    2: "O.K.Retro.otf",
    3: "HornetDisplay-Regular.ttf",
    4: "LCDAT&TPhoneTimeDate.ttf",
}
_HUD_FONT_FALLBACKS = {
    1: "Rushford Clean",
    2: "O.K. Retro",
    3: "HornetDisplay",
    4: "LCD AT&T Phone Time/Date",
}
from engine import brush_geometry, brush_placement
from editor import component_edit
from engine.threaded_game_state import ThreadedGameState, RenderState
from engine.view_distance import ViewDistance
from engine.glasses import (
    DEFAULT_GLASSES, DEFAULT_SPRITE_KEY, GLASSES_STYLES, GLASSES_SUBFOLDER,
    glasses_sprite_key, normalize_glasses,
)
from engine.logic_thread import LogicThread
from engine.constants import RENDER_MODE_LIT, RENDER_MODE_UNLIT, RENDER_MODE_WIREFRAME, RENDER_MODE_VERTEX
from editor.debug_console import CommandInput, DebugConsole, debug_log
from .sysmon import SysMon
from .view_audio import ViewAudio
from .terrain_frame import frustum_planes
from .overlay_geometry import (
    collision_wireframes, connection_segments, face_highlight_triangles)
from .floating_windows import CallbackWindow, WindowManager
import pygame
import ctypes
import os
GL_GPU_MEM_INFO_TOTAL_AVAILABLE_MEM_NVX = 0x9048
GL_GPU_MEM_INFO_CURRENT_AVAILABLE_MEM_NVX = 0x9049
GL_GPU_MEM_INFO_DEDICATED_VIDMEM_NVX = 0x9047
GL_TEXTURE_FREE_MEMORY_ATI = 0x87FC
GL_RENDERBUFFER_FREE_MEMORY_ATI = 0x87FD



#: Play's opening hint: (key, what it does), drawn as keycaps.
PLAY_MODE_KEYS = (('ESC', 'Pause'), ('F1', 'Fullscreen'))
#: Where the hint goes: settings.ini ``[Display] prompt``.
PROMPT_PLACES = ('top', 'bottom', 'off')
DEFAULT_PROMPT_PLACE = 'top'


def prompt_place(config):
    """``[Display] prompt``: ``top`` (the default) puts Play's key hint
    right at the top of the view, ``bottom`` at the very bottom, ``off``
    shows none. Anything else reads as the default."""
    try:
        value = str(config.get('Display', 'prompt', fallback=DEFAULT_PROMPT_PLACE))
    except Exception:
        value = DEFAULT_PROMPT_PLACE
    value = value.strip().lower()
    return value if value in PROMPT_PLACES else DEFAULT_PROMPT_PLACE

#: A HUD message that names a key first -- ``[E] Open`` -- is drawn as that
#: key's keycap with what it does beside it (ViewHud._draw_key_prompt).
KEY_PROMPT = re.compile(r'^\s*\[([^\]]{1,8})\]\s*(.*)$', re.S)
#: In a shown logic_timer's screen_text: the sky cycle's current stage.
SCREEN_TIMER_TIME_OF_DAY = '{time_of_day}'


class ViewHud:
    #: The key prompt ("[E] Open"): seconds to fade in and to fade out, and
    #: how far down the view its row is centred.
    KEY_PROMPT_FADE_IN = 0.15
    KEY_PROMPT_FADE_OUT = 0.3
    KEY_PROMPT_HEIGHT = 0.80
    #: A key tip (the ``tip`` command, "[F11] Toggle Renderer"): drawn as the
    #: key prompt, for this many seconds, fading in and out over these.
    KEY_TIP_SECONDS = 6.0
    KEY_TIP_FADE = 0.6
    #: A logic_timer shown on screen (show_on_screen): its time since it
    #: started, top left, faded in and out over SCREEN_TIMER_FADE seconds
    #: as it is shown and hidden (by property or I/O). Each time
    #: it fires it swells to SCREEN_TIMER_PULSE times its size over
    #: SCREEN_TIMER_RISE seconds and eases back over SCREEN_TIMER_FALL,
    #: counting all the while.
    SCREEN_TIMER_FADE = 1.0
    SCREEN_TIMER_PULSE = 1.6
    SCREEN_TIMER_RISE = 0.12
    SCREEN_TIMER_FALL = 0.5
    #: The weapon-slot flash: seconds to fade in, to hold, and to fade out.
    WEAPON_SWITCH_FADE_IN = 0.08
    WEAPON_SWITCH_HOLD = 0.35
    WEAPON_SWITCH_FADE_OUT = 0.15
    #: The bottom-right HUD icons: their size, the gap between the item icon
    #: and the keys, and how far each further key steps left (keys overlap).
    HUD_CORNER_ICON = 100
    HUD_CORNER_GAP = 15
    HUD_KEY_STEP = 40

    def __init__(self, view):
        self.view = view
        #: (text, font key) -> (QStaticText, ascent): text laid out once and
        #: drawn from then on without shaping it again (see _text).
        self._static_texts = {}
        #: (style, status font key, viewport height) -> the count fonts and
        #: metrics _draw_hud used to build on every frame.
        self._count_fonts = {}

    #: Laid-out strings kept at most; the HUD's counts and prompts are few.
    STATIC_TEXT_LIMIT = 512

    def _draw_console_pick_label(self, painter, viewport_width):
        """What the console's ``pick`` selected, at the top of the view while
        the world waits frozen: its name and its UUID (the commands it takes
        are not drawn over the view)."""
        name, uuid, _commands = self.view.console_pick_label
        title = QFont("Fio UI", 22)              # the HUD's own face, Fio UI
        title.setBold(True)
        msg = self.view._hud_msg_font
        lines = ((title, str(name)),
                 (msg, f"UUID {uuid or '(none)'}"))
        # Stacked by each font's own line spacing, so no line runs into the
        # next whatever the fonts' sizes; a line wider than the view is cut
        # short with an ellipsis rather than run off it.
        y = 52
        previous = None
        for font, text in lines:
            metrics = QFontMetrics(font)
            if previous is not None:
                y += previous.descent() + max(previous.leading(), 2) + metrics.ascent()
            previous = metrics
            text = metrics.elidedText(text, Qt.ElideRight, max(40, viewport_width - 24))
            width = metrics.horizontalAdvance(text)
            x = viewport_width // 2 - width // 2
            painter.setFont(font)
            painter.setPen(self.view._hud_shadow_pen)
            painter.drawText(x + 2, y + 2, text)
            painter.setPen(self.view._hud_grey_pen)
            painter.drawText(x, y, text)
        # Where it ends, for overlays that would sit under it.
        self.view.console_pick_label_bottom = y + previous.descent() + 2

    def _text(self, painter, x, baseline, text):
        """``painter.drawText(x, baseline, text)``, from text laid out once.

        Every HUD string (the counts, the FPS counter, prompts) used to be
        shaped again on each frame although it seldom changes; on the GL paint
        engine that was most of the overlay's cost. A QStaticText keeps the
        layout; it is drawn with the painter's current pen, from its top-left
        corner, so the baseline is moved up by the font's ascent.
        """
        font = painter.font()
        key = (text, font.key())
        entry = self._static_texts.get(key)
        if entry is None:
            static = QStaticText(text)
            static.setTextFormat(Qt.PlainText)
            static.setPerformanceHint(QStaticText.AggressiveCaching)
            static.prepare(QTransform(), font)
            entry = (static, QFontMetrics(font).ascent())
            if len(self._static_texts) >= self.STATIC_TEXT_LIMIT:
                self._static_texts.pop(next(iter(self._static_texts)))
            self._static_texts[key] = entry
        painter.drawStaticText(QPointF(x, baseline - entry[1]), entry[0])

    def _count_fonts_for(self, style, viewport_height):
        """``(health font, its metrics, ammo font, ammo ascent)`` for *style*
        at *viewport_height*: made once, not on every frame."""
        status = self.view._hud_status_font
        key = (style, status.key(), viewport_height)
        fonts = self._count_fonts.get(key)
        if fonts is None:
            health_font = QFont(status)
            health_font.setPointSize(self._hud_health_point_size(style, viewport_height))
            ammo_font = QFont(health_font) if style == 3 else QFont(status)
            ammo_font.setPointSize(
                24 if style == 3 else max(22, min(36, int(viewport_height * 0.045))))
            fonts = (health_font, QFontMetrics(health_font), ammo_font,
                     QFontMetrics(ammo_font).ascent())
            if len(self._count_fonts) >= 32:
                self._count_fonts.clear()
            self._count_fonts[key] = fonts
        return fonts

    @staticmethod
    def _hud_count_baseline(metrics, text, bottom):
        """Baseline that sets the health count's digits just above *bottom*.

        The digits' own ink is measured, not the font's descent: digits end
        at the baseline, so a baseline raised by the (large) descent of the
        HUD font left a band of empty screen under the numbers. A small
        margin, in proportion to the view, keeps them off the very edge.
        """
        ink_bottom = metrics.tightBoundingRect(text).bottom()
        margin = max(4, int(bottom * 0.012))
        return bottom - margin - max(0, ink_bottom)

    def _load_hud_font_families(self):
        """Load the bundled HUD fonts once and remember their Qt families."""
        fonts_dir = os.path.join(os.getcwd(), "assets", "fonts")
        self.view._hud_font_families = {}
        self.view._hud_font_available = {}
        for style, filename in _HUD_FONT_FILES.items():
            family = _HUD_FONT_FALLBACKS[style]
            available = False
            try:
                path = os.path.join(fonts_dir, filename)
                if asset_exists(path):
                    font_id = add_application_font(path)
                    if font_id >= 0:
                        families = QFontDatabase.applicationFontFamilies(font_id)
                        if families:
                            family = families[0]
                            available = True
            except OSError:
                pass
            self.view._hud_font_families[style] = family
            self.view._hud_font_available[style] = available

    def _resolve_hud_font_family(self, selector):
        """Resolve a known font or a safe font filename under assets/fonts."""
        selector = str(selector or "").strip().strip('"').strip("'")
        if not selector:
            return None
        needle = selector.lower()
        for style, family in self.view._hud_font_families.items():
            filename = _HUD_FONT_FILES[style]
            stem = os.path.splitext(filename)[0]
            if needle in (filename.lower(), stem.lower(), family.lower()):
                return family

        basename = os.path.basename(selector)
        if basename != selector or not basename.lower().endswith((".ttf", ".otf")):
            return None
        path = os.path.join(os.getcwd(), "assets", "fonts", basename)
        try:
            if asset_exists(path):
                font_id = add_application_font(path)
                if font_id >= 0:
                    families = QFontDatabase.applicationFontFamilies(font_id)
                    if families:
                        return families[0]
        except OSError:
            pass
        return None

    def _current_hud_font_family(self):
        return self.view._hud_font_override or self.view._hud_font_families.get(
            self.view._hud_style, self.view._hud_font_families.get(1, "Rushford Clean")
        )

    def _refresh_hud_status_font(self):
        self.view._hud_status_font = QFont(self._current_hud_font_family(), 56)

    def _reload_hud_settings(self):
        """Reload persistent HUD settings and reset runtime-only HUD style."""
        config = self.view.editor.config
        try:
            opacity = float(config.get("Display", "hudopacity", fallback="100"))
        except (AttributeError, TypeError, ValueError):
            opacity = 100.0
        if not math.isfinite(opacity):
            opacity = 100.0
        opacity = max(0.0, min(100.0, opacity))

        try:
            fade = config.getboolean("Display", "hudfade", fallback=True)
        except (AttributeError, TypeError, ValueError):
            fade = True

        # HUD style/font are deliberately runtime-only.  A Play start or
        # settings reload returns to the normal Rushford style rather than
        # resurrecting a previous console command from settings.ini.
        self.view._hud_prompt_place = prompt_place(config)
        self.view._hud_style = 1
        self.view._hud_opacity = opacity
        self.view._hud_fade_enabled = fade
        self.view._hud_font_override = None
        self.view._hud_runtime_visible = None

        self._refresh_hud_status_font()
        logic_thread = self.view.logic_thread
        if logic_thread is not None:
            logic_thread.render_runtime.set_hud_fade_enabled(self.view._hud_fade_enabled)

    def set_hud_style(self, style, font_name=None):
        """Apply a HUD style immediately for the current runtime session."""
        try:
            style = int(style)
        except (TypeError, ValueError):
            return False
        if style not in (0, 1, 2, 3, 4):
            return False

        font_override = None
        if style == 4 and font_name:
            font_override = self._resolve_hud_font_family(font_name)
            if font_override is None:
                return False

        self.view._hud_style = style
        self.view._hud_font_override = font_override
        self.view._hud_runtime_visible = style != 0
        self._refresh_hud_status_font()
        self.view.update()
        return True

    def set_hud_opacity(self, opacity):
        """Apply HUD opacity immediately; valid range is 0..100 inclusive."""
        try:
            opacity = float(opacity)
        except (TypeError, ValueError):
            return False
        if not math.isfinite(opacity) or not 0.0 <= opacity <= 100.0:
            return False
        self.view._hud_opacity = opacity
        self.view.update()
        return True

    def set_hud_fade_enabled(self, enabled):
        """Enable/disable the damage-driven health HUD fade immediately."""
        self.view._hud_fade_enabled = bool(enabled)
        logic_thread = self.view.logic_thread
        if logic_thread is not None:
            logic_thread.render_runtime.set_hud_fade_enabled(self.view._hud_fade_enabled)
        self.view.update()
        return True

    def _load_health_font(self):
        """Return the fixed Rushford font used by message-3."""
        return QFont(self.view._hud_font_families.get(1, "Rushford Clean"), 56)

    def _init_hud_caches(self):
        self.view._hud_font = QFont("Fio UI", 11)
        self.view._hud_font.setBold(True)
        self.view._hud_msg_font = QFont("Fio UI", 14)
        self.view._hud_msg_font.setBold(True)
        self.view._fps_font = QFont("Fio UI", 10)
        self.view._sprites_font = QFont("Fio UI", 10)
        self.view._sprites_font.setBold(True)
        self.view._death_title_font = QFont("Fio UI", 64, QFont.Bold)
        self.view._death_sub_font = QFont("Fio UI", 18)
        self._load_hud_font_families()
        self.view._hud_style = 1
        self.view._hud_opacity = 100.0
        self.view._hud_fade_enabled = True
        self.view._hud_font_override = None
        self.view._hud_runtime_visible = None
        self.view._hud_health_font = self._load_health_font()
        self.view._hud_status_font = QFont(
            self.view._hud_font_families.get(1, "Rushford Clean"), 56
        )
        self._reload_hud_settings()
        self.view._face_mode_font_top = QFont("Fio UI", 14, QFont.Bold)
        self.view._face_mode_font_bot = QFont("Fio UI", 10, QFont.Bold)

        self.view._hud_health_orange = QColor(179, 75, 0)
        self.view._hud_ammo_green = QColor("#0b4519")
        self.view._hud_count_shadow_pen = QPen(QColor(0, 0, 0, 85))
        self.view._hud_white_pen = QPen(QColor(255, 255, 255))
        self.view._hud_black_pen = QPen(QColor(0, 0, 0))
        self.view._hud_grey_pen = QPen(QColor(200, 200, 200))
        self.view._hud_shadow_pen = QPen(QColor(0, 0, 0))
        self.view._hud_pink_pen = QPen(QColor(255, 105, 180))
        self.view._hud_fps_bg_brush = QBrush(QColor(0, 0, 0, 128))
        self.view._hud_sprites_bg_brush = QBrush(QColor(0, 0, 0, 128))
        self.view._face_mode_box_brush = QBrush(QColor(0, 0, 0, 180))
        self.view._face_mode_pen = QPen(QColor(255, 255, 255))

        self.view._face_mode_top_width = QFontMetrics(self.view._face_mode_font_top).horizontalAdvance(
            "Select a FACE for texturing")
        self.view._face_mode_bot_width = QFontMetrics(self.view._face_mode_font_bot).horizontalAdvance(
            "Press ESC to cancel")
        self.view._cached_death_title_width = QFontMetrics(self.view._death_title_font).horizontalAdvance(
            "DIED")
        self.view._cached_death_sub_width = QFontMetrics(self.view._death_sub_font).horizontalAdvance(
            "Press Escape to return to the editor")

        self.view._cached_hud_message = None
        self.view._cached_hud_message_width = 0
        self.view._view_message_text = ""
        self.view._view_message_started_at = 0.0
        self.view._view_message_width = 0
        self.view._view_message_queue = deque()
        self.view._view_message2_text = ""
        self.view._view_message2_started_at = 0.0
        self.view._view_message2_width = 0
        self.view._view_message2_queue = deque()
        self.view._view_message3_text = ""
        self.view._view_message3_started_at = 0.0
        self.view._view_message3_width = 0
        self.view._view_message3_queue = deque()
        self.view._cached_gun_hud = {}          # (sprite path, height) -> scaled QPixmap
        self.view._cached_item_icons = {}   # (sprite path, size) -> scaled QPixmap
        self.view._cached_key_pixmaps = {}
        self.view._cached_key_size = 100
        self.view._cached_prompt_key = None
        self.view._cached_prompt_key_pixmap = None
        self.view._cached_prompt_key_loaded = False
        self.view._cached_prompt_key_size = 64

        self.view._key_fallback_cache = {
            'blue_key':   (QColor(50, 100, 200), QPen(QColor(40, 80, 160), 2), QBrush(QColor(50, 100, 200))),
            'red_key':    (QColor(200, 50, 50),   QPen(QColor(160, 40, 40), 2),   QBrush(QColor(200, 50, 50))),
            'yellow_key': (QColor(200, 200, 50),  QPen(QColor(160, 160, 40), 2),  QBrush(QColor(200, 200, 50))),
            'green_key':  (QColor(50, 200, 50),   QPen(QColor(40, 160, 40), 2),   QBrush(QColor(50, 200, 50))),
        }
        self.view._key_fallback_default = (QColor(150, 150, 150), QPen(QColor(120, 120, 120), 2), QBrush(QColor(150, 150, 150)))

    def _draw_underwater_overlay(self, painter, render_state):
        """Tint the view while the camera is below a water surface."""
        p1_under = getattr(self.view, '_cached_underwater', False)
        p2_under = getattr(self.view, '_cached_p2_underwater', False)
        if not p1_under and not p2_under:
            return
        splitscreen = (
            self.view.splitscreen_mode
            and render_state is not None
            and render_state.splitscreen_active
        )
        w, h = self.view.width(), self.view.height()
        if splitscreen:
            half = w // 2
            if p1_under:
                self._fill_underwater_rect(painter, 0, 0, half, h)
            if p2_under:
                self._fill_underwater_rect(painter, half, 0, half, h)
        elif p1_under:
            self._fill_underwater_rect(painter, 0, 0, w, h)

    def _fill_underwater_rect(self, painter, x, y, w, h):
        tint = getattr(self.view, '_cached_underwater_tint', None) or [0.0, 0.4, 0.6]
        r = int(max(0.0, min(1.0, tint[0])) * 255)
        g = int(max(0.0, min(1.0, tint[1])) * 255)
        b = int(max(0.0, min(1.0, tint[2])) * 255)
        # Slow "breathing" so the immersion feels alive rather than a static filter
        wobble = math.sin((time.perf_counter() - self.view.start_time) * 1.7) * 10.0
        grad = QLinearGradient(0, y, 0, y + h)
        grad.setColorAt(0.0, QColor(r, g, b, max(0, min(255, int(95 + wobble)))))
        grad.setColorAt(0.55, QColor(int(r * 0.6), int(g * 0.7), int(b * 0.75), 130))
        grad.setColorAt(1.0, QColor(int(r * 0.3), int(g * 0.4), int(b * 0.5), 165))
        painter.fillRect(x, y, w, h, QBrush(grad))

    #: Directional damage indicators: an arc at the very edge of the view, on
    #: the side a hit came from, with an arrow head pointing out at it. Never
    #: opaque: the game stays visible through them.
    DAMAGE_ARC_SPAN = 34.0        # degrees
    DAMAGE_ARC_OPACITY = 0.55     # at the hit; fades to nothing
    DAMAGE_ARC_RADIUS = 0.46      # of the view's shorter side: the arc's curve
    DAMAGE_ARC_WIDTH = 0.030
    DAMAGE_ARC_COLOUR = (225, 24, 24)

    @staticmethod
    def damage_bearing(view, player_pos, source):
        """Screen bearing of *source* from the player, radians clockwise from up.

        The horizontal offset is turned into view space; what lies ahead of
        the camera (-z) and what lies up the screen (+y) both count as "up".
        So one rule serves both cameras: in first person the offset has no
        height and "ahead" decides; looking straight down from overhead it
        has no depth and "up the screen" decides; a tilted overhead camera
        has both, and they agree. None when the source is on the player.
        """
        dx = float(source[0]) - float(player_pos[0])
        dz = float(source[2]) - float(player_pos[2])
        if dx * dx + dz * dz < 1.0:
            return None
        vx = view[0][0] * dx + view[2][0] * dz
        vy = view[0][1] * dx + view[2][1] * dz
        vz = view[0][2] * dx + view[2][2] * dz
        return math.atan2(vx, vy - vz)

    @staticmethod
    def damage_edge_point(bearing, width, height, margin):
        """Where a line from the view's middle along *bearing* meets its edge,
        *margin* pixels in: (x, y) from the middle, y down."""
        dx, dy = math.sin(bearing), -math.cos(bearing)
        half_w = max(1.0, width / 2.0 - margin)
        half_h = max(1.0, height / 2.0 - margin)
        reach = min(half_w / abs(dx) if abs(dx) > 1e-9 else math.inf,
                    half_h / abs(dy) if abs(dy) > 1e-9 else math.inf)
        return dx * reach, dy * reach

    def _draw_damage_indicators(self, painter, render_state,
                                viewport_width=None, viewport_height=None):
        marks = render_state.damage_marks if render_state is not None else ()
        if not marks or render_state.cinematic_camera_active:
            return
        if not self.view.editor.config.getboolean(
                'Display', 'damage_indicators', fallback=True):
            return
        width = viewport_width or self.view.width()
        height = viewport_height or self.view.height()
        side = min(width, height)
        radius = side * self.DAMAGE_ARC_RADIUS
        band = side * self.DAMAGE_ARC_WIDTH
        outer, inner = radius + band / 2.0, radius - band / 2.0
        span = self.DAMAGE_ARC_SPAN
        start = 90.0 - span / 2.0

        # The arc, pointing up, the tip of its arrow head at the origin; each
        # mark puts that on the edge of the view and turns it to its bearing.
        drop = outer + band * 1.15
        margin = max(3.0, band * 0.25)
        path = QPainterPath()
        ring = QRectF(-outer, drop - outer, 2 * outer, 2 * outer)
        hole = QRectF(-inner, drop - inner, 2 * inner, 2 * inner)
        path.arcMoveTo(ring, start)
        path.arcTo(ring, start, span)
        path.arcTo(hole, start + span, -span)
        path.closeSubpath()
        head = QPainterPath()
        head.moveTo(0.0, 0.0)
        head.lineTo(band * 0.95, band * 0.95)
        head.lineTo(-band * 0.95, band * 0.95)
        head.closeSubpath()

        red, green, blue = self.DAMAGE_ARC_COLOUR
        view = render_state.camera_view_matrix
        player_pos = render_state.player_pos
        painter.save()
        painter.setRenderHint(QPainter.Antialiasing, True)
        painter.setPen(Qt.NoPen)
        painter.translate(width / 2.0, height / 2.0)
        for x, y, z, strength in marks:
            bearing = self.damage_bearing(view, player_pos, (x, y, z))
            if bearing is None:
                continue
            # Full for the first half of its life, then fading out.
            alpha = self.DAMAGE_ARC_OPACITY * max(0.0, min(1.0, strength * 2.0))
            solid = QColor(red, green, blue, int(255 * alpha))
            clear = QColor(red, green, blue, 0)
            # Strongest in the middle of the arc, gone at its ends.
            sweep = QConicalGradient(0.0, drop, start)
            sweep.setColorAt(0.0, clear)
            sweep.setColorAt(span / 720.0, solid)
            sweep.setColorAt(span / 360.0, clear)
            sweep.setColorAt(1.0, clear)
            edge_x, edge_y = self.damage_edge_point(bearing, width, height, margin)
            painter.save()
            painter.translate(edge_x, edge_y)
            painter.rotate(math.degrees(bearing))
            painter.fillPath(path, QBrush(sweep))
            painter.fillPath(head, solid)
            painter.restore()
        painter.restore()

    def _draw_fps_counter(self, painter):
        painter.setFont(self.view._fps_font)
        painter.setPen(self.view._hud_white_pen)
        rect_width = 100
        rect_x = self.view.width() - rect_width - 5
        painter.fillRect(rect_x, 5, rect_width, 20, self.view._hud_fps_bg_brush)
        self._text(painter, rect_x + 5, 20, f"FPS: {self.view.fps:.0f}")

    def _draw_sprites_text(self, painter):
        painter.setFont(self.view._sprites_font)
        painter.setPen(self.view._hud_pink_pen)
        painter.fillRect(5, 5, 80, 25, self.view._hud_sprites_bg_brush)
        painter.drawText(10, 20, "Sprites")

    @staticmethod
    def _hud_health_point_size(style, viewport_height):
        """Return the responsive health-text size for a HUD style."""
        if style == 3:
            return 24
        if style == 2:
            # Style 2 is deliberately more compact than the default HUD.
            return max(32, min(52, int(viewport_height * 0.065)))
        return max(42, min(68, int(viewport_height * 0.085)))

    def _draw_hud(self, painter, render_state, viewport_width=None, viewport_height=None):
        if self.view._hud_style == 0:
            return
        # A LogicCamera owns the player's view completely: no HUD is shown
        # while the cinematic is running.
        if render_state is not None and render_state.cinematic_camera_active:
            return
        if viewport_width is None:
            viewport_width = self.view.width()
        if viewport_height is None:
            viewport_height = self.view.height()
        # In overhead (top-down) mode there is no first-person view, so the gun
        # HUD sprite makes no sense; the held weapon is shown as a small pickup
        # icon bottom-right instead (see below), alongside any held keys.
        # LogicCamera is the authoritative camera mode.
        overhead = self.view.logic_thread.camera.is_overhead()
        health = self.view._cached_health
        max_health = self.view._cached_max_health
        if health is None or max_health is None:
            return
        hud_margin = 20
        active_weapon = self.view._cached_active_weapon
        # What the item in hand is, as this session compiled it.
        held = self._session_item(active_weapon)
        # The weapon drawn, and how far down: the one in hand at rest; while
        # weapons are switched, the one going down or coming up
        # (engine.logic_combat SWITCH_TIME).
        shown_id = getattr(self.view, '_cached_hud_weapon', active_weapon)
        drop = float(getattr(self.view, '_cached_weapon_offset', 0.0) or 0.0)
        shown = held if shown_id == active_weapon else self._session_item(shown_id)

        # The entire HUD fades back in for four seconds after a LogicCamera
        # gives control back to the player. The health count has its own
        # independent opacity state, normally resting at 50% when idle.
        hud_alpha = max(
            0.0, min(1.0, float(render_state.hud_alpha))
        )
        hud_opacity = 1.0 if self.view._hud_style == 3 else self.view._hud_opacity / 100.0
        health_hud_alpha = 1.0 if self.view._hud_style == 3 else max(
            0.0, min(1.0, float(render_state.hud_health_alpha))
        )
        # _draw_hud owns this painter opacity for everything it draws: weapon,
        # health/ammo, crosshair, messages, prompts, overhead icons and keys.
        painter.save()
        painter.setOpacity(hud_alpha * hud_opacity)

        # Draw the weapon before the status counts so the health indicator is
        # always visually on top of any weapon sprite.
        if (active_weapon and shown_id and not overhead and shown is not None
                and drop < 1.0):
            held_now, held = held, shown
            hud_pixmap = self._hud_pixmap(held.hud_sprite)
            if hud_pixmap and not hud_pixmap.isNull():
                # The definition places the item: right-hand, centred, or
                # left-hand, at its own height on a 600-pixel view.
                target_h = int(held.hud_height * viewport_height / 600.0)
                cache_key = (held.hud_sprite, target_h)
                scaled = self.view._cached_gun_hud.get(cache_key)
                if scaled is None or scaled.isNull():
                    if hud_pixmap.height() > 0:
                        target_w = int(hud_pixmap.width() * (target_h / hud_pixmap.height()))
                    else:
                        target_w = target_h
                    img = hud_pixmap.toImage().convertToFormat(QImage.Format_ARGB32_Premultiplied)
                    scaled = QPixmap.fromImage(img).scaled(
                        target_w, target_h, Qt.KeepAspectRatio, Qt.SmoothTransformation)
                    self.view._cached_gun_hud[cache_key] = scaled
                if held.hud_align == 'center':
                    x = (viewport_width - scaled.width()) // 2
                elif held.hud_align == 'left':
                    x = 20
                else:
                    x = viewport_width - scaled.width() - 20
                # Lowered by the switch: the muzzle flash goes with it.
                y = viewport_height - scaled.height() + int(round(drop * scaled.height()))
                painter.save()
                painter.setCompositionMode(QPainter.CompositionMode_SourceOver)
                painter.drawPixmap(x, y, scaled)
                painter.restore()
                if (getattr(self.view, '_cached_muzzle_flash', False)
                        and held.weapon is not None and held.weapon.muzzle_flash):
                    flash_pixmap = self._hud_pixmap(held.weapon.muzzle_flash)
                    if flash_pixmap and not flash_pixmap.isNull():
                        painter.save()
                        painter.setCompositionMode(QPainter.CompositionMode_SourceOver)
                        painter.drawPixmap(x, y, scaled.width(), scaled.height(), flash_pixmap)
                        painter.restore()
            held = held_now

        style = self.view._hud_style
        health_font, metrics, ammo_font, ammo_ascent = self._count_fonts_for(
            style, viewport_height)
        painter.setFont(health_font)
        health_color = self.view._hud_health_orange
        painter.setPen(health_color)
        health_text = str(int(health))
        # Pin health against the bottom-left edge of the viewport.
        health_x = 0
        health_y = self._hud_count_baseline(metrics, health_text, viewport_height)

        # Health remains the Fio orange count. Only health gets the independent
        # damage fade; ammo follows the normal whole-HUD opacity.
        painter.save()
        painter.setOpacity(hud_alpha * hud_opacity * health_hud_alpha)
        painter.setPen(self.view._hud_count_shadow_pen)
        self._text(painter, health_x + 2, health_y + 2, health_text)
        painter.setPen(health_color)
        self._text(painter, health_x, health_y, health_text)
        painter.restore()

        lines = self._hud_stat_lines(
            style, held.weapon if held is not None else None,
            self.view._cached_player_ammo, self.view._cached_player_armor)
        if lines:
            ammo_x = health_x + metrics.horizontalAdvance(health_text)
            if style == 3:
                # Style 3 uses a single compact status line: separate ammo
                # from health with two spaces and keep the counters white.
                ammo_x += 2 * metrics.horizontalAdvance(" ")
            painter.setFont(ammo_font)
            line_height = ammo_ascent
            baseline = health_y - line_height * (len(lines) - 1)
            for text in lines:
                painter.setPen(self.view._hud_count_shadow_pen)
                self._text(painter, ammo_x + 2, baseline + 2, text)
                painter.setPen(Qt.white if style == 3 else self.view._hud_ammo_green)
                self._text(painter, ammo_x, baseline, text)
                baseline += line_height

        # The centre-screen crosshair is a first-person aiming reticle: it marks
        # where the camera-forward hitscan lands. In overhead (top-down) mode the
        # shot travels along the player's ground heading, not through screen
        # centre, so the reticle would be misleading — draw it only first-person.
        if active_weapon and not overhead:
            cx = viewport_width // 2
            cy = viewport_height // 2
            size = 10
            painter.setPen(QPen(QColor(0, 0, 0), 4))
            painter.drawLine(cx - size, cy, cx + size, cy)
            painter.drawLine(cx, cy - size, cx, cy + size)
            painter.setPen(QPen(QColor(0, 255, 0), 2))
            painter.drawLine(cx - size, cy, cx + size, cy)
            painter.drawLine(cx, cy - size, cx, cy + size)
        msg = self.view._cached_hud_message
        prompt_key = render_state.hud_prompt_key if render_state is not None else None
        self._draw_screen_timer(painter, render_state, hud_margin)
        key_prompt = self._key_prompt(msg, prompt_key)
        if key_prompt is None:
            key_prompt = self._key_tip()
        if key_prompt is not None:
            self._draw_key_prompt(painter, key_prompt, viewport_width, viewport_height)
        if msg and not KEY_PROMPT.match(msg):
            # Measured once per message text. (This compared the message with
            # itself -- the frame read stores it in _cached_hud_message -- so
            # the width stayed 0 and every prompt started at the centre of
            # the screen instead of being centred on it.)
            if getattr(self.view, '_cached_hud_message_measured', None) != msg:
                self.view._cached_hud_message_measured = msg
                self.view._cached_hud_message_width = QFontMetrics(self.view._hud_msg_font).horizontalAdvance(msg)
            cx = viewport_width // 2
            cy = viewport_height // 2 + 50
            tw = self.view._cached_hud_message_width
            painter.setFont(self.view._hud_msg_font)
            painter.setPen(self.view._hud_shadow_pen)
            self._text(painter, cx - tw // 2 + 2, cy + 2, msg)
            painter.setPen(self.view._hud_grey_pen)
            self._text(painter, cx - tw // 2, cy, msg)

            if prompt_key:
                # cy is the text baseline, not its lower edge. Position
                # the key from the actual ink bounds so every HUD font keeps
                # the icon directly underneath the prompt rather than relying
                # on a font-independent magic Y offset.
                text_bottom = QFontMetrics(self.view._hud_msg_font).tightBoundingRect(msg).bottom()
                prompt_size = self.view._cached_prompt_key_size
                self._draw_item_key(painter, prompt_key, cx - prompt_size // 2,
                                    cy + text_bottom + 8)
        hint = self.view._play_mode_hint
        place = getattr(self.view, '_hud_prompt_place', DEFAULT_PROMPT_PLACE)
        if hint and not msg and isinstance(hint, tuple):
            if place != 'off':
                self._draw_key_hint(painter, hint, viewport_width, viewport_height,
                                    max(int(hud_margin), 8), top=place == 'top')
        elif hint and not msg:
            if self.view._cached_hint_text != hint:
                self.view._cached_hint_text = hint
                self.view._cached_hint_width = QFontMetrics(self.view._hud_msg_font).horizontalAdvance(hint)
            # At the very bottom of the screen, centred: out of the view's
            # middle, where the player is looking.
            # A message (Play stopping, say) shows wherever the prompt does,
            # and at the bottom when the prompt is off.
            cx = viewport_width // 2
            hint_metrics = QFontMetrics(self.view._hud_msg_font)
            if place == 'top':
                cy = max(int(hud_margin), 8) + hint_metrics.ascent()
            else:
                cy = viewport_height - max(int(hud_margin), 8) - hint_metrics.descent()
            tw = self.view._cached_hint_width
            painter.setFont(self.view._hud_msg_font)
            painter.setPen(self.view._hud_shadow_pen)
            self._text(painter, cx - tw // 2 + 2, cy + 2, hint)
            painter.setPen(self.view._hud_grey_pen)
            self._text(painter, cx - tw // 2, cy, hint)
        if self.view._actor_pick is not None:
            self.view.picking._draw_actor_pick_hint(painter, viewport_width)
        elif getattr(self.view, 'console_pick_label', None):
            self._draw_console_pick_label(painter, viewport_width)
        # Overhead: held weapon shown as a bottom-right collectible icon (like keys).
        # It takes the rightmost slot; keys shift left so both fit side by side.
        # The bottom-right corner holds the item icon (overhead: the weapon in
        # hand; first-person: the slot-key flash, while it shows) and the
        # collected keys; the icon takes the rightmost slot and the keys sit
        # to its left, so the two never overlap.
        item_alpha = 0.0
        if held is not None:
            if overhead:
                item_alpha = 1.0
            elif self.view._weapon_switch_shown_at is not None:
                # A slot key took this weapon in hand: show it for a moment,
                # fading in and out quickly.
                item_alpha = self._weapon_switch_alpha(
                    time.perf_counter() - self.view._weapon_switch_shown_at)
                if item_alpha <= 0.0:
                    self.view._weapon_switch_shown_at = None
        item_pixmap = self._hud_pixmap(held.world_sprite) if item_alpha > 0.0 else None
        item_shown = item_pixmap is not None and not item_pixmap.isNull()
        collected_keys = self.view._cached_collected_keys
        item_rect, key_rects = self._hud_corner_layout(
            viewport_width, viewport_height, hud_margin, item_shown,
            len(collected_keys) if collected_keys else 0)
        if item_rect is not None:
            painter.save()
            painter.setOpacity(painter.opacity() * item_alpha)
            self._draw_item_icon(painter, held, item_rect)
            painter.restore()

        if collected_keys:
            key_size = self.HUD_CORNER_ICON
            if self.view._cached_key_size != key_size:
                self.view._cached_key_pixmaps.clear()
                self.view._cached_key_size = key_size
            for key_name, key_rect in zip(sorted(collected_keys), key_rects):
                icon_x, key_y = key_rect.x(), key_rect.y()
                cached = self.view._cached_key_pixmaps.get(key_name)
                if cached is not None and not cached.isNull():
                    painter.drawPixmap(icon_x, key_y, cached)
                    continue
                try:
                    pixmap = Prop.get_key_pixmap(key_name)
                    if pixmap and not pixmap.isNull():
                        scaled = pixmap.scaled(key_size, key_size, Qt.KeepAspectRatio, Qt.SmoothTransformation)
                        self.view._cached_key_pixmaps[key_name] = scaled
                        painter.drawPixmap(icon_x, key_y, scaled)
                    else:
                        self._draw_key_fallback(painter, key_name, icon_x, key_y, key_size)
                except Exception:
                    self._draw_key_fallback(painter, key_name, icon_x, key_y, key_size)

        painter.restore()

    def _draw_hud_splitscreen(self, painter, render_state):
        if self.view._hud_style == 0:
            return
        if render_state is not None and render_state.cinematic_camera_active:
            return
        w, h = self.view.width(), self.view.height()
        half = w // 2
        painter.setPen(QPen(QColor(0, 0, 0), 4))
        painter.drawLine(half, 0, half, h)
        painter.setPen(QPen(QColor(80, 80, 80), 2))
        painter.drawLine(half, 0, half, h)
        painter.save()
        painter.setClipRect(0, 0, half, h)
        self._draw_hud(painter, render_state, viewport_width=half, viewport_height=h)
        painter.restore()
        hud_alpha = max(
            0.0, min(1.0, float(render_state.hud_alpha))
        )
        hud_opacity = 1.0 if self.view._hud_style == 3 else self.view._hud_opacity / 100.0
        painter.save()
        painter.setOpacity(hud_alpha * hud_opacity)
        painter.setPen(QColor(255, 200, 50))
        painter.setFont(self.view._hud_font)
        painter.drawText(8, 22, "P1")
        painter.restore()
        p2_health = render_state.player2_health
        p2_max_health = render_state.player2_max_health
        p2_dead = render_state.player2_dead
        health_hud_alpha = 1.0 if self.view._hud_style == 3 else max(
            0.0, min(1.0, float(render_state.hud_health_alpha))
        )
        painter.save()
        painter.setClipRect(half, 0, half, h)
        margin = 1
        # The cached font and laid-out text the single-player HUD uses: a
        # QFont, its metrics and a reshaped string every frame were most of
        # this overlay's cost.
        health_font, metrics, _ammo_font, _ammo_ascent = self._count_fonts_for(
            self.view._hud_style, h)
        painter.save()
        painter.setOpacity(hud_alpha * hud_opacity * health_hud_alpha)
        painter.setFont(health_font)
        p2_health_color = self.view._hud_health_orange
        painter.setPen(p2_health_color)
        health_text = str(int(p2_health))
        self._text(
            painter,
            half + margin,
            self._hud_count_baseline(metrics, health_text, h),
            health_text,
        )
        painter.restore()
        cx = half + half // 2
        cy = h // 2
        sz = 10
        painter.setPen(QPen(QColor(0, 0, 0), 4))
        painter.drawLine(cx - sz, cy, cx + sz, cy)
        painter.drawLine(cx, cy - sz, cx, cy + sz)
        painter.setPen(QPen(QColor(0, 200, 255), 2))
        painter.drawLine(cx - sz, cy, cx + sz, cy)
        painter.drawLine(cx, cy - sz, cx, cy + sz)
        painter.save()
        painter.setOpacity(hud_alpha)
        painter.setFont(self.view._hud_font)
        painter.setPen(QColor(0, 200, 255))
        painter.drawText(half + 8, 22, "P2")
        painter.restore()
        if p2_dead:
            painter.setPen(Qt.NoPen)
            painter.setBrush(QBrush(QColor(120, 0, 0, 140)))
            painter.drawRect(half, 0, half, h)
            painter.setFont(self.view._death_title_font)
            lbl = "P2 DIED"
            lbl_w = QFontMetrics(self.view._death_title_font).horizontalAdvance(lbl)
            lbl_x = half + (half - lbl_w) // 2
            painter.setPen(QColor(60, 0, 0, 220))
            painter.drawText(lbl_x + 3, h // 2 + 3, lbl)
            painter.setPen(QColor(255, 60, 60))
            painter.drawText(lbl_x, h // 2, lbl)
        painter.restore()

    def _draw_death_screen(self, painter):
        w, h = self.view.width(), self.view.height()
        painter.setPen(Qt.NoPen)
        painter.setBrush(QBrush(QColor(120, 0, 0, 160)))
        painter.drawRect(0, 0, w, h)
        painter.setFont(self.view._death_title_font)
        title_x = (w - self.view._cached_death_title_width) // 2
        title_y = h // 2 - 20
        painter.setPen(QColor(60, 0, 0, 220))
        painter.drawText(title_x + 3, title_y + 3, "DIED")
        painter.setPen(QColor(255, 60, 60))
        painter.drawText(title_x, title_y, "DIED")
        painter.setFont(self.view._death_sub_font)
        sub_x = (w - self.view._cached_death_sub_width) // 2
        sub_y = title_y + 60
        painter.setPen(QColor(0, 0, 0, 180))
        painter.drawText(sub_x + 2, sub_y + 2, "Press Escape to return to the editor")
        painter.setPen(QColor(220, 180, 180))
        painter.drawText(sub_x, sub_y, "Press Escape to return to the editor")

    def _key_prompt(self, msg, item_key, now=None):
        """``(key, action, item key, opacity)`` of the key prompt to draw
        now, or None: a ``[E] Open`` message fades in while it is shown and
        fades out, as it last read, once it is gone."""
        view = self.view
        now = time.monotonic() if now is None else now
        last = getattr(view, '_key_prompt_at', None)
        dt = 0.0 if last is None else min(0.25, max(0.0, now - last))
        view._key_prompt_at = now
        held = getattr(view, '_key_prompt_held', None)
        alpha = getattr(view, '_key_prompt_alpha', 0.0)
        match = KEY_PROMPT.match(msg) if msg else None
        if match:
            held = (match.group(1).strip(), match.group(2).strip(), item_key or None)
            alpha = min(1.0, alpha + dt / self.KEY_PROMPT_FADE_IN)
        else:
            alpha = max(0.0, alpha - dt / self.KEY_PROMPT_FADE_OUT)
            if alpha <= 0.0:
                held = None
        view._key_prompt_held = held
        view._key_prompt_alpha = alpha
        if held is None or alpha <= 0.0:
            return None
        return held + (alpha,)

    def screen_timer_shown(self, render_state, now=None):
        """``(elapsed, last_fire, text, opacity)`` of the shown logic_timer as
        the view should draw it now, or None. It fades in over
        SCREEN_TIMER_FADE seconds when one is shown (show_on_screen, by
        property or I/O) and out as long when it is hidden or stops, still
        drawn as it last read. Elapsed is carried on smoothly (at most 0.2 s)
        between the logic thread's ticks."""
        view = self.view
        timer = getattr(render_state, 'screen_timer', None) if render_state is not None else None
        now = time.monotonic() if now is None else now
        last = getattr(view, '_screen_timer_at', None)
        view._screen_timer_at = now
        step = 0.0 if last is None else min(0.25, max(0.0, now - last)) / self.SCREEN_TIMER_FADE
        alpha = getattr(view, '_screen_timer_alpha', 0.0)
        if timer is not None:
            view._screen_timer_held = timer
            alpha = min(1.0, alpha + step)
            elapsed = float(timer[0])
            seen = getattr(view, '_screen_timer_seen', None)
            if seen is None or seen[0] != elapsed:
                seen = view._screen_timer_seen = (elapsed, now)
            elapsed += min(0.2, max(0.0, now - seen[1]))
        else:
            timer = getattr(view, '_screen_timer_held', None)
            alpha = max(0.0, alpha - step)
            if timer is None or alpha <= 0.0:
                view._screen_timer_alpha = 0.0
                view._screen_timer_held = view._screen_timer_seen = None
                return None
            elapsed = float(timer[0])
        view._screen_timer_alpha = alpha
        return elapsed, float(timer[1]), timer[2], alpha

    @staticmethod
    def cycle_stage(frame):
        """The name of the stage the sky cycle's lighting is in now (while
        passing to the next, the one it is leaving)."""
        label = str(getattr(frame, 'label', '') or '')
        return label.split(' -> ', 1)[0].strip()

    @classmethod
    def screen_timer_text(cls, text, frame):
        """A shown timer's ``screen_text`` as drawn: one line, with
        ``{time_of_day}`` the sky cycle's current stage (empty without one)."""
        line = str(text or '').splitlines()[0] if text else ''
        if SCREEN_TIMER_TIME_OF_DAY in line:
            line = line.replace(SCREEN_TIMER_TIME_OF_DAY, cls.cycle_stage(frame))
        return line.strip()

    @classmethod
    def screen_timer_look(cls, elapsed, last_fire):
        """``(text, scale)`` of a shown timer *elapsed* seconds after it
        started, which last fired at *last_fire* (-1 before its first):
        swelling once each time it fires."""
        whole = int(elapsed)
        text = "%d:%02d" % (whole // 60, whole % 60)
        scale = 1.0
        into = elapsed - last_fire
        if last_fire >= 0.0 and 0.0 <= into < cls.SCREEN_TIMER_RISE + cls.SCREEN_TIMER_FALL:
            grow = cls.SCREEN_TIMER_PULSE - 1.0
            if into < cls.SCREEN_TIMER_RISE:
                t = into / cls.SCREEN_TIMER_RISE
                scale = 1.0 + grow * (1.0 - (1.0 - t) ** 2)
            else:
                t = (into - cls.SCREEN_TIMER_RISE) / cls.SCREEN_TIMER_FALL
                scale = 1.0 + grow * (1.0 - t * t * (3.0 - 2.0 * t))
        return text, scale

    def _draw_screen_timer(self, painter, render_state, margin, now=None):
        shown = self.screen_timer_shown(render_state, now)
        if shown is None:
            return
        elapsed, last_fire, line, opacity = shown
        text, scale = self.screen_timer_look(elapsed, last_fire)
        if opacity <= 0.0:
            return
        font = self.view._hud_msg_font
        metrics = QFontMetrics(font)
        # Grown about its left edge's middle, so it swells into the view.
        x = float(margin)
        mid = float(margin) + metrics.height() / 2.0
        painter.save()
        painter.setOpacity(painter.opacity() * opacity)
        painter.translate(x, mid)
        painter.scale(scale, scale)
        baseline = (metrics.ascent() - metrics.descent()) / 2.0
        painter.setFont(font)
        painter.setPen(self.view._hud_shadow_pen)
        painter.drawText(QPointF(2.0, baseline + 2.0), text)
        painter.setPen(self.view._hud_grey_pen)
        painter.drawText(QPointF(0.0, baseline), text)
        painter.restore()
        # The timer's line, after the clock, smaller and dimmer.
        stage = self.screen_timer_text(line, getattr(render_state, 'sky_cycle', None))
        if stage:
            small = QFont(font)
            small.setPointSizeF(max(7.0, font.pointSizeF() * 0.75))
            painter.save()
            painter.setOpacity(painter.opacity() * opacity * 0.75)
            painter.setFont(small)
            # Moved along as the clock swells, so the two never meet.
            sx = x + (metrics.horizontalAdvance(text) + 2) * scale + metrics.horizontalAdvance('  ')
            sy = mid + baseline
            painter.setPen(self.view._hud_shadow_pen)
            painter.drawText(QPointF(sx + 1.0, sy + 1.0), stage)
            painter.setPen(self.view._hud_grey_pen)
            painter.drawText(QPointF(sx, sy), stage)
            painter.restore()

    def show_key_tip(self, text, now=None):
        """Show *text* -- ``[F11] Toggle Renderer`` -- as a key prompt for
        :attr:`KEY_TIP_SECONDS`: the keycap with the words beside it, where
        and as the use prompt is drawn. Returns whether it named a key."""
        match = KEY_PROMPT.match(str(text or ''))
        if not match:
            return False
        started = time.monotonic() if now is None else now
        self.view._key_tip = (match.group(1).strip(), match.group(2).strip(), started)
        return True

    def _key_tip(self, now=None):
        """``(key, action, None, opacity)`` of the key tip showing now, or
        None (a use prompt being shown wins: see _draw_hud)."""
        tip = getattr(self.view, '_key_tip', None)
        if tip is None:
            return None
        key, action, started = tip
        elapsed = (time.monotonic() if now is None else now) - started
        total, fade = self.KEY_TIP_SECONDS, self.KEY_TIP_FADE
        if elapsed < 0.0 or elapsed >= total:
            self.view._key_tip = None
            return None
        alpha = min(1.0, elapsed / fade, (total - elapsed) / fade)
        if alpha <= 0.0:
            return None
        return (key, action, None, alpha)

    def _key_prompt_layout(self, prompt, viewport_width, viewport_height):
        """``(cap rect (x, y, w, h), text x, baseline, item key x, item key y)``
        of *prompt*: the keycap and its action side by side, the item key
        (if any) after them, the row centred across the view at
        :attr:`KEY_PROMPT_HEIGHT` of its height."""
        key, action, item_key, _alpha = prompt
        metrics = QFontMetrics(self.view._hud_msg_font)
        cap_h = int(round(metrics.height() * 1.8))
        cap_w = self._keycap_width(key, cap_h)
        space = int(round(cap_h * 0.35))
        text_w = metrics.horizontalAdvance(action) if action else 0
        item_size = self.view._cached_prompt_key_size if item_key else 0
        total = (cap_w + (space + text_w if action else 0)
                 + (space + item_size if item_key else 0))
        x = (viewport_width - total) // 2
        top = int(viewport_height * self.KEY_PROMPT_HEIGHT) - cap_h // 2
        baseline = top + (cap_h + metrics.ascent() - metrics.descent()) // 2
        text_x = x + cap_w + space
        item_x = text_x + (text_w + space if action else 0)
        item_y = top + (cap_h - item_size) // 2
        return (x, top, cap_w, cap_h), text_x, baseline, item_x, item_y

    def _draw_key_prompt(self, painter, prompt, viewport_width, viewport_height):
        """``[E] Open`` as the E keycap with "Open" to its right, at the
        prompt's opacity (it fades in and out)."""
        key, action, item_key, alpha = prompt
        cap, text_x, baseline, item_x, item_y = self._key_prompt_layout(
            prompt, viewport_width, viewport_height)
        painter.save()
        painter.setOpacity(painter.opacity() * alpha)
        painter.setRenderHint(QPainter.Antialiasing, True)
        self._draw_keycap(painter, *cap, key)
        if action:
            painter.setFont(self.view._hud_msg_font)
            painter.setPen(self.view._hud_shadow_pen)
            self._text(painter, text_x + 2, baseline + 2, action)
            painter.setPen(self.view._hud_grey_pen)
            self._text(painter, text_x, baseline, action)
        if item_key:
            self._draw_item_key(painter, item_key, item_x, item_y)
        painter.restore()

    def _draw_item_key(self, painter, prompt_key, x, y):
        """The picture of the key item *prompt_key* (a door's key) at
        (*x*, *y*), the prompt key size square; a drawn key without one."""
        prompt_size = self.view._cached_prompt_key_size
        if self.view._cached_prompt_key != prompt_key:
            self.view._cached_prompt_key = prompt_key
            self.view._cached_prompt_key_pixmap = None
            self.view._cached_prompt_key_loaded = False
        if not self.view._cached_prompt_key_loaded:
            self.view._cached_prompt_key_loaded = True
            try:
                pixmap = Prop.get_key_pixmap(prompt_key)
                if pixmap and not pixmap.isNull():
                    self.view._cached_prompt_key_pixmap = pixmap.scaled(
                        prompt_size, prompt_size,
                        Qt.KeepAspectRatio, Qt.SmoothTransformation)
            except Exception:
                self.view._cached_prompt_key_pixmap = None
        scaled = self.view._cached_prompt_key_pixmap
        if scaled is not None and not scaled.isNull():
            painter.drawPixmap(x + (prompt_size - scaled.width()) // 2, y, scaled)
        else:
            self._draw_key_fallback(painter, prompt_key, x, y, prompt_size)

    def _draw_key_hint(self, painter, pairs, viewport_width, viewport_height, margin,
                       top=False):
        """Play's opening hint, centred right at the top of the view (*top*)
        or at the very bottom: each
        key as a keycap with its word beside it -- ``[ESC] Pause`` and
        ``[F1] Fullscreen`` -- the pairs a wide gap apart."""
        font = self.view._hud_msg_font
        metrics = QFontMetrics(font)
        cap_h = int(round(metrics.height() * 1.6))
        space = int(round(cap_h * 0.35))
        gap = max(int(viewport_width * 0.14), cap_h * 3)
        widths = []
        for key, word in pairs:
            cap_w = self._keycap_width(key, cap_h)
            widths.append((cap_w, metrics.horizontalAdvance(word)))
        total = sum(c + space + w for c, w in widths) + gap * (len(pairs) - 1)
        x = (viewport_width - total) // 2
        top = margin if top else viewport_height - margin - cap_h
        baseline = top + (cap_h + metrics.ascent() - metrics.descent()) // 2
        painter.save()
        painter.setRenderHint(QPainter.Antialiasing, True)
        for (key, word), (cap_w, word_w) in zip(pairs, widths):
            self._draw_keycap(painter, x, top, cap_w, cap_h, key)
            x += cap_w + space
            painter.setFont(font)
            painter.setPen(self.view._hud_shadow_pen)
            self._text(painter, x + 2, baseline + 2, word)
            painter.setPen(self.view._hud_grey_pen)
            self._text(painter, x, baseline, word)
            x += word_w + gap
        painter.restore()

    @staticmethod
    def _keycap_font(cap_h):
        font = QFont("Fio UI")
        font.setPixelSize(max(8, int(round(cap_h * 0.36))))
        font.setBold(True)
        return font

    def _keycap_width(self, label, cap_h):
        if self._key_image(label) is not None:
            return cap_h
        text_w = QFontMetrics(self._keycap_font(cap_h)).horizontalAdvance(label)
        return max(cap_h, text_w + int(round(cap_h * 0.7)))

    #: The keys' pictures (tools/make_key_images.py), in editor.fiopak:
    #: the key's body is KEY_IMAGE_BODY of the picture, the rest its shadow.
    KEY_IMAGE = 'assets/editor/keys/%s.png'
    KEY_IMAGE_BODY = 200.0 / 256.0

    def _key_image(self, label):
        cache = self.view.__dict__.setdefault('_key_image_cache', {})
        if label not in cache:
            try:
                pixmap = load_pixmap(self.KEY_IMAGE % label.lower())
            except Exception:
                pixmap = None
            cache[label] = pixmap if pixmap is not None and not pixmap.isNull() else None
        return cache[label]

    def _draw_keycap(self, painter, x, y, w, h, label):
        """A keyboard key: its picture (a black keycap with its legend),
        or, when the picture cannot be had, a drawn one."""
        pixmap = self._key_image(label)
        if pixmap is not None:
            side = h / self.KEY_IMAGE_BODY
            target = QRectF(x + w / 2.0 - side / 2.0, y + h / 2.0 - side / 2.0, side, side)
            painter.setRenderHint(QPainter.SmoothPixmapTransform, True)
            painter.drawPixmap(target, pixmap, QRectF(pixmap.rect()))
            return
        self._draw_drawn_keycap(painter, x, y, w, h, label)

    def _draw_drawn_keycap(self, painter, x, y, w, h, label):
        """A black keyboard key seen from above: a dark skirt, a lighter
        dished top face inset from it, a soft shadow under it and its
        legend in white."""
        r = h * 0.2
        painter.setPen(Qt.NoPen)
        painter.setBrush(QColor(0, 0, 0, 110))
        painter.drawRoundedRect(QRectF(x + 1.5, y + 3.0, w, h), r, r)
        skirt = QLinearGradient(x, y, x, y + h)
        skirt.setColorAt(0.0, QColor(58, 58, 60))
        skirt.setColorAt(1.0, QColor(12, 12, 13))
        painter.setBrush(QBrush(skirt))
        painter.setPen(QPen(QColor(0, 0, 0, 200), 1.0))
        painter.drawRoundedRect(QRectF(x, y, w, h), r, r)
        inset = h * 0.1
        face = QRectF(x + inset, y + inset * 0.7, w - 2 * inset, h - inset * 2.2)
        top = QLinearGradient(face.left(), face.top(), face.left(), face.bottom())
        top.setColorAt(0.0, QColor(70, 70, 73))
        top.setColorAt(0.55, QColor(40, 40, 42))
        top.setColorAt(1.0, QColor(30, 30, 32))
        painter.setBrush(QBrush(top))
        painter.setPen(QPen(QColor(95, 95, 100, 160), 1.0))
        painter.drawRoundedRect(face, r * 0.75, r * 0.75)
        painter.setFont(self._keycap_font(h))
        painter.setPen(QColor(242, 242, 242))
        painter.drawText(face, int(Qt.AlignCenter), label)

    def _draw_key_fallback(self, painter, key_name, x, y, size):
        color, pen, brush = self.view._key_fallback_cache.get(key_name, self.view._key_fallback_default)
        painter.setPen(pen)
        painter.setBrush(brush)
        painter.drawRoundedRect(x, y, size, size, 4, 4)
        painter.setPen(QPen(QColor(255, 255, 255), 2))
        mid = y + size // 2
        painter.drawLine(x + 8, mid, x + size - 8, mid)
        painter.drawEllipse(x + 4, mid - 6, 12, 12)
        painter.drawLine(x + size - 10, mid, x + size - 10, mid + 6)
        painter.drawLine(x + size - 14, mid, x + size - 14, mid + 4)

    def _draw_render_menu(self, painter):
        width, height = 200, 120
        x, y = (self.view.width() - width) // 2, (self.view.height() - height) // 2
        painter.fillRect(x, y, width, height, QColor(20, 20, 20, 230))
        painter.setPen(QPen(QColor(100, 100, 100), 1))
        painter.drawRect(x, y, width, height)
        font = QFont("Fio UI", 11)                 # HUD text is Fio UI
        font.setBold(True)
        painter.setFont(font)
        painter.setPen(QColor(255, 255, 255))
        painter.drawText(x + 10, y + 25, "Render Mode")
        font.setBold(False)
        font.setPointSize(10)
        painter.setFont(font)
        options = [(RENDER_MODE_LIT, "[1] Lit"), (RENDER_MODE_UNLIT, "[2] Unlit"), (RENDER_MODE_WIREFRAME, "[3] Wire"), (RENDER_MODE_VERTEX, "[4] Vert")]
        cy = y + 55
        for mid, txt in options:
            if self.view.current_render_mode == mid:
                painter.setPen(QColor(100, 255, 100))
                painter.drawText(x + 20, cy, "> " + txt)
            else:
                painter.setPen(QColor(200, 200, 200))
                painter.drawText(x + 20, cy, "  " + txt)
            cy += 20

    def _draw_level_complete_overlay(self, painter):
        w, h = self.view.width(), self.view.height()
        # Dim background
        painter.setPen(Qt.NoPen)
        painter.setBrush(QBrush(QColor(0, 0, 0, 180)))
        painter.drawRect(0, 0, w, h)

        # Title
        title = self.view._cached_level_complete_ui.get('title', 'Complete')
        painter.setFont(QFont("Fio UI", 48, QFont.Bold))
        fm = painter.fontMetrics()
        tw = fm.horizontalAdvance(title)
        painter.setPen(QColor(255, 215, 0))
        painter.drawText((w - tw) // 2, h // 2 - 60, title)

        # Button
        btn_w, btn_h = 280, 50
        btn_x = (w - btn_w) // 2
        btn_y = h // 2
        painter.setPen(QPen(QColor(200, 200, 200), 2))
        painter.setBrush(QBrush(QColor(60, 60, 60, 220)))
        painter.drawRect(btn_x, btn_y, btn_w, btn_h)

        painter.setFont(QFont("Fio UI", 16, QFont.Bold))
        painter.setPen(QColor(255, 255, 255))
        btn_text = self.view._cached_level_complete_ui.get('button_text', 'Continue to Next Map')
        fm = painter.fontMetrics()
        tw = fm.horizontalAdvance(btn_text)
        painter.drawText(btn_x + (btn_w - tw) // 2, btn_y + 34, btn_text)

        # Store rect for click detection
        self.view._level_complete_btn_rect = QRect(btn_x, btn_y, btn_w, btn_h)

        # Hint
        painter.setFont(QFont("Fio UI", 12))
        painter.setPen(QColor(180, 180, 180))
        hint = "E to continue, Esc to cancel"
        fm = painter.fontMetrics()
        tw = fm.horizontalAdvance(hint)
        painter.drawText((w - tw) // 2, btn_y + btn_h + 30, hint)

    def _confirm_level_complete(self):
        ui = getattr(self.view, '_cached_level_complete_ui', None)
        if not ui:
            return
        target_map = ui.get('target_map', '')
        if ui.get('generate_level'):
            self.view.editor.generate_level_signal.emit(dict(ui.get('generator_params') or {}))
        elif target_map:
            self.view.editor.load_level_signal.emit(target_map, ui.get('destination_spawn', ''))
        self.view._cached_level_complete_ui = None
        self.view._level_complete_btn_rect = None
        if self.view.logic_thread:
            self.view.logic_thread.interaction_runtime.level_complete_ui = None

    def _cancel_level_complete(self):
        self.view._cached_level_complete_ui = None
        self.view._level_complete_btn_rect = None
        if self.view.logic_thread:
            self.view.logic_thread.interaction_runtime.level_complete_ui = None

    def _session_item(self, item_id):
        """The compiled item *item_id* of the running session, or None."""
        if not item_id or self.view.logic_thread is None:
            return None
        return self.view.logic_thread.combat_runtime.items.resolve(item_id)

    def _hud_pixmap(self, path):
        """The QPixmap of the HUD sprite at *path*, or None if there is none."""
        if path not in self.view.hud_pixmaps:
            self.view.hud_pixmaps[path] = load_pixmap(path) if path and asset_exists(path) else None
            if path and self.view.hud_pixmaps[path] is None:
                from engine.missing_files import report_missing
                report_missing(path, 'HUD sprite')
        return self.view.hud_pixmaps[path]

    @staticmethod
    def _hud_stat_lines(style, weapon, ammo, armor):
        """The ammo and armor counts beside health, top line first.

        Ammo shows for a weapon that fires ('∞' if it spends nothing per
        shot), armor when the player has any; they share the ammo column and
        colour, armor underneath. Styles 2 and 3 put them on the bottom line
        instead, two spaces apart.
        """
        stats = []
        if weapon is not None and weapon.fires:
            stats.append("∞" if weapon.ammo_per_shot == 0 else str(max(0, int(ammo))))
        if armor > 0:
            stats.append(str(int(armor)))
        if style in (2, 3) and stats:
            return ["  ".join(stats)]
        return stats

    @classmethod
    def _weapon_switch_alpha(cls, elapsed):
        """Opacity of the weapon-slot flash *elapsed* seconds in; 0 when over."""
        if elapsed < 0.0:
            return 0.0
        if elapsed < cls.WEAPON_SWITCH_FADE_IN:
            return elapsed / cls.WEAPON_SWITCH_FADE_IN
        elapsed -= cls.WEAPON_SWITCH_FADE_IN
        if elapsed < cls.WEAPON_SWITCH_HOLD:
            return 1.0
        elapsed -= cls.WEAPON_SWITCH_HOLD
        return max(0.0, 1.0 - elapsed / cls.WEAPON_SWITCH_FADE_OUT)

    @classmethod
    def _hud_corner_layout(cls, viewport_width, viewport_height, margin,
                           item_shown, key_count):
        """``(item rect or None, [key rects])`` of the bottom-right HUD icons.

        The item icon, when shown, takes the rightmost slot; the keys start
        left of it, so the two never overlap.
        """
        size = cls.HUD_CORNER_ICON
        right = viewport_width - margin
        y = viewport_height - margin - size
        item = QRect(right - size, y, size, size) if item_shown else None
        if item is not None:
            right = item.x() - cls.HUD_CORNER_GAP
        keys = [QRect(right - size - i * cls.HUD_KEY_STEP, y, size, size)
                for i in range(key_count)]
        return item, keys

    def _draw_item_icon(self, painter, item, rect):
        """Draw *item*'s world sprite centred in *rect*."""
        pm = self._hud_pixmap(item.world_sprite)
        if not pm or pm.isNull():
            return
        size = rect.width()
        cache_key = (item.world_sprite, size)
        scaled = self.view._cached_item_icons.get(cache_key)
        if scaled is None or scaled.isNull():
            scaled = pm.scaled(size, size, Qt.KeepAspectRatio, Qt.SmoothTransformation)
            self.view._cached_item_icons[cache_key] = scaled
        painter.drawPixmap(rect.x() + (size - scaled.width()) // 2,
                           rect.y() + (size - scaled.height()) // 2, scaled)
