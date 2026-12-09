"""maps/splitflap_test.json: a departures hall whose split-flap board a
timer and a desk change in play, through SetGuiText. Built by
``tools/make_splitflap_test_map.py``."""

import json
import subprocess
import sys

import pytest

pytest.importorskip("PyQt5", reason="the editor and play session need Qt")

from engine import gui_surface as gs                                # noqa: E402
from engine.level_validation import validate_level                 # noqa: E402
from tests.helpers.paths import REPO_ROOT, repo_path                # noqa: E402

pytestmark = pytest.mark.qt

MAP = 'maps/splitflap_test.json'


def _level():
    with open(repo_path(*MAP.split('/')), encoding='utf-8') as handle:
        return json.load(handle)


def _tool():
    sys.path.insert(0, repo_path('tools'))
    try:
        import make_splitflap_test_map as tool
    finally:
        sys.path.pop(0)
    return tool


def test_the_map_is_the_one_the_tool_writes(tmp_path):
    out = tmp_path / 'splitflap_test.json'
    subprocess.run([sys.executable, repo_path('tools', 'make_splitflap_test_map.py'),
                    str(out)], check=True, cwd=REPO_ROOT, capture_output=True)
    assert json.loads(out.read_text(encoding='utf-8')) == _level()


def test_the_timer_and_each_desk_row_send_the_board_a_schedule():
    level = _level()
    validate_level(level)
    tool = _tool()
    desk = next(b for b in level['brushes'] if b.get('name') == 'Desk_Panel')
    rows = gs.row_outputs(gs.find_element(gs.layout_for(desk, 'north'), 'Schedules'))
    wires = {c['output']: (c['target'], c['input'], c['parameter'])
             for c in desk['io_connections']}
    assert len(rows) == len(tool.DESK_ROWS) == len(wires)
    for (_row, output, _text), (_label, schedule) in zip(rows, tool.DESK_ROWS):
        assert wires[output] == ('Board', 'SetGuiText', 'Flaps,' + tool.board_text(schedule))
    timer = next(t for t in level['things'] if t['properties'].get('name') == 'Start_Timer')
    (start,) = timer['io_connections']
    assert (start['target'], start['input']) == ('Board', 'SetGuiText')
    board = next(b for b in level['brushes'] if b.get('name') == 'Board')
    flaps = gs.find_element(gs.layout_for(board, 'north'), 'Flaps')
    assert flaps['type'] == 'flapboard' and flaps['text'] == ''
    # Every schedule fits the board.
    for lines in tool.SCHEDULES.values():
        assert len(lines) <= tool.ROWS and all(len(line) <= tool.COLS for line in lines)


def test_in_play_the_timer_and_the_desk_change_the_board(fio_session):
    tool = _tool()
    session = fio_session(MAP).start_play()
    board = next(b for b in session.state.brushes if b.get('name') == 'Board')
    flaps = gs.find_element(gs.layout_for(board, 'north'), 'Flaps')
    for _ in range(40):
        session.step(10)
        if flaps['text']:
            break
    assert flaps['text'] == tool.board_text('Morning')
    desk = next(b for b in session.state.brushes if b.get('name') == 'Desk_Panel')
    session.logic.io_manager.fire_output(desk, 'OnSchedulesWelcome')
    session.step(2)
    assert flaps['text'] == tool.board_text('Welcome')
