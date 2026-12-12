"""The 1970s lift (tools/office_1970s_lift.py) in maps/Lift_1970s_Test.json
(tools/make_lift_1970s_test_map.py): its GUI panels, their bindings and
outputs, and a short ride.

Floor tops at y 16 (``1``) and 224 (``2``); the car (``Lift``, an 8-unit
platform) stops at PathNodes ``Lift_F1`` and ``Lift_F2``, 4 units below
each floor. The car panel (``Lift_Car_Panel``) rides the car; each landing
has a call station (``Lift_Hall_<n>``) and a floor indicator
(``Lift_Ind_<n>``). The ride is the map's own wiring: a button's output is
fired and the relays, doors and PathNodes do the rest.
"""

import gc
import json
import sys
import zipfile

import pytest

pytestmark = pytest.mark.qt

pytest.importorskip("PyQt5", reason="the logic thread pulls in editor.things")

from editor.editor_state import EditorState                       # noqa: E402
from editor.io_handlers import register_all_input_handlers         # noqa: E402
from editor.io_system import get_connections, validate_all_scene_connections  # noqa: E402
from engine import brush_placement as bp                           # noqa: E402
from engine import gui_surface as gs                               # noqa: E402
from engine.level_validation import validate_level                 # noqa: E402
from engine.logic_thread import LogicThread                        # noqa: E402
from engine.threaded_game_state import ThreadedGameState            # noqa: E402
from tests.helpers.paths import repo_path                           # noqa: E402

sys.path.insert(0, repo_path('tools'))
import office_1970s_lift as lift                                   # noqa: E402

MAP = 'maps/Lift_1970s_Test.json'
PACK = 'assets/models_1970s_lift.fiopak'
DT = 1.0 / 60.0
FLOOR_Y = {'1': 16.0, '2': 224.0}
#: 208 units at speed 140 plus the second the doors are given: under 3 s.
RIDE = 5.0


def _level():
    with open(repo_path(*MAP.split('/')), encoding='utf-8') as handle:
        return json.load(handle)


@pytest.fixture(autouse=True)
def one_world(monkeypatch):
    gc.collect()
    monkeypatch.setattr(bp, '_sources', tuple(
        ref for ref in bp._sources if ref() is bp.PREVIEW))


def _brushes(state):
    return {b.get('name'): b for b in state.brushes}


def _face(brush):
    (key, layout), = gs.gui_faces(brush)
    return key, layout


# --- the map and its GUIs ------------------------------------------------------

def test_the_map_loads_with_no_io_problems():
    data = _level()
    validate_level(data)
    state = EditorState()
    state.load_from_data(data, save_undo=False)
    report = validate_all_scene_connections(state.brushes, state.things)
    assert report['problems'] == [] and report['io_count'] > 0
    guis = sorted(b['name'] for b in state.brushes if gs.has_gui(b))
    assert guis == ['Lift_Car_Panel', 'Lift_Hall_1', 'Lift_Hall_2', 'Lift_Ind_1', 'Lift_Ind_2']
    lift_brush = _brushes(state)['Lift']
    assert lift_brush['is_mover'] and not lift_brush['start_on']
    # The car panel rides the car.
    assert _brushes(state)['Lift_Car_Panel']['brush_group'] == lift_brush['brush_group']
    # Two landing doors a floor, linked, locked.
    for lab in '12':
        left, right = (_brushes(state)['Lift_Door_%s_%s' % (lab, s)] for s in 'LR')
        assert left['door_link'] == right['door_link'] and left['door_locked']
        assert left['door_direction'] != right['door_direction']


def test_every_picture_is_in_the_lift_pack():
    data = _level()
    with zipfile.ZipFile(repo_path(*PACK.split('/'))) as pack:
        names = set(pack.namelist())
    pictures = set()
    for b in data['brushes']:
        for layout in (b.get('gui_faces') or {}).values():
            pictures.add(layout['background'])
            pictures |= {e['image'] for e in layout['elements'] if e['type'] == 'image'}
    assert pictures and all('assets/textures/' + p in names for p in pictures), pictures - {
        p for p in pictures if 'assets/textures/' + p in names}
    assert 'assets/models/1970s_lift/Lift_Surround_70s.obj' in names


