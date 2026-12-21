"""Emit the GUI-screen fixtures for fio-diff: what the player aims at on an
in-world GUI screen, and what pressing it does, tick by tick.

Run from the Python Fio repository root:

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \\
        python fio-rs/diff/python/emit_gui_fixtures.py [NAME ...]

``engine/logic_gui.py`` (``LogicGui``) is the oracle: each tick the view
ray finds the GUI face aimed at within reach, the button or list row under
the cursor, and Use or the fire button press it (the press is the
screen's: no door behind it opens, no shot is fired). Per tick the fixture
holds the input fed (mouse deltas that turn the view onto a target, Use,
the fire button, keys), the entity inputs delivered after the tick
(``io``), and:

* ``focus``: ``published_focus()`` -- ``[carrier name, face, u, v, hit,
  pressed]`` with *hit* ``[index, row]`` or null -- or null;
* ``outputs``: every ``io_manager.fire_output`` call since the tick
  before, in order, ``[source name, output, value]`` (value null for
  none);
* ``sounds``: the files ``game_state.queue_sound`` was asked for (the
  cursor's beep, a weapon's shot);
* ``ammo``: ``combat_runtime.player_ammo`` (a press on a screen spends
  none).

The aim is scripted as a target point: the mouse delta that turns the eye
(``combat_runtime._aim()``'s origin) onto it is worked out here, from the
player as it is, and recorded; Rust replays the deltas.

Scenarios: ``panel`` (a built room: a control panel with buttons, a
greyed-out button, a cut corner, a list with row outputs and a row that
turns the page, a keypad; a second screen to the side behind a pillar; a
third screen blanked until ``GuiOn``; walking out of reach), ``armed``
(the same room with a pistol in hand: the fire button on a screen
presses it and fires no shot, off it shoots) and
``control`` (``maps/gui_control_test.json`` with the player start moved
up to the panel: every button pressed, by Use and by the fire button).

The clock is pinned to the Rust session's (``CLOCK_START`` 1024, a
sixtieth of a second added per tick), so ``PRESS_SHOW`` runs out at the
same tick; ``random`` and NumPy are seeded (1234) after the editor's first
projection, as Rust's session seeds its generator.
"""
import json
import math
import os
import random
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
FIXTURES = os.path.normpath(os.path.join(HERE, '..', 'fixtures'))
OUT = os.path.join(FIXTURES, 'gui')
CLOCK_START = 1024.0
TICK = 1.0 / 60.0
#: engine/logic_player.py::update_primary's mouse sensitivity.
SENSITIVITY = 0.002


# -- the levels -------------------------------------------------------------

def _start(pos, **props):
    from editor.things import PlayerStart
    from tests.helpers.worlds import make_thing
    return make_thing(PlayerStart, 'spawn', pos, **props)


def _el(kind, name, rect, **values):
    from engine import gui_surface as gs
    return gs.new_element(kind, name, rect, **values)


def _layout(size, elements, **values):
    from engine import gui_surface as gs
    layout = gs.new_layout(size)
    layout['elements'] = elements
    layout.update(values)
    return layout


def _conn(output, target, input_name, parameter=''):
    return {'output': output, 'target': target, 'input': input_name,
            'parameter': parameter, 'delay': 0.0, 'fire_once': False}


def _screen(name, pos, size, face, layout, **props):
    from tests.helpers.worlds import box_brush
    brush = box_brush(name, pos, size, **props)
    brush['textures'] = dict(brush['textures'])
    brush['textures'][face] = 'tools/gui.png'
    brush['gui_faces'] = {face: layout}
    return brush


