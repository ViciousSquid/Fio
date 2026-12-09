"""MoveToPathNode: a mover goes to one PathNode and stops there.

An elevator: a lift (a mover) and a PathNode at each floor. A button on a
floor sends the lift to that floor's node; it stops there, whatever the
node's next node and wait time say, and a second press on the way turns it
for the new floor from where it has got to. FollowPath still runs on along
the chain.
"""

import gc

import pytest

pytest.importorskip("PyQt5", reason="the logic thread pulls in editor.things")

from editor.editor_state import EditorState                       # noqa: E402
from editor.io_handlers import register_all_input_handlers         # noqa: E402
from editor.io_system import get_input_names, register_default_io  # noqa: E402
from editor.things import PathNode                                  # noqa: E402
from engine import brush_placement as bp                           # noqa: E402
from engine.level_validation import _STATE_SCHEMAS                 # noqa: E402
from engine.logic_thread import LogicThread                        # noqa: E402
from engine.threaded_game_state import ThreadedGameState            # noqa: E402
from tests.helpers.worlds import box_brush                          # noqa: E402

pytestmark = pytest.mark.qt

DT = 1.0 / 60.0
FLOORS = {'Floor1': 32.0, 'Floor2': 288.0, 'Floor3': 544.0}


@pytest.fixture(autouse=True)
def one_world(monkeypatch):
    gc.collect()
    monkeypatch.setattr(bp, '_sources', tuple(
        ref for ref in bp._sources if ref() is bp.PREVIEW))


class _Lift:
    def __init__(self):
        state = EditorState()
        state.brushes = [
            box_brush("ground", (0, -16, 0), (2048, 32, 2048)),
            box_brush("lift", (0.0, 32.0, 0.0), (128, 16, 128), is_mover=True,
                      start_on=False, speed=200.0, distance=0.0),
        ]
        # The floors' nodes chained (as a mapper may leave them), with a
        # wait: MoveToPathNode must ignore both.
        state.things = [
            PathNode([0.0, FLOORS['Floor1'], 0.0], {'name': 'Floor1', 'next_node': 'Floor2'}),
            PathNode([0.0, FLOORS['Floor2'], 0.0], {'name': 'Floor2', 'next_node': 'Floor3',
                                                    'wait_time': 0.5}),
            PathNode([0.0, FLOORS['Floor3'], 0.0], {'name': 'Floor3', 'next_node': 'Floor1'}),
        ]
        logic = LogicThread(ThreadedGameState(), state)
        logic.session_runtime.play_mode = True
        logic.world_runtime.build_entity_caches()
        register_all_input_handlers(logic.io_manager)
        self.reached = []
        real = logic.io_manager.fire_output

        def fire(entity, output, *args, **kwargs):
            if output == 'OnPathNodeReached':
                self.reached.append(kwargs.get('value'))
            return real(entity, output, *args, **kwargs)

        logic.io_manager.fire_output = fire
        logic.mover_runtime._init_movers()
        logic.mover_runtime._init_doors()
        self.logic = logic
        self.runtime = logic.mover_runtime
        self.brush = state.brushes[1]

    def tick(self, seconds):
        for _ in range(int(round(seconds / DT))):
            self.runtime._update_movers(DT)
            self.runtime._update_doors(DT)
            self.logic.io_manager.update(DT)

    def send(self, input_name, parameter=""):
        self.logic.io_manager._execute_input("lift", input_name, parameter, "test",
                                             target_id=self.brush.get('id', ''))

    def y(self):
        return float(self.runtime._movers().position_of(self.brush)[1])

    def moving(self):
        return any(b is self.brush for i, b in self.runtime.movers
                   if i in self.runtime.mover_path_states)

    def stop(self):
        self.runtime._reset_movers()
        self.runtime._reset_doors()
        self.logic.stop()


@pytest.fixture
def lift():
    made = _Lift()
    yield made
    made.stop()


def test_the_input_is_offered_in_the_io_editor():
    register_default_io()
    assert 'MoveToPathNode' in get_input_names('mover')


def test_a_press_sends_the_lift_to_that_floor_and_it_stops_there(lift):
    lift.send('MoveToPathNode', 'Floor3')
    lift.tick(6.0)
    assert lift.y() == pytest.approx(FLOORS['Floor3'])
    assert not lift.moving()
    assert lift.reached == ['Floor3']
    lift.tick(2.0)                                  # and stays
    assert lift.y() == pytest.approx(FLOORS['Floor3'])

    lift.send('MoveToPathNode', 'Floor2')           # a chained node with a wait
    lift.tick(6.0)
    assert lift.y() == pytest.approx(FLOORS['Floor2'])
    assert not lift.moving() and lift.reached == ['Floor3', 'Floor2']

    lift.send('MoveToPathNode', 'Floor1')
    lift.tick(6.0)
    assert lift.y() == pytest.approx(FLOORS['Floor1'])
    assert lift.reached == ['Floor3', 'Floor2', 'Floor1']


def test_a_press_on_the_way_turns_it_from_where_it_is(lift):
    lift.send('MoveToPathNode', 'Floor3')
    lift.tick(1.0)
    part_way = lift.y()
    assert FLOORS['Floor1'] < part_way < FLOORS['Floor3']
    lift.send('MoveToPathNode', 'Floor1')
    lift.tick(DT)
    assert lift.y() <= part_way + 1e-6, "it does not jump"
    lift.tick(6.0)
    assert lift.y() == pytest.approx(FLOORS['Floor1'])
    assert lift.reached == ['Floor1'], "Floor3 was never reached"


def test_pressing_the_floor_it_is_at_is_harmless(lift):
    lift.send('MoveToPathNode', 'Floor1')
    lift.tick(1.0)
    assert lift.y() == pytest.approx(FLOORS['Floor1'])
    assert not lift.moving()


def test_an_unknown_node_leaves_it_where_it_is(lift):
    lift.send('MoveToPathNode', 'Floor9')
    lift.tick(1.0)
    assert lift.y() == pytest.approx(FLOORS['Floor1'])
    assert not lift.moving()


def test_follow_path_still_runs_on_along_the_chain(lift):
    lift.send('FollowPath', 'Floor2')
    lift.tick(8.0)
    assert lift.reached[:2] == ['Floor2', 'Floor3']


def test_a_save_taken_on_the_way_keeps_its_stop(lift):
    lift.send('MoveToPathNode', 'Floor3')
    lift.tick(0.5)
    i = next(i for i, b in lift.runtime.movers if b is lift.brush)
    state = dict(lift.runtime.mover_path_states[i])
    assert state.get('stop_here') is True
    # A save carries the flag, typed, so a load sends it on to stop there.
    assert _STATE_SCHEMAS['mover_path_states']['stop_here'] == 'bool'
