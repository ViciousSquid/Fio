""".fiogui files: a GUI saved from one face (GUI Editor > GUI > Save GUI As...)
and loaded onto another (Load GUI...), in assets/gui. The face keeps its own
copy, so a map never needs the file."""

import json
import os

import pytest

pytest.importorskip('PyQt5')
from engine import gui_surface as gs                  # noqa: E402

pytestmark = pytest.mark.qt


def _layout():
    layout = gs.new_layout([512, 320])
    layout['elements'] = [gs.new_element('button', 'Go', [10, 10, 100, 50], text='GO')]
    return layout


def test_a_gui_file_round_trips(tmp_path):
    path = tmp_path / 'gui' / 'panel.fiogui'
    gs.save_gui_file(_layout(), str(path))
    data = json.loads(path.read_text())
    assert data['format'] == 'fiogui' and data['version'] == 1
    assert gs.read_gui_file(str(path)) == _layout()


@pytest.mark.parametrize('text', ['not json', '[]', '{"format": "fiogui", "layout": 3}',
                                  '{"format": "fiogui", "version": 99, "layout": {}}'])
def test_what_is_not_a_gui_file_is_refused(text):
    with pytest.raises(ValueError):
        gs.layout_from_gui_file(text)


def test_the_shipped_lift_tablet_loads():
    layout = gs.read_gui_file(os.path.join('assets', 'gui', 'lift_tablet.fiogui'))
    assert [e['name'] for e in gs.elements(layout) if e['type'] == 'button'] == \
        ['Floor1', 'Floor2', 'Floor3']
    assert any(p.endswith('lift_tablet.fiogui') for p in gs.gui_files())


def _editor_on(main_window, brush):
    from editor.gui_editor import GuiEditorWindow
    main_window.state.brushes.append(brush)
    return GuiEditorWindow(main_window, brush, 'north')


def test_save_as_then_load_onto_another_face(main_window, tmp_path, monkeypatch):
    from editor import gui_editor
    source = {'pos': [0, 0, 0], 'size': [64, 64, 8], 'name': 'Panel A',
              'textures': {'north': 'tools/gui.png'}}
    target = {'pos': [200, 0, 0], 'size': [64, 64, 8], 'name': 'Panel B',
              'textures': {'north': 'tools/gui.png'}}
    gs.set_layout(source, 'north', _layout())
    window = _editor_on(main_window, source)
    asked = {}

    def save_name(parent, caption, start, filters):
        asked['start'] = start
        return str(tmp_path / 'saved'), filters        # no extension typed

    monkeypatch.setattr(gui_editor.QFileDialog, 'getSaveFileName', staticmethod(save_name))
    window.save_gui_as()
    # Offered in assets/gui, named after the brush.
    assert asked['start'].replace(os.sep, '/').endswith('assets/gui/Panel_A.fiogui')
    saved = tmp_path / 'saved.fiogui'
    assert saved.is_file()
    window.close()

    other = _editor_on(main_window, target)
    monkeypatch.setattr(gui_editor.QFileDialog, 'getOpenFileName',
                        staticmethod(lambda *a: (str(saved), '')))
    other.load_gui()
    assert gs.find_element(gs.layout_for(target, 'north'), 'Go')['text'] == 'GO'
    # Its own copy: editing it leaves the file and the first face alone.
    gs.find_element(gs.layout_for(target, 'north'), 'Go')['text'] = 'CHANGED'
    assert gs.find_element(gs.layout_for(source, 'north'), 'Go')['text'] == 'GO'
    assert gs.find_element(gs.read_gui_file(str(saved)), 'Go')['text'] == 'GO'
    other.close()


def test_a_bad_file_is_reported_and_changes_nothing(main_window, tmp_path, monkeypatch):
    from editor import gui_editor
    brush = {'pos': [0, 0, 0], 'size': [64, 64, 8], 'textures': {'north': 'tools/gui.png'}}
    gs.set_layout(brush, 'north', _layout())
    window = _editor_on(main_window, brush)
    bad = tmp_path / 'bad.fiogui'
    bad.write_text('nonsense')
    monkeypatch.setattr(gui_editor.QFileDialog, 'getOpenFileName',
                        staticmethod(lambda *a: (str(bad), '')))
    window.load_gui()
    assert 'Could not load bad.fiogui' in window.status.text()
    assert gs.layout_for(brush, 'north') == _layout()
    window.close()
