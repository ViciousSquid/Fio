"""GravityVolumes' live state (engine.gravity_volumes): blends, the authored
snapshot Play puts back, bounds kept in step with the brush, and the boxes a
lookup's answer holds in -- which must stop short of every volume it is
outside, faces and cell edges included."""

import numpy as np
import pytest

from engine import gravity_volumes as gv
from engine.gravity_volumes import DIRECTIONS, GravityVolumes, Volume, _Tracked
from engine.spatial_grid import MAX_STATIC_CELLS, SpatialGrid


def _brush(name='V', pos=(0, 400, 0), size=(800, 800, 800), **extra):
    b = {'name': name, 'pos': list(pos), 'size': list(size), 'is_gravity_volume': True}
    b.update(extra)
    return b


def _field(*brushes):
    grid = SpatialGrid(cell_size=512.0)
    grid.populate(list(brushes))
    field = GravityVolumes()
    field.sync(grid)
    return field, grid


# -- a repeated SetGravity does not restart the blend ---------------------------------

def test_sending_the_same_direction_again_does_not_restart_the_blend():
    v = Volume(_brush(gravity_blend_time=0.5))
    up = DIRECTIONS['up']
    assert v.set_direction(up)
    for _ in range(10):                     # SetGravity up every 0.1 s
        v.advance(0.1)
        assert not v.set_direction(up)      # already on its way there
    assert v.down == up
    assert not v.blending
    assert v.scale == pytest.approx(v.strength)


def test_a_repeat_during_the_fade_in_is_ignored_too():
    v = Volume(_brush(gravity_blend_time=0.5))
    up = DIRECTIONS['up']
    v.set_direction(up)
    v.advance(0.3)                          # past the 0.25 s fade out: fading in
    assert v._phase == 'in' and v.down == up
    t = v._t
    assert not v.set_direction(up)
    assert v._phase == 'in' and v._t == t


def test_a_different_direction_still_reverses_the_fade():
    v = Volume(_brush(gravity_blend_time=0.5))
    v.set_direction(DIRECTIONS['up'])
    v.advance(0.1)
    assert v.set_direction(DIRECTIONS['down'])      # back the way it was
    assert v._phase == 'in'
    assert v.set_direction(DIRECTIONS['east'])      # and somewhere new
    assert v._phase == 'out'


def test_the_same_direction_during_a_strength_ramp_changes_nothing():
    v = Volume(_brush(gravity_blend_time=0.5))
    v.set_strength(2.0)
    assert v._phase == 'ramp'
    assert not v.set_direction(DIRECTIONS['down'])
    assert v._phase == 'ramp'


# -- Play restarted without Stop keeps the designer's settings ------------------------

def test_restarting_play_without_stop_puts_back_the_authored_settings():
    brush = _brush(gravity_enabled=True, gravity_strength=1.0)
    field = GravityVolumes()
    field.start_session([brush])
    grid = SpatialGrid(cell_size=512.0)
    grid.populate([brush])
    field.sync(grid)
    assert field.handle_input(brush, 'Disable')
    assert field.handle_input(brush, 'SetStrength', '0')
    assert brush['gravity_enabled'] is False

    field.start_session([brush])            # Play again, no Stop between
    assert brush['gravity_enabled'] is True
    assert brush['gravity_strength'] == 1.0
    field.end_session()
    assert brush['gravity_enabled'] is True
    assert brush['gravity_strength'] == 1.0
    assert 'gravity_direction' not in brush          # never authored: not invented


# -- a kept volume follows its brush --------------------------------------------------

def test_a_repopulate_after_the_brush_moved_takes_its_new_bounds_and_keeps_live_state():
    brush = _brush(pos=(0, 400, 0), size=(200, 200, 200), gravity_blend_time=0.0)
    field, grid = _field(brush)
    v = field.volumes[0]
    field.handle_input(brush, 'SetStrength', '0.5')
    brush['pos'] = [1000.0, 400.0, 0.0]
    grid.populate([brush])
    field.update(1 / 60, grid)
    assert field.volumes[0] is v                     # the same live volume
    assert v.strength == 0.5 and v.scale == 0.5
    assert v.lo == (900.0, 300.0, -100.0) and v.hi == (1100.0, 500.0, 100.0)
    assert list(v.alo) == list(v.lo) and list(v.ahi) == list(v.hi)
    assert field.volume_at(1000.0, 400.0, 0.0) is v
    assert field.volume_at(0.0, 400.0, 0.0) is None


# -- a lookup's box stops short of the volumes it is outside --------------------------

def _paths_agree(field, pts):
    """Both batched paths -- one by one, and as arrays -- give one answer."""
    pts = np.asarray(pts, dtype=np.float64)
    few = field.gravity_boxes(pts)
    many = field.gravity_boxes(np.repeat(pts, gv.VECTORISE_FROM, axis=0))
    for a, b in zip(few, many):
        b = b[::gv.VECTORISE_FROM]
        assert np.array_equal(a, b)
    return few


