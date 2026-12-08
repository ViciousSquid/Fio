"""QtGameView._publish_terrain: what each view hands the renderers of the
map's terrains. Switching the selected terrain off hides that terrain only."""
from types import SimpleNamespace

import numpy as np

from engine.qt_game_view import QtGameView


class _Terrain:
    def __init__(self, name, enabled=True):
        self.name = name
        self.enabled = enabled
        self.advanced = 0

    def advance(self, camera_pos, planes):
        self.advanced += 1

    def publish(self):
        return ('frame', self.name)


def _publish(first, more):
    view = SimpleNamespace(_frame_terrain=first, _frame_more_terrains=tuple(more),
                           _render_config={})
    eye = np.identity(4, dtype=np.float32)
    QtGameView._publish_terrain(view, eye, eye, (0.0, 0.0, 0.0))
    return view._render_config


def test_every_enabled_terrain_is_published_selected_first():
    a, b, c = _Terrain('a'), _Terrain('b'), _Terrain('c', enabled=False)
    config = _publish(a, (a, b, c))
    assert config['terrain'] == ('frame', 'a')
    assert config['terrains'] == (('frame', 'a'), ('frame', 'b'))
    assert (a.advanced, b.advanced, c.advanced) == (1, 1, 0)


def test_the_selected_terrain_switched_off_hides_only_itself():
    a, b = _Terrain('a', enabled=False), _Terrain('b')
    config = _publish(a, (a, b))
    assert config['terrain'] is None
    assert config['terrains'] == (None, ('frame', 'b'))
    assert (a.advanced, b.advanced) == (0, 1)


def test_nothing_is_published_when_no_terrain_is_on():
    a, b = _Terrain('a', enabled=False), _Terrain('b', enabled=False)
    assert _publish(a, (a, b)) == {'terrain': None, 'terrains': ()}
    assert _publish(None, ()) == {'terrain': None, 'terrains': ()}
