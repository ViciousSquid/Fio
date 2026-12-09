"""No rounded corners: buttons, boxes, fields, panels and overlays are square.

Only true circles keep a radius -- a radio button's dot and the terrain
brush bar's round slider knob -- and three small drawn glyphs (the folder
icon, the push-pin, the fallback key) whose shape is the picture itself.
"""

import os
import re
import subprocess

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

CIRCLES = (
    ('editor_styles.py', 'QRadioButton::indicator'),
    ('editor/terrain_brush_bar.py', 'width: 12px; height: 12px'),
)
GLYPHS = {
    'editor/asset_browser.py',      # the folder icon
    'editor/gui_editor.py',         # the push-pin icon
    'engine/view_hud.py',           # a key's fallback picture
}


def _sources():
    out = subprocess.check_output(['git', 'ls-files', '*.py'], cwd=ROOT, text=True)
    return [p for p in out.split() if not p.startswith('tests/')]


def test_no_stylesheet_rounds_a_corner():
    rounded = re.compile(r'border-radius:\s*(?!0(?:px)?\b)[\d.]+')
    found = []
    for path in _sources():
        with open(os.path.join(ROOT, path), encoding='utf-8') as fh:
            for number, line in enumerate(fh, 1):
                if rounded.search(line) and not any(
                        path == p and marker in line for p, marker in CIRCLES):
                    found.append(f'{path}:{number}: {line.strip()}')
    assert not found, '\n'.join(found)


def test_nothing_paints_a_rounded_box():
    found = []
    for path in _sources():
        if path in GLYPHS:
            continue
        with open(os.path.join(ROOT, path), encoding='utf-8') as fh:
            for number, line in enumerate(fh, 1):
                if 'drawRoundedRect(' in line or 'addRoundedRect(' in line:
                    found.append(f'{path}:{number}: {line.strip()}')
    assert not found, '\n'.join(found)


def test_the_view_hud_only_rounds_the_fallback_key():
    with open(os.path.join(ROOT, 'engine/view_hud.py'), encoding='utf-8') as fh:
        assert fh.read().count('drawRoundedRect(') == 1
