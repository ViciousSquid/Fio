"""Several terrains to a map: each drawn with a GL side of its own
(engine.terrain_set, phase 3).

The first terrain keeps the renderer's one ``_terrain_gl_state`` exactly as
a one-terrain map always had it; the others are held by publication key,
made the first time each is drawn, and freed the frame one is not. When the
first terrain goes, the next one's GL side becomes the first's rather than
being built again. No GL is needed: the GL sides are stand-ins.
"""

import pytest

pytestmark = pytest.mark.gl

pytest.importorskip("OpenGL")

from engine.renderer.forward import passes as forward_passes   # noqa: E402
from engine.renderer.api import FRAME_INPUT                   # noqa: E402


class _FakeGL:
    made = 0

    def __init__(self, *args):
        type(self).made += 1
        self.freed = False

    def cleanup(self):
        self.freed = True


class _Host(forward_passes.PassesMixin):
    def __init__(self):
        self._terrain_gl_state = None
        self.shader_loader = None


@pytest.fixture
def host(monkeypatch):
    monkeypatch.setattr(forward_passes, 'TerrainGL', _FakeGL)
    _FakeGL.made = 0
    return _Host()


def test_the_first_terrain_keeps_the_one_gl_side(host):
    first = host._terrain_gl('a')
    assert host._terrain_gl_state == ('a', first)
    assert host._terrain_gl('a') is first and _FakeGL.made == 1
    assert host._more_terrain_gl() == {}


def test_each_other_terrain_has_its_own_until_it_is_not_drawn(host):
    host._terrain_gl('a')
    b = host._terrain_gl('b', first=False)
    c = host._terrain_gl('c', first=False)
    assert b is not c and host._terrain_gl('b', first=False) is b
    host._free_unseen_terrains(['b'])
    assert c.freed and not b.freed
    assert set(host._more_terrain_gl()) == {'b'}
    host._free_unseen_terrains(())
    assert b.freed and host._more_terrain_gl() == {}


def test_when_the_first_goes_the_next_is_promoted(host):
    a = host._terrain_gl('a')
    b = host._terrain_gl('b', first=False)
    made = _FakeGL.made
    assert host._terrain_gl('b') is b
    assert a.freed and _FakeGL.made == made
    assert host._terrain_gl_state == ('b', b)
    assert 'b' not in host._more_terrain_gl()


def test_the_frame_input_documents_the_terrains():
    assert 'terrains' in FRAME_INPUT and 'terrain' in FRAME_INPUT


def test_the_host_publishes_every_terrain():
    import pathlib
    source = (pathlib.Path(__file__).resolve().parents[2] / 'engine'
              / 'qt_game_view.py').read_text(encoding='utf-8')
    assert 'self._render_config["terrains"] = tuple(frames)' in source
