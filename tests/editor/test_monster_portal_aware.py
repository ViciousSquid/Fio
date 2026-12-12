"""The Monster's "Portal awareness" flag (``portal_aware``): a checkbox
among the monster's behaviour flags, off by default (and for a map saved
before it existed), kept through saving and loading the map."""
import json

import pytest

pytest.importorskip("PyQt5")

from editor.editor_state import EditorState        # noqa: E402
from editor.things import Monster                   # noqa: E402
from tests.helpers.worlds import make_thing         # noqa: E402

pytestmark = pytest.mark.qt


def _panel(main_window, monster):
    main_window.state.things.append(monster)
    main_window.set_selected_objects([monster])     # shows its panel
    return main_window.property_editor


def test_a_new_monster_is_not_portal_aware():
    assert Monster(pos=[0, 0, 0], properties={}).properties['portal_aware'] is False


def test_a_monster_from_an_older_map_is_not_portal_aware():
    state = EditorState()
    state.things = [make_thing(Monster, "grunt", (0, 96, 0))]
    data = json.loads(json.dumps(state.get_level_data()))
    for thing in data['things']:
        thing['properties'].pop('portal_aware', None)
    loaded = EditorState()
    loaded.load_from_data(data)
    grunt, = [t for t in loaded.things if isinstance(t, Monster)]
    assert grunt.properties['portal_aware'] is False


def test_the_checkbox_is_among_the_flags_and_off_by_default(main_window):
    main_window.state.clear_scene()
    monster = make_thing(Monster, "grunt", (0, 96, 0))
    editor = _panel(main_window, monster)
    cb = editor._widgets['monster_flag_portal_aware']
    assert cb.text() == 'Portal awareness'
    assert cb.parent().title() == 'Behaviour Flags'
    assert 'portal' in cb.toolTip().lower()
    assert not cb.isChecked()


def test_checking_it_sets_the_property_and_it_survives_save_and_load(main_window):
    main_window.state.clear_scene()
    monster = make_thing(Monster, "grunt", (0, 96, 0))
    editor = _panel(main_window, monster)
    editor._widgets['monster_flag_portal_aware'].setChecked(True)
    assert monster.properties['portal_aware'] is True
    data = json.loads(json.dumps(main_window.state.get_level_data()))
    loaded = EditorState()
    loaded.load_from_data(data)
    grunt, = [t for t in loaded.things if isinstance(t, Monster)]
    assert grunt.properties['portal_aware'] is True
    main_window.state.clear_scene()
    editor = _panel(main_window, grunt)
    assert editor._widgets['monster_flag_portal_aware'].isChecked()
