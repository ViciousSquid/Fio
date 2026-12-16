"""Emit the sound fixtures for fio-diff: every ``game_state.queue_sound``
request a Play session makes, tick by tick.

Run from the Python Fio repository root:

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \\
        python fio-rs/diff/python/emit_sound_fixtures.py [NAME ...]

Sounds are simulation output: what is asked for, at which tick, with which
parameters, must be Rust's exactly. The audio layer (``engine/view_audio.py``)
only plays them. Each scenario is a level and a script; per tick the
fixture holds the input fed, the entity inputs delivered after the tick
(``io``) and every request queued since the tick before (``sounds``), in
queue order, normalised:

    {"action": "play"|"stop", "file": str|null, "volume": float|null,
     "looping": bool, "entity": [kind, name]|null,
     "position": [x, y, z]|null, "radius": float|null, "global": bool}

``entity`` names the request's ``entity_id`` -- Python's ``id()`` of a
thing -- by what it is: ``["thing", name]`` (a Speaker, a monster) or
``["fire", name]`` (``('barrel_fire', id(prop))``, a burning barrel's
loop). ``radius`` is null when the request has none (the audio layer's
default, 512, applies).

Scenarios: built levels for the Speakers (play on start, PlaySound,
StopSound, Toggle, SetVolume, refused paths), the doors (a sliding and a
swinging door opened and closed by inputs) and the water (the player wading
through a pool); and the inputs of existing fixtures replayed for the
weapons and the monsters (``combat/MonsterTest_armed``: shots, weapon
switches, hits, monsters' shots, pain), the barrels
(``explosions/barrel_shot`` and ``barrel_fuse``: explosions, fire loops and
their stops) and a portal pair given a ``transit_sound``
(``portals/Portal_Test_there_and_back``).

The clock is pinned to the Rust session's (``CLOCK_START`` 1024, a sixtieth
of a second added per tick); ``random`` and NumPy are seeded (1234) after
the editor's first projection, as Rust's session seeds its generator.
"""
import json
import os
import random
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
FIXTURES = os.path.normpath(os.path.join(HERE, '..', 'fixtures'))
OUT = os.path.join(FIXTURES, 'sounds')
CLOCK_START = 1024.0
TICK = 1.0 / 60.0


# -- the levels -------------------------------------------------------------

def _start(pos, **props):
    from editor.things import PlayerStart
    from tests.helpers.worlds import make_thing
    return make_thing(PlayerStart, 'spawn', pos, **props)


def _speaker(name, pos, **props):
    from editor.things import Speaker
    from tests.helpers.worlds import make_thing
    settings = {'io_enabled': True}
    settings.update(props)
    return make_thing(Speaker, name, pos, **settings)


