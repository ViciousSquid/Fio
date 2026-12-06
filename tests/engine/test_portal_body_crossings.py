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
    if isinstance(now, dict):
        return now
    ids, s = now
    return dict(zip(ids.tolist(), s.tolist()))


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
    assert _as_dict(first_loop) == pytest.approx(_as_dict(first_many))

    # Either kind of "before" (a dict from the loop, arrays from NumPy).
    for before in (first_loop, first_many):
        now_loop, hit_loop = LogicPortals._crossings_small(
            frame, w2, h2, entities, centres, reach, before)
        now_many, hit_many = LogicPortals._crossings_many(
            frame, w2, h2, entities, centres, reach, before)
        assert _as_dict(now_loop) == pytest.approx(_as_dict(now_many))
        assert [k for k, _ in hit_loop] == [k for k, _ in hit_many]
        assert [d for _, d in hit_loop] == pytest.approx([d for _, d in hit_many])
