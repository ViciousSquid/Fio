"""Spawning into the conference room puts "best experienced with HD_High
renderer" on the play view's message line, then five seconds later
"Lighting changes over 3.5 minutes...": the spawn PlayerStart's
OnPlayerSpawn runs two LogicCommands' ``message`` commands."""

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
COMMAND = 'message "best experienced with HD_High renderer"'
LATER = 'message "Lighting changes over 3.5 minutes..."'


def test_the_map_wires_the_notice_to_the_spawn():
    with open(MAP) as handle:
        things = json.load(handle)['things']
    start = next(t for t in things if t['type'] == 'playerstart')
    runs = {}
    for wire in start['io_connections']:
        if wire['output'] == 'OnPlayerSpawn' and wire['input'] == 'RunCommand':
            command = next(t for t in things if t['properties'].get('id') == wire['target_id'])
            assert command['type'] == 'logic_command'
            runs[command['properties']['command']] = wire['delay']
    assert runs == {COMMAND: 0.0, LATER: 5.0}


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

        first = run(0.5)
        assert COMMAND in first and LATER not in first
        assert LATER not in run(4.0)
        assert LATER in run(1.5)
    finally:
        logic.session_runtime.apply_play_mode(False)
        logic.stop()
