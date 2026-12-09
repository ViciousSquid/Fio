"""maps/Elevator_Test.json: three floors, a lift, and the buttons that work it.

The map's own wiring is exercised, never a stand-in for it: a button's
``OnTrigger`` output is fired, or the player presses use in front of it,
and the two relays (``Lift_Go``, ``Lift_Ride``), the doors and the
PathNodes' ``OnMoverArrived`` saved in the map do the rest. (``tools/make_elevator_test_map.py`` rebuilds the map.)

Layout: floor tops at y 0, 256 and 512; the lift (``Lift``, a 16-unit
platform) stops at PathNodes ``Floor1``-``Floor3``, 8 units below each, so
its top is flush with the floor. It is worked by GUIs alone: a call panel
``FloorN_Panel`` (button ``Call``) beside each shaft door, and a tablet
``Lift_Tablet`` (buttons ``Floor1``-``Floor3``) riding in the car. The lift
leaves only once every shaft door is shut: one closing on someone in the
doorway opens again, and the lift waits for it.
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
        assert {'Floor%d' % n, 'Floor%d_Panel' % n,
                'Door_F%d_W' % n, 'Door_F%d_E' % n} <= names
    lift = next(b for b in state.brushes if b.get('name') == 'Lift')
    assert lift.get('is_mover') and not lift.get('start_on')
    # The logic is two relays, and nothing else.
    by_name = {t.name: t for t in state.things}
    relays = sorted(t.name for t in state.things
                    if t.properties.get('type') == 'logic_relay')
    assert relays == ['Lift_Go', 'Lift_Ride']
    # A button names the floor (SetPathTarget) and goes (Lift_Go); the ride
    # sends the lift to its path target.
    panel = next(b for b in state.brushes if b.get('name') == 'Floor2_Panel')
    assert [(c.target_name, c.input_name, c.parameter) for c in get_connections(panel)] == [
        ('Lift', 'SetPathTarget', 'Floor2'), ('Lift_Go', 'Trigger', '')]
    moves = [c.parameter for c in get_connections(by_name['Lift_Ride'])
             if c.input_name == 'MoveToPathNode']
    assert moves == ['']
    # Each floor's PathNode opens its own door when the lift arrives.
    arrived = {(c.output_name, c.target_name, c.input_name)
               for c in get_connections(by_name['Floor2'])}
    assert {('OnMoverArrived', 'Door_F2_W', 'Open'),
            ('OnMoverArrived', 'Door_F2_E', 'Open')} <= arrived
    # Two leaves per floor, parting west and east, linked to move together.
    west, east = (next(b for b in state.brushes if b.get('name') == 'Door_F2_' + side)
                  for side in 'WE')
    assert (west['door_direction'], east['door_direction']) == ('west', 'east')
    assert west['door_link'] == east['door_link'] == 'Doors_F2'
    # Brushed steel, each leaf showing its half: the seam where they meet.
    assert west['textures']['south'] == east['textures']['south'] == 'elevator_door_steel.png'
    assert west['uv_scale']['south'] == east['uv_scale']['south'] == [0.5, 1.0]
    assert (west['uv_shift']['south'], east['uv_shift']['south']) == ([0.0, 0.0], [0.5, 0.0])


def test_the_lift_is_worked_by_guis_alone():
    """No control board and no call buttons: no use triggers at all. Each
    floor has a call panel facing into its room; the tablet rides the car."""
    from engine import gui_surface as gs
    state = EditorState()
    state.load_from_data(_level(), save_undo=False)
    assert not [b for b in state.brushes if b.get('trigger_activation') == 'use']
    names = {b.get('name') for b in state.brushes} | {t.name for t in state.things}
    assert not {n for n in names if n and ('Car_Panel' in n or n.endswith('_Call')
                                           or n == 'Lift_Panel_Board')}
    guis = sorted(b['name'] for b in state.brushes if gs.has_gui(b))
    assert guis == ['Floor1_Panel', 'Floor2_Panel', 'Floor3_Panel', 'Lift_Tablet']
    for n in (1, 2, 3):
        panel = next(b for b in state.brushes if b.get('name') == 'Floor%d_Panel' % n)
        layout = gs.layout_for(panel, 'south')
        # Too small for words: it is just one CALL button.
        assert [(e['type'], e['name']) for e in layout['elements']] == [('button', 'Call')]
        assert gs.find_element(layout, 'Call')['text'] == 'CALL'
        # Every CALL can be pressed from the start (floor 1's, where the
        # lift waits, opens its door), and greys itself out during a ride.
        assert gs.find_element(layout, 'Call')['enabled'] is True
        assert gs.find_element(layout, 'Call')['enabled_if'] == '!Lift_Ride.enabled'
        assert list(gs.face_frame(panel, 'south').normal) == [0.0, 0.0, -1.0]
        assert panel.get('brush_group') in (None, '')
    # The tablet: its floor, a status line and the three buttons; no title.
    tablet = next(b for b in state.brushes if b.get('name') == 'Lift_Tablet')
    assert ([e['name'] for e in gs.layout_for(tablet, 'east')['elements']]
            == ['Floor', 'Status', 'Floor1', 'Floor2', 'Floor3'])
    tablet_layout = gs.layout_for(tablet, 'east')
    floor = gs.find_element(tablet_layout, 'Floor')
    # The floor: a banner across the top, white on a black strip.
    assert floor['fill'] == [0, 0, 0] and floor['colour'] == [255, 255, 255]
    assert floor['rect'][1] <= 8 and floor['rect'][2] >= 480
    # Every button, the call panels' too, has its top left corner cut off.
    for n in (1, 2, 3):
        assert gs.find_element(tablet_layout, 'Floor%d' % n)['cut_corner'] == 'top_left'
        panel = next(b for b in state.brushes if b.get('name') == 'Floor%d_Panel' % n)
        assert gs.find_element(gs.layout_for(panel, 'south'), 'Call')['cut_corner'] == 'top_left'
    for n in (1, 2, 3):
        panel = next(b for b in state.brushes if b.get('name') == 'Floor%d_Panel' % n)
        # Smaller than the tablet in the car.
        tablet = next(b for b in state.brushes if b.get('name') == 'Lift_Tablet')
        small, big = gs.face_frame(panel, 'south'), gs.face_frame(tablet, 'east')
        assert small.width < big.width and small.height < big.height


def test_the_player_starts_on_floor_1_facing_the_lift():
    state = EditorState()
    state.load_from_data(_level(), save_undo=False)
    start = next(t for t in state.things if t.properties.get('type') == 'playerstart')
    assert start.properties.get('primary') is True
    assert 0.0 < start.pos[1] < FLOOR_Y[2]
    # Editor 270 degrees is +Z, toward the shaft.
    assert start.get_angle() == pytest.approx(270.0)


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
                name = str(entity.get('name', ''))
                if name.endswith('_W'):       # a floor's doors: once, by its west leaf
                    self.opened.append(name[:-2])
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

    def lookup(self):
        """What the screens read (engine.gui_surface.store_lookup)."""
        from engine import gui_surface as gs
        return gs.store_lookup(self.state.things, self.state.brushes)

    def call(self, floor):
        """Floor *floor*'s CALL pressed: its panel's output, as a press on
        the screen fires it."""
        self.logic.io_manager.fire_output(self.brushes['Floor%d_Panel' % floor], 'OnCall')

    def send(self, floor):
        """The tablet's button *floor* pressed."""
        self.logic.io_manager.fire_output(self.brushes['Lift_Tablet'], 'OnFloor%d' % floor)

    def y(self, name='Lift'):
        return float(self.runtime._movers().position_of(self.brushes[name])[1])

    def door(self, n):
        """Floor *n*'s doors' state: its two leaves move together."""
        states = []
        for side in 'WE':
            brush = self.brushes['Door_F%d_%s' % (n, side)]
            i = next(i for i, b in self.runtime.doors if b is brush)
            states.append(self.runtime.door_states.get(i, {}).get('state', 'closed'))
        assert states[0] == states[1], states
        return states[0]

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


