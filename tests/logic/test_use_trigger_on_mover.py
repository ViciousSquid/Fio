"""A use trigger that rides a mover is used where the mover has carried it.

A lift's car buttons: use triggers grouped with the lift (its brush group)
move with it. Pressing use must find them where they are now -- the prompt
names them there, and E fires them there -- not at the spot they were placed.
"""

import copy
import json
import math

import pytest

pytest.importorskip("PyQt5", reason="the logic thread pulls in editor.things")

from tests.helpers.paths import repo_path                           # noqa: E402

pytestmark = pytest.mark.qt

MAP = 'maps/Elevator_Test.json'
FLOOR_Y = {1: 0.0, 3: 512.0}
LIFT_Y = {n: y - 8.0 for n, y in FLOOR_Y.items()}
RIDE = 8.0


def _level_with_a_car_button():
    """Elevator_Test with a "Car_Down" button on the car's back wall, in the
    lift's brush group, wired to send the lift to floor 1."""
    with open(repo_path(*MAP.split('/')), encoding='utf-8') as handle:
        level = json.load(handle)
    lift = next(b for b in level['brushes'] if b.get('name') == 'Lift')
    goto = next(t for t in level['things']
                if t.get('properties', {}).get('name') == 'Goto_Floor1')
    goto_id = goto['properties']['id']
    button = copy.deepcopy(next(b for b in level['brushes'] if b.get('name') == 'F1_Panel_3'))
    button.update(
        id='car-down-button', name='Car_Down', use_label='Car: Floor 1',
        brush_group=lift['brush_group'],
        # In the car, a hand's height above its platform, by the back wall.
        pos=[0.0, LIFT_Y[1] + 8.0 + 56.0, lift['pos'][2] + 40.0],
        io_connections=[{'output': 'OnTrigger', 'target': 'Goto_Floor1',
                         'input': 'Trigger', 'parameter': '', 'delay': 0.0,
                         'fire_once': False, 'target_id': goto_id}])
    level['brushes'].append(button)
    return level, button


def _place_facing(session, x, y, z, at):
    import glm
    player = session.logic.player_runtime.player
    player.pos = glm.vec3(x, y, z)
    player.velocity = glm.vec3(0.0, 0.0, 0.0)
    player.angle = math.atan2(at[0] - x, at[2] - z)
    player.pitch = 0.0


def _lift_y(session):
    lift = next(b for b in session.state.brushes if b.get('name') == 'Lift')
    return float(session.logic.mover_runtime._movers().position_of(lift)[1])


def test_a_car_button_is_used_where_the_lift_has_carried_it(fio_session):
    level, authored = _level_with_a_car_button()
    session = fio_session(level).start_play()
    session.step(10)
    lift = next(b for b in session.state.brushes if b.get('name') == 'Lift')
    session.logic.io_manager._execute_input('Lift', 'MoveToPathNode', 'Floor3', 'test',
                                            target_id=lift['id'])
    session.step(int(RIDE * 60))
    assert _lift_y(session) == pytest.approx(LIFT_Y[3])

    # The button rode up with the car: stand in the car at floor 3 facing it.
    lifted = [authored['pos'][0], authored['pos'][1] + (LIFT_Y[3] - LIFT_Y[1]),
              authored['pos'][2]]
    _place_facing(session, lifted[0], FLOOR_Y[3] + 50.0, lifted[2] - 40.0, lifted)
    session.step(2)
    assert session.logic.trigger_runtime._trigger_use_prompt == '[E] Car: Floor 1'

    # Nothing to use where it was placed, on floor 1.
    session.step(1, use=True)
    session.step(int(RIDE * 60))
    assert _lift_y(session) == pytest.approx(LIFT_Y[1]), "E sent the lift down"


def test_a_button_that_does_not_move_is_used_where_it_was_placed(fio_session):
    level, _authored = _level_with_a_car_button()
    session = fio_session(level).start_play()
    session.step(10)
    call = next(b for b in session.state.brushes if b.get('name') == 'Floor1_Call')
    _place_facing(session, call['pos'][0], FLOOR_Y[1] + 50.0, call['pos'][2] - 50.0,
                  call['pos'])
    session.step(2)
    assert session.logic.trigger_runtime._trigger_use_prompt == '[E] Call lift'
