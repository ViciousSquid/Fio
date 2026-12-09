"""QtGameView._publish_terrain: what each view hands the renderers of the
map's terrains. Switching the selected terrain off hides that terrain only."""
import numpy as np
import pytest

pytestmark = pytest.mark.qt


class _Terrain:
    def __init__(self, name, enabled=True):
        self.name = name
        self.enabled = enabled
        self.advanced = 0

    def advance(self, camera_pos, planes):
        self.advanced += 1

    def publish(self):
        return ('frame', self.name)


def _publish(view, first, more):
    """What the editor's real 3D view publishes for *first* (selected) and
    the map's terrains *more*."""
    view._frame_terrain, view._frame_more_terrains = first, tuple(more)
    view._render_config = {}
    eye = np.identity(4, dtype=np.float32)
    view._publish_terrain(eye, eye, (0.0, 0.0, 0.0))
    return view._render_config


def test_every_enabled_terrain_is_published_selected_first(main_window):
    a, b, c = _Terrain('a'), _Terrain('b'), _Terrain('c', enabled=False)
    config = _publish(main_window.view_3d, a, (a, b, c))
    assert config['terrain'] == ('frame', 'a')
    assert config['terrains'] == (('frame', 'a'), ('frame', 'b'))
    assert (a.advanced, b.advanced, c.advanced) == (1, 1, 0)


def test_the_selected_terrain_switched_off_hides_only_itself(main_window):
    a, b = _Terrain('a', enabled=False), _Terrain('b')
    config = _publish(main_window.view_3d, a, (a, b))
    assert config['terrain'] is None
    assert config['terrains'] == (None, ('frame', 'b'))
    assert (a.advanced, b.advanced) == (0, 1)


def test_nothing_is_published_when_no_terrain_is_on(main_window):
    a, b = _Terrain('a', enabled=False), _Terrain('b', enabled=False)
    assert _publish(main_window.view_3d, a, (a, b)) == {'terrain': None, 'terrains': ()}
    assert _publish(main_window.view_3d, None, ()) == {'terrain': None, 'terrains': ()}