def built():
    """``(name, level_data, ticks, script)``: *script* maps a tick to the
    inputs delivered after it, and ``'keys'`` to ``(first, last, keys)``
    spans held."""
    from tests.helpers.worlds import box_brush, level_data, room
    out = []

    out.append(('speakers', level_data(brushes=room(size=1600.0), things=[
        _start((0.0, 40.0, 0.0)),
        # On from the start: a positional loop and a global one.
        _speaker('hum', (200.0, 64.0, -100.0), sound_file='Ambient_Loop01.wav',
                 looping=True, play_on_start=True, radius=300.0, volume=0.75),
        _speaker('theme', (0.0, 64.0, 0.0), sound_file='assets/music/theme.ogg',
                 looping=True, play_on_start=True, **{'global': True}),
        # Played by inputs: a one-shot from assets/sounds, a back-slashed
        # path, a radius that is not a number.
        _speaker('click', (-300.0, 32.0, 50.0), sound_file='sounds/activate.wav',
                 volume=0.5),
        _speaker('slashed', (-50.0, 32.0, 400.0), sound_file='sounds\\gibs.wav',
                 radius='far'),
        # Refused: outside assets/sounds and assets/music; not audio; none.
        _speaker('escape', (0.0, 32.0, 0.0), sound_file='../secrets.wav'),
        _speaker('text', (0.0, 32.0, 0.0), sound_file='notes.txt'),
        _speaker('empty', (0.0, 32.0, 0.0), sound_file=''),
    ]), 70, {
        5: [('click', 'PlaySound', '')],
        8: [('slashed', 'PlaySound', '')],
        10: [('hum', 'SetVolume', '0.3')],
        12: [('hum', 'Toggle', '')],
        15: [('hum', 'Toggle', '')],
        18: [('click', 'StopSound', '')],
        20: [('escape', 'PlaySound', ''), ('text', 'PlaySound', ''),
             ('empty', 'PlaySound', '')],
        25: [('click', 'SetVolume', '7'), ('click', 'PlaySound', '')],
        30: [('theme', 'StopSound', ''), ('hum', 'PlaySound', '')],
        40: [('hum', 'SetVolume', 'nan'), ('hum', 'PlaySound', '')],
    }))

    # A sliding door and a swinging one, opened, closed, reversed.
    doors = room(size=1600.0) + [
        box_brush('slide', (300.0, 64.0, -300.0), (128.0, 128.0, 16.0),
                  is_door=True, door_direction='up', door_distance=120.0,
                  door_speed=200.0, door_lip=0.0, door_locked=False),
        box_brush('swing', (-300.0, 64.0, -300.0), (96.0, 128.0, 8.0),
                  is_door=True, door_mode='swing', door_hinge='min',
                  door_swing_angle=90.0, door_swing_side='away',
                  door_speed=120.0, door_locked=False),
    ]
    out.append(('doors', level_data(brushes=doors, things=[
        _start((0.0, 40.0, 0.0)),
    ]), 200, {
        5: [('slide', 'Open', ''), ('swing', 'Open', '')],
        40: [('slide', 'Close', ''), ('swing', 'Close', '')],
        48: [('slide', 'Reverse', '')],
        90: [('slide', 'Toggle', ''), ('swing', 'Toggle', '')],
        100: [('slide', 'Stop', '')],
        110: [('slide', 'Open', '')],
        150: [('swing', 'Close', '')],
    }))

    # A shallow pool on the player's way (the player faces -x): in, wading,
    # out.
    pool = room(size=1600.0) + [
        box_brush('pool', (-300.0, 12.0, 0.0), (256.0, 24.0, 256.0),
                  shader='Water'),
    ]
    out.append(('water', level_data(brushes=pool, things=[
        _start((0.0, 40.0, 0.0)),
    ]), 260, {'keys': [(1, 240, 'W')]}))
    return out


def replayed():
    """``(name, level_path, ticks, frames_in, io)`` from existing fixtures:
    the inputs they recorded, fed again."""
    out = []

    def load(rel):
        with open(os.path.join(FIXTURES, rel), encoding='utf-8') as handle:
            return json.load(handle)

    def inputs(fixture):
        return {f['t']: f['in'] for f in fixture['frames'] if 'in' in f}

    def io(fixture):
        return {f['t']: [tuple(x) for x in f['io']] for f in fixture['frames'] if f.get('io')}

    combat = load('combat/MonsterTest_armed.json')
    out.append(('combat', combat['map'], 600, inputs(combat), {}))
    for name in ('barrel_shot', 'barrel_fuse'):
        fixture = load('explosions/%s.json' % name)
        out.append((name, fixture['map'], fixture['ticks'], inputs(fixture), io(fixture)))
    portal = load('portals/Portal_Test_there_and_back.json')
    out.append(('portal', ('maps/Portal_Test.json', {'Portal_1': {'transit_sound': 'activate.wav'}}),
                portal['ticks'], inputs(portal), {}))
    return out


# -- recording --------------------------------------------------------------

def _vec(v):
    return [float(v[0]), float(v[1]), float(v[2])]


def _hook(session, log):
    game_state = session.game_state
    queue_sound = game_state.queue_sound

    def names():
        return {id(t): str(t.properties.get('name') or '') for t in session.state.things}

    def sound(request):
        entity = request.get('entity_id')
        label = None
        if entity is not None:
            if isinstance(entity, tuple) and entity and entity[0] == 'barrel_fire':
                label = ['fire', names().get(entity[1], '?')]
            else:
                label = ['thing', names().get(entity, '?')]
        position = request.get('position')
        radius = request.get('radius')
        volume = request.get('volume')
        log.append({
            'action': request.get('action', 'play'),
            'file': request.get('file'),
            'volume': float(volume) if volume is not None else None,
            'looping': bool(request.get('looping', False)),
            'entity': label,
            'position': _vec(position) if position is not None else None,
            'radius': float(radius) if radius is not None else None,
            'global': bool(request.get('global', False)),
        })
        return queue_sound(request)
    game_state.queue_sound = sound


