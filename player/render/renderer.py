"""The player's frame: the world drawn by Classic, then the HUD and touch
controls over it.

Classic (``engine.renderer.forward``, the desktop's renderer) draws the
world (:mod:`player.render.classic_view`); this module adds what only the
player has: adaptive resolution, the HUD and pause menu painted with PIL
into one texture, and the on-screen touch controls. GPU state is rebuilt
from the retained scene after Android loses the GL context.
"""

from __future__ import annotations

from typing import Dict

from .uniforms import location as uniform_location

from .gles_context import compile_program
from .overlay import OverlayRenderer
from . import glmath

#: The background before a world is open (and where fog is off).
BACKGROUND = (0.06, 0.07, 0.09)

#: The HUD texture's quad, in GLSL ES 3.00 (for_desktop() on desktop GL).
UI_VERTEX = """#version 300 es
layout (location = 0) in vec2 aPos;
uniform mat4 projection;
out vec2 vUV;
void main() {
    vUV = aPos;
    gl_Position = projection * vec4(aPos, 0.0, 1.0);
}"""
UI_FRAGMENT = """#version 300 es
precision mediump float;
in vec2 vUV;
uniform sampler2D image;
out vec4 FragColor;
void main() {
    FragColor = texture(image, vUV);
}"""


class GLESRenderer:
    """Owns the frame: Classic's world, then the player's HUD and controls."""

    def __init__(self, *, gles=True, quality=None):
        from .quality import REFERENCE
        from ..platform.adaptive import AdaptiveResolution
        from .classic_view import ClassicView
        self.quality = quality or REFERENCE
        self.adaptive = AdaptiveResolution(scale=self.quality.render_scale)
        self._target = None
        self.panel_width = self.panel_height = 1
        self.gles = gles
        self.programs: Dict[str, int] = {}
        self.width = 1
        self.height = 1
        self._scene = None
        #: Images by package path, for the HUD's sprites (held items).
        self._images = None
        self._ui_key = None
        self._ui_texture = self._ui_vao = self._ui_vbo = None
        self.overlay = OverlayRenderer()
        self.frame_stats = {}
        #: Classic draws the world (player/render/classic_view.py).
        self.classic = ClassicView(gles=gles, renderer_settings=self.quality.classic_settings)

    # ------------------------------------------------------------------
    # GL lifecycle
    # ------------------------------------------------------------------
    def on_gl_ready(self) -> None:
        """(Re)build all GL resources. Safe to call again after context loss:
        a lost context's object names are dropped, never deleted or reused."""
        from ..gles_shaders import build_gles_shader_set, for_desktop
        from .uniforms import clear
        from .target import ScaledTarget

        gl = _gl()
        clear()
        # Classic first: on ES it installs the layer every later compile uses.
        self.classic.on_gl_ready()
        self._target = ScaledTarget(gl)
        self._ui_key = None
        self._ui_texture = self._ui_vao = self._ui_vbo = None
        sources = build_gles_shader_set(prefer_arm=True)
        if not self.gles:
            from engine.shaders import DEFAULT_SHADERS
            sources = DEFAULT_SHADERS
        ui = (UI_VERTEX, UI_FRAGMENT) if self.gles else (for_desktop(UI_VERTEX), for_desktop(UI_FRAGMENT))
        self.programs = {
            "simple": compile_program(sources["simple.vert"], sources["simple.frag"]),
            "ui": compile_program(*ui),
        }
        gl.glEnable(gl.GL_DEPTH_TEST)
        gl.glClearColor(*BACKGROUND, 1.0)
        self.overlay.on_gl_ready(self.programs)

    def resize(self, width: int, height: int) -> None:
        self.panel_width = self.width = max(1, width)
        self.panel_height = self.height = max(1, height)
        _gl().glViewport(0, 0, self.width, self.height)

    # ------------------------------------------------------------------
    # Per-frame
    # ------------------------------------------------------------------
    def render(self, render_state=None) -> None:
        gl = _gl()
        scale = self.adaptive.scale if self.quality.adaptive else self.quality.render_scale
        world = self._scene.get('world') if self._scene else None
        # A world is always drawn into the offscreen target, at any scale, as
        # the desktop's view draws Classic into a framebuffer object: Classic
        # copies the scene (water, glass) with glCopyTexSubImage2D, which ES
        # refuses from a window surface whose format is not the texture's
        # (a Mali-G715's at 100%: GL_INVALID_OPERATION).
        offscreen = world is not None
        self.width, self.height = self.panel_width, self.panel_height
        if offscreen:
            self.adaptive.scale = scale
            self.width, self.height = self.adaptive.render_size(self.panel_width, self.panel_height)
            self._target.begin(self.width, self.height)
        else:
            gl.glViewport(0, 0, self.width, self.height)
        gl.glEnable(gl.GL_DEPTH_TEST)
        gl.glDepthMask(True)
        gl.glDisable(gl.GL_SCISSOR_TEST)
        gl.glDisable(gl.GL_CULL_FACE)
        if world is None:
            gl.glClearColor(*BACKGROUND, 1.)
            gl.glClear(gl.GL_COLOR_BUFFER_BIT | gl.GL_DEPTH_BUFFER_BIT)
        else:
            self.classic.render(world, self.width, self.height, (render_state or {}).get('fov', 70))
            stats = self.classic.renderer.render_stats
            self.frame_stats.update(draw_calls=stats.draw_calls,
                                    shadow_draw_calls=stats.shadow_draw_calls,
                                    visible_tris=stats.visible_tris,
                                    pass_ms={name: round(ms, 3) for name, ms in stats.pass_ms.items()})
        if offscreen:
            self._target.present(self.panel_width, self.panel_height)
        self.frame_stats.update(render_width=self.width, render_height=self.height,
                                render_scale=scale, quality=self.quality.name)

    def render_overlay(self, controls, inp, w: int, h: int) -> None:
        """Draw the on-screen touch controls over the scene (call last)."""
        self.overlay.render(controls, inp, w, h)

    # ------------------------------------------------------------------
    # The world
    # ------------------------------------------------------------------
    def load_scene(self, map_data: dict, package=None, world=None) -> None:
        """Play *world* with *package*'s assets: Classic builds what it draws
        from the logic's tables itself."""
        from .assets import Images
        self._scene = {"map": map_data, "package": package, "world": world}
        self._images = Images(package)
        if world:
            # Set each new level's simulation and rendering horizon together.
            # ViewDistance also derives the projection far plane and fog range.
            world.logic.render_runtime.view_distance.distance = self.quality.view_distance
        self.classic.use_package(package)

    def clear_scene(self):
        self._scene = None
        self._images = None
        self.classic.use_package(None)

    def close(self):
        self.clear_scene()
        self.classic.close()
        if self._target:
            self._target.close()
        gl = _gl()
        for vao in (self._ui_vao, self.overlay._disc_vao):
            if vao:
                gl.glDeleteVertexArrays(1, [vao])
        for vbo in (self._ui_vbo, self.overlay._disc_vbo):
            if vbo:
                gl.glDeleteBuffers(1, [vbo])
        if self._ui_texture:
            gl.glDeleteTextures([self._ui_texture])
        for program in self.programs.values():
            gl.glDeleteProgram(program)
        self.programs.clear()

    # ------------------------------------------------------------------
    # HUD and menus
    # ------------------------------------------------------------------
    def render_ui(self, state, width, height, has_world=True):
        import ctypes
        import numpy as np
        from PIL import Image
        from ..menu import root_page

        gl = _gl()
        page = state.get('menu') or root_page(has_world)
        key = (tuple(state.get('game_hud', {}).items()), state.get('hud', ''), state.get('paused', False),
               width, height, has_world, state.get('control_buttons', ()),
               page if state.get('paused') else None, state.get('menu_focus'), state.get('plugin_ui_key'),
               state.get('messages', ()),
               tuple((name, placement, size, opacity) for name, _image, placement, size, opacity
                     in state.get('cutscene_images', ())))
        if key != self._ui_key:
            self._ui_key = key
            image = Image.new('RGBA', (width, height), (0, 0, 0, 0))
            if state.get('paused'):
                paint_menu(image, page, state.get('menu_focus'))
            else:
                paint_hud(image, state, self._images)
            if self._ui_texture:
                gl.glDeleteTextures([self._ui_texture])
            self._ui_texture = gl.glGenTextures(1)
            gl.glActiveTexture(gl.GL_TEXTURE0)
            gl.glBindTexture(gl.GL_TEXTURE_2D, self._ui_texture)
            from .assets import upload_rgba
            upload_rgba(gl, image)
            for param, value in ((gl.GL_TEXTURE_MIN_FILTER, gl.GL_LINEAR),
                                 (gl.GL_TEXTURE_MAG_FILTER, gl.GL_LINEAR),
                                 (gl.GL_TEXTURE_WRAP_S, gl.GL_CLAMP_TO_EDGE),
                                 (gl.GL_TEXTURE_WRAP_T, gl.GL_CLAMP_TO_EDGE)):
                gl.glTexParameteri(gl.GL_TEXTURE_2D, param, value)
        if self._ui_vao is None:
            self._ui_vao = gl.glGenVertexArrays(1)
            self._ui_vbo = gl.glGenBuffers(1)
            vertices = np.array([(0, 0), (1, 0), (1, 1), (0, 0), (1, 1), (0, 1)], dtype=np.float32)
            gl.glBindVertexArray(self._ui_vao)
            gl.glBindBuffer(gl.GL_ARRAY_BUFFER, self._ui_vbo)
            gl.glBufferData(gl.GL_ARRAY_BUFFER, vertices.nbytes, vertices, gl.GL_STATIC_DRAW)
            gl.glVertexAttribPointer(0, 2, gl.GL_FLOAT, gl.GL_FALSE, 8, ctypes.c_void_p(0))
            gl.glEnableVertexAttribArray(0)
        prog = self.programs['ui']
        gl.glUseProgram(prog)
        # Image row 0 is the top of the screen.
        gl.glUniformMatrix4fv(uniform_location(gl, prog, 'projection'), 1, gl.GL_FALSE,
                              glmath.column_major(glmath.ortho(0, 1, 1, 0)))
        gl.glActiveTexture(gl.GL_TEXTURE0)
        gl.glBindTexture(gl.GL_TEXTURE_2D, self._ui_texture)
        gl.glUniform1i(uniform_location(gl, prog, 'image'), 0)
        gl.glViewport(0, 0, width, height)
        gl.glDisable(gl.GL_DEPTH_TEST)
        gl.glDisable(gl.GL_CULL_FACE)
        gl.glEnable(gl.GL_BLEND)
        gl.glBlendFunc(gl.GL_SRC_ALPHA, gl.GL_ONE_MINUS_SRC_ALPHA)
        gl.glBindVertexArray(self._ui_vao)
        gl.glDrawArrays(gl.GL_TRIANGLES, 0, 6)
        gl.glBindVertexArray(0)
        gl.glUseProgram(0)
        gl.glDisable(gl.GL_BLEND)
        gl.glEnable(gl.GL_DEPTH_TEST)