def panel_level(**start):
    from tests.helpers.worlds import box_brush, level_data, room
    main = _layout([512, 384], [
        _el('text', 'Title', [0, 0, 512, 52], text='CONTROL'),
        _el('button', 'Door', [16, 66, 236, 64]),
        _el('button', 'Locked', [16, 144, 236, 64], enabled=False),
        _el('button', 'Corner', [16, 222, 236, 64], cut_corner='top_left'),
        _el('list', 'Floors', [264, 66, 232, 150],
            items=['Lobby', 'Floor 2 => Two', 'Roof'], row_outputs=True),
        _el('button', 'Key4', [264, 230, 70, 60], action='type', value='4'),
        _el('button', 'Key2', [344, 230, 70, 60], action='type', value='2'),
        _el('button', 'Enter', [424, 230, 72, 60], action='enter'),
        _el('button', 'Lamp', [16, 300, 236, 64], page='Main'),
        _el('button', 'Back', [16, 300, 236, 64], page='Two', goto='Main'),
    ], params={'code': '42'}, pages=['Main', 'Two'], page='Main')
    side = _layout([256, 256], [
        _el('button', 'Ping', [16, 16, 224, 100]),
        _el('button', 'Pong', [16, 140, 224, 100]),
    ])
    dark = _layout([256, 256], [
        _el('button', 'Wake', [16, 16, 224, 224]),
    ], enabled=False)
    brushes = room(size=1600.0) + [
        _screen('Panel_A', (0.0, 80.0, 145.5), (160.0, 120.0, 3.0), 'north', main,
                io_connections=[_conn('OnDoor', 'Door_A', 'Toggle')]),
        _screen('Panel_B', (-80.0, 80.0, 260.0), (3.0, 120.0, 160.0), 'east', side),
        _screen('Panel_C', (90.0, 80.0, 260.0), (3.0, 120.0, 160.0), 'west', dark),
        box_brush('pillar', (-62.0, 80.0, 300.0), (8.0, 160.0, 8.0)),
        box_brush('Door_A', (-600.0, 64.0, -600.0), (128.0, 128.0, 16.0),
                  is_door=True, door_direction='up', door_distance=100.0,
                  door_speed=100.0, door_locked=False),
    ]
    # Crates out of the way: a map of fewer than 16 collision brushes has
    # no collision rows (DENSE_WALK_MIN_BRUSHES), and Python's _blocked
    # then sees nothing in the way (Rust blocks in every map).
    brushes += [box_brush('crate_%d' % i, (500.0, 32.0, -500.0 + 120.0 * i), (64.0, 64.0, 64.0))
                for i in range(6)]
    return level_data(brushes=brushes, things=[_start((0.0, 40.0, 240.0), **start)])


# -- scripts ------------------------------------------------------------------
#
# A script is a list of steps, each one tick:
#   ('aim', carrier, face, u, v[, extra]) turn onto GUI point (u, v) of a face
#   ('aimat', (x, y, z)[, press])   turn onto a world point
#   ('use',) ('shoot',)    press Use / the fire button (no mouse)
#   ('wait', n)            n ticks of nothing
#   ('keys', keys, n)      n ticks holding keys
#   ('io', target, input, parameter)  delivered after the tick before
# An 'aim' may carry 'use' or 'shoot' to press in the same tick.

def _canvas_uv(layout, x, y):
    from engine import gui_surface as gs
    w, h = gs.canvas_size(layout)
    return x / w, y / h


def _centre(layout, name, dx=0.5, dy=0.5):
    from engine import gui_surface as gs
    element = gs.find_element(layout, name)
    x, y, w, h = gs.element_rect(element)
    return _canvas_uv(layout, x + w * dx, y + h * dy)


def _row(layout, name, row):
    from engine import gui_surface as gs
    element = gs.find_element(layout, name)
    x, y, w, _h = gs.element_rect(element)
    top = gs._list_top(element, layout)
    height = gs.list_row_height(element, layout)
    return _canvas_uv(layout, x + w * 0.5, y + top + height * (row + 0.5))


