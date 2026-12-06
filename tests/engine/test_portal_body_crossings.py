"""LogicPortals' body crossing test: its Python loop (a few bodies) and its
NumPy path (many) give the same answer either side of _BODY_VECTOR_FROM."""

import math

import numpy as np
import pytest

pytest.importorskip("PyQt5")

from engine.logic_portals import LogicPortals, _BODY_VECTOR_FROM  # noqa: E402

pytestmark = pytest.mark.qt


class _Body:
    """An entity: only its identity is read."""


def _frame(rng):
    yaw = rng.uniform(0.0, 2.0 * math.pi)
    n = (math.sin(yaw), 0.0, math.cos(yaw))
    r = (math.cos(yaw), 0.0, -math.sin(yaw))
    u = (0.0, 1.0, 0.0)
    o = tuple(rng.uniform(-500.0, 500.0, 3).tolist())
    return (o, (r, u, n))


def _case(n, seed):
    rng = np.random.default_rng(seed)
    frame = _frame(rng)
    (o, (r, u, nn)) = frame
    entities = [_Body() for _ in range(n)]
    local = np.column_stack([rng.uniform(-80, 80, n), rng.uniform(-120, 120, n),
                             rng.uniform(-60, 60, n)])
    basis = np.asarray((r, u, nn))
    centres = np.asarray(o) + local @ basis
    reach = rng.uniform(4.0, 40.0, (n, 3))
    w2, h2 = 64.0, 96.0
    return frame, w2, h2, entities, centres, reach


def _as_dict(now):
    """``{id: (s, right, up)}`` from either kind of snapshot."""
    if isinstance(now, dict):
        return {k: tuple(v) for k, v in now.items()}
    ids, rows = now
    return dict(zip(ids.tolist(), map(tuple, rows.tolist())))


def _same(a, b):
    a, b = _as_dict(a), _as_dict(b)
    assert sorted(a) == sorted(b)
    for k in a:
        assert a[k] == pytest.approx(b[k])


@pytest.mark.parametrize("n", [1, 3, _BODY_VECTOR_FROM - 1, _BODY_VECTOR_FROM,
                               _BODY_VECTOR_FROM + 1, 4 * _BODY_VECTOR_FROM])
def test_the_loop_and_numpy_find_the_same_crossings(n):
    frame, w2, h2, entities, centres, reach = _case(n, seed=n)
    # Last tick: each body somewhat further out along the normal, so some
    # faces go from in front to behind.
    (o, (r, u, nn)) = frame
    back = centres + np.asarray(nn) * 30.0
    first_loop, _ = LogicPortals._crossings_small(frame, w2, h2, entities, back, reach, None)
    first_many, _ = LogicPortals._crossings_many(frame, w2, h2, entities, back, reach, None)
    _same(first_loop, first_many)

    # Either kind of "before" (a dict from the loop, arrays from NumPy).
    for before in (first_loop, first_many):
        now_loop, hit_loop = LogicPortals._crossings_small(
            frame, w2, h2, entities, centres, reach, before)
        now_many, hit_many = LogicPortals._crossings_many(
            frame, w2, h2, entities, centres, reach, before)
        _same(now_loop, now_many)
        assert [k for k, _ in hit_loop] == [k for k, _ in hit_many]
        assert [d for _, d in hit_loop] == pytest.approx([d for _, d in hit_many])


@pytest.mark.parametrize("n", [3, _BODY_VECTOR_FROM + 1])
def test_the_loop_and_numpy_agree_on_bodies_moving_across_the_aperture(n):
    """Bodies sliding sideways as they cross: both paths judge the aperture
    where the face crossed the plane, so they still agree."""
    frame, w2, h2, entities, centres, reach = _case(n, seed=100 + n)
    (o, (r, u, nn)) = frame
    rng = np.random.default_rng(n)
    drift = (np.asarray(r) * rng.uniform(-40, 40, (n, 1))
             + np.asarray(u) * rng.uniform(-40, 40, (n, 1)))
    back = centres + np.asarray(nn) * 30.0 + drift
    for path in (LogicPortals._crossings_small, LogicPortals._crossings_many):
        before, _ = path(frame, w2, h2, entities, back, reach, None)
        now_loop, hit_loop = LogicPortals._crossings_small(
            frame, w2, h2, entities, centres, reach, before)
        now_many, hit_many = LogicPortals._crossings_many(
            frame, w2, h2, entities, centres, reach, before)
        _same(now_loop, now_many)
        assert [k for k, _ in hit_loop] == [k for k, _ in hit_many]


_FLAT = ((0.0, 0.0, 0.0), ((1.0, 0.0, 0.0), (0.0, 1.0, 0.0), (0.0, 0.0, 1.0)))
_PATHS = [LogicPortals._crossings_small, LogicPortals._crossings_many]


def _crosses(path, w2, h2, back, now, half):
    """Whether one body of half size *half* moving from centre *back* to
    *now* crosses the aperture on the frame _FLAT, by *path*."""
    entities = [_Body()]
    reach = np.asarray([half], dtype=np.float64)
    before, _ = path(_FLAT, w2, h2, entities, np.asarray([back], dtype=np.float64),
                     reach, None)
    _now, hit = path(_FLAT, w2, h2, entities, np.asarray([now], dtype=np.float64),
                     reach, before)
    return bool(hit)


@pytest.mark.parametrize("path", _PATHS)
def test_a_body_is_judged_where_it_crosses_the_plane(path):
    # Half width 100: from right 108 to 96 as its face goes from 1 in front
    # to 9 behind, it crosses the plane at right 106.8 -- outside.
    half = (0.5, 0.5, 0.5)
    assert not _crosses(path, 100.0, 100.0, (108.0, 0.0, 0.5), (96.0, 0.0, -9.5), half)
    # The same slide nearer the middle crosses inside: it goes.
    assert _crosses(path, 100.0, 100.0, (10.0, 0.0, 0.5), (-2.0, 0.0, -9.5), half)


@pytest.mark.parametrize("path", _PATHS)
def test_a_body_must_fit_in_the_aperture_where_it_crosses(path):
    # Half width 50: a crate reaching 10 with its centre 45 across sticks out
    # to 55; centred 40 across it reaches 50 and fits.
    half = (10.0, 10.0, 10.0)
    assert not _crosses(path, 50.0, 100.0, (45.0, 0.0, 12.0), (45.0, 0.0, 0.0), half)
    assert _crosses(path, 50.0, 100.0, (40.0, 0.0, 12.0), (40.0, 0.0, 0.0), half)