@pytest.mark.parametrize("floor", [3, 2])
def test_each_call_button_brings_the_lift_flush_to_its_floor(building, floor):
    building.call(floor)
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


def test_call_where_the_lift_waits_opens_its_door(building):
    """The lift starts at floor 1, door shut: its CALL opens the door
    there, with no ride, and again once the door has shut on its own."""
    from engine import gui_surface as gs
    for _ in range(2):
        building.tick(1.0)
        assert building.door(1) == 'closed'
        call = gs.find_element(gs.layout_for(building.brushes['Floor1_Panel'], 'south'),
                               'Call')
        assert gs.element_enabled(call, building.lookup())
        building.call(1)
        building.tick(2.0)
        assert building.door(1) in ('opening', 'open')
        assert building.y() == pytest.approx(LIFT_Y[1])
        building.tick(10.0)                     # it shuts on its own
    assert building.opened == ['Door_F1', 'Door_F1']
    assert all(building.door(n) == 'closed' for n in (2, 3))


def test_call_opens_the_door_wherever_the_lift_has_come_to(building):
    """Called to floor 3, the lift waits there with the door shut after a
    while; floor 3's CALL opens it again, and floor 1's sends for it."""
    from engine import gui_surface as gs
    building.call(3)
    building.tick(RIDE + 10.0)
    assert building.y() == pytest.approx(LIFT_Y[3]) and building.door(3) == 'closed'
    for n in (1, 2, 3):
        layout = gs.layout_for(building.brushes['Floor%d_Panel' % n], 'south')
        assert gs.element_enabled(gs.find_element(layout, 'Call'), building.lookup()), n
    building.call(3)
    building.tick(2.0)
    assert building.door(3) in ('opening', 'open')
    assert building.y() == pytest.approx(LIFT_Y[3])
    building.tick(10.0)
    building.call(1)
    building.tick(RIDE)
    assert building.y() == pytest.approx(LIFT_Y[1])
    assert building.door(1) in ('opening', 'open')


