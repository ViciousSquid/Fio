"""A Prop's built-in screen picture (engine.gui_models.shared_screen).

The 1970s office's terminals are far too small to use, so they hold no GUI:
each names the built-in ``terminal`` picture instead (``screen_picture``).
Every one shows the same layout object: one bake, one texture, one draw for
all of them, one measurement for their light -- and nothing to aim at or tick.
The models are unchanged; the e-mail test map keeps its GUI terminals.
"""
import json

import numpy as np
import pytest

pytestmark = pytest.mark.gl

from engine import gui_models
from engine import gui_surface as gs
from engine import gui_surface_gl as gsg
from engine import screen_light as sl

TERMINAL = 'assets/models/1970s/Terminal_70s.obj'


def _terminal(x=0.0, picture='terminal', yaw=180.0):
    from editor.things import Prop
    prop = Prop(pos=[x, 40.0, 0.0])
    prop.properties.update(model_path=TERMINAL, render_mode='model',
                           rotation=[0, yaw, 0], name='T%d' % int(x))
    if picture is not None:
        prop.properties['screen_picture'] = picture
    return prop


def test_every_prop_naming_it_shares_one_layout():
    a, b = _terminal(0.0), _terminal(100.0)
    layout = gui_models.shared_screen(a)
    assert layout is not None and layout is gui_models.shared_screen(b)
    assert gs.is_terminal(layout) and not gs.is_interactive(layout)
    assert gui_models.shared_screen(_terminal(picture=None)) is None
    assert gui_models.shared_screen(_terminal(picture='no such picture')) is None
    # Not a GUI: nothing for Play's GUI logic to find.
    assert not gs.carries_layouts(a)


def test_its_screens_are_shared_faces_near_and_far_in_play_and_the_editor():
    props = [_terminal(x) for x in (0.0, 120.0, 240.0)]
    layout = gui_models.shared_screen(props[0])
    eye = (0.0, 48.0, -400.0)
    for dark in (True, False):
        faces = gsg.collect([], eye=eye, things=props, dark=dark,
                            max_distance=100000.0, near_distance=10.0)
        assert len(faces) == 3
        assert all(f.shared and f.layout is layout for f in faces)
    # Without the property, Play still draws the screen switched off.
    plain = gsg.collect([], eye=eye, things=[_terminal(picture=None)], dark=True)
    assert len(plain) == 1 and plain[0].layout is not layout


def test_shared_faces_are_one_draw_per_picture():
    calls = []

    class _Renderer(gsg.GuiSurfaceRenderer):
        def _draw_face(self, face, lookup, focus, seconds):
            calls.append(('face', face.key))

        def _draw_shared(self, faces):
            calls.append(('shared', len(faces)))

        def _init_gl(self):
            return True

    class _GL:
        def __getattr__(self, name):
            return lambda *a, **k: None

    renderer = _Renderer.__new__(_Renderer)
    gsg.GuiSurfaceRenderer.__init__(renderer)
    renderer._gl = _GL()
    renderer._loc = {k: 0 for k in ('mvp', 'tex')}
    renderer._prog = renderer._vao = 0
    renderer._ok = True
    import engine.renderer.core.gl_state as gl_state
    props = [_terminal(x) for x in (0.0, 120.0, 240.0, 360.0)]
    faces = gsg.collect([], eye=(0.0, 48.0, -400.0), things=props, dark=True)
    import glm
    saved = {}
    for name in ('glUseProgram', 'glActiveTexture', 'glUniform1i', 'glEnable', 'glDepthFunc',
                 'glDepthMask', 'glDisable', 'glBlendFunc', 'glBindVertexArray'):
        saved[name] = getattr(gl_state, name)
        setattr(gl_state, name, lambda *a, **k: None)
    try:
        renderer.draw(glm.mat4(1.0), glm.mat4(1.0), faces, forget=False)
    finally:
        for name, fn in saved.items():
            setattr(gl_state, name, fn)
    assert calls == [('shared', 4)]


def test_triangles_from_a_fan():
    fan = np.arange(5 * 5, dtype=np.float32).reshape(5, 5)
    tris = gsg.GuiSurfaceRenderer._triangles(fan)
    assert tris.shape == (9, 5)
    assert [int(v) for v in tris[:, 0] // 5] == [0, 1, 2, 0, 2, 3, 0, 3, 4]


@pytest.fixture
def qapp():
    from PyQt5.QtWidgets import QApplication
    return QApplication.instance() or QApplication([])


@pytest.mark.qt
def test_the_picture_lights_the_room_green_measured_once(qapp):
    things = [_terminal(x) for x in np.arange(0.0, 40 * 64.0, 64.0)]
    lights = sl.ScreenLights()
    sl_batch, sl.BATCH = sl.BATCH, False
    try:
        out = None
        for _ in range(200):
            out = lights.lights([], things, structure=1)
            if out is not None and not lights._waiting:
                break
    finally:
        sl.BATCH = sl_batch
    assert out is not None and len(out[0]) == 40
    colours = out[1]
    assert (colours[:, 1] > colours[:, 0]).all() and (colours[:, 1] > colours[:, 2]).all()
    assert lights.measured == 1


def test_the_office_terminals_hold_no_gui_and_show_the_picture():
    with open('maps/Office_1970s.json') as handle:
        data = json.load(handle)
    terminals = [t['properties'] for t in data['things']
                 if str(t.get('properties', {}).get('model_path', '')).endswith('Terminal_70s.obj')]
    assert len(terminals) > 300
    assert not [p for p in terminals if gs.LAYOUTS_KEY in p]
    # All but the halls' two old terminals, which were left switched off.
    off = [p['name'] for p in terminals if p.get('screen_picture') != 'terminal']
    assert sorted(off) == ['Rooms/Halls/Off9_OldTerm', 'Rooms/Halls/Old_Term']
    # The e-mail test map keeps its GUI terminals.
    with open('maps/Email_Terminals_Test.json') as handle:
        email = json.load(handle)
    assert any(gs.LAYOUTS_KEY in t.get('properties', {}) for t in email['things'])
