"""Emit the split-flap boards' flaps as Python draws them, for fio-app's
``gui_flaps`` test: every quad of a board at rest and while it turns.

    PYTHONHASHSEED=0 python fio-rs/diff/python/emit_splitflap_quads_fixtures.py

The oracle is the real ``GuiSurfaceRenderer._board_vertices`` (it needs no
GL). The fixture (``diff/fixtures/splitflap_quads.json``): per board its
brush and, per moment, the clock, the text and the vertices (x, y, z, u, v,
shade), rounded.
"""
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.normpath(os.path.join(HERE, '..', 'fixtures', 'splitflap_quads.json'))
sys.path.insert(0, os.path.normpath(os.path.join(HERE, '..', '..', '..')))

from engine import gui_surface as gs, gui_surface_gl as gl  # noqa: E402

runs = []
for name, face, more in (('one', 'north', {'rows': 2, 'cols': 5}),
                         ('two', 'east', {'rows': 1, 'cols': 4, 'align': 'right', 'flip_rate': 23})):
    element = {'type': 'flapboard', 'name': 'Flaps', 'rect': [20, 30, 400, 200], 'text': 'AB|C', **more}
    layout = {'size': [512, 300], 'enabled': True, 'elements': [element]}
    brush = {'id': name, 'pos': [40, 100, -60], 'size': [160, 90, 200], 'gui_faces': {face: layout},
             'textures': {face: 'tools/gui.png'}}
    renderer = gl.GuiSurfaceRenderer()
    first = json.loads(json.dumps(brush))
    shot = gl.GuiFace((name, face), brush, face, layout, gs.face_frame(brush, face, layout))
    moments = []
    for clock, text in ((3.0, 'AB|C'), (3.1, 'CD|9'), (3.3, 'CD|9'), (3.45, 'CD|9'), (3.62, 'CD|9'),
                        (3.71, 'CD|9'), (4.2, 'X'), (4.93, 'X'), (12.0, 'X')):
        element['text'] = text
        v = renderer._board_vertices(shot, 0, element, None, clock)
        moments.append([clock, text, [[round(float(x), 5) for x in row] for row in v]])
    runs.append({'brush': first, 'face': face, 'moments': moments})

with open(OUT, 'w', encoding='utf-8') as f:
    json.dump(runs, f, separators=(',', ':'))
    f.write('\n')
print(OUT, os.path.getsize(OUT))
