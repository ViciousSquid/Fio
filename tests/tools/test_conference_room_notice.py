"""Spawning into the conference room shows a key tip -- the F11 keycap with
"Toggle Renderer", drawn as the use prompt -- and puts "2 minute mini engine
showcase" on the play view's message line: the spawn PlayerStart's
OnPlayerSpawn runs one LogicCommand once per command line, in order. A
logic_timer shown on screen counts the showcase in step with the sky cycle."""

import json
import os

import pytest

pytest.importorskip("PyQt5", reason="drives the real editor state and logic thread")

from editor.editor_state import EditorState                # noqa: E402
from engine.logic_thread import LogicThread                # noqa: E402
from engine.player import Player                           # noqa: E402
from engine.threaded_game_state import ThreadedGameState   # noqa: E402

pytestmark = [pytest.mark.qt, pytest.mark.integration]

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
MAP = os.path.join(ROOT, 'maps', 'conference_room.json')
COMMAND = 'tip "[F11] Toggle Renderer"'
LATER = 'message "2 minute mini engine showcase"'


def test_the_map_wires_the_notice_to_the_spawn():
    with open(MAP) as handle:
        things = json.load(handle)['things']
    start = next(t for t in things if t['type'] == 'playerstart')
    wires = [w for w in start['io_connections']
             if w['output'] == 'OnPlayerSpawn' and w['input'] == 'RunCommand']
    assert [w['parameter'] for w in wires] == [COMMAND, LATER]
    assert len({w['target_id'] for w in wires}) == 1
    command = next(t for t in things if t['properties'].get('id') == wires[0]['target_id'])
    assert command['type'] == 'logic_command'
    assert sum(t['type'] == 'logic_command' for t in things) == 1


def test_spawning_queues_the_message():
    with open(MAP) as handle:
        data = json.load(handle)
    state = EditorState()
    state.load_from_data(data, save_undo=False)
    logic = LogicThread(ThreadedGameState(), state)
    logic.player_runtime.player = Player(0.0, 0.0)
    try:
        logic.session_runtime.apply_play_mode(True)
        logic.session_runtime.stop_monster_ai()
        def run(seconds):
            queued = []
            for _ in range(int(round(seconds * 60))):
                logic._tick_play_mode(1.0 / 60.0)
                queued += logic.game_state.consume_console_commands()
            return queued

        queued = run(0.5)
        assert queued.index(COMMAND) < queued.index(LATER)
        # The showcase timer counts the sky cycle's clock, the stage beside it.
        elapsed, fired, stage = logic.timing_runtime.screen_timer()
        assert elapsed == pytest.approx(logic.sky_cycle_runtime.clock)
        assert fired == -1.0 and stage == '{time_of_day}'
    finally:
        logic.session_runtime.apply_play_mode(False)
        logic.stop()


def test_the_showcase_timer_fires_each_minute_on_screen():
    with open(MAP) as handle:
        things = json.load(handle)['things']
    timers = [t for t in things if t['type'] == 'logic_timer']
    assert len(timers) == 1
    props = timers[0]['properties']
    assert props['interval'] == 60.0 and props['start_on'] and not props['one_shot']
    assert props['show_on_screen'] and props['screen_text'] == '{time_of_day}'
