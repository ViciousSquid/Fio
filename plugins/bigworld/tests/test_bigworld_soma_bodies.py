"""Soma's bodies under Big World: simulation tiers and parking.

A physics body travels on its own. Thrown, kicked or rolling down a slope, it
can leave the live region while the player stands still, and Big World re-files
entities only on the player's own cell crossings -- so without help a barrel
kicked down a long road rolled on, simulated and drawn, over cells that were
parked. The engine reports the bodies that crossed a cell boundary on each step
(``physics.crossed_cell``), and Big World re-files exactly those: a body that
leaves the live region is parked (Soma holds it, velocity and all, until its
cell comes back), and one that stays takes its new cell's tier.
"""

import pytest

from engine.spatial import (SIM_TIER_KEY, TIER_ACTIVE, TIER_DORMANT, TIER_NEAR,
                            tier_of)
from plugins.bigworld.manager import BigWorldManager


def _thing(x, z, uuid):
    from editor.things import Thing
    return Thing(pos=[float(x), 0.0, float(z)],
                 properties={"type": "monster", "id": uuid})


# -- the manager: re-filing a list somebody else drew up ------------------------

def _manager(*things):
    manager = BigWorldManager(activation_radius=1024, deactivation_radius=1152)
    manager.index_world([], list(things))
    manager.update([0, 0, 0], force=True)
    return manager


def test_a_body_that_crossed_into_a_resident_cell_is_refiled_there():
    pytest.importorskip("PyQt5", reason="a Thing comes from the editor")
    body = _thing(100, 100, "body")
    manager = _manager(body)
    body.pos = [700.0, 0.0, 100.0]
    delta = manager.refile_things([body], [0, 0, 0])
    assert delta.changed and delta.things_refiled == [body]
    assert [c for c, cell in manager.cells.items() if body in cell.things] == [(1, 0)]
    assert manager.is_thing_active(body)
    assert delta.things_leaving == []


def test_a_body_that_left_the_live_region_is_handed_back_to_be_parked():
    pytest.importorskip("PyQt5", reason="a Thing comes from the editor")
    body, anchor = _thing(100, 100, "body"), _thing(3000, 100, "anchor")
    manager = _manager(body, anchor)
    body.pos = [3100.0, 0.0, 100.0]
    delta = manager.refile_things([body], [0, 0, 0])
    assert delta.things_leaving == [body]
    assert not manager.is_thing_active(body)


def test_only_what_the_manager_filed_and_holds_resident_is_refiled():
    pytest.importorskip("PyQt5", reason="a Thing comes from the editor")
    body, stranger = _thing(100, 100, "body"), _thing(100, 100, "stranger")
    manager = _manager(body)
    stranger.pos = [700.0, 0.0, 100.0]
    assert not manager.refile_things([stranger], [0, 0, 0]).changed
    body.pos = [100.0, 0.0, 120.0]                  # moved, same cell
    assert not manager.refile_things([body], [0, 0, 0]).changed


# -- a real play session: Soma, a LogicThread and a Big World map ---------------

def _session():
    pytest.importorskip("PyQt5", reason="a play session needs the real LogicThread")
    import glm
    from editor.editor_state import EditorState
    from editor.things import PlayerStart
    from engine.logic_thread import LogicThread
    from engine.player import Player
    from engine.prop_entity import Prop
    from engine.threaded_game_state import ThreadedGameState
    from plugins.bigworld.entities import BigWorldSettings
    from tests.helpers.worlds import box_brush, make_thing

    state = EditorState()
    # A floor road along +x, one slab per cell.
    state.brushes = [box_brush(f"road{cx}", (cx * 512 + 256, -32, 256), (510, 64, 510))
                     for cx in range(-2, 16)]

    def body(name, pos):
        return Prop(pos=list(pos), properties={
            'name': name, 'targetname': name, 'physics_enabled': True,
            'no_collision': False, 'model_path': 'assets/models/Oil_Drum.obj',
            'collision_shape': 'aabb'})

    bodies = {'barrel': body('barrel', (300, 40, 256)),
              'crate': body('crate', (1100, 40, 420)),
              'falling': body('falling', (256, 3000, 256))}
    state.things = [make_thing(BigWorldSettings, "bw", (0, 0, 0),
                               activation_radius=2048.0, deactivation_radius=2304.0,
                               sim_near_radius=1024.0),
                    make_thing(PlayerStart, "spawn", (256, 64, 256)),
                    *bodies.values()]
    logic = LogicThread(ThreadedGameState(), state)
    logic.plugins.auto_enable_for_map(state.get_level_data())
    logic.player_runtime.player = Player(256.0, 256.0)
    logic.session_runtime.apply_play_mode(True)
    player = logic.player_runtime.player
    player.physics_enabled = False

    def run(ticks):
        for _ in range(ticks):
            logic._tick(logic.TICK_DURATION)

    def stand_at(x):
        player.pos = glm.vec3(x, 64, 256)
        run(3)

    return logic, bodies, run, stand_at


