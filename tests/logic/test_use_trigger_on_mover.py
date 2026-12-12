"""What rides a mover is used where the mover has carried it.

A lift's tablet (a GUI face in the lift's brush group) and a use trigger in
that group move with the lift. Aiming and pressing use must find them where
they are now -- the GUI focus and the use prompt name them there, and E
fires them there -- not at the spot they were placed.
"""

import json
import math
import os

import pytest

pytest.importorskip("PyQt5", reason="the logic thread pulls in editor.things")

pytestmark = pytest.mark.qt

#: Its tablet (Lift_Tablet) is in the lift's brush group, LiftCar.
MAP = 'maps/Elevator_Test.json'
FLOOR_Y = {1: 0.0, 3: 512.0}
LIFT_Y = {n: y - 8.0 for n, y in FLOOR_Y.items()}
RISE = LIFT_Y[3] - LIFT_Y[1]
#: Long enough for a door to close behind a press and the lift to arrive.
TRAVEL = 20.0


def _brush(session, name):
    return next(b for b in session.state.brushes if b.get('name') == name)


def _place(session, x, y, z):
    import glm
    player = session.logic.player_runtime.player
    player.pos = glm.vec3(x, y, z)
    player.velocity = glm.vec3(0.0, 0.0, 0.0)


def _aim_at(session, point):
    player = session.logic.player_runtime.player
    origin, _direction = session.logic.combat_runtime._aim()
    dx, dy, dz = (point[0] - origin.x, point[1] - origin.y, point[2] - origin.z)
    player.angle = math.atan2(dx, dz)
    player.pitch = math.atan2(dy, math.hypot(dx, dz))


def _lift_y(session):
    return float(session.logic.mover_runtime._movers().position_of(_brush(session, 'Lift'))[1])


def _ride_to(session, floor):
    """Step until the lift is at *floor* (or the time runs out)."""
    for _ in range(int(TRAVEL * 60)):
        session.step(1)
        if _lift_y(session) == pytest.approx(LIFT_Y[floor]):
            return
    assert _lift_y(session) == pytest.approx(LIFT_Y[floor])


def test_the_tablet_is_used_where_the_lift_has_carried_it(fio_session):
    from engine import gui_surface as gs

    session = fio_session(MAP).start_play()
    session.step(10)
    tablet = _brush(session, 'Lift_Tablet')
    assert tablet.get('brush_group') == _brush(session, 'Lift').get('brush_group')
    session.logic.io_manager.fire_output(tablet, 'OnFloor3')
    _ride_to(session, 3)

    # The tablet rode up with the car: stand in the car at floor 3, in front
    # of its 1 button where the lift has taken it.
    layout = gs.layout_for(tablet, 'east')
    x, y, w, h = gs.find_element(layout, 'Floor1')['rect']
    cw, ch = gs.canvas_size(layout)
    # face_frame: the face where the brush is now.
    frame = gs.face_frame(tablet, 'east', layout)
    lifted = frame.point((x + w / 2) / cw, (y + h / 2) / ch)
    authored_y = tablet['pos'][1] - tablet['size'][1] / 2 + tablet['size'][1] * (
        1.0 - (y + h / 2) / ch)
    assert lifted[1] == pytest.approx(authored_y + RISE, abs=0.5)
    _place(session, lifted[0] + 56.0, FLOOR_Y[3] + 50.0, lifted[2])
    session.step(2)
    _aim_at(session, lifted)
    session.step(2)
    focus = session.logic.gui_runtime.focus
    assert focus is not None and focus[0] is tablet, "the tablet is where the lift is"
    assert gs.elements(focus[2])[focus[5][0]]['name'] == 'Floor1'

    session.step(1, use=True)
    _ride_to(session, 1)


def _with_car_button():
    """The map, with a use trigger in the lift's brush group that sends it
    to floor 1 (as the map's buttons do)."""
    with open(os.path.join(os.path.dirname(__file__), '..', '..', MAP)) as handle:
        data = json.load(handle)
    ids = {e.get('name') or e.get('properties', {}).get('name'):
           e.get('id') or e.get('properties', {}).get('id')
           for e in data['things'] + data['brushes']}
    data['brushes'].append({
        'id': 'car-button-0000-0000-000000000001', 'name': 'Car_Button',
        'pos': [0.0, 56.0, 362.0], 'size': [20.0, 20.0, 12.0],
        'textures': {face: 'tools/trigger.jpg'
                     for face in ('north', 'south', 'east', 'west', 'top', 'down')},
        'is_trigger': True, 'trigger_type': 'Multiple', 'trigger_activation': 'use',
        'use_label': 'Floor 1', 'use_radius': 54.0, 'trigger_poll_interval': 0.25,
        'brush_group': 'LiftCar',
        'io_connections': [{'output': 'OnTrigger', 'target': 'Lift',
                            'input': 'SetPathTarget', 'parameter': 'Floor1', 'delay': 0.0,
                            'fire_once': False, 'target_id': ids['Lift']},
                           {'output': 'OnTrigger', 'target': 'Lift_Go',
                            'input': 'Trigger', 'parameter': '', 'delay': 0.0,
                            'fire_once': False, 'target_id': ids['Lift_Go']}],
    })
    return data


def test_a_use_trigger_is_used_where_the_lift_has_carried_it(fio_session):
    session = fio_session(_with_car_button()).start_play()
    session.step(10)
    button = _brush(session, 'Car_Button')
    session.logic.io_manager.fire_output(_brush(session, 'Lift_Tablet'), 'OnFloor3')
    _ride_to(session, 3)

    # The button rode up with the car: stand in the car at floor 3 facing it.
    lifted = (button['pos'][0], button['pos'][1] + RISE, button['pos'][2])
    _place(session, lifted[0] - 6.0, FLOOR_Y[3] + 50.0, lifted[2] - 36.0)
    player = session.logic.player_runtime.player
    player.angle = math.atan2(lifted[0] - player.pos.x, lifted[2] - player.pos.z)
    player.pitch = 0.0
    session.step(2)
    assert session.logic.trigger_runtime._trigger_use_prompt == '[E] Floor 1'

    session.step(1, use=True)
    _ride_to(session, 1)
