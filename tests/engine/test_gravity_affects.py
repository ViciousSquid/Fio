"""Who a gravity volume pulls (its ``gravity_affects_*`` flags): every
lookup says which kind of mover asks, and a volume that does not pull that
kind is not there for it -- it neither holds it nor cuts its box."""

import numpy as np
import pytest

from engine import gravity_volumes as gv
from engine.gravity_volumes import (AFFECTS_ALL, AFFECTS_MONSTERS, AFFECTS_PHYSICS,
                                    AFFECTS_PLAYER, WORLD, GravityVolumes, Volume)
from engine.spatial_grid import SpatialGrid


def _brush(name='V', pos=(0, 400, 0), size=(800, 800, 800), **extra):
    b = {'name': name, 'pos': list(pos), 'size': list(size), 'is_gravity_volume': True,
         'gravity_direction': 'up'}
    b.update(extra)
    return b


def _field(*brushes):
    grid = SpatialGrid(cell_size=512.0)
    grid.populate(list(brushes))
    field = GravityVolumes()
    field.sync(grid)
    return field


def test_a_volume_pulls_everything_by_default():
    assert Volume(_brush()).affects == AFFECTS_ALL
    for key in ('gravity_affects_player', 'gravity_affects_monsters',
                'gravity_affects_physics'):
        assert gv.DEFAULTS[key] is True


def test_physics_only_reads_from_the_flags_and_saved_strings():
    v = Volume(_brush(gravity_affects_player=False, gravity_affects_monsters='false'))
    assert v.affects == AFFECTS_PHYSICS


def test_a_physics_only_volume_is_not_there_for_the_player():
    field = _field(_brush(gravity_affects_player=False, gravity_affects_monsters=False))
    assert field.affects == AFFECTS_PHYSICS
    assert field.volume_at(0, 400, 0, AFFECTS_PLAYER) is None
    assert field.volume_at(0, 400, 0, AFFECTS_MONSTERS) is None
    assert field.volume_at(0, 400, 0, AFFECTS_PHYSICS) is field.volumes[0]
    assert field.gravity_at(0, 400, 0, AFFECTS_PLAYER) is WORLD
    assert field.player_gravity((0, 400, 0), 1 / 60) == WORLD


def test_a_volume_not_for_the_asker_does_not_cut_its_box():
    field = _field(_brush('Phys', pos=(0, 400, 0), size=(200, 200, 200),
                          gravity_affects_player=False))
    _v, lo, hi = field.lookup_box(0, 100, 0, AFFECTS_PLAYER)
    _v2, lo2, hi2 = field.lookup_box(0, 100, 0, AFFECTS_PHYSICS)
    assert hi[1] == float('inf')                  # nothing to stay away from
    assert hi2[1] == pytest.approx(300.0)         # bodies ask again near it


@pytest.mark.parametrize('n', [4, 200])            # one by one, and as arrays
def test_batched_lookups_ask_for_the_kind_of_mover(n):
    field = _field(_brush(gravity_affects_physics=False))
    pts = np.tile([0.0, 400.0, 0.0], (n, 1))
    inside, _down, _scale, lo, hi = field.gravity_boxes(pts, AFFECTS_PHYSICS)
    assert not inside.any()
    inside, *_ = field.gravity_boxes(pts, AFFECTS_PLAYER)
    assert inside.all()


@pytest.mark.qt
@pytest.mark.parametrize('pulls_player', [False, True])
def test_the_player_takes_its_own_path_where_no_volume_pulls_it(
        fio_session, monkeypatch, pulls_player):
    """Zero cost for the player in a world of physics-only volumes: the
    framed step is never taken. (A volume that does pull it is.)"""
    pytest.importorskip('PyQt5')
    from editor.things import PlayerStart
    from engine import gravity_frame
    from tests.helpers.worlds import level_data, make_thing, room

    volume = _brush(gravity_affects_player=pulls_player)
    session = fio_session(level_data(
        brushes=room() + [volume],
        things=[make_thing(PlayerStart, 'start', (0, 8, 0))])).start_play()
    calls = []
    monkeypatch.setattr(gravity_frame, 'step_player',
                        lambda *a, **k: calls.append('framed'))
    session.step(5)
    assert session.logic.gravity_runtime.active
    assert bool(calls) is pulls_player