def test_an_outside_answer_does_not_hold_on_a_volumes_face():
    up = _brush(pos=(15, 100, 100), size=(10, 200, 200), gravity_direction='up')
    field, _grid = _field(up)
    vol, lo, hi = field.lookup_box(0.0, 100.0, 100.0)
    assert vol is None
    assert hi[0] < 10.0                              # the face is the volume's
    assert field.volume_at(10.0, 100.0, 100.0) is field.volumes[0]

    tracked = _Tracked()
    state, *_ = field.tracked_gravity(tracked, 0.0, 100.0, 100.0, 1 / 60)
    assert state.volume is None
    state, *_ = field.tracked_gravity(tracked, 10.0, 100.0, 100.0, 1 / 60)
    assert state.volume is field.volumes[0]

    _inside, _down, _scale, blo, bhi = _paths_agree(field, [(0.0, 100.0, 100.0)])
    assert bhi[0, 0] < 10.0


@pytest.mark.parametrize('x', [0.0, 3.0, 9.0, 9.999999, -1e6 + 0.5])
def test_no_point_of_an_outside_box_is_inside_the_volume(x):
    vol = _brush(pos=(15, 100, 100), size=(10, 200, 200))
    field, _grid = _field(vol)
    v, lo, hi = field.lookup_box(x, 100.0, 100.0)
    if v is None and lo[0] <= hi[0]:
        assert not field.volumes[0].contains(hi[0], 100.0, 100.0)


def test_an_answer_does_not_hold_on_the_next_cells_edge():
    # Filed only in the next cell (x from 512): not in this cell's bucket.
    vol = _brush(pos=(612, 100, 100), size=(200, 200, 200))
    field, _grid = _field(vol)
    v, lo, hi = field.lookup_box(500.0, 100.0, 100.0)
    assert v is None
    assert hi[0] < 512.0
    assert field.volume_at(512.0, 100.0, 100.0) is field.volumes[0]
    _inside, _down, _scale, blo, bhi = _paths_agree(field, [(500.0, 100.0, 100.0)])
    assert bhi[0, 0] < 512.0


def test_inside_answers_still_hold_on_the_volumes_own_faces():
    vol = _brush(pos=(0, 400, 0), size=(400, 400, 400))
    field, _grid = _field(vol)
    v, lo, hi = field.lookup_box(0.0, 400.0, 0.0)
    assert v is field.volumes[0]
    assert lo[1] == 200.0 and hi[1] == 600.0


def test_both_paths_give_the_same_boxes_around_nested_volumes():
    outer = _brush('Outer', pos=(0, 400, 0), size=(800, 800, 800))
    inner = _brush('Inner', pos=(100, 300, 50), size=(100, 100, 100),
                   gravity_direction='east')
    field, _grid = _field(outer, inner)
    rng = np.random.default_rng(3)
    pts = rng.uniform((-500, -100, -500), (500, 900, 500), size=(40, 3))
    pts[0] = (50.0, 300.0, 50.0)                     # on the inner's face
    pts[1] = (-400.0, 400.0, 0.0)                    # on the outer's face
    _paths_agree(field, pts)


# -- an oversized volume is not filed cell by cell ------------------------------------

def test_a_vast_gravity_volume_is_left_out_not_filed_under_every_cell(capsys):
    # Just past the limit (1e9 square is the real hazard, but a regression
    # here should cost a second, not the machine's memory).
    side = 512.0 * (int(MAX_STATIC_CELLS ** 0.5) + 2)
    vast = _brush('Vast', pos=(0, 0, 0), size=(side, 100, side))
    normal = _brush('Normal', pos=(0, 400, 0), size=(1200, 800, 1200))
    grid = SpatialGrid(cell_size=512.0)
    grid.populate([vast, normal])                   # returns at once
    assert grid.gravity_volumes == [normal]
    assert all(vast not in bucket for bucket in grid.gravity_volume_cells().values())
    # The normal one is filed under every cell it covers (-600..600: cells
    # -2..1, 4 x 4).
    assert len(grid.gravity_volume_cells()) == 16
    assert 'too large' in capsys.readouterr().out


# -- split-screen Player 2 put in again starts afresh -----------------------------------

def test_a_new_player_two_takes_no_grace_from_the_last_one():
    """Player 2 leaves an east volume (its grace still running), split-screen
    goes off and on: the new Player 2, spawned outside, is in the world's
    gravity at once. The same Player 2 walking out keeps its grace."""
    field, _grid = _field(_brush(gravity_direction='east'))
    old, new = object(), object()
    inside, outside = (0.0, 400.0, 0.0), (2000.0, 400.0, 0.0)
    assert field.player2_gravity(inside, 1 / 60, old).volume is field.volumes[0]
    # The same player walking out: the volume's pull outlasts it a moment.
    assert field.player2_gravity(outside, 1 / 60, old).volume is field.volumes[0]
    # Another player in its place: no grace from where the last one was.
    assert field.player2_gravity(outside, 1 / 60, new).volume is None
