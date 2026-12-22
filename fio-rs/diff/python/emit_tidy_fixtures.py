"""Write ``fio-rs/diff/fixtures/tidy.json``: a Play of the Tidy plugin
(``plugins/tidy/runtime.py``) in a made-up room. The player stands still
and turns: books and a cup are picked up and put away in a shelf for two
books and a bin for anything; the goals count; then the inputs ``Reset``,
``Enable`` and ``Disable``. Every tick: the prompt, what is held, where each
Prop is and whether it can be carried, and the outputs fired.

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen python3 fio-rs/diff/python/emit_tidy_fixtures.py

Read by ``fio-rs/crates/fio-diff/tests/tidy.rs``.
"""
import json
import math
import os
import random
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
OUT = os.path.normpath(os.path.join(HERE, '..', 'fixtures', 'tidy.json'))


def _prop(name, pos, category, **more):
    return {'type': 'prop_physics', 'pos': pos, 'properties': dict({
        'type': 'prop_physics', 'name': name, 'id': 'id-' + name, 'tidy_category': category,
        'model_path': 'plugins/tidy/assets/book.obj', 'render_mode': 'model', 'rotation': [0, 0, 0],
        'scale': 1.0, 'carry_enabled': True, 'mass': 8.0}, **more)}


def _thing(kind, name, pos, wires=(), **more):
    return {'type': kind, 'pos': pos, 'io_connections': [
        {'output': o, 'target': t, 'target_id': 'id-' + t, 'input': i, 'parameter': '', 'delay': 0,
         'fire_once': False} for o, t, i in wires],
        'properties': dict({'type': kind, 'name': name, 'id': 'id-' + name}, **more)}


def level():
    floor = {'id': 'id-floor', 'name': 'floor', 'pos': [0, -8, 0], 'size': [900, 16, 900],
             'textures': {t: 'default.png' for t in ('north', 'south', 'east', 'west', 'top', 'down')}}
    things = [
        _thing('playerstart', 'start', [0, 50, 0], angle=180),
        _prop('book1', [48, 12, 57], 'book'), _prop('book2', [75, 12, 0], ' book '),
        _prop('book3', [48, 12, -57], 'book'), _prop('cup', [-48, 12, 57], 'cup'),
        _prop('drum', [-75, 12, 0], ''),
        _thing('tidyreceptacle', 'shelf', [0, 90, -130], [('OnFull', 'lamp', 'TurnOff')], accepts='Book',
               capacity=2, slot_cols=3, slot_spacing=[30, 44, 5], slot_offset=[0, 6, 1], reach=180),
        _thing('tidyreceptacle', 'bin', [0, 80, 130], accepts='any', slot_cols=2, reach=200.0),
        _thing('tidygoal', 'all', [0, 60, 200], [('OnComplete', 'bin', 'Disable')]),
        _thing('tidygoal', 'books', [0, 60, 220], category='BOOK', target='2'),
        _thing('light', 'lamp', [0, 200, 0]),
    ]
    return {'version': 5, 'brushes': [floor], 'things': things}


def main():
    os.chdir(REPO)
    sys.path.insert(0, REPO)
    import time
    import numpy as np
    from PyQt5.QtWidgets import QApplication
    app = QApplication.instance() or QApplication([])
    from tests.helpers.session import FioTestSession
    doc = level()
    path = OUT + '.level.json'
    with open(path, 'w') as f:
        json.dump(doc, f)
    session = FioTestSession(app, path, size=(160, 120))
    os.remove(path)
    clock = [time.perf_counter() + 1000.0]
    time.perf_counter = time.monotonic = lambda: clock[0]
    random.seed(1234)
    np.random.seed(1234)
    session.publish()
    session.start_play()
    logic = session.logic
    assert any(p.name == 'tidy' and p.enabled for p in logic.plugins.plugins)
    by_name = {t.name: t for t in session.state.things}
    props = [by_name[n] for n in ('book1', 'book2', 'book3', 'cup', 'drum')]
    fired, frames = [], []
    real_fire = logic.io_manager.fire_output

    def record(entity, output, value=None, *args, **kwargs):
        props_ = entity if isinstance(entity, dict) else entity.properties
        fired.append([props_.get('name'), output, value])
        return real_fire(entity, output, value, *args, **kwargs)
    logic.io_manager.fire_output = record

    def step(look=None, use=False, io=()):
        clock[0] += 1.0 / 60.0
        player = logic.player_runtime.player
        for target, name in io:
            logic.io_manager._execute_input(target, name, '', 'console')
        if look is not None:
            eye = (float(player.pos[0]), float(player.pos[1]) + float(player.camera_height), float(player.pos[2]))
            d = [float(look.pos[k]) - eye[k] for k in range(3)]
            look = [math.atan2(d[0], d[2]), math.asin(d[1] / math.sqrt(sum(v * v for v in d)))]
            # Turned to it, not at once: what is held must follow.
            turn = (look[0] - player.angle + math.pi) % (2 * math.pi) - math.pi
            look[0] = player.angle + max(-0.05, min(0.05, turn))
            look[1] = player.pitch + max(-0.05, min(0.05, look[1] - player.pitch))
            player.angle, player.pitch = look
        session.step(1, use=use)
        held = logic.prop_runtime.held
        frames.append({
            'look': look, 'use': use, 'io': [list(i) for i in io],
            'hud': logic.interaction_runtime.current_hud_message,
            'held': held.name if held is not None else None,
            'props': [[[float(c) for c in p.pos], bool(p.properties.get('carry_enabled'))] for p in props],
            'fired': list(fired)})
        fired.clear()

    def carry(prop, to, wait=70):
        for _ in range(65):
            step(by_name[prop])
        step(by_name[prop], use=True)
        for _ in range(wait):
            step(by_name[to])
        step(by_name[to], use=True)
        for _ in range(15):
            step()

    for _ in range(30):
        step()
    carry('book1', 'shelf')
    step(io=[('shelf', 'Disable')])
    carry('book2', 'shelf')     # the shelf is shut: dropped
    step(io=[('shelf', 'Enable')])
    carry('book2', 'shelf')     # full
    carry('book3', 'shelf')     # no room: dropped
    carry('book3', 'bin')
    step(io=[('book1', 'Reset')])
    for _ in range(40):
        step()
    carry('book1', 'shelf')     # full again
    carry('cup', 'bin')         # all four: the goal closes the bin
    step(io=[('all', 'Disable'), ('shelf', 'Reset')])
    for _ in range(40):
        step()
    step(io=[('all', 'Enable'), ('bin', 'Reset')])
    for _ in range(20):
        step()
    carry('drum', 'bin')        # no category: dropped
    with open(OUT, 'w', encoding='utf-8', newline='\n') as f:
        json.dump({'level': doc, 'frames': frames}, f, separators=(',', ':'), ensure_ascii=False)
        f.write('\n')
    last = None
    for i, f in enumerate(frames):
        if f['fired'] or f['hud'] != last:
            print(i, f['held'], repr(f['hud']), f['fired'])
        last = f['hud']
    return 0


if __name__ == '__main__':
    code = main()
    sys.stdout.flush()
    os._exit(code)
