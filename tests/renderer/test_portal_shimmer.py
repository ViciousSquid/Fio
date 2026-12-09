"""A portal's Shimmer (engine.renderer.core.portal_shimmer): Off, Feather
or Rim. A new portal is Feather, pulsing and flickering; one set Off costs
nothing beyond one read from its row."""

import pytest

pytest.importorskip("PyQt5")
pytest.importorskip("OpenGL")

from editor.things import Portal  # noqa: E402
from engine.entity_table import (EntityTable, SHIMMER_FEATHER,  # noqa: E402
                                 SHIMMER_RIM, shimmer_of)
from engine.renderer.core import portal_shimmer  # noqa: E402
from tests.helpers.worlds import make_thing  # noqa: E402

pytestmark = pytest.mark.qt


def _table(shimmer=None):
    extra = {} if shimmer is None else {'shimmer': shimmer}
    a = make_thing(Portal, "Portal_A", (0.0, 128.0, 0.0), portal_target="Portal_B", **extra)
    b = make_thing(Portal, "Portal_B", (512.0, 128.0, 0.0), portal_target="Portal_A")
    table = EntityTable()
    table.begin_frame([a, b], epoch=1)
    return table, a, b


def test_a_new_portal_is_feathered():
    assert Portal().properties['shimmer'] == 'feather'
    table, _a, _b = _table()
    assert (table.portal_shimmer[table.portal_slots] == SHIMMER_FEATHER).all()


def test_a_portal_that_does_not_say_is_feathered():
    # A tier without editor.things reads the bare properties.
    assert shimmer_of({}) == SHIMMER_FEATHER


def test_off_is_off():
    table, _a, _b = _table(shimmer='off')
    slots = list(table.portal_slots)
    assert sorted(int(table.portal_shimmer[s]) for s in slots) == [0, SHIMMER_FEATHER]


@pytest.mark.parametrize('choice, code', [('feather', SHIMMER_FEATHER),
                                          ('rim', SHIMMER_RIM)])
def test_the_choice_reaches_the_portals_row(choice, code):
    table, _a, _b = _table(shimmer=choice)
    slots = list(table.portal_slots)
    assert sorted(int(table.portal_shimmer[s]) for s in slots) == sorted([SHIMMER_FEATHER, code])


@pytest.mark.parametrize('value, code', [
    (True, SHIMMER_FEATHER),        # saved when Shimmer was a checkbox
    (False, 0), ('Rim', SHIMMER_RIM), ('nonsense', 0), (None, 0)])
def test_old_and_odd_values_read_sensibly(value, code):
    assert shimmer_of({'shimmer': value}) == code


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
    portal_shimmer.note(r, [(0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0)], (1.0, 0.5, 0.0),
                        SHIMMER_RIM)
    assert len(r._shimmer_pending) == 1
    r.shader_loader = None                  # compiling fails: no GL here
    portal_shimmer.draw_pending(r, None, None)
    assert r._shimmer_pending == []


def test_pulse_is_on_by_default_and_reaches_the_row():
    assert Portal().properties['shimmer_pulse'] is True
    table, _a, _b = _table(shimmer='feather')
    assert table.portal_shimmer_pulse[table.portal_slots].all()


def test_only_a_feathered_edge_pulses():
    class R:
        pass
    r = R()
    quad = [(0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0)]
    portal_shimmer.note(r, quad, (1.0, 1.0, 1.0), SHIMMER_FEATHER, True)
    portal_shimmer.note(r, quad, (1.0, 1.0, 1.0), SHIMMER_RIM, True)
    assert [p[3] for p in r._shimmer_pending] == [True, False]


def test_a_noted_aperture_carries_the_portals_fade():
    class R:
        pass
    r = R()
    quad = [(0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0)]
    portal_shimmer.note(r, quad, (1.0, 1.0, 1.0), SHIMMER_FEATHER, True, 0.25)
    portal_shimmer.note(r, quad, (1.0, 1.0, 1.0), SHIMMER_FEATHER, True)
    assert [p[4] for p in r._shimmer_pending] == [0.25, 1.0]
