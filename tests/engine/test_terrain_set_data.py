"""Several terrains to a map: the data (engine.terrain_set, phase 1).

* The first terrain is ``terrain_data`` as ever; the others are
  ``additional_terrains``, written only when there are any, so a one-terrain
  map saves byte for byte as it did (and an older build loads the first).
* Each terrain of a map with several keeps its id through a save.
* The editor holds them as ``terrains_data``; ``terrain_data`` is the first.
* A paint file keeps the others' paint by terrain id.
* A map file's terrains are validated: each record, and how many.
"""

import json

import pytest

from engine import terrain_set, terrain_stamp
from engine.level_validation import validate_level
from engine.terrain import Terrain


def _terrain(seed=1, x=0):
    terrain = Terrain(seed=seed)
    terrain.set_bounds(x, x + 1, 0, 1)
    return terrain


def test_a_one_terrain_record_has_its_id_and_no_other_new_key():
    """Every terrain's id is saved, a lone terrain's too; nothing else new
    unless it is set (name, height rect, gain, bias)."""
    terrain = _terrain()
    record = terrain.to_dict()
    assert record['id'] == terrain.id and len(terrain.id) == 32
    assert 'name' not in record
    again = Terrain()
    again.from_dict(record)
    assert again.id == terrain.id
    assert json.dumps(again.to_dict(), sort_keys=True) == json.dumps(record, sort_keys=True)


def test_a_record_without_an_id_gets_a_new_one():
    record = _terrain().to_dict()
    record.pop('id')
    a, b = Terrain(), Terrain()
    a.from_dict(record)
    b.from_dict(record)
    assert len(a.id) == 32 and a.id != b.id and a.to_dict()['id'] == a.id


def test_level_terrains_and_back():
    a, b, c = (_terrain(i, 2 * i).to_dict() for i in range(3))
    level = terrain_set.set_level_terrains({'version': 5}, [a])
    assert level == {'version': 5, 'terrain_data': a}
    assert terrain_set.level_terrains(level) == [a]
    level = terrain_set.set_level_terrains({'version': 5}, [a, b, c])
    assert level['terrain_data'] is a and level['additional_terrains'] == [b, c]
    assert terrain_set.level_terrains(level) == [a, b, c]
    assert terrain_set.level_terrains({'version': 5}) == []
    assert terrain_set.set_level_terrains(level, []) == {'version': 5}


def test_built_terrains_of_a_map_with_several_keep_their_ids():
    records = [_terrain(i, 2 * i).to_dict() for i in range(3)]
    terrains = terrain_set.build_terrains(records, Terrain)
    assert len({t.id for t in terrains}) == 3
    saved = [t.to_dict() for t in terrains]
    assert all('id' in r for r in saved)
    again = terrain_set.build_terrains(saved, Terrain)
    assert [t.id for t in again] == [t.id for t in terrains]
    one = terrain_set.build_terrains(records[:1], Terrain)
    assert one[0].to_dict()['id'] == records[0]['id']


def test_copied_ids_are_made_unique():
    record = _terrain().to_dict()
    record['id'] = 'same'
    terrains = terrain_set.build_terrains([record, dict(record)], Terrain)
    assert terrains[0].id == 'same' and terrains[1].id != 'same'


def test_terrains_past_the_chunk_budget_are_left_out():
    big = _terrain().to_dict()
    big.update(min_chunk_x=0, max_chunk_x=127, min_chunk_z=0, max_chunk_z=127)
    terrains = terrain_set.build_terrains([big] * 6, Terrain)
    assert len(terrains) == terrain_set.MAX_TOTAL_CHUNKS // (128 * 128)


