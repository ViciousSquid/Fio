"""Build ``assets/editor_tools.fiopak``: the editor's tool textures.

Clip, nodraw, trigger, gravity and gui (engine.tool_textures) under
``assets/textures/tools/`` in one archive, which engine.asset_archives
reads in place as a user pack. The gravity texture is drawn here (white
"Gravity" in the editor's bold face on purple, as clip.jpg is "Clip" on
red), and so is the GUI texture (light blue, a white border, "GUI":
engine.gui_surface.draw_placeholder) and the mirror one (silver, two
glints, "Mirror"); the other three are taken from the
pack as it is, or from the loose ``assets/textures/<name>.jpg`` of an older
checkout.

    python tools/make_editor_tools_pack.py
"""

from __future__ import annotations

import io
import os
import sys
import zipfile

from PIL import Image, ImageDraw, ImageFont

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, ROOT)

from engine import tool_textures  # noqa: E402

ASSETS = os.path.join(ROOT, 'assets')
PACK = os.path.join(ASSETS, tool_textures.PACK)
FONT_MEMBER = 'assets/fonts/editor/FioUI-Bold.ttf'
SIZE = 128
GRAVITY_BACKGROUND = (120, 60, 210)


def member(name):
    """The archive member of a tool texture name (``tools/clip.jpg``)."""
    return 'assets/textures/' + name


def _existing(name):
    """A tool texture's current bytes: the pack's, else the old loose file."""
    if os.path.exists(PACK):
        with zipfile.ZipFile(PACK) as pack:
            if member(name) in pack.namelist():
                return pack.read(member(name))
    loose = os.path.join(ASSETS, 'textures', os.path.basename(name))
    with open(loose, 'rb') as handle:
        return handle.read()


def _font(size):
    with zipfile.ZipFile(os.path.join(ASSETS, 'fonts.fiopak')) as fonts:
        return ImageFont.truetype(io.BytesIO(fonts.read(FONT_MEMBER)), size)


def draw_gravity():
    """``gravity.jpg``'s bytes: drawn 4x and scaled down, as clip.jpg was."""
    scale = 4
    image = Image.new('RGB', (SIZE * scale, SIZE * scale), GRAVITY_BACKGROUND)
    draw = ImageDraw.Draw(image)
    text = 'Gravity'
    font = _font(25 * scale)
    left, top, right, bottom = draw.textbbox((0, 0), text, font=font)
    x = (SIZE * scale - (right - left)) / 2 - left
    y = (SIZE * scale - (bottom - top)) / 2 - top
    draw.text((x, y), text, font=font, fill=(255, 255, 255))
    image = image.resize((SIZE, SIZE), Image.LANCZOS)
    out = io.BytesIO()
    image.save(out, 'JPEG', quality=92)
    return out.getvalue()


def draw_gui():
    """``gui.png``'s bytes (engine.gui_surface.draw_placeholder)."""
    from engine.gui_surface import draw_placeholder
    out = io.BytesIO()
    draw_placeholder(SIZE).save(out, 'PNG', optimize=True)
    return out.getvalue()


def draw_mirror():
    """``mirror.jpg``'s bytes: silver glass, two glints, "Mirror"."""
    scale = 4
    side = SIZE * scale
    image = Image.new('RGB', (side, side))
    draw = ImageDraw.Draw(image)
    for y in range(side):
        t = y / side
        draw.line([(0, y), (side, y)], fill=(int(176 - 70 * t), int(192 - 66 * t), int(206 - 58 * t)))
    for at, wide in ((0.18, 0.10), (0.36, 0.04)):
        x = side * at
        w = side * wide
        lean = side * 0.55
        draw.polygon([(x + lean, 0), (x + lean + w, 0), (x + w - lean, side), (x - lean, side)],
                     fill=(222, 232, 240))
    draw.rectangle((0, 0, side - 1, side - 1), outline=(238, 244, 248), width=3 * scale)
    font = _font(27 * scale)
    left, top, right, bottom = draw.textbbox((0, 0), 'Mirror', font=font)
    x = (side - (right - left)) / 2 - left
    y = (side - (bottom - top)) / 2 - top
    draw.text((x, y), 'Mirror', font=font, fill=(24, 34, 46))
    out = io.BytesIO()
    image.resize((SIZE, SIZE), Image.LANCZOS).save(out, 'JPEG', quality=92)
    return out.getvalue()


def build():
    data = {name: _existing(name) for name in
            (tool_textures.CLIP, tool_textures.NODRAW, tool_textures.TRIGGER)}
    data[tool_textures.GRAVITY] = draw_gravity()
    data[tool_textures.GUI] = draw_gui()
    data[tool_textures.MIRROR] = draw_mirror()
    temporary = PACK + '.tmp'
    with zipfile.ZipFile(temporary, 'w', zipfile.ZIP_STORED) as pack:
        for name in tool_textures.ALL:
            info = zipfile.ZipInfo(member(name), date_time=(2026, 1, 1, 0, 0, 0))
            info.external_attr = 0o644 << 16
            pack.writestr(info, data[name])
    os.replace(temporary, PACK)
    print(f'{PACK}: {", ".join(tool_textures.ALL)}')


if __name__ == '__main__':
    build()
