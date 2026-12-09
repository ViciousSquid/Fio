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
from engine.terrain import Terrain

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
    # One name everywhere: the row's is the editor's.
    assert [r.text(0) for r in rows] == [host.terrain_label(one), host.terrain_label(two)]
    assert rows[0].text(0) == f"Terrain 1 ({one.biome.name})"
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


# -- the Terrain Editor's terrain list ------------------------------------------

def _combo_texts(panel):
    combo = panel.terrain_combo
    return [combo.itemText(i) for i in range(combo.count())]


def test_the_terrain_editor_lists_the_maps_terrains(main_window):
    host = main_window
    one, two = _two(host)
    host.open_terrain_editor()
    panel = host.terrain_editor_window
    assert panel.terrain is two
    texts = _combo_texts(panel)
    biome = one.biome.name
    assert texts == [f"Terrain 1 ({biome})", f"Terrain 2 ({two.biome.name})"]
    assert panel.terrain_combo.itemData(0) == one.id
    assert panel.terrain_id_label.text() == two.id[:6]
    assert panel.terrain_combo.currentIndex() == 1

    # Choosing one: it is the active terrain and the panel is about it.
    one.set_seed(1234)
    panel.on_terrain_chosen(0)
    assert host.terrain is one and panel.terrain is one
    assert panel.seed_spin.value() == 1234
    assert panel.terrain_combo.currentIndex() == 0


def test_the_list_follows_the_editor(main_window):
    host = main_window
    one, two = _two(host)
    host.select_terrain(one)
    host.open_terrain_editor()
    panel = host.terrain_editor_window
    host.select_terrain(two)                    # the hierarchy, or the 2D view
    assert panel.terrain is two and panel.terrain_combo.currentIndex() == 1
    host.rename_terrain(one, 'Meadow')
    assert _combo_texts(panel)[0] == "Meadow"
    three = host.add_neighbour_terrain('+x', two)
    assert three is not None and panel.terrain_combo.count() == 3
    assert panel.terrain is three
    host.remove_terrain(three)
    assert panel.terrain_combo.count() == 2 and panel.terrain in host.terrains


def test_one_terrain_is_listed_too_and_the_action_says_which(main_window):
    host = main_window
    brush = box_brush('a', (0, 0, 0), (CS, 32, CS))
    host.state.brushes.append(brush)
    one = host.convert_brush_to_terrain(brush)
    label = f"Terrain 1 ({one.biome.name})"
    assert label in host.terrain_action.toolTip()
    host.open_terrain_editor()
    assert _combo_texts(host.terrain_editor_window) == [label]
    host.rename_terrain(one, 'Hills')
    assert "Hills" in host.terrain_action.toolTip()


# -- every terrain has an id, always saved ----------------------------------------

def test_a_one_terrain_map_saves_its_terrains_id(main_window, tmp_path):
    host = main_window
    brush = box_brush('a', (0, 0, 0), (CS, 32, CS))
    host.state.brushes.append(brush)
    one = host.convert_brush_to_terrain(brush)
    data = host.state.get_level_data()
    assert data['terrain_data']['id'] == one.id
    assert 'additional_terrains' not in data and data['version'] == 5
    path = tmp_path / 'one.json'
    path.write_text(json.dumps(data))
    host.load_level_file(str(path))
    assert host.terrain.id == one.id
    host.undo() if host.state.undo_stack else None


def test_an_older_map_gets_ids_that_then_stay(main_window, tmp_path):
    from engine.terrain import Terrain
    host = main_window
    record = Terrain(seed=5).to_dict()
    record.pop('id')
    path = tmp_path / 'old.json'
    path.write_text(json.dumps({'version': 5, 'brushes': [], 'things': [],
                                'terrain_data': record}))
    host.load_level_file(str(path))
    given = host.terrain.id
    assert len(given) == 32 and host.state.terrain_data['id'] == given
    again = tmp_path / 'again.json'
    again.write_text(json.dumps(host.state.get_level_data()))
    host.load_level_file(str(again))
    assert host.terrain.id == given


def test_ids_survive_undo_and_the_world_play_builds(main_window):
    from engine.terrain import Terrain
    from engine.terrain_set import build_terrains, level_terrains
    host = main_window
    one, two = _two(host)
    host.remove_terrain(two)
    host.undo()
    assert [t.id for t in host.terrains] == [one.id, two.id]
    played = build_terrains(level_terrains(host.state.get_level_data()), Terrain)
    assert [t.id for t in played] == [one.id, two.id]


def test_a_copied_record_gets_a_fresh_id():
    from engine.terrain import Terrain
    from engine.terrain_set import build_terrains
    record = Terrain(seed=5).to_dict()
    copy = dict(record, offset_x=record.get('offset_x', 0.0) + 4096.0)
    a, b = build_terrains([record, copy], Terrain)
    assert a.id == record['id'] and b.id != a.id and len(b.id) == 32