def _gl():
    import OpenGL.GL as gl
    return gl


def _logo_path():
    """The Fio logo: staged beside the player in the APK
    (player/tools/stage_runtime.py), else the checkout's own."""
    from pathlib import Path
    player = Path(__file__).resolve().parents[1]
    for path in (player / 'runtime' / 'logo.png', player.parent / 'assets' / 'logo.png'):
        if path.is_file():
            return path
    return None


def _paint_logo(image, height):
    """The Fio logo, centred in the start page's logo band."""
    from PIL import Image
    from ..menu import LOGO_BAND
    path = _logo_path()
    if path is None:
        return
    with Image.open(path) as source:
        logo = source.convert('RGBA')
    top, bottom = height * LOGO_BAND[0], height * LOGO_BAND[1]
    scale = (bottom - top) / logo.height
    logo = logo.resize((max(1, round(logo.width * scale)), max(1, round(logo.height * scale))),
                       Image.LANCZOS)
    image.alpha_composite(logo, (round((image.width - logo.width) / 2), round(top)))


def paint_menu(image, page, focus=None):
    """Draw a pause-menu page; the same layout resolves taps (player.menu).
    *focus* is the item a gamepad has picked: outlined, so A's choice shows."""
    from PIL import ImageDraw, ImageFont
    from ..menu import layout
    width, height = image.size
    draw = ImageDraw.Draw(image)
    font = ImageFont.load_default(size=max(14, min(28, height // 28)))
    small = ImageFont.load_default(size=max(12, min(22, height // 36)))
    draw.rectangle((0, 0, width, height), fill=(10, 14, 22, 215))
    placed = layout(page, width, height)
    title_y = (placed[0][2][1] if placed else height * .3) - max(28, height * .06)
    if getattr(page, 'logo', False):
        _paint_logo(image, height)
    draw.text((width / 2, title_y), page.title, font=font, anchor='mm', fill='white')
    fills = {'button': (45, 65, 90, 255), 'selected': (40, 120, 110, 255),
             'field': (25, 32, 44, 255), 'disabled': (35, 40, 48, 255)}
    for key, label, (x, y, w, h), style in placed:
        if style == 'label':
            draw.text((x + w / 2, y + h / 2), label, font=small, anchor='mm', fill=(200, 210, 220))
            continue
        if style == 'link':
            colour = (240, 128, 0)      # Fio orange
            draw.text((x + w / 2, y + h / 2), label, font=font, anchor='mm', fill=colour)
            left, _top, right, bottom = draw.textbbox((x + w / 2, y + h / 2), label, font=font,
                                                      anchor='mm')
            draw.line((left, bottom + 3, right, bottom + 3), fill=colour, width=2)
            if focus is not None and key == focus:
                draw.rectangle((left - 10, _top - 8, right + 10, bottom + 10),
                               outline=(240, 128, 0, 255), width=4)
            continue
        draw.rectangle((x, y, x + w, y + h), fill=fills.get(style, fills['button']),
                               outline=(140, 160, 180, 255) if style != 'disabled' else (70, 75, 85, 255),
                               width=2)
        if focus is not None and key == focus:
            draw.rectangle((x - 5, y - 5, x + w + 5, y + h + 5), outline=(240, 128, 0, 255), width=4)
        color = 'white' if style != 'disabled' else (120, 125, 135)
        if style == 'field':
            draw.text((x + 14, y + h / 2), label, font=font, anchor='lm', fill=color)
        else:
            draw.text((x + w / 2, y + h / 2), label, font=font, anchor='mm', fill=color)
    if page.status:
        draw.multiline_text((width / 2, height * .965), page.status, font=small, anchor='md',
                            align='center', fill=(200, 210, 220))


def paint_hud(image, state, images):
    """The in-play HUD, plugin panels and touch-control labels."""
    from PIL import ImageDraw, ImageFont
    from .hud import paint
    width, height = image.size
    draw = ImageDraw.Draw(image)
    font = ImageFont.load_default(size=max(14, min(28, height // 28)))
    from .hud import paint_cutscene_images
    paint_cutscene_images(image, state.get('cutscene_images', ()))
    paint(image, state, images)
    from .. import messages
    messages.paint(image, state.get('messages', ()))
    if not state.get('game_hud'):
        draw.multiline_text((18, 14), state.get('hud', ''), font=font, fill='white')
    if state.get('arena'):
        from ..plugin_ui import scoreboard
        scoreboard.paint(image, state['arena'], full=state.get('arena_full', False))
    if state.get('bigworld'):
        from ..plugin_ui import bigworld
        bigworld.paint(image, state['bigworld'])
    labels = {'weapon': 'Weapon', 'scores': 'Scores', 'restart': 'Restart'}
    for action, x, y in state.get('control_buttons', ()):
        draw.text((x * width, y * height), labels.get(action, action.title()), font=font, anchor='mm',
                  fill='white', stroke_width=1, stroke_fill='black')