def test_screens_read_where_the_lift_is_and_where_it_is_going(building):
    """A GUI reads the lift itself: ``{Lift.target}`` while it rides,
    ``{Lift.node}`` (the PathNode it last reached) once it is there; and
    the floor's PathNode hears it arrive (``OnMoverArrived``)."""
    from engine import gui_bindings
    gui_bindings.bind_world(building.logic)
    try:
        lookup = building.lookup()
        heard = []
        real = building.logic.io_manager.fire_output

        def fire(entity, output, *args, **kwargs):
            if output == 'OnMoverArrived':
                heard.append((entity.name, kwargs.get('value')))
            return real(entity, output, *args, **kwargs)

        building.logic.io_manager.fire_output = fire
        building.call(3)
        building.tick(2.5)
        assert lookup('Lift', 'moving') is True
        assert lookup('Lift', 'target') == 'Floor3'
        assert lookup('Lift', 'node') == ''
        assert lookup('Lift_Ride', 'enabled') is True
        building.tick(RIDE)
        assert lookup('Lift', 'moving') is False
        assert lookup('Lift', 'node') == 'Floor3'
        assert lookup('Lift_Ride', 'enabled') is False
        assert heard == [('Floor3', 'Lift')]
    finally:
        gui_bindings.unbind_world(building.logic)


def test_the_call_buttons_one_after_another(building):
    for floor in (2, 3, 1, 3, 2):
        building.call(floor)
        building.tick(RIDE)
        assert building.y() == pytest.approx(LIFT_Y[floor]), floor


def test_the_shaft_door_closes_on_its_own_and_the_lift_waits(building):
    """The door shuts a few seconds after the lift arrives; the lift stays
    where it is, doors shut, until it is called -- the door shutting does not
    send it anywhere."""
    building.call(1)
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
    building.call(1)
    building.tick(2.0)
    assert building.door(1) == 'open'
    building.send(3)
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
    building.call(panel_floor)
    building.tick(RIDE)
    assert building.y() == pytest.approx(LIFT_Y[panel_floor])
    building.send(target)
    building.opened.clear()
    building.tick(RIDE)
    assert building.y() == pytest.approx(LIFT_Y[target])
    assert building.opened == ['Door_F%d' % target]


