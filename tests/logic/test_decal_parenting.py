"""Decals ride movers (``parent_mover``), as lights and portals do.

A decal attached to a mover follows it rigidly in play -- slid with it and
turned with its spin about any axis -- and is put back as authored when play
stops. The decal table remakes its row from the change journal, so what is
painted moves with it.
"""

import math

import numpy as np
import pytest

pytest.importorskip("PyQt5", reason="the logic thread pulls in editor.things")

pytestmark = pytest.mark.qt

from editor.editor_state import EditorState                       # noqa: E402
from editor.things import Decal                                    # noqa: E402
from engine import brush_placement as bp                           # noqa: E402
from engine.decal_table import DecalTable, box_matrix, placed_row  # noqa: E402
from engine.logic_parenting import decal_angles, decal_frame       # noqa: E402
from engine.logic_thread import LogicThread                        # noqa: E402
from engine.threaded_game_state import ThreadedGameState            # noqa: E402
from tests.helpers.worlds import box_brush, make_thing             # noqa: E402

DT = 1.0 / 60.0


def _playing(brushes, things):
    state = EditorState()
    state.brushes = list(brushes)
    state.things = list(things)
    logic = LogicThread(ThreadedGameState(), state)
    logic.session_runtime.play_mode = True
    logic.world_runtime.build_entity_caches()
    logic.mover_runtime._init_movers()
    logic.mover_runtime._init_doors()
    logic.parenting_runtime._init_parented_decals()
    return logic


def _tick(logic, ticks):
    for _ in range(ticks):
        logic.mover_runtime._update_movers(DT)
        logic.mover_runtime._update_doors(DT)
        logic.parenting_runtime._update_parented_decals()


def _sign(pos, **props):
    props.setdefault('texture', '')
    props.setdefault('text', '3')
    props.setdefault('width', 24.0)
    props.setdefault('height', 24.0)
    props.setdefault('depth', 6.0)
    props.setdefault('yaw', -90.0)
    props.setdefault('pitch', 0.0)
    return make_thing(Decal, 'sign', pos, **props)


def _axes(props):
    """The (right, up, forward) unit columns of a decal's box."""
    model = np.asarray(placed_row((0.0, 0.0, 0.0), props, 0)[0], dtype=np.float64).reshape(4, 4)
    return [model[k, :3] / np.linalg.norm(model[k, :3]) for k in range(3)]


@pytest.mark.parametrize('yaw,pitch,roll', [
    (0.0, -90.0, 0.0), (-90.0, 0.0, 0.0), (35.0, 20.0, 0.0), (120.0, -40.0, 75.0),
    (-150.0, 60.0, -130.0), (10.0, 89.0, 30.0), (0.0, 0.0, 180.0)])
def test_a_decals_frame_and_its_angles_are_one_another(yaw, pitch, roll):
    props = {'yaw': yaw, 'pitch': pitch, 'roll': roll, 'width': 10.0, 'depth': 4.0}
    forward, up = decal_frame(props)
    right_m, up_m, forward_m = _axes(props)
    assert forward == pytest.approx(tuple(forward_m), abs=1e-6)
    assert up == pytest.approx(tuple(up_m), abs=1e-6)
    back = dict(zip(('yaw', 'pitch', 'roll'), decal_angles(forward, up)))
    for got, want in zip(_axes({**props, **back}), (right_m, up_m, forward_m)):
        assert got == pytest.approx(want, abs=1e-5)


def test_a_decal_rides_a_lift_and_goes_home_when_play_stops(request):
    lift = box_brush('lift', (0, 16, 0), (128, 32, 128), is_mover=True, start_on=True,
                     speed=96.0, distance=256.0, direction=[0, 1, 0])
    sign = _sign((0.0, 60.0, -64.0), parent_mover='lift')
    logic = _playing([lift], [sign])
    request.addfinalizer(logic.stop)
    _tick(logic, 60)
    centre = bp.placed_box(lift)[:3]
    assert centre[1] > 16.0 + 50.0
    assert list(sign.pos) == pytest.approx([0.0, centre[1] + 44.0, -64.0])
    assert (sign.properties['yaw'], sign.properties['pitch']) == (-90.0, 0.0)
    assert 'roll' not in sign.properties or sign.properties['roll'] == 0.0

    logic.parenting_runtime._reset_parented_decals()
    assert list(sign.pos) == [0.0, 60.0, -64.0]
    assert (sign.properties['yaw'], sign.properties['pitch']) == (-90.0, 0.0)


def test_a_decal_turns_with_a_spinning_mover(request):
    wheel = box_brush('wheel', (0, 64, 0), (128, 128, 16), is_mover=True, start_on=True,
                      rotate=True, rot_axis=[0, 0, 1], speed=90.0, distance=0.0)
    sign = _sign((40.0, 64.0, -8.0), yaw=90.0, pitch=0.0, roll=0.0,
                 parent_mover='wheel')
    before_axes = _axes(sign.properties)
    logic = _playing([wheel], [sign])
    request.addfinalizer(logic.stop)
    _tick(logic, 30)
    spin = bp.runtime_spin(wheel)
    assert spin is not None and abs(float(spin[3])) > 0.2
    turn = np.asarray(bp.rotation_matrix(spin[:3], spin[3]), dtype=np.float64)
    centre = np.asarray(bp.placed_box(wheel)[:3], dtype=np.float64)
    want = centre + turn @ np.array([40.0, 0.0, -8.0])
    assert list(sign.pos) == pytest.approx(want.tolist(), abs=1e-4)
    for got, was in zip(_axes(sign.properties), before_axes):
        assert got == pytest.approx((turn @ was).tolist(), abs=1e-5)

    logic.parenting_runtime._reset_parented_decals()
    assert (sign.properties['yaw'], sign.properties['pitch'], sign.properties['roll']) == (
        90.0, 0.0, 0.0)


def test_what_is_painted_moves_with_it(request):
    lift = box_brush('lift', (0, 16, 0), (128, 32, 128), is_mover=True, start_on=True,
                     speed=96.0, distance=256.0, direction=[0, 1, 0])
    sign = _sign((0.0, 60.0, -64.0), parent_mover='lift')
    logic = _playing([lift], [sign])
    request.addfinalizer(logic.stop)
    table = DecalTable()
    things = logic.editor_state.things
    table.place(things, show_selection=False, epoch=1)
    assert table.placed_model[0][13] == pytest.approx(60.0)
    _tick(logic, 30)
    assert table.place(things, show_selection=False, epoch=1)
    assert table.placed_model[0][13] == pytest.approx(float(sign.pos[1]))
    assert float(sign.pos[1]) > 60.0 + 4.0


def test_a_decal_on_no_mover_or_a_missing_one_stays_put(request):
    lift = box_brush('lift', (0, 16, 0), (128, 32, 128), is_mover=True, start_on=True,
                     speed=96.0, distance=256.0, direction=[0, 1, 0])
    loose = _sign((0.0, 60.0, -64.0))
    lost = _sign((10.0, 60.0, -64.0), parent_mover='nowhere')
    logic = _playing([lift], [loose, lost])
    request.addfinalizer(logic.stop)
    _tick(logic, 30)
    assert list(loose.pos) == [0.0, 60.0, -64.0]
    assert list(lost.pos) == [10.0, 60.0, -64.0]
    assert not math.isnan(float(loose.pos[0]))