@pytest.mark.qt                     # editor.editor_state is the editor's (PyQt5)
def test_the_editor_state_saves_one_terrain_as_ever_and_several_beside_it():
    from editor.editor_state import EditorState
    state = EditorState()
    first = _terrain().to_dict()
    state.terrain_data = first
    assert state.terrains_data == [first]
    level = state.get_level_data()
    assert level['terrain_data'] is first and 'additional_terrains' not in level

    terrains = terrain_set.build_terrains(
        [_terrain(i, 2 * i).to_dict() for i in range(2)], Terrain)
    state.terrains_data = [t.to_dict() for t in terrains]
    level = json.loads(json.dumps(state.get_level_data()))
    assert [r['id'] for r in terrain_set.level_terrains(level)] == [t.id for t in terrains]

    loaded = EditorState()
    loaded.load_from_data(level, save_undo=False)
    assert [r['id'] for r in loaded.terrains_data] == [t.id for t in terrains]
    assert loaded.terrain_data is loaded.terrains_data[0]
    assert loaded.terrain_record(terrains[1].id) is loaded.terrains_data[1]
    loaded.terrain_data = None
    assert loaded.terrains_data == [] and loaded.terrain_data is None


def test_a_one_terrain_maps_paint_file_has_no_terrains_key():
    level = terrain_set.set_level_terrains({'version': 5}, [_terrain().to_dict()])
    _for_map, paint = terrain_stamp.split_level(level)
    assert 'terrains' not in paint


def test_additional_terrains_are_validated():
    base = {'version': 5, 'brushes': [], 'things': [], 'terrain_data': _terrain().to_dict()}
    validate_level(dict(base, additional_terrains=[_terrain(2, 4).to_dict()]))
    with pytest.raises(ValueError):
        validate_level(dict(base, additional_terrains={'a': 1}))
    with pytest.raises(ValueError):
        validate_level(dict(base, additional_terrains=[{'seed': 'abc'}]))
    with pytest.raises(ValueError):
        validate_level(dict(base, additional_terrains=[{}] * terrain_set.MAX_TERRAINS))
    with pytest.raises(ValueError):
        validate_level(dict(base, additional_terrains=[{'id': 7}]))


def test_the_set_answers_heights_from_the_terrain_holding_the_point():
    a, b = _terrain(1, 0), _terrain(2, 2)           # 0..512 and 512..1024 in X
    terrains = terrain_set.TerrainSet([a, b])
    assert terrains.terrain_at(100.0, 100.0) is a
    assert terrains.terrain_at(700.0, 100.0) is b
    assert terrains.terrain_at(2000.0, 100.0) is None
    assert terrains.get_height_at_safe(700.0, 100.0) == pytest.approx(
        b.get_height_at_safe(700.0, 100.0))
    heights = terrains.get_heights_at_safe([100.0, 700.0, 5000.0], [100.0] * 3)
    assert heights[0] == pytest.approx(a.get_height_at_safe(100.0, 100.0))
    assert heights[1] == pytest.approx(b.get_height_at_safe(700.0, 100.0))
    assert heights[2] != heights[2]                 # NaN: off every terrain
    assert terrain_set.touching_side(a, b) == '+x'
    assert terrain_set.touching_side(b, a) == '-x'
    assert terrains.touching() == [(a, b, '+x')]


def test_snap_to_neighbour():
    a, b = _terrain(1, 0), _terrain(2, 2)
    b.offset_x = 20.0                               # a 20-unit gap
    assert terrain_set.snap_offset(b, [a]) == pytest.approx((-20.0, 0.0))
    b.offset_x = 100.0                              # too far to snap
    assert terrain_set.snap_offset(b, [a])[0] == 0.0


@pytest.mark.qt                     # editor.editor_state is the editor's (PyQt5)
@pytest.mark.parametrize('name', ['Terrain_Test_small.json', 'Topdown_example.json'])
def test_an_example_maps_terrain_saves_with_no_new_keys(name):
    import pathlib
    from editor.editor_state import EditorState
    path = pathlib.Path(__file__).resolve().parents[2] / 'maps' / name
    level = json.loads(path.read_text(encoding='utf-8'))
    terrain = Terrain()
    terrain.from_dict(level['terrain_data'])
    record = terrain.to_dict()
    # Its id (new: the stock map has none) and nothing else new.
    new = {'name', 'height_rect', 'height_gain', 'height_bias'}
    assert not new & set(record) and len(record['id']) == 32
    state = EditorState()
    state.load_from_data(level, save_undo=False)
    saved = state.get_level_data()
    assert 'additional_terrains' not in saved
    assert saved['terrain_data'] == level['terrain_data']
