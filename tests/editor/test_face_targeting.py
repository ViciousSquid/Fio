"""Texturing a face changes that face, and nothing touches a face unasked.

Three ways an edit used to land on the wrong face, each reproduced with a
real mouse and keyboard before it was fixed:

* Return anywhere in the Surface Inspector pressed its default button,
  **Apply**, which put the Asset Browser's texture on the face the panel was
  bound to -- the one textured last;
* the mouse wheel over the Inspector's Face picker bound the panel to another
  face of the brush, and over a number field changed that face's shift,
  scale or rotation, with nothing clicked;
* a Face Mode click that moved a few pixels counted as a drag: nothing was
  textured and the Inspector stayed on the face before, where the next edit
  then landed.
"""

from types import SimpleNamespace

import pytest
from PyQt5.QtCore import QEvent, QPoint, QPointF, Qt
from PyQt5.QtGui import QMouseEvent, QWheelEvent
from PyQt5.QtTest import QTest
from PyQt5.QtWidgets import QAbstractSpinBox, QApplication, QComboBox, QPushButton

from engine import brush_faces
from tests.helpers.worlds import box_brush

pytestmark = pytest.mark.qt

TAGS = ('north', 'south', 'east', 'west', 'top', 'down')


def _settle():
    for _ in range(4):
        QApplication.processEvents()


def _textures(*brushes):
    return {(b['name'], tag): brush_faces.face_record(b, tag).get('texture')
            for b in brushes for tag in TAGS}


def _changed(before, *brushes):
    now = _textures(*brushes)
    return sorted(key for key in now if now[key] != before[key])


@pytest.fixture
def scene(main_window, tmp_path):
    host = main_window
    first = box_brush('first', (0.0, 64.0, -300.0), (128.0, 128.0, 128.0))
    second = box_brush('second', (400.0, 64.0, -300.0), (128.0, 128.0, 128.0))
    for brush in (first, second):
        brush['textures'] = {tag: 'default.png' for tag in TAGS}
        host.state.brushes.append(brush)
    host.state.ensure_entity_ids()
    host.state.mark_world_changed()
    host.asset_browser.tab_textures.selected_item = SimpleNamespace(
        file_path='assets/textures/caulk.jpg')
    host.asset_browser.tabs.setCurrentWidget(host.asset_browser.tab_textures)
    host.toggle_face_mode(True)
    _settle()
    return host, first, second


def _pick(host, texture):
    host.asset_browser.tab_textures.selected_item = SimpleNamespace(
        file_path='assets/textures/' + texture)


def _mouse(kind, pos, button=Qt.LeftButton, buttons=Qt.LeftButton):
    return QMouseEvent(kind, QPointF(pos), button, buttons, Qt.NoModifier)


def _over(view, monkeypatch, face):
    """The cursor is over *face* (``(brush, tag)``, or None for nothing)."""
    def under(pos=None):
        view.hovered_face_info = face
        return face
    monkeypatch.setattr(view, 'face_under_cursor', under)


def _click(view, monkeypatch, face, at=QPoint(100, 100)):
    _over(view, monkeypatch, face)
    view.mousePressEvent(_mouse(QEvent.MouseButtonPress, at))
    view.mouseReleaseEvent(_mouse(QEvent.MouseButtonRelease, at, buttons=Qt.NoButton))
    _settle()


# -- the click itself ---------------------------------------------------------

def test_a_click_textures_the_face_clicked_and_no_other(scene, monkeypatch):
    host, first, second = scene
    view = host.view_3d
    before = _textures(first, second)
    _click(view, monkeypatch, (first, 'east'))
    assert _changed(before, first, second) == [('first', 'east')]

    _pick(host, 'default.png')
    _pick(host, 'nodraw.jpg')
    before = _textures(first, second)
    _click(view, monkeypatch, (second, 'top'))
    assert _changed(before, first, second) == [('second', 'top')]
    assert host.surface_inspector.target == (second, 'top')


def test_a_press_whose_release_was_lost_is_not_finished_by_a_later_click(scene, monkeypatch):
    host, first, second = scene
    view = host.view_3d
    _over(view, monkeypatch, (first, 'east'))
    view.mousePressEvent(_mouse(QEvent.MouseButtonPress, QPoint(100, 100)))
    assert view._face_mode_press is not None
    # ...the release never reaches the view. The next click is on nothing.
    _pick(host, 'nodraw.jpg')
    before = _textures(first, second)
    _click(view, monkeypatch, None, at=QPoint(300, 200))
    assert _changed(before, first, second) == []
    assert view._face_mode_press is None


def test_a_release_after_face_mode_was_left_textures_nothing(scene, monkeypatch):
    host, first, second = scene
    view = host.view_3d
    _over(view, monkeypatch, (first, 'east'))
    view.mousePressEvent(_mouse(QEvent.MouseButtonPress, QPoint(100, 100)))
    host.toggle_face_mode(False)
    before = _textures(first, second)
    view.mouseReleaseEvent(_mouse(QEvent.MouseButtonRelease, QPoint(100, 100),
                                  buttons=Qt.NoButton))
    assert _changed(before, first, second) == []


# -- a click with an unsteady hand --------------------------------------------

def test_a_click_that_moves_but_cannot_drag_is_still_a_click(scene, monkeypatch):
    host, first, second = scene
    view = host.view_3d
    _click(view, monkeypatch, (first, 'east'))          # the face before
    monkeypatch.setattr(view.components, '_begin_face_mode_drag', lambda pos: False)
    _pick(host, 'nodraw.jpg')
    before = _textures(first, second)
    _over(view, monkeypatch, (second, 'north'))
    view.mousePressEvent(_mouse(QEvent.MouseButtonPress, QPoint(100, 100)))
    for dx in range(1, 8):
        view.mouseMoveEvent(_mouse(QEvent.MouseMove, QPoint(100 + dx, 100),
                                   button=Qt.NoButton))
    view.mouseReleaseEvent(_mouse(QEvent.MouseButtonRelease, QPoint(107, 100),
                                  buttons=Qt.NoButton))
    _settle()
    assert _changed(before, first, second) == [('second', 'north')]
    assert host.surface_inspector.target == (second, 'north')


