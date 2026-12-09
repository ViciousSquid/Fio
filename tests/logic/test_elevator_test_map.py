"""maps/Elevator_Test.json: three floors, a lift, and the buttons that work it.

The map's own wiring is exercised, never a stand-in for it: a button's
``OnTrigger`` output is fired, or the player presses use in front of it,
and the relays, doors and ``MoveToPathNode`` connections saved in the map
do the rest. (``tools/make_elevator_test_map.py`` rebuilds the map.)

Layout: floor tops at y 0, 256 and 512; the lift (``Lift``, a 16-unit
platform) stops at PathNodes ``Floor1``-``Floor3``, 8 units below each, so
its top is flush with the floor. Call buttons ``FloorN_Call`` beside each
shaft door; the floor buttons ``Car_Panel_N`` on the car's control board,
riding with it, their labels decals attached to the lift. The lift leaves
only once every shaft door is shut: one closing on someone in the doorway
opens again, and the lift waits for it.
"""

import gc
import json
import math

import pytest

pytest.importorskip("PyQt5", reason="the logic thread pulls in editor.things")

from editor.editor_state import EditorState                       # noqa: E402
from editor.io_handlers import register_all_input_handlers         # noqa: E402
from editor.io_system import (get_connections,                     # noqa: E402
                              validate_all_scene_connections)
from engine import brush_placement as bp                           # noqa: E402
from engine.level_validation import validate_level                 # noqa: E402
from engine.logic_thread import LogicThread                        # noqa: E402
from engine.threaded_game_state import ThreadedGameState            # noqa: E402
from tests.helpers.paths import repo_path                           # noqa: E402

pytestmark = pytest.mark.qt

MAP = 'maps/Elevator_Test.json'
DT = 1.0 / 60.0
FLOOR_Y = {1: 0.0, 2: 256.0, 3: 512.0}
#: The platform's centre when its top is flush with floor N.
LIFT_Y = {n: y - 8.0 for n, y in FLOOR_Y.items()}
#: Floor 1 to floor 3 is 512 units at speed 110: under 5 s, plus the 1 s
#: the doors are given to shut.
RIDE = 8.0
#: How long a shaft door stays open before it closes on its own.
DOOR_OPEN_TIME = 5.0


def _level():
    with open(repo_path(*MAP.split('/')), encoding='utf-8') as handle:
        return json.load(handle)


@pytest.fixture(autouse=True)
def one_world(monkeypatch):
    gc.collect()
    monkeypatch.setattr(bp, '_sources', tuple(
        ref for ref in bp._sources if ref() is bp.PREVIEW))


# --- The map as a file --------------------------------------------------------

def test_the_map_is_a_valid_version_5_map():
    data = _level()
    assert data['version'] == 5
    validate_level(data)


def test_the_editor_loads_it_with_no_io_problems():
    state = EditorState()
    state.load_from_data(_level(), save_undo=False)
    report = validate_all_scene_connections(state.brushes, state.things)
    assert report['problems'] == []
    assert report['io_count'] > 0
    names = {b.get('name') for b in state.brushes} | {t.name for t in state.things}
    for n in (1, 2, 3):
        assert {'Floor%d' % n, 'Floor%d_Call' % n, 'Car_Panel_%d' % n, 'Door_F%d' % n,
                'Goto_Floor%d' % n, 'Depart_Floor%d' % n, 'Arrive_Floor%d' % n} <= names
    lift = next(b for b in state.brushes if b.get('name') == 'Lift')
    assert lift.get('is_mover') and not lift.get('start_on')
    # Every button reaches a floor through MoveToPathNode in the end.
    by_name = {t.name: t for t in state.things}
    moves = {c.parameter for c in get_connections(by_name['Depart_Floor2'])
             if c.input_name == 'MoveToPathNode'}
    assert moves == {'Floor2'}


