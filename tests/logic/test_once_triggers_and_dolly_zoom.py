"""Once triggers fire once, ever (until Reset); Multiple triggers every time.
A trigger's dolly zoom (engine.dolly_zoom) widens the player's view as they
walk through it, and plays as often as the trigger fires."""
import math

import glm
import pytest

from engine import dolly_zoom
from engine.dolly_zoom import fov_for

pytestmark = pytest.mark.qt


class _IO:
    current_time = 0.0

    def __init__(self):
        self.fired = []
        self.event_queue = []

    def fire_output(self, entity, output, **_kw):
        self.fired.append(output)


def _logic(trigger_type='Once', dolly=False, **extra):
    from editor.editor_state import EditorState
    from engine.logic_thread import LogicThread
    from engine.threaded_game_state import ThreadedGameState

    state = EditorState()
    state.things = []
    logic = LogicThread(ThreadedGameState(), state)
    if logic.player_runtime.player is None:
        from engine.player import Player
        logic.player_runtime.player = Player(0.0, 0.0)
    player = logic.player_runtime.player
    player.pos = glm.vec3(-900.0, 0.0, 0.0)
    player.angle = math.pi / 2.0            # facing +x
    trigger = {
        'id': 'trig', 'pos': [0.0, 50.0, 0.0], 'size': [1600.0, 100.0, 200.0],
        'is_trigger': True, 'trigger_activation': 'touch', 'trigger_action': 'target',
    }
    if trigger_type is not None:
        trigger['trigger_type'] = trigger_type
    if dolly:
        trigger['dolly_zoom'] = True
    trigger.update(extra)
    # The wall at the corridor's far end: its face at x = 1000.
    wall = {'id': 'wall', 'pos': [1016.0, 50.0, 0.0], 'size': [32.0, 200.0, 400.0]}
    state.brushes = [trigger, wall]
    logic.trigger_runtime.rebuild_trigger_index(state.brushes)
    logic.trigger_runtime._reset_trigger_state()
    logic.io_manager = _IO()
    return logic, trigger


def _walk(logic, xs):
    player = logic.player_runtime.player
    for x in xs:
        player.pos = glm.vec3(float(x), 0.0, 0.0)
        logic.trigger_runtime._poll_triggers()


IN, OUT = -700.0, -900.0


def test_a_once_trigger_fires_on_its_first_entry_and_never_again():
    logic, _ = _logic('Once')
    _walk(logic, [IN, OUT, IN, OUT, IN, OUT])
    assert logic.io_manager.fired == ['OnStartTouch', 'OnTrigger', 'OnEndTouch']


def test_a_trigger_with_no_type_is_once_as_the_editor_shows_it():
    logic, _ = _logic(None)
    _walk(logic, [IN, OUT, IN, OUT])
    assert logic.io_manager.fired == ['OnStartTouch', 'OnTrigger', 'OnEndTouch']


def test_a_multiple_trigger_fires_on_every_entry():
    logic, _ = _logic('Multiple')
    _walk(logic, [IN, OUT, IN, OUT])
    assert logic.io_manager.fired == ['OnStartTouch', 'OnTrigger', 'OnEndTouch'] * 2


def test_reset_rearms_a_once_trigger_for_one_more_firing():
    logic, trigger = _logic('Once')
    _walk(logic, [IN, OUT, IN, OUT])
    logic.trigger_runtime.rearm(trigger)
    _walk(logic, [IN, OUT, IN, OUT])
    assert logic.io_manager.fired == ['OnStartTouch', 'OnTrigger', 'OnEndTouch'] * 2


def test_reset_while_inside_waits_for_the_next_entry():
    logic, trigger = _logic('Once')
    _walk(logic, [IN])
    logic.trigger_runtime.rearm(trigger)
    _walk(logic, [IN + 10.0])
    assert logic.io_manager.fired == ['OnStartTouch', 'OnTrigger']
    _walk(logic, [OUT, IN])
    assert logic.io_manager.fired.count('OnTrigger') == 2


def test_a_multiple_trigger_ignores_reset():
    logic, trigger = _logic('Multiple')
    _walk(logic, [IN])
    logic.trigger_runtime.rearm(trigger)
    _walk(logic, [IN + 10.0, OUT])
    assert logic.io_manager.fired == ['OnStartTouch', 'OnTrigger', 'OnEndTouch']


