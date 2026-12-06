"""A portal's Shimmer (engine.renderer.core.portal_shimmer): off by default,
and a portal without it costs nothing beyond one boolean read."""

import pytest

pytest.importorskip("PyQt5")
pytest.importorskip("OpenGL")

from editor.things import Portal  # noqa: E402
from engine.entity_table import EntityTable  # noqa: E402
from engine.renderer.core import portal_shimmer  # noqa: E402
from tests.helpers.worlds import make_thing  # noqa: E402


def _table(shimmer=None):
    extra = {} if shimmer is None else {'shimmer': shimmer}
    a = make_thing(Portal, "Portal_A", (0.0, 128.0, 0.0), portal_target="Portal_B", **extra)
    b = make_thing(Portal, "Portal_B", (512.0, 128.0, 0.0), portal_target="Portal_A")
    table = EntityTable()
    table.begin_frame([a, b], epoch=1)
    return table, a, b


def test_shimmer_is_off_by_default():
    assert Portal().properties['shimmer'] is False
    table, _a, _b = _table()
    assert not table.portal_shimmer[table.portal_slots].any()


def test_the_property_reaches_the_portals_row():
    table, _a, _b = _table(shimmer=True)
    slots = list(table.portal_slots)
    assert sorted(bool(table.portal_shimmer[s]) for s in slots) == [False, True]


class _Untouchable:
    """A renderer any GL work would have to reach into."""

    def __getattr__(self, name):
        if name == '_shimmer_pending':
            raise AttributeError(name)
        raise AssertionError('shimmer reached into the renderer for %r' % name)


def test_nothing_noted_nothing_done():
    portal_shimmer.draw_pending(_Untouchable(), None, None)


def test_a_noted_aperture_is_drawn_once():
    class R:
        pass
    r = R()
    portal_shimmer.note(r, [(0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0)], (1.0, 0.5, 0.0))
    assert len(r._shimmer_pending) == 1
    r.shader_loader = None                  # compiling fails: no GL here
    portal_shimmer.draw_pending(r, None, None)
    assert r._shimmer_pending == []
