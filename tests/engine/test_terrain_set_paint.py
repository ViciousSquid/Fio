"""Each of a map's terrains keeps its paint in the map's paint file, by id
(engine.terrain_stamp with engine.terrain_set). Qt: the stamp is an image."""

import json

import pytest

from engine import terrain_set, terrain_stamp
from engine.terrain import Terrain
from tests.engine.test_terrain_set_data import _terrain

pytestmark = pytest.mark.qt


def test_a_paint_file_keeps_each_terrains_paint_by_id(tmp_path):
    from PyQt5.QtGui import QColor, QImage
    image = QImage(16, 16, QImage.Format_RGBA8888)
    image.fill(QColor(200, 100, 50, 255))
    texture = str(tmp_path / "rock.png")
    assert image.save(texture)

    terrains = terrain_set.build_terrains(
        [_terrain(1, 0).to_dict(), _terrain(2, 2).to_dict()], Terrain)
    terrains[0].add_paint_stamp(100.0, 100.0, 40.0, texture)
    terrains[1].add_paint_stamp(600.0, 100.0, 40.0, texture)
    level = terrain_set.set_level_terrains(
        {'version': 5, 'brushes': [], 'things': []}, [t.to_dict() for t in terrains])
    snapshot = json.loads(json.dumps(level))

    for_map, paint = terrain_stamp.split_level(level)
    assert json.loads(json.dumps(level)) == snapshot, "the live level was changed"
    for record in terrain_set.level_terrains(for_map):
        assert 'paint_stamps' not in record and 'texture_paint' not in record
    assert set(paint['terrains']) == {terrains[1].id}

    map_path = str(tmp_path / 'two.json')
    terrain_stamp.write_map_stamps(map_path, paint)
    joined = terrain_stamp.join_level(json.loads(json.dumps(for_map)), map_path)
    assert json.loads(json.dumps(joined)) == snapshot