def test_the_car_panel_rides_the_car():
    """Its board, plates, buttons and use triggers are in the car's brush
    group, and the number labels are decals attached to the lift."""
    state = EditorState()
    state.load_from_data(_level(), save_undo=False)
    group = next(b for b in state.brushes if b.get('name') == 'Lift')['brush_group']
    for name in ['Lift_Panel_Board'] + ['Car_Panel_%d%s' % (n, part) for n in (1, 2, 3)
                                        for part in ('', '_Plate', '_Button')]:
        brush = next(b for b in state.brushes if b.get('name') == name)
        assert brush.get('brush_group') == group, name
    for n in (1, 2, 3):
        label = next(t for t in state.things if t.name == 'Car_Panel_%d_Label' % n)
        assert label.properties.get('parent_mover') == 'Lift'


def test_the_player_starts_on_floor_1_facing_the_lift():
    state = EditorState()
    state.load_from_data(_level(), save_undo=False)
    start = next(t for t in state.things if t.properties.get('type') == 'playerstart')
    assert start.properties.get('primary') is True
    assert 0.0 < start.pos[1] < FLOOR_Y[2]
    # Editor 270 degrees is +Z, toward the shaft.
    assert start.get_angle() == pytest.approx(270.0)


def test_no_button_can_be_pressed_from_a_doorway():
    """From wherever a player in a doorway can stand (between its jambs,
    the hull's half width in from them, and over the door's line), every use
    trigger is out of reach: a press is made from the room or the car."""
    state = EditorState()
    state.load_from_data(_level(), save_undo=False)
    half = 25.0                                         # the player hull's half width
    triggers = [b for b in state.brushes if b.get('trigger_activation') == 'use']
    assert len(triggers) == 6
    for door in (b for b in state.brushes if b.get('is_door')):
        (dx, dy, dz), (sx, sy, sz) = door['pos'], door['size']
        lo = (dx - sx / 2 + half, dy - sy / 2, dz - sz / 2 - half)
        hi = (dx + sx / 2 - half, dy + sy / 2, dz + sz / 2 + half)
        for trigger in triggers:
            gap = math.sqrt(sum(max(lo[a] - trigger['pos'][a], 0.0, trigger['pos'][a] - hi[a]) ** 2
                                for a in range(3)))
            assert gap > trigger['use_radius'], (door['name'], trigger['name'])


# --- The wiring, in a logic thread ---------------------------------------------

class _Building:
    """The map in a play-mode logic thread, no window: movers, doors and I/O
    stepped by hand, as tests/logic/test_mover_move_to_path_node.py does."""

    def __init__(self):
        state = EditorState()
        state.load_from_data(_level(), save_undo=False)
        logic = LogicThread(ThreadedGameState(), state)
        logic.session_runtime.play_mode = True
        logic.world_runtime.build_entity_caches()
        register_all_input_handlers(logic.io_manager)
        self.reached = []
        #: Shaft doors that started opening, in order (their OnOpen).
        self.opened = []
        real = logic.io_manager.fire_output

        def fire(entity, output, *args, **kwargs):
            if output == 'OnPathNodeReached':
                self.reached.append(kwargs.get('value'))
            elif output == 'OnOpen' and isinstance(entity, dict):
                self.opened.append(entity.get('name'))
            return real(entity, output, *args, **kwargs)

        logic.io_manager.fire_output = fire
        logic.mover_runtime._init_movers()
        logic.mover_runtime._init_doors()
        self.state = state
        self.logic = logic
        self.runtime = logic.mover_runtime
        self.brushes = {b.get('name'): b for b in state.brushes}
        self.things = {t.name: t for t in state.things}
        self.lift = self.brushes['Lift']

    def tick(self, seconds):
        for _ in range(int(round(seconds / DT))):
            self.runtime._update_movers(DT)
            self.runtime._update_doors(DT)
            self.logic.io_manager.update(DT)

    def press(self, button):
        """The button's own OnTrigger output, as its use trigger fires it."""
        self.logic.io_manager.fire_output(self.brushes[button], 'OnTrigger')

    def y(self, name='Lift'):
        return float(self.runtime._movers().position_of(self.brushes[name])[1])

    def door(self, n):
        brush = self.brushes['Door_F%d' % n]
        i = next(i for i, b in self.runtime.doors if b is brush)
        return self.runtime.door_states[i]['state']

    def stop(self):
        self.runtime._reset_movers()
        self.runtime._reset_doors()
        self.logic.stop()