def test_the_car_carries_its_walls_tablet_and_lights(building):
    building.call(3)
    building.tick(RIDE)
    rise = LIFT_Y[3] - LIFT_Y[1]
    for name in ('Lift_Wall_W', 'Lift_Wall_E', 'Lift_Rail_W', 'Lift_Rail_E',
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
    """Floor *n*'s doors' state: its two leaves move together."""
    runtime = session.logic.mover_runtime
    states = []
    for side in 'WE':
        brush = next(b for b in session.state.brushes
                     if b.get('name') == 'Door_F%d_%s' % (n, side))
        i = next(i for i, b in runtime.doors if b is brush)
        states.append(runtime.door_states.get(i, {}).get('state', 'closed'))
    assert states[0] == states[1], states
    return states[0]


def _element_point(brush, face, name):
    """The world point at the middle of GUI element *name* on *brush*'s face."""
    from engine import gui_surface as gs
    layout = gs.layout_for(brush, face)
    x, y, w, h = gs.find_element(layout, name)['rect']
    cw, ch = gs.canvas_size(layout)
    frame = gs.face_frame(brush, face, layout)
    return frame.point((x + w / 2) / cw, (y + h / 2) / ch), frame.normal


def _aim_at(session, point):
    """Turn the player's view onto *point* (yaw and pitch), from its eye."""
    player = session.logic.player_runtime.player
    origin, _direction = session.logic.combat_runtime._aim()
    dx, dy, dz = (point[0] - origin.x, point[1] - origin.y, point[2] - origin.z)
    player.angle = math.atan2(dx, dz)
    player.pitch = math.atan2(dy, math.hypot(dx, dz))


def _press_gui(session, name, face, element, back=48.0):
    """Stand *back* units in front of GUI *element* of brush *name*, aim at
    it and press use: as a player does."""
    brush = next(b for b in session.state.brushes if b.get('name') == name)
    point, normal = _element_point(brush, face, element)
    player = session.logic.player_runtime.player
    _place(session, point[0] + normal[0] * back, player.pos.y, point[2] + normal[2] * back)
    session.step(2)
    _aim_at(session, point)
    session.step(2)
    focus = session.logic.gui_runtime.focus
    assert focus is not None and focus[0] is brush, 'not aiming at %s' % name
    from engine import gui_surface as gs
    hit = focus[5]
    assert hit is not None and gs.elements(focus[2])[hit[0]]['name'] == element
    session.step(1, use=True)


def test_played_call_the_lift_ride_it_and_walk_out(fio_session):
    from PyQt5.QtCore import Qt

    session = fio_session(MAP).start_play()
    player = session.logic.player_runtime.player
    session.step(20)
    assert player.on_ground
    assert player.pos.y - player.height / 2 == pytest.approx(FLOOR_Y[1], abs=1.0)

    # Send the lift up and away first (the tablet's 3, through the map's
    # wiring), so the call has something to do.
    lift = next(b for b in session.state.brushes if b.get('name') == 'Lift')
    session.logic.io_manager.fire_output(
        next(b for b in session.state.brushes if b.get('name') == 'Lift_Tablet'), 'OnFloor3')
    session.step(int((RIDE + DOOR_OPEN_TIME) * 60))
    assert _lift_y(session) == pytest.approx(LIFT_Y[3])

    # Stand in front of floor 1's call panel, aim at CALL, press use.
    _press_gui(session, 'Floor1_Panel', 'south', 'Call')
    session.step(int(RIDE * 60))
    assert _lift_y(session) == pytest.approx(LIFT_Y[1])
    assert _door(session, 1) in ('opening', 'open')

    # Walk in through the open door, to the tablet.
    _place(session, 0.0, FLOOR_Y[1] + 50.0, 150.0)
    _face(session, 0.0, 330.0)
    session.step(45, keys={Qt.Key_W})
    session.step(10)
    assert player.pos.z > 240.0, "in the car"
    assert player.ground_object is lift
    # The tablet on the car's west wall: aim at 3, press use.
    _press_gui(session, 'Lift_Tablet', 'east', 'Floor3', back=56.0)
    assert player.ground_object is lift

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


def test_played_call_on_the_first_floor_lets_the_player_in(fio_session):
    """From the start, where the lift waits at floor 1 behind a shut door:
    CALL, aimed at and used, opens the door, and the player walks in."""
    from PyQt5.QtCore import Qt

    session = fio_session(MAP).start_play()
    player = session.logic.player_runtime.player
    lift = next(b for b in session.state.brushes if b.get('name') == 'Lift')
    session.step(20)
    assert _door(session, 1) == 'closed'
    _press_gui(session, 'Floor1_Panel', 'south', 'Call', back=80.0)
    session.step(120)
    assert _door(session, 1) in ('opening', 'open')
    assert _lift_y(session) == pytest.approx(LIFT_Y[1])
    _place(session, 0.0, FLOOR_Y[1] + 50.0, 150.0)
    _face(session, 0.0, 330.0)
    session.step(45, keys={Qt.Key_W})
    session.step(10)
    assert player.pos.z > 240.0, "in the car"
    assert player.ground_object is lift


@pytest.mark.parametrize("x", [0.0, 80.0], ids=["between_the_leaves", "one_leaf"])
def test_played_the_lift_waits_for_someone_in_the_doorway(fio_session, x):
    """A shaft door closing on a player in its doorway opens again, and the
    lift does not leave with it open: it goes once the doorway is clear and
    the door has shut. In front of one leaf only (x 80), the other leaf --
    linked -- opens again with it, so neither shuts and sends the lift."""
    session = fio_session(MAP).start_play()
    player = session.logic.player_runtime.player
    session.step(20)
    io = session.logic.io_manager
    io.fire_output(next(b for b in session.state.brushes
                        if b.get('name') == 'Floor1_Panel'), 'OnCall')
    session.step(150)                  # the 1 s departure, then the door opens
    assert _door(session, 1) == 'open'

    # In the doorway, on the line the door closes along.
    _place(session, x, FLOOR_Y[1] + 50.5, 208.0)
    session.step(10)
    floor = float(player.pos.y)
    io.fire_output(next(b for b in session.state.brushes
                        if b.get('name') == 'Lift_Tablet'), 'OnFloor3')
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
    building.call(3)
    building.tick(RIDE)
    rise = LIFT_Y[3] - LIFT_Y[1]
    assert building.y('Lift_Tablet') == pytest.approx(tablet['pos'][1] + rise)
    # The screen itself -- where it is drawn and aimed at -- went up with it.
    assert gs.face_frame(tablet, 'east').origin[1] == pytest.approx(before + rise)


def _tablet_enabled(building):
    from engine import gui_surface as gs
    layout = gs.layout_for(building.brushes['Lift_Tablet'], 'east')
    return [gs.element_enabled(gs.find_element(layout, 'Floor%d' % n), building.lookup())
            for n in (1, 2, 3)]


def _tablet_floor_text(building):
    from engine import gui_surface as gs
    layout = gs.layout_for(building.brushes['Lift_Tablet'], 'east')
    return gs.find_element(layout, 'Floor')['text']


def _tablet_status(building):
    from engine import gui_surface as gs
    layout = gs.layout_for(building.brushes['Lift_Tablet'], 'east')
    return gs.find_element(layout, 'Status')['text']


def test_the_tablet_says_it_waits_for_the_doors_to_close(building):
    tablet = building.brushes['Lift_Tablet']
    assert _tablet_status(building) == ''
    building.logic.io_manager.fire_output(tablet, 'OnFloor3')
    building.tick(2.5 + RIDE)
    assert building.y() == pytest.approx(LIFT_Y[3])
    assert building.door(3) in ('opening', 'open')
    # Sent back down with floor 3's door open: it waits for that door.
    building.send(1)
    building.tick(0.2)
    assert building.y() == pytest.approx(LIFT_Y[3])
    assert _tablet_status(building) == 'Waiting for doors to close'
    assert _tablet_floor_text(building) == 'FLOOR 3'
    building.tick(2.5)                                  # shut, and on its way
    assert building.y() < LIFT_Y[3]
    assert _tablet_status(building) == ''
    assert _tablet_floor_text(building) == 'IN MOTION'


def test_the_tablet_greys_its_buttons_while_a_ride_is_under_way(building):
    tablet = building.brushes['Lift_Tablet']
    assert _tablet_enabled(building) == [True, True, True]
    building.logic.io_manager.fire_output(tablet, 'OnFloor3')
    building.tick(2.5)                                  # on its way
    assert LIFT_Y[1] < building.y() < LIFT_Y[3]
    assert _tablet_enabled(building) == [False, False, False]
    assert _tablet_floor_text(building) == 'IN MOTION'
    building.tick(RIDE)
    assert building.y() == pytest.approx(LIFT_Y[3])
    assert _tablet_floor_text(building) == 'FLOOR 3'
    assert _tablet_enabled(building) == [True, True, True]
    # Called from floor 2 by its call button: the tablet follows too.
    building.call(2)
    building.tick(0.5)
    assert _tablet_enabled(building) == [False, False, False]
    building.tick(RIDE)
    assert _tablet_enabled(building) == [True, True, True]