def test_touch_test_is_a_once_triggers_one_firing():
    logic, trigger = _logic('Once')
    runtime = logic.trigger_runtime
    assert runtime.claim_once(trigger) is True
    assert runtime.claim_once(trigger) is False
    _walk(logic, [IN, OUT])
    assert logic.io_manager.fired == []
    logic2, multiple = _logic('Multiple')
    assert logic2.trigger_runtime.claim_once(multiple) is True
    assert logic2.trigger_runtime.claim_once(multiple) is True


def test_a_once_hurt_trigger_hurts_once():
    logic, _ = _logic('Once', trigger_action='hurt', hurt_amount=10)
    _walk(logic, [IN])
    assert 'trig' not in logic.trigger_runtime.hurt_trigger_timers
    logic2, _ = _logic('Multiple', trigger_action='hurt', hurt_amount=10)
    _walk(logic2, [IN])
    assert 'trig' in logic2.trigger_runtime.hurt_trigger_timers


def test_a_fired_once_trigger_stays_fired_through_a_save():
    from engine import savegame
    logic, _ = _logic('Once')
    _walk(logic, [IN, OUT])
    io, logic.io_manager = logic.io_manager, None     # no I/O queue to save
    snapshot = savegame.build_snapshot(logic, map_name='t')
    logic.io_manager = io
    assert snapshot['runtime']['fired_once_triggers'] == ['trig']
    logic.trigger_runtime.fired_once_triggers.clear()
    savegame._restore_runtime_and_players(logic, snapshot)
    assert logic.trigger_runtime.fired_once_triggers == {'trig'}
    _walk(logic, [IN, OUT])
    assert logic.io_manager.fired.count('OnTrigger') == 1


def test_the_io_lists_reset_for_triggers():
    from editor.io_system import get_inputs
    names = [d.name for d in get_inputs('trigger')]
    assert 'Reset' in names


# --- the dolly zoom -----------------------------------------------------------

def test_fov_for_holds_the_far_wall_at_strength_one():
    for d in (1000.0, 600.0, 300.0):
        fov = fov_for(1000.0, d, 90.0, 1.0, 170.0)
        # The wall's half height over its distance is what the view holds.
        assert math.tan(math.radians(fov) / 2) * d == pytest.approx(1000.0)


def test_fov_for_never_narrows_and_is_capped():
    assert fov_for(1000.0, 1200.0, 90.0, 2.0, 140.0) == 90.0
    assert fov_for(1000.0, 50.0, 90.0, 2.0, 140.0) == 140.0
    assert fov_for(1000.0, 600.0, 90.0, 2.0, 170.0) > fov_for(1000.0, 600.0, 90.0, 1.0, 170.0)


def test_cast_finds_the_first_wall_ahead():
    wall = {'pos': [1016.0, 50.0, 0.0], 'size': [32.0, 200.0, 400.0]}
    behind = {'pos': [-1016.0, 50.0, 0.0], 'size': [32.0, 200.0, 400.0]}
    trigger = {'pos': [0.0, 50.0, 0.0], 'size': [4000.0, 200.0, 400.0], 'is_trigger': True}
    assert dolly_zoom.cast((0.0, 50.0, 0.0), (1.0, 0.0, 0.0), [behind, trigger, wall]) \
        == pytest.approx(1000.0)


def _view_fov(logic, seconds=1.0):
    for _ in range(int(seconds * 60)):
        logic.trigger_runtime._handle_triggers(False, 1.0 / 60.0)
    return logic.trigger_runtime.dolly.fov(logic.camera.frustum_fov)


