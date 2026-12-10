"""What a map of hundreds of GUI screens costs a frame and a tick.

The 1970s office has over four hundred screens -- a terminal on nearly every
desk -- and every one of them used to be worked out, looked up and drawn every
frame, and aimed at every tick, wherever it was. Now:

* a hidden screen (hidden by I/O, or parked by Big World) is not drawn, and
  cannot be aimed at;
* only the screens near the camera show their GUIs, in Play and in the
  editor; the rest are blank, all sharing one picture (``GUI_DRAW_DISTANCE``);
* a GUI nothing on which can change (no buttons, lists, boards, bound text
  or pages: ``is_interactive``) is baked once, as a still, and drawn as a
  picture -- no lookups, hover or animation per frame;
* a frame bakes at most a few pictures, nearest first, so a room of screens
  coming into view does not stall it;
* a model screen's frame is worked out again only when its Prop moves.
"""

import glm
import numpy as np
import pytest

pytestmark = pytest.mark.gl

from engine import gui_models, play_passes
from engine import gui_surface as gs
from engine import gui_surface_gl
from engine.logic_gui import LogicGui
from tests.helpers.worlds import box_brush

MONITOR = 'Flat_Panel_Monitor.obj'


class _Prop:
    def __init__(self, pos=(0.0, 0.0, 0.0), ident='prop-1', **props):
        self.pos = list(pos)
        self.properties = {'type': 'prop', 'render_mode': 'model', 'model_path': MONITOR,
                           'rotation': [0.0, 0.0, 0.0], 'scale': [1.0, 1.0, 1.0],
                           'name': ident, 'id': ident, **props}


def _text_layout():
    layout = gs.new_layout([640, 480])
    layout['elements'].append(gs.new_element('text', 'Mail', [10, 10, 600, 400]))
    return layout


def _button_layout():
    layout = _text_layout()
    layout['elements'].append(gs.new_element('button', 'Call', [10, 420, 200, 40]))
    return layout


def _screen(pos, ident, layout=None):
    prop = _Prop(pos, ident)
    gs.set_layout(prop, 'screen', layout if layout is not None else _text_layout())
    return prop


#: In front of a screen at the origin (the monitors face +Z).
EYE = (0.0, 20.0, 60.0)


@pytest.fixture(autouse=True)
def _fresh_models():
    gui_models.forget()
    yield
    gui_models.forget()


# --- which screens are collected -------------------------------------------------

def test_a_hidden_screen_is_not_drawn():
    shown, hidden = _screen((0, 0, 0), 'a'), _screen((30, 0, 0), 'b')
    hidden.properties['hidden'] = True
    faces = gui_surface_gl.collect([], EYE, [shown, hidden], dark=True)
    assert [f.brush for f in faces] == [shown]


def test_a_hidden_brush_screen_is_not_drawn():
    brush = box_brush('Panel', pos=(0, 48, 0), size=(48, 64, 8), id='Panel')
    brush.setdefault('textures', {})['south'] = gs.GUI_TEXTURE
    gs.set_layout(brush, 'south', gs.new_layout([384, 512]))
    eye = (0.0, 48.0, -100.0)
    assert len(gui_surface_gl.collect([brush], eye)) == 1
    brush['hidden'] = True
    assert gui_surface_gl.collect([brush], eye) == []


def test_screens_past_the_far_plane_are_not_collected():
    near, far = _screen((0, 0, 0), 'near'), _screen((0, 0, -9000), 'far')
    faces = gui_surface_gl.collect([], (0.0, 20.0, 60.0), [near, far], dark=True,
                                   max_distance=3000.0)
    assert [f.brush for f in faces] == [near]


def test_only_near_screens_show_their_gui_the_rest_are_blank():
    near, far = _screen((0, 0, 0), 'near'), _screen((0, 0, -2000), 'far')
    faces = gui_surface_gl.collect([], (0.0, 20.0, 60.0), [near, far], dark=True,
                                   near_distance=1024.0)
    by_prop = {f.brush.properties['id']: f for f in faces}
    assert not by_prop['near'].shared
    assert by_prop['near'].layout is near.properties[gs.LAYOUTS_KEY]['screen']
    assert by_prop['far'].shared
    assert by_prop['far'].layout is gui_surface_gl._dark()


@pytest.mark.parametrize('play', [True, False])
def test_the_screens_pass_blanks_far_screens_in_play_and_in_the_editor(play):
    near, far = _screen((0, 0, 0), 'near'), _screen((0, 0, -2000), 'far')
    drawn = []

    class _Fake:
        def draw(self, projection, view, faces, lookup=None, focus=None, seconds=None,
                 forget=True, keep=()):
            drawn.extend((f.brush.properties['id'], f.shared) for f in faces)

    class _State:
        render_table = None
        gui_focus = None

    screens = play_passes.GuiScreens()
    screens._renderer = _Fake()
    screens.draw(_State(), glm.perspective(1.2, 1.6, 1.0, 4000.0), None,
                 (0.0, 20.0, 60.0), [near, far], play=play)
    assert sorted(drawn) == [('far', True), ('near', False)]


def test_screens_facing_away_are_named_so_their_pictures_are_kept():
    facing, away = _screen((0, 0, 0), 'facing'), _screen((0, 0, 0), 'away')
    away.properties['rotation'] = [0.0, 180.0, 0.0]
    culled = []
    faces = gui_surface_gl.collect([], EYE, [facing, away], dark=True, culled=culled)
    assert [f.brush for f in faces] == [facing]
    assert culled == [('away', 'screen')]