@pytest.fixture
def building():
    made = _Building()
    yield made
    made.stop()


def test_the_lift_waits_at_floor_1_with_every_door_shut(building):
    building.tick(1.0)
    assert building.y() == pytest.approx(LIFT_Y[1])
    assert [building.door(n) for n in (1, 2, 3)] == ['closed'] * 3


@pytest.mark.parametrize("floor", [3, 2, 1])
def test_each_call_button_brings_the_lift_flush_to_its_floor(building, floor):
    building.press('Floor%d_Call' % floor)
    building.tick(RIDE)
    assert building.y() == pytest.approx(LIFT_Y[floor])
    top = building.y() + 8.0
    assert top == pytest.approx(FLOOR_Y[floor]), "the platform is flush with the floor"
    assert building.reached[-1] == 'Floor%d' % floor
    # That floor's shaft door opened for it, and no other.
    assert building.opened == ['Door_F%d' % floor]
    assert all(building.door(n) == 'closed' for n in (1, 2, 3) if n != floor)
    # The indicators above the doors say where it is.
    for n in (1, 2, 3):
        assert building.things['F%d_Indicator' % n].properties['text'] == str(floor)


def test_the_call_buttons_one_after_another(building):
    for floor in (2, 3, 1, 3, 2):
        building.press('Floor%d_Call' % floor)
        building.tick(RIDE)
        assert building.y() == pytest.approx(LIFT_Y[floor]), floor


def test_the_shaft_door_closes_on_its_own_and_the_lift_waits(building):
    """The door shuts a few seconds after the lift arrives; the lift stays
    where it is, doors shut, until it is called -- the door shutting does not
    send it anywhere."""
    building.press('Floor1_Call')
    building.tick(2.0)
    assert building.door(1) == 'open'
    building.tick(DOOR_OPEN_TIME + 1.0)
    assert building.door(1) == 'closed'
    reached = list(building.reached)
    building.tick(30.0)
    assert building.y() == pytest.approx(LIFT_Y[1])
    assert building.door(1) == 'closed'
    assert building.reached == reached, "nothing sent it on"


def test_the_doors_shut_before_the_lift_leaves(building):
    building.press('Floor1_Call')
    building.tick(2.0)
    assert building.door(1) == 'open'
    building.press('Car_Panel_3')
    # It goes the moment the door is shut (its OnFullyClosed), not before.
    for _ in range(int(round(0.9 / DT))):
        building.tick(DT)
        if building.door(1) != 'closed':
            assert building.y() == pytest.approx(LIFT_Y[1]), "gone with the door open"
    assert building.door(1) == 'closed', "shut within the departure delay"
    assert building.door(3) == 'closed'
    building.tick(RIDE)
    assert building.y() == pytest.approx(LIFT_Y[3])


@pytest.mark.parametrize("panel_floor,target", [(1, 2), (1, 3), (2, 1), (2, 3), (3, 1), (3, 2)])
def test_the_car_buttons_send_the_lift(building, panel_floor, target):
    building.press('Floor%d_Call' % panel_floor)
    building.tick(RIDE)
    assert building.y() == pytest.approx(LIFT_Y[panel_floor])
    building.press('Car_Panel_%d' % target)
    building.opened.clear()
    building.tick(RIDE)
    assert building.y() == pytest.approx(LIFT_Y[target])
    assert building.opened == ['Door_F%d' % target]


def test_a_press_mid_ride_turns_the_lift_for_the_new_floor(building):
    building.press('Floor3_Call')
    building.tick(2.5)                          # 1 s for the doors, then on its way
    part_way = building.y()
    assert LIFT_Y[1] < part_way < LIFT_Y[3]
    building.press('Floor1_Call')
    building.tick(RIDE)
    assert building.y() == pytest.approx(LIFT_Y[1])
    assert 'Floor3' not in building.reached, "it never got to floor 3"
    assert building.opened == ['Door_F1']


