"""Split-flap boards (engine.splitflap, the ``flapboard`` GUI element): the
drum, the motion, the flap pictures, the element and its clatter in play."""

import pytest

from engine import gui_surface as gs
from engine import splitflap as sf


def test_text_is_laid_out_on_the_grid_in_drum_characters():
    cells = sf.board_cells('London 14:05|gate b7 é', 3, 10)
    assert len(cells) == 30
    assert cells[:10] == 'LONDON 14:'          # upper case, cut at the edge
    assert cells[10:20] == 'GATE B7   '        # a character not on the drum is a blank
    assert cells[20:] == ' ' * 10
    assert sf.board_cells('AB', 1, 6, 'center') == '  AB  '
    assert sf.board_cells('AB', 1, 6, 'right') == '    AB'
    assert sf.board_cells('ONE\nTWO', 2, 3) == 'ONETWO'


def test_every_cell_turns_one_way_round_the_drum_to_its_letter():
    start = sf.board_cells('ZEBRA', 1, 5)
    target = sf.board_cells('APPLE', 1, 5)
    plan = sf.schedule(start, target, seed='s')
    size = len(sf.DRUM)
    for (delay, rate, flips), a, b in zip(plan, start, target):
        assert flips == (sf.DRUM.index(b) - sf.DRUM.index(a)) % size
        assert 0.0 <= delay <= sf.START_SPREAD
        assert abs(rate / sf.FLIP_RATE - 1.0) <= sf.RATE_JITTER + 1e-9
    assert sf.shown_now(start, plan, 0.0) == start
    assert sf.shown_now(start, plan, sf.duration(plan) + 0.01) == target
    # Part way, cells show the letters between, in drum order.
    middle = sf.shown_now(start, plan, sf.duration(plan) / 2)
    assert middle != start and middle != target


def test_a_cell_shows_the_falling_flap_between_two_letters():
    shown, coming, phase = sf.cell_at(' ', (0.0, 10.0, 3), 0.15)
    assert (shown, coming) == ('A', 'B') and phase == pytest.approx(0.5)
    assert sf.cell_at(' ', (0.0, 10.0, 3), 0.5) == ('C', 'C', None)
    assert sf.cell_at('Q', (0.2, 10.0, 4), 0.1) == ('Q', 'Q', None)   # not started


def test_a_flap_falls_faster_and_faster_and_bounces_once():
    angles = [sf.flap_angle(i / 100) for i in range(101)]
    fall = angles[:int(sf.FALL * 100)]
    assert angles[0] == 0.0 and max(angles) == pytest.approx(180.0, abs=0.5)
    steps = [b - a for a, b in zip(fall, fall[1:])]
    assert all(b >= a - 1e-9 for a, b in zip(steps, steps[1:]))
    assert min(angles[int(sf.FALL * 100) + 1:]) < 175.0          # the bounce
    assert angles[-1] == pytest.approx(180.0)


def test_a_new_text_mid_turn_carries_on_from_what_is_shown():
    motion = sf.BoardMotion(sf.board_cells('', 1, 4), 0.0)
    assert motion.update(sf.board_cells('ZZZZ', 1, 4), 0.0, seed='m')
    halfway = [c[0] for c in motion.cells(1.2)]
    assert motion.falling(1.2) > 0
    assert motion.update(sf.board_cells('AAAA', 1, 4), 1.2, seed='m')
    assert list(motion.start) == halfway
    assert not motion.update(sf.board_cells('AAAA', 1, 4), 1.3)      # the same text
    later = motion.cells(30.0)
    assert ''.join(c[0] for c in later) == 'AAAA' and motion.falling(30.0) == 0


def test_every_drum_character_has_a_glyph_and_a_tile():
    assert set(sf.DRUM) - set(sf.GLYPHS) == {' '}
    tile = sf.glyph_tile('A')
    assert tile.size == sf.TILE and tile.mode == 'RGBA'
    blank = sf.glyph_tile(' ')
    # The letter is light ink on the dark flap; the corners are clear.
    assert max(tile.convert('L').getdata()) > 200 > max(blank.convert('L').getdata())
    assert tile.getpixel((0, 0))[3] < 40
    atlas = sf.atlas()
    u0, v0, u1, v1 = sf.atlas_uv('B')
    assert 0 < u0 < u1 < 1 and 0 < v0 < v1 < 1
    assert round((u1 - u0) * atlas.width) == sf.TILE[0]


def test_the_flapboard_element_bakes_its_text_and_reads_bindings():
    layout = gs.new_layout([640, 200])
    board = gs.new_element('flapboard', 'Board', [0, 0, 640, 200], rows=2, cols=8,
                           text='GATE {param.gate}|OPEN')
    layout['elements'].append(board)
    layout['params'] = {'gate': 'B7'}
    lookup = gs.layout_lookup(layout, None)
    assert gs.flapboard_cells(board, lookup) == 'GATE B7 OPEN    '
    image = gs.bake(layout, scale=1.0)
    assert image.size == (640, 200)
    assert max(image.convert('L').getdata()) > 200        # letters drawn
    # Not something to press: the cursor passes over it.
    assert gs.element_at(layout, 0.5, 0.5) is None
    assert 'flapboard' in gs.ELEMENT_TYPES


