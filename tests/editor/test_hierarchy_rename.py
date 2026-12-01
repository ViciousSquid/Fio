"""Renaming an object gives its row new text; it does not rebuild the tree.

A rename used to rebuild every row of the Scene Hierarchy. When names are
all that changed and the rows would stand in the same order, the renamed
rows are given their text in place. The tree must then be, row for row,
the tree a full rebuild makes.
"""

import pytest

pytest.importorskip('PyQt5', reason='the hierarchy is a Qt widget')

from editor.scene_hierarchy import SceneHierarchy
from tests.editor.test_hierarchy_refresh import (       # noqa: F401  (fixture)
    HierarchyThing, hierarchy, hierarchy_rows)

pytestmark = pytest.mark.qt


def _scene(panel, sort_mode=SceneHierarchy.SORT_DEFAULT):
    brushes = [{'id': 'a', 'name': 'zebra', 'hidden': True, 'color': 'red'},
               {'id': 'b', 'name': 'alpha', 'lock': True},
               {'id': 'c'}, {'id': 'd', 'is_trigger': True},
               {'id': 'e', 'name': 'mid', 'group': 'g1'},
               {'id': 'f', 'name': 'other', 'group': 'g1'}]
    things = [HierarchyThing('prop', lock=True), HierarchyThing('lamp'),
              HierarchyThing('door', hidden=True)]
    state = panel.main_window.state
    state.brushes, state.things = brushes, things
    brushes, things = state.brushes, state.things       # the state's own lists
    panel.sort_mode = sort_mode
    panel._search_matches = set()
    state.selected_objects = [brushes[1], things[0]]
    panel.refresh_list()
    return state, brushes, things


def _rebuilds(panel, monkeypatch):
    calls = []
    real = panel._rebuild_items
    monkeypatch.setattr(panel, '_rebuild_items',
                        lambda key=None: (calls.append(1), real(key))[1])
    return calls


def _fresh_rows(panel):
    """The rows a full rebuild makes of the scene as it is now."""
    panel._rows = None
    panel._rows_key = None
    panel.refresh_list()
    return hierarchy_rows(panel)


@pytest.mark.parametrize('sort_mode', range(SceneHierarchy.SORT_MODE_COUNT))
def test_a_rename_that_keeps_the_order_retexts_the_row(hierarchy, monkeypatch, sort_mode):   # noqa: F811
    state, brushes, things = _scene(hierarchy, sort_mode)
    items_before = [item for item, _kind, _index in hierarchy._rows[1]]
    rebuilds = _rebuilds(hierarchy, monkeypatch)
    # Names that sort where the old ones did, in every sort mode.
    brushes[0]['name'] = 'zebras'
    things[1].name = things[1].properties['name'] = 'lamp2'
    hierarchy.refresh_list()
    in_place = hierarchy_rows(hierarchy)
    if sort_mode == SceneHierarchy.SORT_DEFAULT:
        assert rebuilds == []
        assert [item for item, _kind, _index in hierarchy._rows[1]] == items_before
    assert in_place == _fresh_rows(hierarchy)
    texts = [row[0] for row in in_place]
    assert 'zebras' in texts and 'lamp2' in texts and 'zebra' not in texts


def test_a_rename_in_the_default_order_never_rebuilds(hierarchy, monkeypatch):   # noqa: F811
    state, brushes, things = _scene(hierarchy)
    rebuilds = _rebuilds(hierarchy, monkeypatch)
    for name in ('a first name', 'zzz last', '', 'Mixed Case'):
        brushes[2]['name'] = name
        hierarchy.refresh_list()
        assert hierarchy_rows(hierarchy) == _fresh_rows(hierarchy)
    assert len(rebuilds) == 4               # only the _fresh_rows rebuilds


def test_a_rename_that_moves_the_row_rebuilds(hierarchy, monkeypatch):   # noqa: F811
    state, brushes, things = _scene(hierarchy, SceneHierarchy.SORT_ALPHABETICAL)
    rebuilds = _rebuilds(hierarchy, monkeypatch)
    brushes[0]['name'] = 'aaa first now'            # was 'zebra': sorts first
    hierarchy.refresh_list()
    assert rebuilds == [1]
    assert hierarchy_rows(hierarchy) == _fresh_rows(hierarchy)


def test_a_rename_with_anything_else_rebuilds(hierarchy, monkeypatch):   # noqa: F811
    state, brushes, things = _scene(hierarchy)
    rebuilds = _rebuilds(hierarchy, monkeypatch)
    brushes[1]['name'] = 'renamed'
    brushes[1]['hidden'] = True                     # and hidden: icon, colour
    hierarchy.refresh_list()
    assert rebuilds == [1]
    assert hierarchy_rows(hierarchy) == _fresh_rows(hierarchy)


def test_a_rename_keeps_the_selection(hierarchy, monkeypatch):   # noqa: F811
    state, brushes, things = _scene(hierarchy)
    brushes[1]['name'] = 'still selected'
    state.selected_objects = [brushes[1], brushes[3]]
    hierarchy.refresh_list()
    selected = sorted(row[0] for row in hierarchy_rows(hierarchy) if row[3])
    assert selected == sorted(['still selected', 'Trigger 4'])
    assert hierarchy_rows(hierarchy) == _fresh_rows(hierarchy)


def test_an_added_object_rebuilds(hierarchy, monkeypatch):   # noqa: F811
    state, brushes, things = _scene(hierarchy)
    rebuilds = _rebuilds(hierarchy, monkeypatch)
    state.brushes[0]['name'] = 'renamed'
    state.brushes.append({'id': 'new', 'name': 'new'})
    hierarchy.refresh_list()
    assert rebuilds == [1]
