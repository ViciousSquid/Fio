"""A Prop whose model has a GUI screen: its Properties offer Edit GUI..., and
the GUI Editor lays out the screen's GUI on the Prop (engine.gui_models)."""

import json
import os

import pytest

pytest.importorskip("PyQt5", reason="the property panel is editor-tier")

from engine import gui_surface as gs                       # noqa: E402

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))

pytestmark = pytest.mark.qt


@pytest.fixture
def main_window(qt_app):
    from editor.main_window import MainWindow
    editor = MainWindow(ROOT)
    yield editor
    for window in list(getattr(editor, '_gui_editors', {}).values()):
        window.close()
        window.deleteLater()
    editor.unsaved_changes = False
    editor.close()
    editor.deleteLater()
    qt_app.processEvents()


def _prop(model):
    from editor.things import Prop
    return Prop.for_model(model, pos=[0, 0, 0])


def _panel(main_window, prop):
    from editor.property_editor import PropertyEditor
    panel = PropertyEditor(main_window)
    panel.current_object = prop
    panel.populate_for_thing(prop)
    return panel


def test_a_screen_model_offers_edit_gui_and_opens_the_gui_editor_on_the_prop(main_window):
    prop = _prop('Flat_Panel_Monitor.obj')
    main_window.state.things.append(prop)
    panel = _panel(main_window, prop)
    button = panel._widgets.get('prop_gui_screen_button')
    assert button is not None and button.text() == 'Edit GUI...'
    button.click()
    layout = gs.layout_for(prop, 'screen')
    assert layout is not None
    # The new GUI's canvas is the screen's shape: 16:9.
    width, height = gs.canvas_size(layout)
    assert width / height == pytest.approx(16 / 9, rel=0.02)
    window = next(iter(main_window._gui_editors.values()))
    assert window.is_model and window.layout is layout
    assert 'screen' in window.windowTitle()
    # A button laid out there fires its output on the Prop.
    window.add_element('button')
    names = [name for name, _ in gs.brush_outputs(prop)]
    assert any(name.startswith('On') and name not in ('OnGuiFocus', 'OnGuiBlur',
                                                      'OnGuiPage', 'OnGuiPress')
               for name in names)
    panel.deleteLater()


def test_a_gui_put_on_a_model_screen_draws_no_bezel_of_its_own(main_window, monkeypatch):
    """The model is the monitor: its bezel is round the screen already, so a
    terminal GUI's own would be a second one inside it."""
    from editor import gui_editor
    from tests.helpers.paths import repo_path
    prop = _prop('Retro_CRT_Monitor.obj')
    main_window.state.things.append(prop)
    window = gui_editor.GuiEditorWindow(main_window, prop, 'screen')
    try:
        assert gs.layout_for(prop, 'screen')['bezel'] is False          # a new GUI
        path = repo_path('assets', 'gui', 'terminal_mail.fiogui')
        assert gs.read_gui_file(path)['bezel'] is True
        monkeypatch.setattr(gui_editor.QFileDialog, 'getOpenFileName',
                            staticmethod(lambda *a, **k: (path, '')))
        window.load_gui()                                                # a loaded one
        layout = gs.layout_for(prop, 'screen')
        assert gs.is_terminal(layout) and layout['bezel'] is False
        assert gs.bezel_width(layout) == 0.0
        gui_editor._CLIPBOARD['layout'] = json.dumps(gs.read_gui_file(path))
        window.paste_gui()                                               # a pasted one
        assert gs.layout_for(prop, 'screen')['bezel'] is False
    finally:
        window.close()
        window.deleteLater()


def test_a_brush_face_keeps_the_terminal_bezel(qt_app):
    from editor import gui_editor
    brush = {'id': 'face', 'name': 'Screen', 'pos': [0.0, 0.0, 0.0],
             'size': [64.0, 48.0, 4.0], 'textures': {'north': 'tools/gui.png'}}
    window = gui_editor.GuiEditorWindow(None, brush, 'north')
    try:
        assert gs.layout_for(brush, 'north')['bezel'] is True
    finally:
        window.close()
        window.deleteLater()


def test_a_model_without_a_screen_has_no_gui_row(main_window):
    prop = _prop('Oil_Drum.obj')
    panel = _panel(main_window, prop)
    assert panel._widgets.get('prop_gui_screen_button') is None
    panel.deleteLater()


def test_the_gui_editor_finds_the_prop_again_after_an_undo(main_window):
    from editor.gui_editor import GuiEditorWindow
    prop = _prop('Info_Kiosk.obj')
    main_window.state.things.append(prop)
    window = GuiEditorWindow(main_window, prop, 'screen')
    try:
        assert gs.layout_for(prop, 'screen') is not None
        replacement = _prop('Info_Kiosk.obj')
        replacement.properties['id'] = prop.properties['id']
        main_window.state.things[main_window.state.things.index(prop)] = replacement
        assert window._live_brush() is replacement
    finally:
        window.close()
        window.deleteLater()


def test_a_list_offers_an_output_per_row_and_lists_each_rows_connections(qt_app):
    from PyQt5.QtWidgets import QCheckBox, QComboBox
    from editor import gui_editor
    brush = {'id': 'face', 'name': 'Screen', 'pos': [0.0, 0.0, 0.0],
             'size': [64.0, 48.0, 4.0], 'textures': {'north': 'tools/gui.png'}}
    window = gui_editor.GuiEditorWindow(None, brush, 'north')
    try:
        layout = window.layout
        layout['elements'].append(gs.new_element('list', 'Floors', [0, 0, 100, 100],
                                                 items=['Lobby', 'Roof']))
        window.select(len(layout['elements']) - 1)
        panel = window.props_area.widget()
        box = next(b for b in panel.findChildren(QCheckBox) if b.text() == 'Output per row')
        assert not box.isChecked()
        box.setChecked(True)
        qt_app.processEvents()
        assert window.selected_element()['row_outputs'] is True
        panel = window.props_area.widget()
        combos = [c for c in panel.findChildren(QComboBox)
                  if c.count() and c.itemData(0) == 'OnFloorsSelect']
        assert combos and [combos[0].itemData(i) for i in range(combos[0].count())] == [
            'OnFloorsSelect', 'OnFloorsLobby', 'OnFloorsRoof']
        combos[0].setCurrentIndex(2)
        assert window._actions_output == 'OnFloorsRoof'
    finally:
        window.close()
        window.deleteLater()


def test_the_editor_adds_a_split_flap_board_and_edits_its_rows(qt_app):
    from PyQt5.QtWidgets import QPlainTextEdit
    from editor import gui_editor
    brush = {'id': 'face', 'name': 'Screen', 'pos': [0.0, 0.0, 0.0],
             'size': [64.0, 48.0, 4.0], 'textures': {'north': 'tools/gui.png'}}
    window = gui_editor.GuiEditorWindow(None, brush, 'north')
    try:
        window.add_element('flapboard')
        element = window.selected_element()
        assert element['type'] == 'flapboard' and element['name'] == 'Board1'
        board = window.props_area.widget().findChildren(QPlainTextEdit)[0]
        board.setPlainText('LONDON\nPARIS')
        assert element['text'] == 'LONDON|PARIS'
        assert gs.bake(window.layout).size[0] > 0
    finally:
        window.close()
        window.deleteLater()