def panel_script(layouts):
    a, b, c = layouts['Panel_A'], layouts['Panel_B'], layouts['Panel_C']
    A = lambda *uv, **kw: ('aim', 'Panel_A', 'north') + tuple(uv) + (kw.get('press'),)
    B = lambda *uv, **kw: ('aim', 'Panel_B', 'east') + tuple(uv) + (kw.get('press'),)
    C = lambda *uv, **kw: ('aim', 'Panel_C', 'west') + tuple(uv) + (kw.get('press'),)
    s = [('wait', 10)]
    # Onto the Door button: focus, the beep; Use presses it, pressed shows
    # for PRESS_SHOW.
    s += [A(*_centre(a, 'Door')), ('wait', 2), ('use',), ('wait', 12)]
    # Along the button, then off it onto the title (no element).
    s += [A(*_centre(a, 'Door', 0.2, 0.3)), A(*_centre(a, 'Door', 0.9, 0.8)),
          A(*_centre(a, 'Title')), ('use',), ('wait', 3)]
    # The greyed-out button: no beep, its press fires nothing but shows.
    s += [A(*_centre(a, 'Locked')), ('use',), ('wait', 3), ('shoot',), ('wait', 2)]
    # The cut corner is not the button; its middle is.
    s += [A(*_centre(a, 'Corner', 0.04, 0.06)), ('shoot',), ('wait', 2),
          A(*_centre(a, 'Corner'), press='shoot'), ('wait', 3)]
    # List rows: Lobby by Use, Roof by the fire button, below the rows.
    s += [A(*_row(a, 'Floors', 0)), ('use',), ('wait', 2),
          A(*_row(a, 'Floors', 2), press='shoot'), ('wait', 2),
          A(*_centre(a, 'Floors', 0.5, 0.97)), ('use',), ('wait', 2)]
    # The keypad: 4, 2, Enter is right; 4, Enter wrong.
    for key in ('Key4', 'Key2', 'Enter', 'Key4', 'Enter'):
        s += [A(*_centre(a, key)), ('use',), ('wait', 1)]
    # Floor 2 turns the page: the Lamp button gives way to Back, which
    # turns it back.
    s += [A(*_row(a, 'Floors', 1)), ('use',), ('wait', 2),
          A(*_centre(a, 'Lamp')), ('use',), ('wait', 2),
          A(*_centre(a, 'Lamp')), ('use',), ('wait', 2)]
    # The side screen: blur A, focus B; behind the pillar it is not aimed
    # at.
    s += [B(*_centre(b, 'Ping')), ('wait', 1), ('use',), ('wait', 2),
          B(*_centre(b, 'Pong'), press='shoot'), ('wait', 2)]
    s += [('aimat', (-62.0, 70.0, 300.0)), ('use',), ('wait', 2)]
    # The blanked screen is not aimed at until GuiOn.
    s += [C(*_centre(c, 'Wake')), ('use',), ('wait', 2),
          ('io', 'Panel_C', 'GuiOn', ''), ('wait', 1), ('use',), ('wait', 2),
          ('io', 'Panel_C', 'GuiOff', ''), ('wait', 2)]
    # A bare wall: the fire button is no screen's.
    s += [('aimat', (0.0, 60.0, 800.0)), ('shoot',), ('wait', 2)]
    # Panel A blanked and back while aimed at, then walking out of reach.
    s += [A(*_centre(a, 'Door')), ('wait', 1),
          ('io', 'Panel_A', 'GuiOff', ''), ('wait', 2),
          ('io', 'Panel_A', 'GuiOn', ''), ('wait', 2),
          ('keys', 'S', 40), ('wait', 5)]
    return s


def control_level():
    path = os.path.join(REPO, 'maps', 'gui_control_test.json')
    with open(path, encoding='utf-8') as handle:
        data = json.load(handle)
    for thing in data.get('things', []):
        if thing.get('type') == 'playerstart':
            thing['pos'] = [0.0, 32.0, 230.0]
    return data


def control_script(layouts):
    a = layouts['Control_Panel']
    A = lambda *uv, **kw: ('aim', 'Control_Panel', 'north') + tuple(uv) + (kw.get('press'),)
    s = [('wait', 10)]
    s += [A(*_centre(a, 'Portals')), ('use',), ('wait', 5), ('shoot',), ('wait', 5)]
    for _ in range(4):
        s += [A(*_centre(a, 'Spawn')), ('use',), ('wait', 5)]
    s += [A(*_centre(a, 'Gravity')), ('shoot',), ('wait', 5), ('use',), ('wait', 5)]
    s += [A(*_centre(a, 'Door')), ('use',), ('wait', 200), ('shoot',), ('wait', 20)]
    s += [('aimat', (0.0, 40.0, 600.0)), ('wait', 5)]
    return s