class _Dragging:
    """A component controller in the middle of a drag."""
    drag = object()


def _end_a_face_drag(view, monkeypatch, face, release_at, moved):
    # The stand-in controller is there for the release only: the window asks
    # the real one about component modes whenever it repaints.
    with monkeypatch.context() as patch:
        patch.setattr(view.components, '_components', lambda: _Dragging)
        patch.setattr(view.components, '_end_component_drag', lambda: moved)
        view._face_mode_drag_face = face
        view.component_drag_origin = QPoint(100, 100)
        view.mouseReleaseEvent(_mouse(QEvent.MouseButtonRelease, release_at,
                                      buttons=Qt.NoButton))
    view.component_drag_origin = None
    _settle()


def test_a_drag_of_a_few_pixels_that_moved_nothing_is_a_click(scene, monkeypatch):
    host, first, second = scene
    view = host.view_3d
    _click(view, monkeypatch, (first, 'east'))
    _pick(host, 'nodraw.jpg')
    before = _textures(first, second)
    _end_a_face_drag(view, monkeypatch, (second, 'north'), QPoint(106, 101), moved=False)
    assert _changed(before, first, second) == [('second', 'north')]
    assert host.surface_inspector.target == (second, 'north')
    assert view._face_mode_drag_face is None


def test_a_real_drag_textures_nothing_and_the_inspector_follows_it(scene, monkeypatch):
    host, first, second = scene
    view = host.view_3d
    _click(view, monkeypatch, (first, 'east'))
    _pick(host, 'nodraw.jpg')
    before = _textures(first, second)
    _end_a_face_drag(view, monkeypatch, (second, 'north'), QPoint(190, 100), moved=True)
    assert _changed(before, first, second) == []
    assert host.surface_inspector.target == (second, 'north')


def test_a_long_drag_back_to_where_it_began_textures_nothing(scene, monkeypatch):
    host, first, second = scene
    view = host.view_3d
    before = _textures(first, second)
    _end_a_face_drag(view, monkeypatch, (second, 'north'), QPoint(160, 100), moved=False)
    assert _changed(before, first, second) == []


# -- the Surface Inspector does nothing unasked ------------------------------

@pytest.fixture
def panel(scene, monkeypatch):
    host, first, second = scene
    _click(host.view_3d, monkeypatch, (first, 'east'))
    return host, host.surface_inspector, first, second


def test_no_inspector_button_is_a_default_button(panel):
    _host, inspector, _first, _second = panel
    buttons = inspector.findChildren(QPushButton)
    assert len(buttons) > 5
    assert not [b.text() for b in buttons if b.autoDefault() or b.isDefault()]


@pytest.mark.parametrize("key", [Qt.Key_Return, Qt.Key_Enter])
def test_return_in_the_inspector_applies_no_texture(panel, key):
    host, inspector, first, second = panel
    _pick(host, 'nodraw.jpg')
    before = _textures(first, second)
    for widget in (inspector, inspector.hshift, inspector.face_combo):
        QTest.keyClick(widget, key)
        _settle()
    assert _changed(before, first, second) == []


def test_apply_still_applies_when_it_is_clicked(panel):
    host, inspector, first, second = panel
    _pick(host, 'nodraw.jpg')
    before = _textures(first, second)
    inspector.apply_tex_btn.click()
    _settle()
    assert _changed(before, first, second) == [('first', 'east')]


def _wheel(widget):
    centre = QPointF(widget.rect().center())
    event = QWheelEvent(centre, QPointF(widget.mapToGlobal(centre.toPoint())),
                        QPoint(0, -120), QPoint(0, -120), Qt.NoButton,
                        Qt.NoModifier, Qt.ScrollUpdate, False)
    QApplication.sendEvent(widget, event)
    _settle()


def test_the_wheel_over_the_face_picker_does_not_change_the_face(panel):
    _host, inspector, first, _second = panel
    inspector.setFocus()
    _wheel(inspector.face_combo)
    assert inspector.target == (first, 'east')


def test_the_wheel_over_a_number_field_does_not_change_the_face(panel):
    _host, inspector, first, _second = panel
    inspector.setFocus()
    before = dict(brush_faces.face_record(first, 'east'))
    fields = inspector.findChildren(QAbstractSpinBox)
    assert len(fields) >= 4
    for field in fields:
        _wheel(field)
    assert dict(brush_faces.face_record(first, 'east')) == before


def test_a_field_that_was_clicked_into_takes_the_wheel(panel):
    _host, inspector, first, _second = panel
    inspector.show()
    inspector.activateWindow()
    QTest.qWaitForWindowActive(inspector, 500)
    before = dict(brush_faces.face_record(first, 'east'))
    inspector.hshift.setFocus()
    _settle()
    if not inspector.hshift.hasFocus():
        pytest.skip("this display gives no keyboard focus")
    _wheel(inspector.hshift)
    assert dict(brush_faces.face_record(first, 'east')) != before


def test_hovering_the_wheel_gives_a_control_no_focus(panel):
    _host, inspector, _first, _second = panel
    for control in (*inspector.findChildren(QComboBox),
                    *inspector.findChildren(QAbstractSpinBox)):
        assert control.focusPolicy() == Qt.StrongFocus