def test_the_lists_label_reads_terrain_object_and_is_never_clipped(main_window, qt_app):
    host = main_window
    _two(host)
    host.open_terrain_editor()
    panel = host.terrain_editor_window
    label = panel.terrain_list_label
    assert label.text() == "Terrain Object:"
    strip = panel.terrain_strip
    # The whole strip (label, list, id) is royal purple with white text.
    for child in (label, panel.terrain_combo, panel.terrain_id_label):
        assert strip.isAncestorOf(child)
    qt_app.processEvents()
    pixel = strip.grab().toImage().pixelColor(2, strip.height() // 2)
    assert pixel.name().lower() == '#7851a9'
    assert label.palette().color(label.foregroundRole()).name() == '#ffffff'
    combo = panel.terrain_combo
    assert combo.palette().color(combo.foregroundRole()).name() == '#ffffff'
    idc = panel.terrain_id_label.palette().color(panel.terrain_id_label.foregroundRole())
    assert idc.name() == '#ffffff' and 150 <= idc.alpha() < 255
    assert strip.width() >= panel.width() - 40  # fills the panel's width
    host.set_terrain_editor_floating(True)
    panel.resize(260, 600)
    for _ in range(5):
        qt_app.processEvents()
    assert label.width() >= label.sizeHint().width()
    assert label.fontMetrics().horizontalAdvance(label.text()) <= label.contentsRect().width()


def test_the_blend_width_is_set_per_terrain_in_the_weld_border_group(main_window, qt_app):
    """The Terrain Editor's Weld / Border group sets the terrain's Blend
    Width; the wider of two welded terrains' is used on both sides, it is
    saved with the terrain, and choosing the other terrain shows its own."""
    from PyQt5.QtWidgets import QGroupBox
    host = main_window
    one, two = _two(host)
    host.select_terrain(one)
    host.open_terrain_editor()
    panel = host.terrain_editor_window
    qt_app.processEvents()
    spin = panel.blend_width_spin
    group = spin.parent()
    while group is not None and not isinstance(group, QGroupBox):
        group = group.parent()
    assert group is not None and group.title() == "Weld / Border"
    assert spin.value() == Terrain.DEFAULT_BLEND_WIDTH
    spin.setValue(4.0)
    assert one.blend_width == 4.0 and two.blend_width == Terrain.DEFAULT_BLEND_WIDTH
    assert one._weld_blend() == two._weld_blend() == 0.5 * 4.0 * one.chunk_size
    host.state.sync_terrain()
    assert one.to_dict()['blend_width'] == 4.0
    panel.on_terrain_chosen(1)
    qt_app.processEvents()
    assert panel.terrain is two and spin.value() == Terrain.DEFAULT_BLEND_WIDTH


def test_undo_restores_the_terrain_it_was_taken_of_not_the_one_selected(main_window):
    """A checkpoint's terrain fields (CSG, paint, stamps) are its terrain's:
    undone after another terrain is selected, they go back into the first,
    and the selected one keeps its own (they used to wipe it and give it the
    first's)."""
    host = main_window
    one, two = _two(host)
    host.set_active_terrain(two)
    assert two.subtract_aabb((CS * 2 + 10, -500.0, 10.0), (CS * 2 + 90, 500.0, 90.0))
    host.state.terrain_data = two.to_dict()
    host.set_active_terrain(one)
    host.state.save_state()                     # before the cut on one
    assert one.subtract_aabb((10.0, -500.0, 10.0), (90.0, 500.0, 90.0))
    host.state.terrain_data = one.to_dict()
    host.set_active_terrain(two)                # select the other, then undo

    host.undo()
    by_id = {t.id: t for t in host.terrains}
    records = {r['id']: r for r in host.state.terrains_data}
    assert by_id[one.id].csg_subtractions == []
    assert not records[one.id].get('csg_subtractions')
    assert by_id[two.id].csg_subtractions == [[CS * 2 + 10, -500.0, 10.0, CS * 2 + 90, 500.0, 90.0]]
    assert records[two.id]['csg_subtractions'] == by_id[two.id].csg_subtractions


def test_a_row_clicked_is_not_deleted_while_qt_selects_it(main_window, qt_app, monkeypatch):
    """Picking another terrain's row rebuilds the tree (the edited terrain
    changed), but not inside the tree's own selection signal: that deleted
    the row Qt was still selecting (an access violation on Windows). The rows
    are rebuilt once Qt is done, and show the new selection."""
    host = main_window
    one, two = _two(host)
    host.update_all_ui()
    hierarchy = host.scene_hierarchy
    tree = hierarchy.tree
    header = next(tree.topLevelItem(i) for i in range(tree.topLevelItemCount())
                  if tree.topLevelItem(i).text(0) == 'Terrain')
    first = header.child(0)
    cleared = []
    clear = tree.clear
    monkeypatch.setattr(tree, 'clear', lambda: (cleared.append(1), clear())[1])
    tree.clearSelection()

    first.setSelected(True)                       # through itemSelectionChanged
    assert host.terrain is one and host.terrain_selected
    assert not cleared, "the tree was cleared inside its own selection signal"

    qt_app.processEvents()
    assert cleared, "the rows were never brought up to date"
    header = next(tree.topLevelItem(i) for i in range(tree.topLevelItemCount())
                  if tree.topLevelItem(i).text(0) == 'Terrain')
    assert [header.child(i).isSelected() for i in range(header.childCount())] == [True, False]