def test_a_press_mid_ride_for_a_floor_on_the_way(building):
    building.press('Floor3_Call')
    building.tick(2.5)
    building.press('Floor2_Call')
    building.tick(RIDE)
    assert building.y() == pytest.approx(LIFT_Y[2])
    assert building.opened == ['Door_F2']


def test_the_car_carries_its_walls_and_light(building):
    building.press('Floor3_Call')
    building.tick(RIDE)
    rise = LIFT_Y[3] - LIFT_Y[1]
    for name in ('Lift_Wall_W', 'Lift_Wall_E', 'Lift_Rail_W', 'Lift_Rail_E',
                 'Lift_Panel_Board', 'Car_Panel_1', 'Car_Panel_2', 'Car_Panel_3',
                 'Lift_Tablet'):
        authored = building.brushes[name]['pos'][1]
        assert building.y(name) == pytest.approx(authored + rise), name
    parenting = building.logic.parenting_runtime
    parenting._init_parented_lights()
    parenting._update_parented_lights()
    light = building.things['Lift_Light']
    assert light.pos[1] == pytest.approx(LIFT_Y[3] + 178.0)
    # The tablet's glow rides with it, just in front of the screen.
    glow = building.things['Lift_Tablet_Glow']
    tablet = building.brushes['Lift_Tablet']
    assert glow.pos[1] == pytest.approx(tablet['pos'][1] + rise)
    assert glow.properties['colour'] != [255, 255, 255]
    assert tablet['pos'][0] < glow.pos[0] < tablet['pos'][0] + 20.0
    labels = [building.things['Car_Panel_%d_Label' % n] for n in (1, 2, 3)]
    authored = [float(label.pos[1]) for label in labels]
    parenting._init_parented_decals()
    building.press('Floor1_Call')
    for _ in range(int(round(RIDE / DT))):
        building.tick(DT)
        parenting._update_parented_decals()
    # Fixed in the car's frame at floor 3; carried down to floor 1 with it.
    for label, was in zip(labels, authored):
        assert float(label.pos[1]) == pytest.approx(was - rise), label.name


# --- Played: the use key, and a ride ------------------------------------------

def _face(session, x, z):
    """Turn the player to face the point (x, z), level."""
    player = session.logic.player_runtime.player
    player.angle = math.atan2(x - player.pos.x, z - player.pos.z)
    player.pitch = 0.0


def _place(session, x, y, z):
    import glm
    player = session.logic.player_runtime.player
    player.pos = glm.vec3(x, y, z)
    player.velocity = glm.vec3(0.0, 0.0, 0.0)


def _lift_y(session):
    lift = next(b for b in session.state.brushes if b.get('name') == 'Lift')
    return float(session.logic.mover_runtime._movers().position_of(lift)[1])


def _door(session, n):
    runtime = session.logic.mover_runtime
    brush = next(b for b in session.state.brushes if b.get('name') == 'Door_F%d' % n)
    i = next(i for i, b in runtime.doors if b is brush)
    return runtime.door_states[i]['state']


