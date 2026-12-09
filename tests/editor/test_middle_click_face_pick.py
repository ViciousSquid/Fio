"""Middle click in the 3D view is a second FACE button: it picks the face
under the cursor, and the next texture clicked in the Asset Browser goes on
it -- without Face Mode, and without applying anything at the click."""

import os

import pytest

pytest.importorskip('PyQt5')
from PyQt5.QtCore import QEvent, QPoint, QPointF, Qt  # noqa: E402
from PyQt5.QtGui import QMouseEvent                   # noqa: E402

from editor import face_texture as ft                 # noqa: E402
from tests.editor.test_surface_inspector import make_box  # noqa: E402

pytestmark = pytest.mark.qt


def _tile(path):
    return type('Tile', (), {'file_path': path, 'animated': False})()


def _middle_press(view):
    view.mousePressEvent(QMouseEvent(QEvent.MouseButtonPress, QPointF(QPoint(10, 10)),
                                     Qt.MiddleButton, Qt.MiddleButton, Qt.NoModifier))


@pytest.fixture
def scene(main_window, monkeypatch):
    brush = make_box()
    main_window.state.brushes.append(brush)
    tab = main_window.asset_browser.tab_textures
    main_window.asset_browser.tabs.setCurrentWidget(tab)
    monkeypatch.setattr(tab.model, 'refresh_path', lambda *_: None)
    monkeypatch.setattr(tab, 'stop_preview', lambda *_: None, raising=False)
    view = main_window.view_3d
    hit = {'face': (brush, 'north')}
    monkeypatch.setattr(view.picking, 'get_brush_face_at_coords',
                        lambda x, y: hit['face'])
    return main_window, view, tab, brush, hit


def _texture(brush, face):
    return os.path.basename(ft.get_transform(brush, face)['texture'])


def test_middle_click_picks_and_a_texture_click_applies(scene):
    window, view, tab, brush, _hit = scene
    assert not view.face_mode_active
    before = _texture(brush, 'north')
    _middle_press(view)
    assert window.texture_pick == (brush, 'north')
    assert not view.face_mode_active               # FACE's pick, not Face Mode
    assert _texture(brush, 'north') == before      # nothing applied at the click
    tab.select_item(_tile(os.path.join('assets', 'textures', 'brick.png')))
    assert _texture(brush, 'north') == 'brick.png'
    assert _texture(brush, 'south') == 'tex_south.png'
    # Still picked: browsing on tries the next texture on the same face.
    tab.select_item(_tile(os.path.join('assets', 'textures', 'metal.png')))
    assert _texture(brush, 'north') == 'metal.png'


def test_middle_click_on_nothing_lets_the_pick_go(scene):
    window, view, tab, brush, hit = scene
    _middle_press(view)
    hit['face'] = None
    _middle_press(view)
    assert window.texture_pick is None
    tab.select_item(_tile(os.path.join('assets', 'textures', 'brick.png')))
    assert _texture(brush, 'north') == 'tex_north.png'


def test_a_removed_brush_takes_no_texture(scene):
    window, view, tab, brush, _hit = scene
    _middle_press(view)
    window.state.brushes.remove(brush)
    tab.select_item(_tile(os.path.join('assets', 'textures', 'brick.png')))
    assert window.texture_pick is None
    assert _texture(brush, 'north') == 'tex_north.png'


def _key(window, key=Qt.Key_F, modifiers=Qt.NoModifier):
    from PyQt5.QtGui import QKeyEvent
    window.keyPressEvent(QKeyEvent(QEvent.KeyPress, key, modifiers))


def test_f_is_the_face_button(main_window):
    view = main_window.view_3d
    button = main_window.asset_browser.tab_textures.face_btn
    assert not view.face_mode_active
    _key(main_window)
    assert view.face_mode_active and button.isChecked()
    _key(main_window)
    assert not view.face_mode_active and not button.isChecked()


def test_shift_f_is_still_face_component_mode(main_window):
    _key(main_window, Qt.Key_F, Qt.ShiftModifier)
    assert not main_window.view_3d.face_mode_active
