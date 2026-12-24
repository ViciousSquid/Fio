"""A digest of what a Play session computes, for comparing two checkouts.

    xvfb-run -a python tools/trace_play.py [--tree PATH] [--json OUT] [MAP ...]
    python tools/trace_play.py --compare BEFORE.json AFTER.json

Opens each map in the real editor, starts Play and runs fixed logic ticks
with held input (walking forward, turning, firing now and then), the monster
AI stepped as the game steps it. After every tick it folds into a SHA-256:
the player's position, angle and health; every entity's position; every
monster's angle and its dead / awake / shooting flags; every brush's
published centre and rotation; and the entity table's drawn columns
(position, hidden, class, sprite, facing, model matrix, opacity). The clock
is a counter that advances one tick at a time and the random generators are
seeded per map, so a checkout prints the same digests every run; two
checkouts that print the same digests simulated and published the same
world, bit for bit. No picture is drawn (``tools/hd_golden.py --base``
compares those).
"""
import argparse
import hashlib
import json
import os
import random
import struct
import sys

MAPS = ('maps/_SHOWCASE.json', 'maps/MonsterTest.json', 'maps/Office_Floor.json',
        'maps/Portal_Test.json', 'maps/Spawner_Test.json', 'maps/Key_Test.json',
        'fio-rs/diff/fixtures/maps/BigWorld_streaming_test.json', 'maps/Simple_Map_Test_Extended.json')
COLUMNS = ('pos', 'hidden', 'class_bits', 'sprite_key_id', 'sprite_size',
           'monster_angle', 'model_base_matrix', 'render_alpha',
           'sprite_fixed_yaw', 'model_recipe_id')


def _digest(session, digest):
    import numpy as np
    logic = session.logic
    player = logic.player_runtime.player
    if player is not None:
        digest.update(struct.pack('<5d', float(player.pos.x), float(player.pos.y),
                                  float(player.pos.z), float(player.angle),
                                  float(logic.player_runtime.player_health)))
    for thing in session.state.things:
        pos = thing.pos
        digest.update(struct.pack('<3d', float(pos[0]), float(pos[1]), float(pos[2])))
        props = getattr(thing, 'properties', None) or {}
        if type(thing).__name__ == 'Monster':
            digest.update(struct.pack('<d4?', float(props.get('angle', 0.0)),
                                      bool(props.get('dead')), bool(props.get('awake')),
                                      bool(props.get('is_shooting')),
                                      bool(props.get('hidden'))))
    # The frame the tick published, borrowed as the renderer borrows it. The
    # write buffer is the one publication just handed back: last tick's
    # tables, its visible slots reset.
    with session.render_state() as state:
        table, etable = state.render_table, state.entity_table
        if table is not None and table.count:
            digest.update(np.ascontiguousarray(table.bounds[:table.count]).tobytes())
            digest.update(np.ascontiguousarray(table.rot[:table.count]).tobytes())
            digest.update(np.ascontiguousarray(table.hidden[:table.count]).tobytes())
        if etable is not None and etable.count:
            for name in COLUMNS:
                digest.update(
                    np.ascontiguousarray(getattr(etable, name)[:etable.count]).tobytes())
            digest.update(
                np.ascontiguousarray(state.visible_thing_slots).astype('<i8').tobytes())


def _trace(app, level, ticks):
    from PyQt5.QtCore import Qt
    from tests.helpers.session import FioTestSession
    import time
    import numpy as np
    session = FioTestSession(app, level, size=(160, 120))
    digest = hashlib.sha256()
    marks = []
    real_clocks = time.perf_counter, time.monotonic
    clock = [real_clocks[0]() + 1000.0]
    try:
        # Cooldowns, fades and effect clocks read the time: a counter, as
        # tests/helpers/golden.py pins it for the stored frames.
        time.perf_counter = time.monotonic = lambda: clock[0]
        random.seed(1234)
        np.random.seed(1234)
        session.publish()
        _digest(session, digest)
        try:
            session.start_play()
        except AssertionError:
            return {'play': False, 'digest': digest.hexdigest()}
        for tick in range(1, ticks + 1):
            clock[0] += 1.0 / 60.0
            keys = {Qt.Key_W} if tick > 4 else set()
            if tick % 90 > 60:
                keys = keys | {Qt.Key_D}
            session.step(1, keys=keys, mouse=(3.0, 0.0) if tick > 12 else (0.0, 0.0),
                         shoot=tick % 23 == 0, use=tick % 61 == 0)
            _digest(session, digest)
            if tick % 100 == 0:
                marks.append(digest.hexdigest()[:16])
    finally:
        time.perf_counter, time.monotonic = real_clocks
        try:
            session.close()
        except AssertionError:
            pass
    return {'play': True, 'digest': digest.hexdigest(), 'marks': marks}


def main():
    parser = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    parser.add_argument('maps', nargs='*')
    parser.add_argument('--tree', default=None)
    parser.add_argument('--json', default=None)
    parser.add_argument('--ticks', type=int, default=600)
    parser.add_argument('--compare', nargs=2, metavar=('BEFORE', 'AFTER'))
    args = parser.parse_args()
    if args.compare:
        with open(args.compare[0]) as handle:
            before = json.load(handle)
        with open(args.compare[1]) as handle:
            after = json.load(handle)
        different = 0
        for level, was in before.items():
            now = after.get(level)
            same = now is not None and now['digest'] == was['digest']
            different += not same
            where = ''
            if not same and now is not None:
                pairs = list(zip(was.get('marks', ()), now.get('marks', ())))
                first = next((i for i, (a, b) in enumerate(pairs) if a != b), None)
                where = ('  (first differs by tick %d)' % ((first + 1) * 100)
                         if first is not None else '  (differs after the last mark)')
            verdict = 'identical' if same else 'DIFFERENT'
            if not was.get('play') or (now is not None and not now.get('play')):
                # Play did not start in a checkout: only the map as loaded
                # was digested, and no tick was compared.
                verdict = 'NO PLAY'
                where = '  (Play did not start: no tick compared)'
                different += same           # not a pass either way
            print("%-10s %s%s" % (verdict, level, where))
        added = sorted(set(after) - set(before))
        for level in added:
            print("%-10s %s  (only in AFTER)" % ('DIFFERENT', level))
        return 1 if different or added else 0
    tree = os.path.abspath(args.tree or os.path.join(os.path.dirname(__file__), '..'))
    os.chdir(tree)
    sys.path.insert(0, tree)
    os.environ.setdefault('PYTHONHASHSEED', '0')
    from PyQt5.QtWidgets import QApplication
    app = QApplication.instance() or QApplication([])
    result = {}
    for level in (args.maps or MAPS):
        result[level] = _trace(app, level, args.ticks)
        print("%s  %s" % (result[level]['digest'][:16], level))
        sys.stdout.flush()
    if args.json:
        with open(args.json, 'w') as handle:
            json.dump(result, handle, indent=1)
    return 0


if __name__ == '__main__':
    code = main()
    sys.stdout.flush()
    os._exit(code)
