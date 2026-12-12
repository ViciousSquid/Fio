"""The GUI Editor's Elements tab: + adds an element, - deletes one; the
screen's settings are a click on an empty part of the canvas."""

import pytest

pytest.importorskip('PyQt5')

pytestmark = pytest.mark.qt


@pytest.fixture
def editor(qt_app):
    from editor import gui_editor
    brush = {'id': 'bar', 'name': 'Screen', 'pos': [0.0, 0.0, 0.0],
             'size': [64.0, 64.0, 4.0], 'textures': {'north': 'tools/gui.png'}}
    window = gui_editor.GuiEditorWindow(None, brush, 'north')
    window.resize(1000, 700)
    window.show()
    yield window
    window.close()
    window.deleteLater()


def test_plus_and_minus_replace_screen_settings_and_the_toolbars_add_and_del(editor):
    from PyQt5.QtWidgets import QPushButton, QToolButton
    texts = {b.text() for b in editor.findChildren(QToolButton)}
    assert '+' in texts and '-' in texts
    assert not texts & {'Add', 'Del'}
    assert not [b for b in editor.findChildren(QPushButton) if b.text() == 'Screen settings']
    # Square, green and red.
    assert '#2E7D32' in editor.add_button.styleSheet()
    assert '#C62828' in editor.delete_button.styleSheet()
    assert 'border-radius: 0px' in editor.add_button.styleSheet()


def test_plus_adds_each_kind_and_minus_deletes_the_selected(editor):
    from engine import gui_surface as gs
    actions = editor.add_button.menu().actions()
    assert [a.text() for a in actions] == ['Text', 'Button', 'Image', 'List', 'Split-flap board']
    before = len(gs.elements(editor.layout))
    actions[1].trigger()
    assert len(gs.elements(editor.layout)) == before + 1
    assert gs.elements(editor.layout)[-1]['type'] == 'button'
    editor.delete_button.click()
    assert len(gs.elements(editor.layout)) == before


def test_modern_buttons_have_square_corners():
    from engine import gui_surface as gs
    layout = gs.new_layout([384, 512])
    layout['background_colour'] = [10, 10, 10]
    layout['border_width'] = 0
    layout['elements'] = [gs.new_element('button', 'Go', [100, 100, 200, 200], text='',
                                         fill=[200, 0, 0], border=[200, 0, 0])]
    image = gs.bake(layout, scale=1.0)
    for x, y in ((101, 101), (298, 101), (101, 298), (298, 298)):
        assert image.getpixel((x, y))[:3] == (200, 0, 0), (x, y)


def test_plus_minus_sit_far_left_and_apply_far_right_under_both_tabs(editor):
    from PyQt5.QtWidgets import QApplication, QPushButton
    for tab in (0, 1):                      # Properties, Elements
        editor.tabs.setCurrentIndex(tab)
        QApplication.processEvents()
        assert editor.apply_button.isVisible() and editor.add_button.isVisible()
    column = editor.tabs.parentWidget()
    margins = column.layout().itemAt(1).layout().contentsMargins()
    plus, minus = editor.add_button.geometry(), editor.delete_button.geometry()
    apply = editor.apply_button.geometry()
    assert plus.left() == margins.left()
    assert abs(apply.right() + 1 - (column.width() - margins.right())) <= 2
    assert plus.right() < minus.left() < minus.right() < apply.left()
    # Orange and square; the only Apply in the window.
    assert '#F08000' in editor.apply_button.styleSheet()
    assert 'border-radius: 0px' in editor.apply_button.styleSheet()
    assert [b for b in editor.findChildren(QPushButton) if b.text() == 'Apply'] == [
        editor.apply_button]


def test_new_gui_starts_a_blank_gui_shaped_like_the_face(qt_app):
    import json
    from PyQt5.QtWidgets import QToolButton
    from editor import gui_editor
    from engine import gui_surface as gs

    with open('maps/Elevator_Test.json') as handle:
        brush = next(b for b in json.load(handle)['brushes']
                     if b.get('name') == 'Lift_Tablet')

    class Host:
        saves = 0

        def save_state(self):
            Host.saves += 1

    window = gui_editor.GuiEditorWindow(Host(), brush, 'east')
    try:
        gui = next(b for b in window.findChildren(QToolButton) if b.text() == 'GUI')
        actions = [a for a in gui.menu().actions() if not a.isSeparator()]
        assert actions[0].text() == 'New GUI'
        assert gs.elements(window.layout)
        actions[0].trigger()
        layout = gs.layout_for(brush, 'east')
        assert gs.elements(layout) == []
        frame = gs.face_frame(brush, 'east')
        assert gs.canvas_size(layout) == tuple(gs.canvas_for(frame.width, frame.height))
        assert Host.saves == 1, "one undo step"
        assert window.element_list.count() == 0
    finally:
        window.close()
        window.deleteLater()