def test_set_gui_text_sends_a_board_new_text():
    brush = {'id': 'b', 'name': 'Board', 'pos': [0, 0, 0], 'size': [64, 32, 4],
             'textures': {'north': gs.GUI_TEXTURE}}
    layout = gs.new_layout([640, 320])
    layout['elements'].append(gs.new_element('flapboard', 'Flaps', [0, 0, 640, 320]))
    gs.set_layout(brush, 'north', layout)
    assert gs.apply_input(brush, 'SetGuiText', 'Flaps,LONDON|PARIS, ON TIME')
    assert layout['elements'][0]['text'] == 'LONDON|PARIS, ON TIME'


class _Bag:
    pass


def test_a_turning_board_clatters_from_where_it_is():
    from engine.logic_gui import LogicGui
    brush = {'id': 'b', 'name': 'Board', 'pos': [0.0, 100.0, 0.0], 'size': [200.0, 80.0, 4.0],
             'textures': {'north': gs.GUI_TEXTURE}, gs.LAYOUTS_KEY: {}}
    layout = gs.new_layout([640, 256])
    layout['elements'].append(gs.new_element('flapboard', 'Flaps', [0, 0, 640, 256], text=''))
    gs.set_layout(brush, 'north', layout)
    logic = _Bag()
    logic.editor_state = _Bag()
    logic.editor_state.brushes = [brush]
    logic.editor_state.things = []
    sounds = []
    logic.game_state = _Bag()
    logic.game_state.queue_sound = sounds.append
    gui = LogicGui(logic)
    clock = [100.0]
    import engine.logic_gui as logic_gui
    real = logic_gui.time.perf_counter
    logic_gui.time.perf_counter = lambda: clock[0]
    try:
        gui._tick_boards()
        assert sounds == []                         # at rest
        layout['elements'][0]['text'] = '|'.join(['MANCHESTER PICCADILLY 12'] * 6)
        for _ in range(240):                        # four seconds
            clock[0] += 1.0 / 60.0
            gui._tick_boards()
        layout['elements'][0]['sound'] = False
        layout['elements'][0]['text'] = 'ZZZZ'
        quiet = len(sounds)
        for _ in range(60):
            clock[0] += 1.0 / 60.0
            gui._tick_boards()
    finally:
        logic_gui.time.perf_counter = real
    assert sounds and len(sounds) == quiet          # a board set silent stays silent
    # The whole board turning, then the last cells landing; from the board.
    files = [s['file'] for s in sounds]
    assert any(f.startswith('splitflap_many_') for f in files)
    assert files[-1].startswith('splitflap_few_')
    assert sounds[0]['position'][1] == pytest.approx(100.0, abs=1.0)
    assert all(0.0 < s['volume'] <= 1.0 for s in sounds)
    import os
    for density in ('few', 'some', 'many'):
        for take in (1, 2, 3):
            assert os.path.isfile(os.path.join('assets', 'sounds',
                                               f'splitflap_{density}_{take}.wav'))


def _board_world(*brushes):
    from engine.logic_gui import LogicGui
    logic = _Bag()
    logic.editor_state = _Bag()
    logic.editor_state.brushes = list(brushes)
    logic.editor_state.things = []
    sounds = []
    logic.game_state = _Bag()
    logic.game_state.queue_sound = sounds.append
    return LogicGui(logic), sounds


def _screen(name, *elements):
    brush = {'id': name, 'name': name, 'pos': [0.0, 100.0, 0.0], 'size': [200.0, 80.0, 4.0],
             'textures': {'north': gs.GUI_TEXTURE}, gs.LAYOUTS_KEY: {}}
    layout = gs.new_layout([640, 256])
    layout['elements'].extend(elements)
    gs.set_layout(brush, 'north', layout)
    return brush, layout


def test_only_screens_with_a_board_are_followed_each_tick():
    """A tick reads the screens that hold a split-flap board, not every
    screen; a board the GUI Editor adds (gs.touch) is followed from then."""
    board, _ = _screen('board', gs.new_element('flapboard', 'Flaps', [0, 0, 640, 256]))
    plain, plain_layout = _screen('plain', gs.new_element('button', 'Go', [0, 0, 64, 32]))
    gui, _sounds = _board_world(board, plain)
    gui._tick_boards()
    assert gui.board_carriers() == [board]
    assert {key[0][0] for key in gui._boards} == {gs.carrier_id(board)}
    plain_layout['elements'].append(gs.new_element('flapboard', 'More', [0, 64, 640, 128]))
    gs.touch()
    gui._tick_boards()
    assert gui.board_carriers() == [board, plain]


def test_a_board_switched_off_at_run_time_is_left_alone():
    """GuiOff by I/O changes no index: the board is skipped all the same."""
    board, layout = _screen('board', gs.new_element('flapboard', 'Flaps', [0, 0, 640, 256]))
    gui, _sounds = _board_world(board)
    gui._tick_boards()
    assert gui._boards
    assert gs.apply_input(board, 'GuiOff', None)
    gui._tick_boards()
    assert gui._boards == {}
    assert gs.apply_input(board, 'GuiOn', None)
    gui._tick_boards()
    assert gui._boards