def _qt_keys(names):
    from PyQt5.QtCore import Qt
    table = {'W': Qt.Key_W, 'S': Qt.Key_S, 'A': Qt.Key_A, 'D': Qt.Key_D,
             ' ': Qt.Key_Space, 'C': Qt.Key_C, '^': Qt.Key_Shift}
    return {table[c] for c in names if c in table}


def run(app, name, level, ticks, frames_in, io):
    import time
    import numpy as np
    from tests.helpers.session import FioTestSession
    session = FioTestSession(app, level, size=(160, 120))
    real_clocks = time.perf_counter, time.monotonic
    clock = [CLOCK_START]
    frames = []
    log = []
    try:
        time.perf_counter = time.monotonic = lambda: clock[0]
        session.publish()
        random.seed(1234)
        np.random.seed(1234)
        _hook(session, log)
        session.start_play()
        logic = session.logic
        frames.append({'t': 0, 'sounds': list(log)})
        log.clear()
        for tick in range(1, ticks + 1):
            clock[0] += TICK
            fed = frames_in.get(tick) or {'keys': '', 'mouse': [0.0, 0.0],
                                          'shoot': False, 'use': False}
            for slot in fed.get('slots', ()):
                session.game_state.queue_weapon_slot(int(slot))
            session.step(1, keys=_qt_keys(fed.get('keys', '')),
                         mouse=tuple(fed.get('mouse', (0.0, 0.0))),
                         shoot=bool(fed.get('shoot')), use=bool(fed.get('use')))
            frame = {'t': tick, 'in': fed}
            done = []
            for target, input_name, parameter in io.get(tick, ()):
                logic.io_manager._execute_input(target, input_name, parameter, 'console')
                done.append([target, input_name, parameter])
            if done:
                frame['io'] = done
            frame['sounds'] = list(log)
            log.clear()
            frames.append(frame)
    finally:
        time.perf_counter, time.monotonic = real_clocks
        try:
            session.close()
        except AssertionError:
            pass
    return {'map': level, 'name': name, 'ticks': ticks, 'frames': frames}


def _script_inputs(script, ticks):
    frames_in = {}
    for tick in range(1, ticks + 1):
        keys = ''
        for first, last, held in script.get('keys', ()):
            if first <= tick <= last:
                keys += held
        frames_in[tick] = {'keys': keys, 'mouse': [0.0, 0.0], 'shoot': False, 'use': False}
    io = {t: v for t, v in script.items() if isinstance(t, int)}
    return frames_in, io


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
    sys.path.insert(0, HERE)
    try:
        # The barrel fixtures' rule for Soma (a drum meets bodies as its
        # cylinder), so they replay as their own emitter ran them.
        from emit_explosion_fixtures import drums_as_cylinders
        drums_as_cylinders()
    except ImportError:
        pass
    os.makedirs(os.path.join(OUT, 'maps'), exist_ok=True)
    only = set(sys.argv[1:])
    jobs = []
    for name, data, ticks, script in built():
        jobs.append((name, lambda n=name, d=data: _write_map(n, d), ticks,
                     *_script_inputs(script, ticks)))
    for name, level, ticks, frames_in, io in replayed():
        if isinstance(level, tuple):
            source, edits = level

            def make(n=name, source=source, edits=edits):
                with open(os.path.join(REPO, source), encoding='utf-8') as handle:
                    data = json.load(handle)
                for thing in data.get('things', []):
                    props = thing.get('properties') or {}
                    if props.get('name') in edits:
                        props.update(edits[props['name']])
                return _write_map(n, data)
            jobs.append((name, make, ticks, frames_in, io))
        else:
            jobs.append((name, lambda level=level: level, ticks, frames_in, io))
    for name, level_of, ticks, frames_in, io in jobs:
        if only and name not in only:
            continue
        result = run(app, name, level_of(), ticks, frames_in, io)
        path = os.path.join(OUT, name + '.json')
        with open(path, 'w', encoding='utf-8', newline='\n') as handle:
            json.dump(result, handle, separators=(',', ':'))
            handle.write('\n')
        count = sum(len(f['sounds']) for f in result['frames'])
        files = sorted({s['file'] or 'stop' for f in result['frames'] for s in f['sounds']})
        print("%-12s %4d ticks  %3d requests  %s" % (name, ticks, count, files))
        sys.stdout.flush()
    return 0


if __name__ == '__main__':
    code = main()
    sys.stdout.flush()
    os._exit(code)
