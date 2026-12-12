"""Build ``assets/models/IBM_1052_Desktop.obj``: the IBM 1052 printer-keyboard
for a desk, without its pedestal.

It is made from ``IBM_1052_IO_Printer_Keyboard.obj`` (in
``assets/models_office.fiopak``): the pedestal, its braces and the two cables
that run down to the floor are left out, everything else is lowered onto
y = 0, and four rubber feet go under the console shell. It shares the
original's materials (``IBM_1052_IO_Printer_Keyboard.mtl``). Y-up,
centimetres, front +Z, as the original.

    python tools/make_ibm1052_desktop.py [OUT_DIR]
    (default: into assets/models_office.fiopak; with OUT_DIR, a loose file there)
"""

from __future__ import annotations

import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)

import make_office_pack  # noqa: E402

SOURCE = make_office_pack.member('IBM_1052_IO_Printer_Keyboard.obj')
NAME = 'IBM_1052_Desktop.obj'


def _scale_lines(name):
    line = make_office_pack.scale_line(name)
    return [line] if line else []

#: The objects of the floor-standing model that a desk takes the place of.
DROPPED = ('Support pedestal', 'Support braces', 'Thick mains cable', 'Signal cable')
#: The feet: (x, z) centres under the shell's corners, their half-size, and
#: how far the lowest part of the console (its front apron) clears the desk.
FEET = ((-52.0, -38.0), (52.0, -38.0), (-52.0, 40.0), (52.0, 40.0))
FOOT_HALF = 3.0
FOOT_HEIGHT = 1.0


def _fmt(value):
    text = ('%.4f' % value).rstrip('0').rstrip('.')
    return '0' if text in ('-0', '') else text


def desktop(text):
    """The desktop model's OBJ text, from the floor model's *text*."""
    vertices, objects, current = [], [], None
    for line in text.splitlines():
        parts = line.split()
        if not parts:
            continue
        if parts[0] == 'v':
            vertices.append(tuple(float(p) for p in parts[1:4]))
        elif parts[0] == 'o':
            current = {'name': line[2:].strip(), 'faces': []}
            objects.append(current)
        elif parts[0] == 'usemtl':
            current['faces'].append(('usemtl', parts[1]))
        elif parts[0] == 'f':
            current['faces'].append(('f', [int(p.split('/')[0]) for p in parts[1:]]))
    kept = [o for o in objects if o['name'] not in DROPPED]
    used = sorted({i for o in kept for kind, f in o['faces'] if kind == 'f' for i in f})
    drop = min(vertices[i - 1][1] for i in used) - FOOT_HEIGHT
    # The feet reach up to the console shell's underside.
    shell = next(o for o in kept if o['name'] == 'Console worktop shell')
    top = min(vertices[i - 1][1] for kind, f in shell['faces'] if kind == 'f' for i in f) - drop
    lines = ['# IBM 1052 I/O Printer-Keyboard, desktop version (no pedestal)',
             '# Made from IBM_1052_IO_Printer_Keyboard.obj by tools/make_ibm1052_desktop.py.',
             '# Y-up; desk origin; operator/front side faces +Z; centimetres.'] + _scale_lines(
                 NAME) + ['mtllib IBM_1052_IO_Printer_Keyboard.mtl']
    index = {}
    for old in used:
        x, y, z = vertices[old - 1]
        index[old] = len(index) + 1
        lines.append('v %s %s %s' % (_fmt(x), _fmt(y - drop), _fmt(z)))
    # The feet: boxes from the desk up to the shell.
    feet = []
    for cx, cz in FEET:
        base = len(index) + len(feet) * 8
        x0, x1, z0, z1 = cx - FOOT_HALF, cx + FOOT_HALF, cz - FOOT_HALF, cz + FOOT_HALF
        for x, y, z in ((x0, 0, z0), (x1, 0, z0), (x1, top, z0), (x0, top, z0),
                        (x0, 0, z1), (x1, 0, z1), (x1, top, z1), (x0, top, z1)):
            lines.append('v %s %s %s' % (_fmt(x), _fmt(y), _fmt(z)))
        feet.append(base)
    for o in kept:
        lines.append('o ' + o['name'])
        for kind, value in o['faces']:
            if kind == 'usemtl':
                lines.append('usemtl ' + value)
            else:
                lines.append('f ' + ' '.join(str(index[i]) for i in value))
    lines += ['o Rubber feet', 'usemtl rubber']
    for base in feet:
        for face in ((1, 4, 3, 2), (5, 6, 7, 8), (1, 5, 8, 4),
                     (2, 3, 7, 6), (1, 2, 6, 5), (4, 8, 7, 3)):
            lines.append('f ' + ' '.join(str(base + c) for c in face))
    return '\n'.join(lines) + '\n'


def build(out=None):
    text = desktop(make_office_pack.current()[SOURCE].decode('utf-8'))
    if out is None:
        make_office_pack.update({make_office_pack.member(NAME): text.encode('utf-8')})
    else:
        os.makedirs(out, exist_ok=True)
        with open(os.path.join(out, NAME), 'w', newline='\n') as handle:
            handle.write(text)
    print(f'{NAME}: {text.count(chr(10) + "v ")} vertices')


if __name__ == '__main__':
    build(sys.argv[1] if len(sys.argv) > 1 else None)
