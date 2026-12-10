"""Big World parks before the world is built: only the starting cells are.

A Big World map of thousands of props used to build all of them when Play
started -- every model file read, every collision proxy, every physics body
-- and only then park the ones far from the player. Now the plugin's
``on_play_prepare`` runs before the session builds anything, and the model
collision of every prop outside the cells around the PlayerStart is deferred
(``collision_runtime.defer_model_collision``). The session builds each as its
cell comes in, once.
"""

import pytest

pytestmark = [pytest.mark.qt, pytest.mark.integration]

MODEL = 'assets/models/Oil_Drum.obj'


def _session(bigworld=True):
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

    def scenery(name, pos):
        return Prop(pos=list(pos), properties={
            'name': name, 'model_path': MODEL, 'collision_shape': 'aabb'})

    def body(name, pos):
        return Prop(pos=list(pos), properties={
            'name': name, 'physics_enabled': True, 'no_collision': False,
            'model_path': MODEL, 'collision_shape': 'aabb'})

    props = {'near_scenery': scenery('near_scenery', (600, 40, 256)),
             'near_body': body('near_body', (300, 40, 256)),
             'far_scenery': scenery('far_scenery', (6400, 40, 256)),
             'far_body': body('far_body', (6600, 40, 256))}
    things = [make_thing(PlayerStart, "spawn", (256, 64, 256)), *props.values()]
    if bigworld:
        things.insert(0, make_thing(BigWorldSettings, "bw", (0, 0, 0),
                                    activation_radius=1024.0,
                                    deactivation_radius=1280.0,
                                    sim_near_radius=512.0))
    state.things = things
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

    return logic, props, run, stand_at


def _proxied(logic):
    """The entities the session has built model collision for."""
    return {id(b.get('_physics_entity'))
            for b in logic.collision_runtime._model_collision_brushes}


def _bodies(logic):
    return set(logic.session_runtime.physics_world.bodies)


def _in_grid(logic, thing):
    """Whether *thing*'s scenery proxy is in the spatial grid where it stands."""
    x, _y, z = (float(v) for v in thing.pos)
    return any(b.get('_physics_entity') is thing
               for b in logic.session_runtime.spatial_grid.get_nearby_brushes(x, z, 64.0))


@pytest.fixture
def session():
    made = _session()
    logic = made[0]
    assert logic.plugins.services.get("bigworld") is not None
    yield made
    logic.session_runtime.apply_play_mode(False)
    logic.stop()


def test_only_the_props_around_the_start_are_built(session):
    logic, props, _run, _stand_at = session
    built = _proxied(logic)
    assert id(props['near_scenery']) in built
    assert id(props['near_body']) in built
    assert id(props['far_scenery']) not in built
    assert id(props['far_body']) not in built
    assert id(props['near_body']) in _bodies(logic)
    assert id(props['far_body']) not in _bodies(logic)
    collision = logic.collision_runtime
    assert collision.is_model_collision_deferred(props['far_scenery'])
    assert not collision.is_model_collision_deferred(props['near_scenery'])


def test_a_cell_coming_in_builds_its_props_once(session):
    logic, props, run, stand_at = session
    stand_at(6500)
    built = _proxied(logic)
    assert id(props['far_scenery']) in built
    assert id(props['far_body']) in built
    assert id(props['far_body']) in _bodies(logic)
    assert _in_grid(logic, props['far_scenery'])
    assert not logic.collision_runtime.is_model_collision_deferred(props['far_scenery'])
    proxies = len(logic.collision_runtime._model_collision_brushes)

    # Leaving and coming back keeps what was built: nothing is built twice.
    stand_at(256)
    stand_at(6500)
    assert len(logic.collision_runtime._model_collision_brushes) == proxies


def test_stopping_play_forgets_what_was_deferred(session):
    logic, props, _run, _stand_at = session
    logic.session_runtime.apply_play_mode(False)
    assert not logic.collision_runtime.is_model_collision_deferred(props['far_scenery'])
    logic.session_runtime.apply_play_mode(True)        # stopped again by the fixture


def test_a_map_without_big_world_builds_everything():
    logic, props, _run, _stand_at = _session(bigworld=False)
    try:
        built = _proxied(logic)
        assert all(id(thing) in built for thing in props.values())
        assert id(props['far_body']) in _bodies(logic)
    finally:
        logic.session_runtime.apply_play_mode(False)
        logic.stop()


def test_a_prop_whose_model_is_still_being_read_waits_unless_it_is_near(session, monkeypatch):
    """The nearest queued props' model files are read on a background thread
    (LogicCollision.read_ahead) before they are built; one not urgent waits
    in the queue until its read is done, the props behind it go on."""
    logic, props, run, stand_at = session
    collision = logic.collision_runtime
    far = props['far_scenery']
    reading = {id(far)}
    monkeypatch.setattr(collision, 'read_ready', lambda thing: id(thing) not in reading)
    # Close enough for its cell to come in, not so close it is urgent.
    stand_at(6400 - 900)
    run(10)
    assert id(far) not in _proxied(logic)
    assert collision.is_model_collision_deferred(far)
    reading.clear()                     # its read is done
    run(3)
    assert id(far) in _proxied(logic)


def test_reading_ahead_fills_what_the_build_reads(session):
    logic, props, _run, _stand_at = session
    collision = logic.collision_runtime
    collision.forget_model_files()
    far = props['far_scenery']
    key = collision.read_key(far)
    assert key == (MODEL, 'aabb', False)
    collision.read_ahead([far])
    collision._reads[key].result(timeout=30)
    assert collision.read_ready(far)
    assert collision._model_file_bounds.get(MODEL) is not None


def test_what_reads_nothing_has_no_read_key():
    from engine.logic_collision import LogicCollision
    from engine.prop_entity import Prop
    sized = Prop(pos=[0, 0, 0], properties={'model_path': MODEL, 'collision_size': [8, 8, 8]})
    sprite = Prop(pos=[0, 0, 0], properties={'model_path': MODEL, 'render_mode': 'billboard'})
    body = Prop(pos=[0, 0, 0], properties={'model_path': MODEL, 'collision_shape': 'simple'})
    body.properties['type'] = 'prop_physics'
    assert LogicCollision.read_key(sized) is None
    assert LogicCollision.read_key(sprite) is None
    assert LogicCollision.read_key(body)[1:] == ('simple', True)
