"""Several terrains in the editor (engine.terrain_set).

* A terrain is added against another's side (add_neighbour_terrain), welded
  to it, and taken away again (remove_terrain) -- each one undo step.
* Each terrain keeps its id across undo/redo and a save and load.
* Selecting a terrain (Scene Hierarchy row, Shift+click in the Top view)
  makes it the one edited; each row locks its own terrain.
* A 2D resize never pushes one terrain over another.
"""

import json

import pytest
from PyQt5.QtCore import QPointF

from tests.helpers.worlds import box_brush

pytestmark = pytest.mark.qt

CS = 256.0


def _two(host):
    brush = box_brush('a', (0, 0, 0), (2 * CS, 32, 2 * CS))
    host.state.brushes.append(brush)
    one = host.convert_brush_to_terrain(brush)
    two = host.add_neighbour_terrain('+x', one)
    assert one is not None and two is not None
    return one, two


def _rect(terrain):
    (x0, x1), (z0, z1) = terrain.get_terrain_bounds()
    return x0, x1, z0, z1


def test_a_neighbour_is_added_welded_and_undone(main_window):
    host = main_window
    one, two = _two(host)
    assert len(host.terrains) == 2 and host.terrain is two
    assert _rect(two)[0] == pytest.approx(_rect(one)[1])     # edge to edge
    assert one._weld_members and two._weld_members           # welded
    assert one.id != two.id and len(host.state.terrains_data) == 2
    assert {r['id'] for r in host.state.terrains_data} == {one.id, two.id}

    host.undo()
    assert len(host.terrains) == 1 and host.terrain.id == one.id
    assert not host.terrain._weld_members
    host.redo()
    assert [t.id for t in host.terrains] == [one.id, two.id]
    assert all(t._weld_members for t in host.terrains)


def test_a_neighbour_that_would_overlap_is_refused(main_window):
    host = main_window
    one, two = _two(host)
    depth = len(host.state.undo_stack)
    # one's +x side is two's ground already.
    assert host.add_neighbour_terrain('+x', one) is None
    assert len(host.terrains) == 2 and len(host.state.undo_stack) == depth


def test_removing_one_terrain_keeps_the_other(main_window):
    host = main_window
    one, two = _two(host)
    assert host.remove_terrain(one)
    assert [t.id for t in host.terrains] == [two.id]
    assert not two._weld_members
    host.undo()
    assert sorted(t.id for t in host.terrains) == sorted([one.id, two.id])


def test_selecting_a_terrain_makes_it_the_one_edited(main_window):
    host = main_window
    one, two = _two(host)
    assert host.select_terrain(one)
    assert host.terrain is one and host.state.active_terrain_index == 0
    assert host.state.terrain_data['id'] == one.id
    assert host.select_terrain(two)
    assert host.terrain is two and host.state.active_terrain_index == 1


def test_the_hierarchy_has_a_row_a_terrain(main_window):
    host = main_window
    one, two = _two(host)
    host.update_all_ui()
    tree = host.scene_hierarchy.tree
    header = next(tree.topLevelItem(i) for i in range(tree.topLevelItemCount())
                  if tree.topLevelItem(i).text(0) == 'Terrain')
    rows = [header.child(i) for i in range(header.childCount())]
    assert [r.data(0, 0x0100) for r in rows] == [('terrain', 0), ('terrain', 1)]
    assert host.terrain is two
    tree.clearSelection()
    rows[0].setSelected(True)
    host.scene_hierarchy._apply_tree_selection()     # the row's terrain
    assert host.terrain is one and host.terrain_selected


def test_each_terrain_locks_on_its_own(main_window):
    host = main_window
    one, two = _two(host)
    host.set_terrain_locked(True, one)
    assert one.locked and not two.locked
    assert host.terrain_locked(one) and not host.terrain_locked(two)
    assert host.state.terrains_data[0].get('lock') is True
    assert not host.state.terrains_data[1].get('lock')
    host.set_terrain_locked(False, one)
    assert not host.terrain_locked(one)


def test_shift_click_in_the_top_view_picks_a_terrain(main_window):
    host = main_window
    one, two = _two(host)
    view = host.view_top
    x0, x1, z0, z1 = _rect(one)
    assert view._terrain_at_point(QPointF((x0 + x1) / 2, (z0 + z1) / 2)) is one
    x0, x1, z0, z1 = _rect(two)
    assert view._terrain_at_point(QPointF((x0 + x1) / 2, (z0 + z1) / 2)) is two
    assert view._terrain_at_point(QPointF(x1 + 5 * CS, z1 + 5 * CS)) is None


def test_a_resize_stops_at_a_neighbour(main_window):
    host = main_window
    one, two = _two(host)
    view = host.view_top
    before = _rect(one)
    assert one.resize_chunks(right=1)
    assert view._terrain_overlaps_another(one)
    one.resize_chunks(right=-1)
    assert _rect(one) == pytest.approx(before)
    assert not view._terrain_overlaps_another(one)


def test_several_terrains_save_and_load_with_their_ids(main_window, tmp_path):
    host = main_window
    one, two = _two(host)
    two.name = 'east'
    host._sync_terrain_records()
    data = host.state.get_level_data()
    path = tmp_path / 'two.json'
    path.write_text(json.dumps(data))
    host.load_level_file(str(path))
    assert [t.id for t in host.terrains] == [one.id, two.id]
    assert host.terrains[1].name == 'east'
    assert all(t._weld_members for t in host.terrains)