def test_the_far_plane_is_read_off_the_projection():
    assert play_passes.far_plane(glm.perspective(1.2, 1.6, 1.0, 3000.0)) \
        == pytest.approx(3000.0, rel=1e-3)
    assert play_passes.far_plane(glm.ortho(-1, 1, -1, 1, 0.1, 100.0)) is None
    assert play_passes.far_plane(None) is None


# --- which GUIs are worked out every frame ---------------------------------------

def test_plain_text_is_static_and_anything_usable_or_bound_is_not():
    assert not gs.is_interactive(_text_layout())
    assert gs.is_interactive(_button_layout())
    bound = _text_layout()
    bound['elements'][0]['text'] = 'Floor {param.floor}'
    assert gs.is_interactive(bound)


def test_an_edit_is_seen_by_the_static_test():
    layout = _text_layout()
    assert not gs.is_interactive(layout)
    layout['elements'].append(gs.new_element('list', 'Rows', [0, 0, 10, 10]))
    gs.touch()
    assert gs.is_interactive(layout)


class _Renderer(gui_surface_gl.GuiSurfaceRenderer):
    """The renderer with its GL uploads and PIL bakes counted, not made."""

    def __init__(self, monkeypatch):
        super().__init__()
        self.bakes = []
        textures = iter(range(1, 10_000))
        monkeypatch.setattr(gui_surface_gl, '_upload',
                            lambda gl, gl_state, image, texture=None, repeat=False:
                            texture or next(textures))
        monkeypatch.setattr(gs, 'bake',
                            lambda layout, lookup=None, scale=None, animated=False:
                            self.bakes.append((id(layout), animated)))


def test_a_static_gui_is_baked_once_as_a_still(monkeypatch):
    renderer = _Renderer(monkeypatch)
    face = gui_surface_gl.collect([], EYE, [_screen((0, 0, 0), 'a')], dark=True)[0]
    calls = []
    monkeypatch.setattr(gs, 'bound_values',
                        lambda layout, lookup: calls.append(1) or ())
    first = renderer._face_texture(face, None)
    assert renderer._face_texture(face, None) == first
    assert renderer.bakes == [(id(face.layout), True)]
    assert calls == [], "a static GUI's values were looked up"


def test_far_screens_share_one_blank_picture(monkeypatch):
    renderer = _Renderer(monkeypatch)
    far = [_screen((x, 0, -3000), f'far{x}') for x in range(0, 300, 30)]
    faces = gui_surface_gl.collect([], EYE, far, dark=True, near_distance=1024.0)
    textures = {renderer._face_texture(f, None) for f in faces}
    assert len(faces) == 10 and len(textures) == 1
    assert len(renderer.bakes) == 1


def test_a_frame_bakes_only_its_share_and_the_rest_wait(monkeypatch):
    renderer = _Renderer(monkeypatch)
    screens = [_screen((x, 0, 0), f's{x}') for x in range(0, 150, 30)]
    faces = gui_surface_gl.collect([], EYE, screens, dark=True)
    renderer._bakes_left = renderer.BAKES_PER_DRAW
    got = [renderer._face_texture(f, None) for f in faces]
    budget = renderer.BAKES_PER_DRAW
    assert all(got[:budget]) and got[budget:] == [None] * (len(faces) - budget)
    renderer._bakes_left = renderer.BAKES_PER_DRAW
    assert all(renderer._face_texture(f, None) for f in faces[:2 * budget])


# --- frames and aim ----------------------------------------------------------------

def test_a_model_screens_frame_is_kept_until_the_prop_moves():
    prop = _screen((0, 0, 0), 'a')
    first = gs.face_frame(prop, 'screen')
    assert gs.face_frame(prop, 'screen') is first
    prop.pos = [10.0, 0.0, 0.0]
    moved = gs.face_frame(prop, 'screen')
    assert moved is not first
    assert np.allclose(moved.origin - first.origin, (10.0, 0.0, 0.0))
    prop.properties['rotation'] = [0.0, 90.0, 0.0]
    assert gs.face_frame(prop, 'screen') is not moved


class _Logic:
    pass


def test_aim_skips_hidden_and_far_screens_before_working_them_out(monkeypatch):
    gui = LogicGui.__new__(LogicGui)
    origin = np.array(EYE)
    near, far, hidden = (_screen((0, 0, 0), 'near'), _screen((0, 0, -5000), 'far'),
                         _screen((10, 0, 0), 'hidden'))
    hidden.properties['hidden'] = True
    assert gui._may_reach(near, origin, gs.USE_REACH)
    assert not gui._may_reach(far, origin, gs.USE_REACH)
    assert not gui._may_reach(hidden, origin, gs.USE_REACH)
    worked = []
    real = gs.face_frame
    monkeypatch.setattr(gs, 'face_frame',
                        lambda carrier, key, layout=None:
                        worked.append(carrier) or real(carrier, key, layout))
    monkeypatch.setattr(gui, 'brushes', lambda: [near, far, hidden], raising=False)
    monkeypatch.setattr(gui, '_blocked', lambda *a: False, raising=False)
    found = gui._nearest(origin, np.array((0.0, 0.0, -1.0)), gs.USE_REACH)
    assert worked == [near]
    assert found is not None and found[0] is near