def test_walking_through_a_dolly_trigger_widens_the_view_then_gives_it_back():
    logic, _ = _logic('Once', dolly=True, dolly_strength=1.0, dolly_ease_in=0.0,
                      dolly_max_fov=170.0, trigger_poll_interval=0.05)
    logic.camera.frustum_fov = 90.0
    player = logic.player_runtime.player
    player.pos = glm.vec3(IN, 0.0, 0.0)
    assert _view_fov(logic, 0.5) == 0.0          # entered at d0: no wider yet
    player.pos = glm.vec3(400.0, 0.0, 0.0)
    fov = _view_fov(logic, 1.0)
    d0, d = 1000.0 - IN, 600.0
    assert fov == pytest.approx(fov_for(d0, d, 90.0, 1.0, 170.0), abs=0.5)
    assert logic.camera.frustum_fov == 90.0      # the player's own: untouched
    player.pos = glm.vec3(OUT, 0.0, 0.0)
    assert _view_fov(logic, 2.0) == 0.0          # out: back to the player's own


def test_a_once_dolly_trigger_plays_on_the_first_walk_only():
    logic, _ = _logic('Once', dolly=True, dolly_ease_in=0.0, trigger_poll_interval=0.05)
    logic.camera.frustum_fov = 90.0
    player = logic.player_runtime.player
    for walk in range(2):
        player.pos = glm.vec3(IN, 0.0, 0.0)
        _view_fov(logic, 0.3)
        player.pos = glm.vec3(500.0, 0.0, 0.0)
        widened = _view_fov(logic, 1.0)
        assert (widened > 100.0) if walk == 0 else (widened == 0.0)
        player.pos = glm.vec3(OUT, 0.0, 0.0)
        _view_fov(logic, 2.0)


def test_a_multiple_dolly_trigger_plays_every_walk():
    logic, _ = _logic('Multiple', dolly=True, dolly_ease_in=0.0, trigger_poll_interval=0.05)
    logic.camera.frustum_fov = 90.0
    player = logic.player_runtime.player
    for _ in range(2):
        player.pos = glm.vec3(IN, 0.0, 0.0)
        _view_fov(logic, 0.3)
        player.pos = glm.vec3(500.0, 0.0, 0.0)
        assert _view_fov(logic, 1.0) > 100.0
        player.pos = glm.vec3(OUT, 0.0, 0.0)
        _view_fov(logic, 2.0)


def test_dolly_settings_go_with_the_trigger_kind():
    from engine.brush_kinds import TRIGGER_KEYS
    assert set(dolly_zoom.DOLLY_KEYS) <= set(TRIGGER_KEYS)


def _widened(logic, x, seconds=1.0):
    logic.player_runtime.player.pos = glm.vec3(float(x), 0.0, 0.0)
    return _view_fov(logic, seconds)


def test_a_set_direction_decides_the_walk_whatever_the_player_faces_on_entry():
    # Walking in backwards (east, facing -x): auto would take the walk to
    # run west, towards no wall. Set east, it runs at the wall at x = 1000.
    logic, _ = _logic('Once', dolly=True, dolly_direction='east', dolly_ease_in=0.0,
                      trigger_poll_interval=0.05)
    logic.camera.frustum_fov = 90.0
    player = logic.player_runtime.player
    player.angle = -math.pi / 2.0
    player.velocity = glm.vec3(150.0, 0.0, 0.0)
    _widened(logic, IN, 0.3)
    walk = next(iter(logic.trigger_runtime.dolly.passes.values()))
    assert (walk.axis, walk.sign) == (0, 1.0)
    assert walk.focus == pytest.approx(1000.0)


def test_looking_away_fades_the_effect_and_looking_back_brings_it_back():
    logic, _ = _logic('Once', dolly=True, dolly_direction='east', dolly_ease_in=0.0,
                      dolly_max_fov=170.0, trigger_poll_interval=0.05)
    logic.camera.frustum_fov = 90.0
    player = logic.player_runtime.player
    _widened(logic, IN, 0.3)
    ahead = _widened(logic, 500.0)
    assert ahead > 120.0
    player.angle = 0.0                          # at the side wall (+z)
    assert _view_fov(logic, 2.5) == 0.0         # a normal lens
    player.angle = math.pi / 2.0                # down the corridor again
    assert _view_fov(logic, 2.5) == pytest.approx(ahead, abs=0.5)
    player.angle = math.pi / 2.0
    player.pitch = -1.3                         # at the floor
    assert _view_fov(logic, 2.5) == 0.0


