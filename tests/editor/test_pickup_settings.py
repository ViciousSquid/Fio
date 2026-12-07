"""Settings > Appearance > Pickups, and a pickup's "Lit by world" box.

* The Pickups group sits directly under Glasses: "Pickup style" (Neon/Flat)
  and "Rotates"; nothing saved means Neon, rotating.
* The choice is kept in settings.ini (``[Appearance] pickup_style`` and
  ``pickup_rotates``) like the glasses.
* A collectible Prop shows "Lit by world" in the property editor, ticked
  unless the map says otherwise, and the box writes ``collect_lit``.
"""

import configparser
import os

import pytest

pytest.importorskip("PyQt5", reason="the settings window and property panel are editor-tier")

from PyQt5.QtWidgets import QGroupBox                                   # noqa: E402

from engine.pickup_look import (CLASSIC_LOOK, DEFAULT_LOOK, PickupLook,  # noqa: E402
                                pickup_look_from, store_pickup_look)

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))

pytestmark = pytest.mark.qt


def _settings(config):
    from editor.SettingsWindow import SettingsWindow
    cwd = os.getcwd()
    os.chdir(ROOT)              # thumbnails load from assets/ like the app
    try:
        return SettingsWindow(config)
    finally:
        os.chdir(cwd)


def _appearance_tab(dialog):
    for i in range(dialog.tabs.count()):
        if dialog.tabs.tabText(i) == 'Appearance':
            return dialog.tabs.widget(i)
    raise AssertionError("no Appearance tab")


def test_the_default_is_neon_and_rotating():
    assert DEFAULT_LOOK == PickupLook('neon', True)
    assert pickup_look_from(configparser.ConfigParser()) == DEFAULT_LOOK
    assert CLASSIC_LOOK == PickupLook('flat', False)


def test_the_look_round_trips_through_the_config():
    config = configparser.ConfigParser()
    store_pickup_look(config, CLASSIC_LOOK)
    assert config.get('Appearance', 'pickup_style') == 'flat'
    assert config.getboolean('Appearance', 'pickup_rotates') is False
    assert pickup_look_from(config) == CLASSIC_LOOK
    config.set('Appearance', 'pickup_style', 'sparkly')        # not a style
    assert pickup_look_from(config).style == DEFAULT_LOOK.style


def test_the_pickups_group_sits_directly_under_glasses(qt_app):
    dialog = _settings(configparser.ConfigParser())
    tab = _appearance_tab(dialog)
    layout = tab.layout()
    groups = [layout.itemAt(i).widget() for i in range(layout.count())]
    groups = [g for g in groups if isinstance(g, QGroupBox)]
    titles = [g.title() for g in groups]
    glasses = next(i for i, t in enumerate(titles) if 'Glasses' in t)
    assert titles[glasses + 1] == 'Pickups'
    combo = dialog.pickup_style_combo
    assert [combo.itemText(i) for i in range(combo.count())] == ['Neon', 'Flat']
    assert dialog.pickup_rotates_checkbox.text() == 'Rotates'
    # Nothing saved yet: Neon, rotating.
    assert combo.currentText() == 'Neon'
    assert dialog.pickup_rotates_checkbox.isChecked()
    assert dialog.selected_pickup_look() == DEFAULT_LOOK


def test_the_choice_round_trips_through_settings_ini(qt_app):
    config = configparser.ConfigParser()
    dialog = _settings(config)
    dialog.pickup_style_combo.setCurrentIndex(dialog.pickup_style_combo.findData('flat'))
    dialog.pickup_rotates_checkbox.setChecked(False)
    dialog._save_settings()
    assert config.get('Appearance', 'pickup_style') == 'flat'
    assert config.getboolean('Appearance', 'pickup_rotates') is False

    again = _settings(config)
    assert again.selected_pickup_look() == CLASSIC_LOOK
    assert again.pickup_style_combo.currentText() == 'Flat'
    assert not again.pickup_rotates_checkbox.isChecked()


# -- Lit by world ---------------------------------------------------------------

@pytest.fixture
def panel(qt_app):
    from editor.main_window import MainWindow
    from editor.property_editor import PropertyEditor
    editor = MainWindow(ROOT)
    widget = PropertyEditor(editor)
    yield widget
    widget.deleteLater()
    editor.unsaved_changes = False
    editor.close()
    editor.deleteLater()
    qt_app.processEvents()


def _show(panel, prop):
    panel.current_object = prop
    panel.populate_for_thing(prop)
    assert panel._prop_lit_cb is not None, "the Prop inspector has no Lit by world box"
    return panel._prop_lit_cb


def test_a_pickup_shows_lit_by_world_ticked(panel):
    from engine.prop_entity import prop_physics
    prop = prop_physics(pos=[0, 0, 0])
    panel.current_object = prop
    panel.populate_for_thing(prop)
    panel.on_prop_collectible_toggled(True)
    box = panel._prop_lit_cb
    assert box.text() == 'Lit by world'
    assert box.isVisibleTo(panel)
    assert box.isChecked()

    box.setChecked(False)
    assert prop.properties['collect_lit'] is False
    box.setChecked(True)
    assert prop.properties['collect_lit'] is True


def test_the_box_follows_the_pickup_it_shows(panel):
    from engine.prop_entity import prop_physics
    unlit = prop_physics(pos=[0, 0, 0], properties={
        'collect_enabled': True, 'collect_type': 'item', 'collect_item': 'gun2',
        'collect_lit': False})
    assert not _show(panel, unlit).isChecked()
    lit = prop_physics(pos=[0, 0, 0], properties={
        'collect_enabled': True, 'collect_type': 'item', 'collect_item': 'gun2'})
    assert _show(panel, lit).isChecked()


def test_a_prop_that_is_not_collectible_hides_the_box(panel):
    from engine.prop_entity import prop_physics
    prop = prop_physics(pos=[0, 0, 0])
    box = _show(panel, prop)
    assert not box.isVisibleTo(panel)