def armed_script(layouts):
    """A pistol in hand: the fire button aimed at a screen presses it and
    fires no shot (no ammunition spent, no shot's sound); aimed away it
    shoots; back on the screen, presses again at once, whatever the
    weapon's cooldown."""
    a = layouts['Panel_A']
    A = lambda *uv, **kw: ('aim', 'Panel_A', 'north') + tuple(uv) + (kw.get('press'),)
    s = [('wait', 30)]
    s += [A(*_centre(a, 'Door')), ('shoot',), ('wait', 3), ('shoot',), ('wait', 3)]
    s += [('aimat', (0.0, 60.0, 800.0)), ('shoot',), ('wait', 1),
          A(*_centre(a, 'Key4'), press='shoot'), ('wait', 2),
          ('aimat', (300.0, 60.0, 800.0), 'shoot'), ('wait', 40),
          ('aimat', (-300.0, 60.0, 800.0)), ('shoot',), ('wait', 20)]
    s += [A(*_row(a, 'Floors', 0), press='shoot'), ('wait', 3), ('shoot',), ('wait', 5)]
    return s


SCENARIOS = {
    'panel': (lambda: _write_map('panel', panel_level()), panel_script),
    'armed': (lambda: _write_map('armed', panel_level(starting_weapon='gun1')), armed_script),
    'control': (lambda: _write_map('control', control_level()), control_script),
}


# -- recording --------------------------------------------------------------

def _name(carrier):
    from engine import gui_surface as gs
    return gs.carrier_name(carrier)


def _hook(session, outputs, sounds):
    logic = session.logic
    manager = logic.io_manager
    fire_output = manager.fire_output

    def fire(source, output_name, *args, **kwargs):
        value = kwargs.get('value', args[0] if args else None)
        record = source if isinstance(source, dict) else getattr(source, 'properties', None)
        name = str((record or {}).get('name') or '') if isinstance(record, dict) else ''
        outputs.append([name, str(output_name), None if value is None else str(value)])
        return fire_output(source, output_name, *args, **kwargs)
    manager.fire_output = fire

    game_state = session.game_state
    queue_sound = game_state.queue_sound

    def sound(request):
        sounds.append(request.get('file'))
        return queue_sound(request)
    game_state.queue_sound = sound


def _focus(logic):
    published = logic.gui_runtime.published_focus()
    if published is None:
        return None
    (carrier_id, face), u, v, hit, pressed = published
    carrier = logic.gui_runtime.focus[0]
    return [_name(carrier), face, float(u), float(v),
            None if hit is None else [int(hit[0]), int(hit[1])], bool(pressed)]


def _wrap(angle):
    while angle > math.pi:
        angle -= 2.0 * math.pi
    while angle <= -math.pi:
        angle += 2.0 * math.pi
    return angle


def _mouse_onto(logic, target):
    """The mouse delta that turns the player's view onto *target*."""
    origin, _direction = logic.combat_runtime._aim()
    player = logic.player_runtime.player
    d = (target[0] - float(origin.x), target[1] - float(origin.y), target[2] - float(origin.z))
    length = math.sqrt(d[0] ** 2 + d[1] ** 2 + d[2] ** 2)
    yaw = math.atan2(d[0], d[2])
    pitch = math.asin(d[1] / length)
    return [_wrap(float(player.angle) - yaw) / SENSITIVITY,
            (float(player.pitch) - pitch) / SENSITIVITY]


def _carriers(logic):
    out = {}
    for carrier in logic.gui_runtime.brushes():
        out[_name(carrier)] = carrier
    return out


def _point(logic, carrier_name, face, u, v):
    from engine import gui_surface as gs
    carrier = _carriers(logic)[carrier_name]
    layout = gs.layout_for(carrier, face)
    frame = gs.face_frame(carrier, face, layout)
    return [float(x) for x in frame.point(u, v)]


def _qt_keys(names):
    from PyQt5.QtCore import Qt
    table = {'W': Qt.Key_W, 'S': Qt.Key_S, 'A': Qt.Key_A, 'D': Qt.Key_D,
             ' ': Qt.Key_Space, 'C': Qt.Key_C, '^': Qt.Key_Shift}
    return {table[c] for c in names if c in table}