def test_the_car_panel_is_the_photograph_with_live_display_and_buttons():
    state = EditorState()
    state.load_from_data(_level(), save_undo=False)
    _key, layout = _face(_brushes(state)['Lift_Car_Panel'])
    assert layout['background'] == '1970s_lift/car_panel_1_2.png'
    rects = lift.car_panel_layout(['1', '2'])
    assert layout['size'] == rects['size']
    by_name = {e['name']: e for e in layout['elements']}
    # The buttons: GUI buttons where the photograph's are, under their own
    # picture, a lit picture over it while the call is pending.
    for lab in '12':
        button = by_name['Floor' + lab]
        assert button['type'] == 'button' and button['rect'] == [float(v) for v in rects['buttons'][lab]]
        assert gs.button_output('Floor' + lab) == 'OnFloor' + lab
        assert button['enabled_if'] == '!Lift_Ride.enabled'
        assert by_name['Floor%s_Cap' % lab]['rect'] == button['rect']
        assert by_name['Floor%s_Lit' % lab]['visible_if'] == 'param.call_%s == lit' % lab
    # A button is found under its picture (pictures are not pressed).
    w, h = layout['size']
    x, y, bw, bh = rects['buttons']['2']
    hit = gs.element_at(layout, (x + bw / 2.0) / w, (y + bh / 2.0) / h)
    assert layout['elements'][hit[0]]['name'] == 'Floor2'
    # The display: an LED arrow each way and a numeral per floor, bound.
    assert by_name['Arrow_Up']['visible_if'] == 'param.dir == up'
    assert by_name['Arrow_Down']['visible_if'] == 'param.dir == down'
    assert by_name['Digit2']['visible_if'] == 'param.floor == 2'
    assert by_name['Arrow_Up']['rect'] == [float(v) for v in rects['arrow']]
    assert layout['params']['floor'] == '1' and layout['params']['dir'] == 'idle'


def test_the_landing_stations():
    state = EditorState()
    state.load_from_data(_level(), save_undo=False)
    b = _brushes(state)
    # The bottom landing calls up only, the top down only.
    for lab, key in (('1', 'Up'), ('2', 'Down')):
        _k, layout = _face(b['Lift_Hall_' + lab])
        buttons = [e['name'] for e in layout['elements'] if e['type'] == 'button']
        assert buttons == [key]
        assert gs.find_element(layout, key + '_Lit')['visible_if'] == 'param.call_%s == lit' % key.lower()
        outs = {c.output_name for c in get_connections(b['Lift_Hall_' + lab])}
        assert outs == {'On' + key}


# --- a ride --------------------------------------------------------------------

class _Building:
    def __init__(self):
        state = EditorState()
        state.load_from_data(_level(), save_undo=False)
        logic = LogicThread(ThreadedGameState(), state)
        logic.session_runtime.play_mode = True
        logic.world_runtime.build_entity_caches()
        register_all_input_handlers(logic.io_manager)
        logic.mover_runtime._init_movers()
        logic.mover_runtime._init_doors()
        self.state, self.logic, self.runtime = state, logic, logic.mover_runtime
        self.brushes = _brushes(state)

    def tick(self, seconds):
        for _ in range(int(round(seconds / DT))):
            self.runtime._update_movers(DT)
            self.runtime._update_doors(DT)
            self.logic.io_manager.update(DT)

    def top(self):
        return float(self.runtime._movers().position_of(self.brushes['Lift'])[1]) + lift.CAR_T / 2.0

    def layout(self, name):
        return _face(self.brushes[name])[1]

    def shown(self, name):
        """The names of the elements GUI *name* draws now."""
        layout = self.layout(name)
        lookup = gs.layout_lookup(layout, gs.store_lookup(self.state.things, self.state.brushes))
        return {e['name'] for e in layout['elements'] if gs.element_shown(e, lookup)}

    def enabled(self, name, element):
        layout = self.layout(name)
        lookup = gs.layout_lookup(layout, gs.store_lookup(self.state.things, self.state.brushes))
        return gs.element_enabled(gs.find_element(layout, element), lookup)

    def press(self, name, element):
        """A press on *element*, as the screen fires it (nothing when greyed)."""
        if self.enabled(name, element):
            self.logic.io_manager.fire_output(self.brushes[name], gs.button_output(element))

    def stop(self):
        self.runtime._reset_movers()
        self.runtime._reset_doors()
        self.logic.stop()


@pytest.fixture
def building():
    made = _Building()
    yield made
    made.stop()