def test_played_call_the_lift_ride_it_and_walk_out(fio_session):
    from PyQt5.QtCore import Qt

    session = fio_session(MAP).start_play()
    player = session.logic.player_runtime.player
    session.step(20)
    assert player.on_ground
    assert player.pos.y - player.height / 2 == pytest.approx(FLOOR_Y[1], abs=1.0)

    # Send the lift up and away first, so the call has something to do.
    lift = next(b for b in session.state.brushes if b.get('name') == 'Lift')
    session.logic.io_manager._execute_input('Lift', 'MoveToPathNode', 'Floor3', 'test',
                                            target_id=lift['id'])
    session.step(int(RIDE * 60))
    assert _lift_y(session) == pytest.approx(LIFT_Y[3])

    # Stand in front of floor 1's call button, face it, press use.
    call = next(b for b in session.state.brushes if b.get('name') == 'Floor1_Call')
    _place(session, call['pos'][0], FLOOR_Y[1] + 50.0, call['pos'][2] - 50.0)
    _face(session, call['pos'][0], call['pos'][2])
    session.step(2)
    assert session.logic.trigger_runtime._trigger_use_prompt == '[E] Call lift'
    session.step(1, use=True)
    session.step(int(RIDE * 60))
    assert _lift_y(session) == pytest.approx(LIFT_Y[1])
    assert _door(session, 1) in ('opening', 'open')

    # Walk in through the open door, to the car's buttons.
    _place(session, 0.0, FLOOR_Y[1] + 50.0, 150.0)
    _face(session, 0.0, 330.0)
    session.step(45, keys={Qt.Key_W})
    session.step(10)
    assert player.pos.z > 240.0, "in the car"
    assert player.ground_object is lift
    # Button 3 is at x -96 on the car's board: step in front of it (the
    # car's wall is at x -120, so as near as the player's width allows) and
    # press.
    button = next(b for b in session.state.brushes if b.get('name') == 'Car_Panel_3')
    _place(session, button['pos'][0] + 6.0, player.pos.y, button['pos'][2] - 36.0)
    _face(session, button['pos'][0], button['pos'][2])
    session.step(5)
    assert player.ground_object is lift
    assert session.logic.trigger_runtime._trigger_use_prompt == '[E] Floor 3'
    session.step(1, use=True)

    # The ride: carried all the way, never through the platform.
    lowest_gap = 0.0
    for _ in range(int(RIDE * 60)):
        session.step(1)
        feet = player.pos.y - player.height / 2
        lowest_gap = min(lowest_gap, feet - (_lift_y(session) + 8.0))
    assert _lift_y(session) == pytest.approx(LIFT_Y[3])
    assert lowest_gap > -2.0, "the player sank into the platform"
    session.step(10)
    assert player.on_ground and player.ground_object is lift
    assert player.pos.y - player.height / 2 == pytest.approx(FLOOR_Y[3], abs=1.0)
    assert _door(session, 3) in ('opening', 'open')

    # Out onto floor 3, from the middle of the car.
    _place(session, 0.0, player.pos.y, 320.0)
    _face(session, 0.0, -200.0)
    session.step(2)
    session.step(70, keys={Qt.Key_W})
    session.step(20)
    assert player.pos.z < 150.0, "out of the shaft"
    assert player.on_ground
    assert player.pos.y - player.height / 2 == pytest.approx(FLOOR_Y[3], abs=1.0)


def test_played_the_lift_waits_for_someone_in_the_doorway(fio_session):
    """A shaft door closing on a player in its doorway opens again, and the
    lift does not leave with it open: it goes once the doorway is clear and
    the door has shut."""
    session = fio_session(MAP).start_play()
    player = session.logic.player_runtime.player
    session.step(20)
    io = session.logic.io_manager
    io.fire_output(next(b for b in session.state.brushes
                        if b.get('name') == 'Floor1_Call'), 'OnTrigger')
    session.step(150)                  # the 1 s departure, then the door opens
    assert _door(session, 1) == 'open'

    # In the doorway, on the line the door closes along.
    _place(session, 0.0, FLOOR_Y[1] + 50.5, 208.0)
    session.step(10)
    floor = float(player.pos.y)
    io.fire_output(next(b for b in session.state.brushes
                        if b.get('name') == 'Car_Panel_3'), 'OnTrigger')
    for _ in range(int(4.0 * 60)):
        session.step(1)
        assert float(player.pos.y) == pytest.approx(floor, abs=0.5), "pushed through the floor"
    assert _door(session, 1) in ('opening', 'open'), "it opened again"
    assert _lift_y(session) == pytest.approx(LIFT_Y[1]), "and the lift waited"

    # Out of the doorway: the door shuts after its open time, then the lift goes.
    _place(session, 0.0, FLOOR_Y[1] + 50.5, 60.0)
    shut = moved = None
    for tick in range(int((DOOR_OPEN_TIME + 1.0 + RIDE) * 60)):
        session.step(1)
        if shut is None and _door(session, 1) == 'closed':
            shut = tick
        if moved is None and _lift_y(session) > LIFT_Y[1] + 0.01:
            moved = tick
    assert shut is not None and moved is not None
    assert moved >= shut, "it left before the door was shut"
    assert _lift_y(session) == pytest.approx(LIFT_Y[3])


