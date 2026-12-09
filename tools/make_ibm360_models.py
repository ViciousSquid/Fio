"""Rebuild the two IBM System/360-era models that arrived damaged.

The IBM System/360-era models (``assets/models/ibm360/`` in
``assets/models_IBM360.fiopak``) were uploaded as a zip in which two members
were corrupt:

* ``ibm360_operator_console.obj`` lost the end of its compressed data. Every
  vertex survived (43 boxes) and so did the materials of the first 13 boxes;
  the materials of the side control panel and its four lamps were found by
  matching the archive's CRC-32 and size, so this writes the original file
  byte for byte (CRC ``eb29857d``, 12834 bytes).
* ``ibm360_peripheral_control_cabinet.obj`` ("tall interface/control
  cabinet") could not be read at all, and is drawn again here in the same
  style and scale as its neighbours: the mainframe cabinet's height and
  depth, cream door panel, red identity strip, lamp panel and vents.

Both are written as the other machines are: Y-up boxes in ``ibm_system360.mtl``
materials, front -Z, Fio units (the player is 100 tall), no textures.

    python tools/make_ibm360_models.py [OUT_DIR]
    (default: into assets/models_IBM360.fiopak; with OUT_DIR, loose files there)
"""

from __future__ import annotations

import os
import sys


def _scale_lines(name):
    """The model's ``# fio:scale=`` line (tools/make_office_pack.SCALES), as
    a list: empty when it has none."""
    sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
    import make_office_pack
    line = make_office_pack.scale_line(name)
    return [line] if line else []

FOLDER = 'ibm360/'

#: The order the six faces of a box are written in, as in the other
#: machines: corners 1-4 on the back (min z), 5-8 on the front (max z).
_FACES = ((1, 4, 3, 2), (5, 6, 7, 8), (1, 5, 8, 4),
          (2, 3, 7, 6), (1, 2, 6, 5), (4, 8, 7, 3))


def obj_text(name, comment, boxes):
    """An OBJ of axis-aligned *boxes* ``[(material, (x0, y0, z0), (x1, y1, z1))]``."""
    lines = [f'# {comment}', '# fio:up=y'] + _scale_lines(FOLDER + name + '.obj') + [
        'mtllib ibm_system360.mtl', f'o {name}']
    for _material, (x0, y0, z0), (x1, y1, z1) in boxes:
        for x, y, z in ((x0, y0, z0), (x1, y0, z0), (x1, y1, z0), (x0, y1, z0),
                        (x0, y0, z1), (x1, y0, z1), (x1, y1, z1), (x0, y1, z1)):
            lines.append('v %.3f %.3f %.3f' % (x, y, z))
    current = None
    for i, (material, _low, _high) in enumerate(boxes):
        if material != current:
            lines.append(f'usemtl {material}')
            current = material
        base = i * 8
        lines += ['f ' + ' '.join(str(base + c) for c in face) for face in _FACES]
    return '\n'.join(lines) + '\n'


def operator_console():
    """The operator console: desk, CRT, keyboard and a side control panel."""
    boxes = [
        ('black', (-33.0, 0.0, -31.0), (33.0, 78.0, 31.0)),       # pedestal
        ('plinth', (-36.0, 0.0, -35.0), (36.0, 16.0, 33.0)),
        ('cream', (-47.0, 74.0, -48.0), (47.0, 82.0, 28.0)),      # desk top
        ('cabinet', (-25.0, 66.0, -49.0), (25.0, 100.0, -39.0)),  # CRT housing
        ('dark', (-22.0, 72.5, -51.0), (22.0, 97.5, -49.0)),      # bezel
        ('glass', (-19.0, 75.5, -52.0), (19.0, 94.5, -51.0)),     # screen
        ('silver', (-24.0, 99.5, -49.0), (24.0, 102.5, -45.0)),   # top trim
        ('dark', (-27.0, 82.5, -21.0), (23.0, 85.5, 3.0)),        # keyboard
    ]
    for z in (-18.6, -13.1, -7.6):                                # 3 rows of keys
        for column in range(10):
            x = -25.7 + 4.8 * column
            boxes.append(('cream', (round(x, 3), 85.35, z),
                          (round(x + 3.4, 3), 86.65, round(z + 3.2, 3))))
    boxes.append(('silver', (23.0, 80.0, -34.0), (45.0, 84.0, -18.0)))  # side panel
    for column, lamp in enumerate(('green', 'amber', 'red', 'blue')):
        x = 24.5 + 5.3 * column
        boxes.append((lamp, (round(x, 3), 84.0, -32.0), (round(x + 3.0, 3), 86.0, -30.0)))
    return obj_text('ibm360_operator_console',
                    'IBM System/360-inspired operator console with CRT, keyboard and '
                    'indicator controls.', boxes)


def peripheral_control_cabinet():
    """A tall interface/control cabinet, the mainframe cabinet's height."""
    boxes = [
        ('cabinet', (-30.0, 0.0, -41.0), (30.0, 148.0, 41.0)),    # body
        ('plinth', (-32.0, 0.0, -45.0), (32.0, 10.0, 43.0)),
        ('dark', (-31.0, 148.0, -42.0), (31.0, 152.0, 42.0)),     # top cap
        ('cream', (-27.0, 13.0, -42.8), (27.0, 141.0, -40.8)),    # door panel
        ('red', (-27.0, 127.0, -43.6), (27.0, 131.0, -42.8)),     # identity strip
        ('dark', (-22.0, 98.0, -43.6), (22.0, 122.0, -42.8)),     # lamp panel
    ]
    for row, lamp in enumerate(('amber', 'green')):
        y = 113.0 - 9.0 * row
        for column in range(4):
            x = -18.0 + 10.0 * column
            boxes.append((lamp, (x, y, -44.6), (x + 6.0, y + 3.0, -43.6)))
    for slat in range(4):                                         # vents
        y = 20.0 + 6.0 * slat
        boxes.append(('dark', (-22.0, y, -43.4), (22.0, y + 2.5, -42.8)))
    boxes.append(('silver', (19.0, 62.0, -45.0), (22.0, 82.0, -42.8)))  # handle
    return obj_text('ibm360_peripheral_control_cabinet',
                    'IBM System/360-inspired peripheral control cabinet; tall '
                    'interface housing with lamp panel.', boxes)


MODELS = {
    'ibm360_operator_console.obj': operator_console,
    'ibm360_peripheral_control_cabinet.obj': peripheral_control_cabinet,
}


def build(out=None):
    files = {name: make() for name, make in MODELS.items()}
    if out is None:
        sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
        import make_office_pack
        make_office_pack.update({make_office_pack.member(FOLDER + name): text.encode('utf-8')
                                 for name, text in files.items()})
    else:
        os.makedirs(out, exist_ok=True)
        for name, text in files.items():
            with open(os.path.join(out, name), 'w', newline='\n') as handle:
                handle.write(text)
    for name, text in files.items():
        print(f'{name}: {text.count(chr(10) + "v ")} vertices')


if __name__ == '__main__':
    build(sys.argv[1] if len(sys.argv) > 1 else None)