def test_a_glance_does_not_pump_the_lens():
    logic, _ = _logic('Once', dolly=True, dolly_direction='east', dolly_ease_in=0.0,
                      dolly_max_fov=170.0, trigger_poll_interval=0.05)
    logic.camera.frustum_fov = 90.0
    player = logic.player_runtime.player
    _widened(logic, IN, 0.3)
    ahead = _widened(logic, 500.0)
    player.angle = 0.0
    glance = _view_fov(logic, 0.1)              # a tenth of a second away
    assert glance > 90.0 + 0.5 * (ahead - 90.0)


def test_look_weight_is_full_ahead_none_aside_and_behind():
    w = dolly_zoom.look_weight
    assert w((1.0, 0.0, 0.0), 0, 1.0) == 1.0
    assert w((math.cos(math.radians(20)), 0.0, math.sin(math.radians(20))), 0, 1.0) == 1.0
    assert 0.0 < w((math.cos(math.radians(45)), 0.0, math.sin(math.radians(45))), 0, 1.0) < 1.0
    assert w((0.0, 0.0, 1.0), 0, 1.0) == 0.0
    assert w((-1.0, 0.0, 0.0), 0, 1.0) == 0.0
    assert w((0.0, 0.0, -1.0), 2, -1.0) == 1.0     # south is -z


def test_the_2d_views_draw_a_set_direction_as_arrows():
    from editor.view_2d import dolly_view_mark
    brush = {'is_trigger': True, 'dolly_zoom': True, 'dolly_direction': 'east'}
    assert dolly_view_mark(brush, 'top') == ('arrow', 1.0, 0.0)
    assert dolly_view_mark(brush, 'side')[0] == 'cross'
    assert dolly_view_mark(dict(brush, dolly_direction='west'), 'front') == ('arrow', -1.0, 0.0)
    assert dolly_view_mark(dict(brush, dolly_direction='auto'), 'top') is None
    assert dolly_view_mark(dict(brush, dolly_zoom=False), 'top') is None


def test_a_set_direction_is_the_way_in_the_other_way_sets_nothing_off():
    # The corridor's trigger: Once, east. Walked west first it plays
    # nothing, fires nothing and is still to come; walked east it plays,
    # once.
    logic, _ = _logic('Once', dolly=True, dolly_direction='east', dolly_ease_in=0.0,
                      trigger_poll_interval=0.05)
    logic.camera.frustum_fov = 90.0
    player = logic.player_runtime.player
    player.angle = -math.pi / 2.0                # facing west
    player.velocity = glm.vec3(-150.0, 0.0, 0.0)
    player.pos = glm.vec3(990.0, 0.0, 0.0)       # past the far end: outside
    _view_fov(logic, 0.3)
    for x in (700.0, 300.0, -300.0, -750.0):     # in at the east end, west through it
        assert _widened(logic, x, 0.3) == 0.0
    _widened(logic, OUT, 0.3)                     # out at the west end
    assert logic.io_manager.fired == []
    assert not logic.trigger_runtime.fired_once_triggers
    player.angle = math.pi / 2.0                 # turn round, walk east
    player.velocity = glm.vec3(150.0, 0.0, 0.0)
    _widened(logic, IN, 0.3)
    assert _widened(logic, 500.0) > 100.0
    assert logic.io_manager.fired == ['OnStartTouch', 'OnTrigger']
    _widened(logic, OUT, 2.0)
    _widened(logic, IN, 0.3)                     # and never again
    assert _widened(logic, 500.0) == 0.0


def test_which_way_a_player_heads_moving_or_standing():
    from engine.dolly_zoom import heads_its_way
    east = {'dolly_zoom': True, 'dolly_direction': 'east'}
    auto = {'dolly_zoom': True, 'dolly_direction': 'auto'}
    facing_west, facing_east = -math.pi / 2.0, math.pi / 2.0
    assert heads_its_way(auto, (-300.0, 0.0, 0.0), facing_west)
    assert heads_its_way(east, (150.0, 0.0, 0.0), facing_west)        # backwards, east
    assert not heads_its_way(east, (-150.0, 0.0, 0.0), facing_east)   # backing west
    assert heads_its_way(east, (0.0, -400.0, 0.0), facing_east)       # standing: facing
    assert not heads_its_way(east, (5.0, 0.0, 0.0), facing_west)