# --- The tablet: a GUI riding the car -------------------------------------------

def test_the_tablet_is_a_gui_in_the_car_group():
    from engine import gui_surface as gs
    state = EditorState()
    state.load_from_data(_level(), save_undo=False)
    tablet = next(b for b in state.brushes if b.get('name') == 'Lift_Tablet')
    assert tablet.get('brush_group') == 'LiftCar'
    assert gs.is_gui_texture(gs.face_texture(tablet, 'east'))
    layout = gs.layout_for(tablet, 'east')
    buttons = [e['name'] for e in gs.elements(layout) if e['type'] == 'button']
    assert buttons == ['Floor1', 'Floor2', 'Floor3']
    # It faces into the car, from its west wall.
    assert list(gs.face_frame(tablet, 'east').normal) == [1.0, 0.0, 0.0]


@pytest.mark.parametrize("target", [3, 2])
def test_the_tablet_buttons_send_the_lift_and_show_the_floor(building, target):
    from engine import gui_surface as gs
    tablet = building.brushes['Lift_Tablet']
    building.logic.io_manager.fire_output(tablet, 'OnFloor%d' % target)
    building.tick(RIDE)
    assert building.y() == pytest.approx(LIFT_Y[target])
    floor = gs.find_element(gs.layout_for(tablet, 'east'), 'Floor')
    assert floor['text'] == 'FLOOR %d' % target


def test_the_tablet_rides_the_lift(building):
    from engine import gui_surface as gs
    tablet = building.brushes['Lift_Tablet']
    before = gs.face_frame(tablet, 'east').origin[1]
    building.press('Floor3_Call')
    building.tick(RIDE)
    rise = LIFT_Y[3] - LIFT_Y[1]
    assert building.y('Lift_Tablet') == pytest.approx(tablet['pos'][1] + rise)
    # The screen itself -- where it is drawn and aimed at -- went up with it.
    assert gs.face_frame(tablet, 'east').origin[1] == pytest.approx(before + rise)


def _tablet_enabled(building):
    from engine import gui_surface as gs
    layout = gs.layout_for(building.brushes['Lift_Tablet'], 'east')
    return [bool(gs.find_element(layout, 'Floor%d' % n).get('enabled', True))
            for n in (1, 2, 3)]


def _tablet_floor_text(building):
    from engine import gui_surface as gs
    layout = gs.layout_for(building.brushes['Lift_Tablet'], 'east')
    return gs.find_element(layout, 'Floor')['text']


def test_the_tablet_greys_its_buttons_on_the_way_and_its_floor_after(building):
    tablet = building.brushes['Lift_Tablet']
    assert _tablet_enabled(building) == [False, True, True], "it starts at floor 1"
    building.logic.io_manager.fire_output(tablet, 'OnFloor3')
    building.tick(2.5)                                  # on its way
    assert LIFT_Y[1] < building.y() < LIFT_Y[3]
    assert _tablet_enabled(building) == [False, False, False]
    assert _tablet_floor_text(building) == 'IN MOTION'
    building.tick(RIDE)
    assert building.y() == pytest.approx(LIFT_Y[3])
    assert _tablet_floor_text(building) == 'FLOOR 3'
    assert _tablet_enabled(building) == [True, True, False]
    # Called from floor 2 by its call button: the tablet follows too.
    building.press('Floor2_Call')
    building.tick(0.5)
    assert _tablet_enabled(building) == [False, False, False]
    building.tick(RIDE)
    assert _tablet_enabled(building) == [True, False, True]