@pytest.fixture
def session():
    made = _session()
    logic = made[0]
    assert logic.plugins.services.get("bigworld") is not None
    assert type(logic.session_runtime.physics_world).__name__ == 'Soma'
    yield made
    logic.session_runtime.apply_play_mode(False)
    logic.stop()


@pytest.mark.qt
@pytest.mark.integration
def test_a_body_rolling_out_of_the_live_region_is_parked_and_carries_on_later(session):
    logic, bodies, run, stand_at = session
    world = logic.session_runtime.physics_world
    barrel = bodies['barrel']
    run(30)
    world.wake(barrel, [4000.0, 0.0, 0.0])
    run(60)                                     # the player never moves

    # Parked at the edge of the live region, not rolling on over parked cells.
    x = float(barrel.pos[0])
    assert 2048 <= x < 2048 + 2 * 512, x
    assert tier_of(barrel) == TIER_DORMANT
    assert barrel.properties['hidden'] is True and barrel.properties['disabled'] is True
    run(60)
    assert float(barrel.pos[0]) == x, "a parked body was simulated"

    # The player walks up to it: it carries on rolling, with the speed it had.
    stand_at(2400)
    run(6)
    assert tier_of(barrel) in (TIER_NEAR, TIER_ACTIVE)
    assert float(barrel.pos[0]) > x + 100, "an unparked body did not carry on"


@pytest.mark.qt
@pytest.mark.integration
def test_a_body_that_rolls_into_an_active_cell_takes_its_tier(session):
    logic, bodies, run, _stand_at = session
    world = logic.session_runtime.physics_world
    crate = bodies['crate']
    run(30)
    assert tier_of(crate) == TIER_NEAR
    world.wake(crate, [1500.0, 0.0, 0.0])
    for _ in range(40):
        run(15)
        if 1536 < float(crate.pos[0]) < 2048:   # a cell beyond the NEAR radius
            break
    else:
        raise AssertionError("the crate never reached an ACTIVE cell: %r" % (crate.pos,))
    assert tier_of(crate) == TIER_ACTIVE, crate.properties.get(SIM_TIER_KEY)


@pytest.mark.qt
@pytest.mark.integration
def test_a_body_parked_in_mid_air_falls_on_when_it_is_back(session):
    logic, bodies, run, stand_at = session
    falling = bodies['falling']
    run(30)
    height = float(falling.pos[1])
    assert 0 < height < 3000
    stand_at(7000)                              # everything at home is parked
    run(60)
    assert tier_of(falling) == TIER_DORMANT
    assert float(falling.pos[1]) == height
    stand_at(256)
    run(240)
    assert tier_of(falling) == TIER_NEAR
    assert float(falling.pos[1]) < 50, "it did not fall on, or fell through the floor"
    assert float(falling.pos[1]) > -10


@pytest.mark.qt
@pytest.mark.integration
def test_the_engine_reports_crossings_to_listeners(session):
    logic, bodies, run, _stand_at = session
    heard = []
    logic.plugins.events.on("physics.crossed_cell",
                            lambda ev: heard.extend(ev["entities"]))
    run(30)
    logic.session_runtime.physics_world.wake(bodies['barrel'], [1500.0, 0.0, 0.0])
    run(30)
    assert bodies['barrel'] in heard
    assert bodies['crate'] not in heard