def _display(shown):
    arrow = 'up' if 'Arrow_Up' in shown else 'down' if 'Arrow_Down' in shown else None
    digits = [n[5:] for n in shown if n.startswith('Digit')]
    return arrow, digits


def test_pressing_2_in_the_car_brings_it_to_floor_2(building):
    building.tick(0.5)
    assert building.top() == pytest.approx(FLOOR_Y['1'])
    assert _display(building.shown('Lift_Car_Panel')) == (None, ['1'])
    building.press('Lift_Car_Panel', 'Floor2')
    building.tick(0.2)
    # The call is pending: its ring lit, the arrow up, the buttons greyed.
    shown = building.shown('Lift_Car_Panel')
    assert 'Floor2_Lit' in shown and 'Floor1_Lit' not in shown
    assert _display(shown) == ('up', ['1'])
    assert _display(building.shown('Lift_Ind_2')) == ('up', ['1'])
    assert not building.enabled('Lift_Car_Panel', 'Floor1')
    building.tick(RIDE)
    assert building.top() == pytest.approx(FLOOR_Y['2'])
    # Arrived: the display reads 2, no arrow; the ring out; the doors open.
    shown = building.shown('Lift_Car_Panel')
    assert _display(shown) == (None, ['2'])
    assert 'Floor2_Lit' not in shown
    for name in ('Lift_Ind_1', 'Lift_Ind_2'):
        assert _display(building.shown(name)) == (None, ['2'])
    states = [building.runtime.door_states.get(i, {}).get('state')
              for i, b in building.runtime.doors if b.get('name', '').startswith('Lift_Door_2_')]
    assert states and all(s in ('opening', 'open') for s in states)
    assert building.enabled('Lift_Car_Panel', 'Floor1')


def test_a_landing_call_brings_it_down_with_the_arrow_down(building):
    building.press('Lift_Car_Panel', 'Floor2')
    building.tick(RIDE + 8.0)
    assert building.top() == pytest.approx(FLOOR_Y['2'])
    building.press('Lift_Hall_1', 'Up')
    building.tick(0.2)
    assert 'Up_Lit' in building.shown('Lift_Hall_1')
    assert _display(building.shown('Lift_Car_Panel')) == ('down', ['2'])
    building.tick(RIDE)
    assert building.top() == pytest.approx(FLOOR_Y['1'])
    assert 'Up_Lit' not in building.shown('Lift_Hall_1')
    assert _display(building.shown('Lift_Ind_1')) == (None, ['1'])


# --- the office building's lifts ------------------------------------------------

def test_the_office_lifts_serve_basement_ground_and_the_top():
    """maps/Office_1970s.json: six lifts by the atrium (W0-W2, E0-E2), each
    stopping at B (y -192), 1 (y 16) and the atrium's top level; the car
    panel's buttons B, 1 and the top's number; a landing station a stop
    (the basement's up only, the top's down only)."""
    with open(repo_path('maps', 'Office_1970s.json'), encoding='utf-8') as handle:
        data = json.load(handle)
    brushes = {b.get('name'): b for b in data['brushes']}
    nodes = {t['properties']['name']: t for t in data['things'] if t['type'] == 'path_node'}
    for side in 'WE':
        for k in range(3):
            n = 'Lift_%s%d' % (side, k)
            assert brushes[n]['is_mover']
            _key, layout = _face(brushes[n + '_Car_Panel'])
            buttons = [e['name'] for e in layout['elements'] if e['type'] == 'button']
            assert len(buttons) == 3 and buttons[:2] == ['FloorB', 'Floor1'], buttons
            top = buttons[2][5:]
            assert layout['background'] == '1970s_lift/car_panel_B_1_%s.png' % top
            ys = sorted(nodes['%s_F%s' % (n, lab)]['pos'][1] + lift.CAR_T / 2.0 for lab in ('B', '1', top))
            assert ys[:2] == [-192.0, 16.0] and ys[2] >= 600.0
            for lab, only in (('B', 'Up'), (top, 'Down')):
                _k, hall = _face(brushes['%s_Hall_%s' % (n, lab)])
                assert [e['name'] for e in hall['elements'] if e['type'] == 'button'] == [only]
            _k, hall = _face(brushes[n + '_Hall_1'])
            assert [e['name'] for e in hall['elements'] if e['type'] == 'button'] == ['Up', 'Down']