def run(app, name, level, script_of):
    import copy
    import time
    import numpy as np
    from engine import gui_surface as gs
    from tests.helpers.session import FioTestSession
    session = FioTestSession(app, level, size=(160, 120))
    real_clocks = time.perf_counter, time.monotonic
    clock = [CLOCK_START]
    frames = []
    outputs, sounds = [], []
    try:
        time.perf_counter = time.monotonic = lambda: clock[0]
        session.publish()
        random.seed(1234)
        np.random.seed(1234)
        session.start_play()
        logic = session.logic
        _hook(session, outputs, sounds)
        # The layouts as authored, for the script's targets (a press may
        # turn a page; the targets are where the elements are drawn).
        layouts = {n: copy.deepcopy(next(iter(gs.layouts(c).values())))
                   for n, c in _carriers(logic).items()}
        script = script_of(layouts)
        steps = []
        for step in script:
            if step[0] == 'wait':
                steps += [('none',)] * step[1]
            elif step[0] == 'keys':
                steps += [('keys', step[1])] * step[2]
            else:
                steps.append(step)
        frames.append({'t': 0, 'focus': _focus(logic), 'outputs': list(outputs),
                       'sounds': list(sounds),
                       'ammo': int(logic.combat_runtime.player_ammo)})
        outputs.clear()
        sounds.clear()
        pending_io = []
        tick = 0
        for step in steps:
            if step[0] == 'io':
                pending_io.append(list(step[1:]))
                continue
            done = []
            for target, input_name, parameter in pending_io:
                logic.io_manager._execute_input(target, input_name, parameter, 'console')
                done.append([target, input_name, parameter])
            pending_io = []
            fed = {'keys': '', 'mouse': [0.0, 0.0], 'shoot': False, 'use': False}
            if step[0] == 'aim':
                _kind, carrier, face, u, v, press = step
                fed['mouse'] = _mouse_onto(logic, _point(logic, carrier, face, u, v))
                if press:
                    fed[press] = True
            elif step[0] == 'aimat':
                fed['mouse'] = _mouse_onto(logic, step[1])
                if len(step) > 2:
                    fed[step[2]] = True
            elif step[0] in ('use', 'shoot'):
                fed[step[0]] = True
            elif step[0] == 'keys':
                fed['keys'] = step[1]
            # io delivered before this tick is recorded with the tick before.
            if done:
                frames[-1]['io'] = done
                frames[-1]['outputs'] = frames[-1]['outputs'] + list(outputs)
                frames[-1]['sounds'] = frames[-1]['sounds'] + list(sounds)
                outputs.clear()
                sounds.clear()
            tick += 1
            clock[0] += TICK
            session.step(1, keys=_qt_keys(fed['keys']), mouse=tuple(fed['mouse']),
                         shoot=fed['shoot'], use=fed['use'])
            frames.append({'t': tick, 'in': fed, 'focus': _focus(logic),
                           'outputs': list(outputs), 'sounds': list(sounds),
                           'ammo': int(logic.combat_runtime.player_ammo)})
            outputs.clear()
            sounds.clear()
    finally:
        time.perf_counter, time.monotonic = real_clocks
        try:
            session.close()
        except AssertionError:
            pass
    return {'map': level, 'name': name, 'ticks': len(frames) - 1, 'frames': frames}


def _write_map(name, data):
    path = os.path.join(OUT, 'maps', name + '.json')
    with open(path, 'w', encoding='utf-8', newline='\n') as handle:
        json.dump(data, handle, indent=1)
        handle.write('\n')
    return os.path.relpath(path, REPO).replace(os.sep, '/')


def main():
    os.chdir(REPO)
    sys.path.insert(0, REPO)
    from PyQt5.QtWidgets import QApplication
    app = QApplication.instance() or QApplication([])
    os.makedirs(os.path.join(OUT, 'maps'), exist_ok=True)
    only = set(sys.argv[1:])
    for name, (level_of, script_of) in SCENARIOS.items():
        if only and name not in only:
            continue
        result = run(app, name, level_of(), script_of)
        path = os.path.join(OUT, name + '.json')
        with open(path, 'w', encoding='utf-8', newline='\n') as handle:
            json.dump(result, handle, separators=(',', ':'))
            handle.write('\n')
        focused = sum(1 for f in result['frames'] if f['focus'] is not None)
        pressed = sum(1 for f in result['frames'] if f['focus'] and f['focus'][5])
        fired = sorted({o[1] for f in result['frames'] for o in f['outputs']})
        print("%-8s %4d ticks  %3d focused  %3d pressed  %s" % (
            name, result['ticks'], focused, pressed, fired))
        sys.stdout.flush()
    return 0


if __name__ == '__main__':
    code = main()
    sys.stdout.flush()
    os._exit(code)
