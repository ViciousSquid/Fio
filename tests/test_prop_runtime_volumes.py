"""A dropped (non-physics) Prop falling in gravity volumes: it lands on what
its fall crosses, however thin, keeps falling the way it was going into
zero-g, and fires OnRest once when it comes to rest there."""
import glm
import pytest

pytest.importorskip("PyQt5", reason="Prop runtime tests exercise the real LogicThread")

from editor.editor_state import EditorState                    # noqa: E402
from engine.logic_thread import LogicThread                     # noqa: E402
from engine.player import Player                                 # noqa: E402
from engine.prop_entity import Prop                              # noqa: E402
from engine.spatial_grid import SpatialGrid                      # noqa: E402
from engine.threaded_game_state import ThreadedGameState         # noqa: E402
from tests.helpers.worlds import box_brush                       # noqa: E402

pytestmark = pytest.mark.qt

TICK = 1.0 / 60.0
HALF = 16.0                       # half a dropped Prop's default 32-high sprite


def _volume(direction, strength=1.0, pos=(0, 400, 0), size=(1200, 800, 1200)):
    return box_brush("Chamber", pos, size, is_gravity_volume=True,
                     gravity_direction=direction, gravity_strength=strength,
                     gravity_blend_time=0.0)


@pytest.fixture
def dropped(request):
    made = []

    def build(brushes, prop):
        state = EditorState()
        state.brushes = list(brushes)
        state.things = [prop]
        logic = LogicThread(ThreadedGameState(), state)
        made.append(logic)
        player = Player(0.0, 0.0, angle=0.0)
        player.pos = glm.vec3(0.0, 0.0, -2000.0)
        player.pitch = 0.0
        logic.player_runtime.player = player
        grid = SpatialGrid(cell_size=512.0)
        grid.populate(state.brushes)
        logic.session_runtime.spatial_grid = grid
        logic.gravity_runtime.update(0.0, grid)
        events = []
        io = logic.io_manager
        fire = io.fire_output

        def recording(source, output, value=None, activator_entity=None):
            events.append(output)
            return fire(source, output, value=value, activator_entity=activator_entity)

        io.fire_output = recording
        session = logic.prop_runtime
        session.start()

        def tick(n=1):
            for _ in range(n):
                logic.gravity_runtime.update(TICK, grid)
                session._update_falling(TICK)

        return session, events, tick

    yield build
    for logic in reversed(made):
        try:
            logic.prop_runtime.stop()
        finally:
            logic.stop()


@pytest.mark.parametrize("start", [0.0, 1.5, 3.0, 4.5, 6.0, 7.5])
def test_a_prop_falling_east_fast_lands_on_a_thin_wall(dropped, start):
    """A 2-unit wall is thinner than the probe step: the fall is swept, so
    the Prop lands on its near face whatever the phase of its steps."""
    wall = box_brush("Thin", (201.0, 400.0, 0.0), (2.0, 800.0, 1200.0))
    floor = box_brush("Floor", (0, -16, 0), (4000, 32, 4000))
    prop = Prop(pos=[start, 400.0, 0.0], properties={})
    session, events, tick = dropped([floor, wall, _volume("east")], prop)
    session._falling[id(prop)] = {"entity": prop, "velocity": 2400.0}

    tick(30)

    assert id(prop) not in session._falling
    assert prop.pos[0] == pytest.approx(200.0 - HALF, abs=0.05)
    assert events.count("OnRest") == 1


def test_a_prop_drifting_in_zero_g_into_a_wall_fires_on_rest_once(dropped):
    wall = box_brush("WallE", (316.0, 400.0, 0.0), (32.0, 800.0, 1200.0))
    floor = box_brush("Floor", (0, -16, 0), (4000, 32, 4000))
    prop = Prop(pos=[200.0, 400.0, 0.0], properties={})
    session, events, tick = dropped([floor, wall, _volume("east", strength=0.0)], prop)
    session._falling[id(prop)] = {"entity": prop, "velocity": 300.0,
                                  "drift": (1.0, 0.0, 0.0)}

    tick(60)

    assert prop.pos[0] == pytest.approx(300.0 - HALF, abs=0.05)
    assert events.count("OnRest") == 1
    # Still kept, so a change of gravity would move it on.
    assert id(prop) in session._falling
    tick(60)
    assert events.count("OnRest") == 1


def test_a_prop_falling_into_zero_g_keeps_falling_down(dropped):
    """It falls the world's way above a zero-g volume pulling east: inside
    it drifts on down, never turned toward the volume's direction."""
    floor = box_brush("Floor", (0, -16, 0), (4000, 32, 4000))
    zero = _volume("east", strength=0.0, pos=(0, 200, 0), size=(1200, 400, 1200))
    prop = Prop(pos=[0.0, 700.0, 0.0], properties={})
    session, events, tick = dropped([floor, zero], prop)
    session._falling[id(prop)] = {"entity": prop, "velocity": 0.0}

    entered = False
    for _ in range(120):
        tick()
        if prop.pos[1] < 380.0:
            entered = True
            break
    assert entered
    y = prop.pos[1]
    tick(10)
    assert prop.pos[0] == pytest.approx(0.0, abs=1e-9)
    assert prop.pos[1] < y


def _switch_off_gravity_volume(session):
    field = session.logic.gravity_runtime
    field.handle_input(field.volumes[0].brush, "Disable")


def test_a_prop_at_rest_in_zero_g_that_falls_to_land_fires_on_rest_again(dropped):
    """Rested against a wall a tenth of a unit over the floor: the world's
    gravity back, it falls that tenth and lands in one tick -- a new rest."""
    wall = box_brush("WallE", (316.0, 400.0, 0.0), (32.0, 800.0, 1200.0))
    floor = box_brush("Floor", (0, -16, 0), (4000, 32, 4000))
    prop = Prop(pos=[200.0, HALF + 0.1, 0.0], properties={})
    session, events, tick = dropped([floor, wall, _volume("east", strength=0.0)], prop)
    session._falling[id(prop)] = {"entity": prop, "velocity": 300.0,
                                  "drift": (1.0, 0.0, 0.0)}
    tick(60)
    assert events.count("OnRest") == 1
    assert prop.pos[1] == pytest.approx(HALF + 0.1)

    _switch_off_gravity_volume(session)
    tick(1)

    assert id(prop) not in session._falling
    assert prop.pos[1] == pytest.approx(HALF)
    assert events.count("OnRest") == 2


def test_a_prop_at_rest_on_the_floor_in_zero_g_is_not_reported_resting_again(dropped):
    floor = box_brush("Floor", (0, -16, 0), (4000, 32, 4000))
    prop = Prop(pos=[0.0, 200.0, 0.0], properties={})
    session, events, tick = dropped([floor, _volume("east", strength=0.0)], prop)
    session._falling[id(prop)] = {"entity": prop, "velocity": 300.0,
                                  "drift": (0.0, -1.0, 0.0)}
    tick(60)
    assert events.count("OnRest") == 1
    assert prop.pos[1] == pytest.approx(HALF)

    _switch_off_gravity_volume(session)
    tick(2)

    assert id(prop) not in session._falling
    assert events.count("OnRest") == 1
