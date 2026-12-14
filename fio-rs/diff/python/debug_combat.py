"""Debug aid for the pickups / player-combat lane: run ``tools/trace_play.py``'s
session and print, per tick, what the Prop domain and ``LogicCombat`` hold
(collected Props, HUD line, weapons, ammunition, switch state, shots, bullet
marks, noise events, projectiles, monster health).

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \
        python fio-rs/diff/python/debug_combat.py [--ticks N] [--out FILE] MAP

Writes one JSON line per tick whose record differs from the tick before (the
tick number aside). Not a fixture emitter: nothing is committed.
"""
import argparse
import json
import os
import random
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))


def record(session):
    logic = session.logic
    combat = logic.combat_runtime
    props = logic.prop_runtime
    inter = logic.interaction_runtime
    pr = logic.player_runtime
    things = session.state.things
    index = {id(t): i for i, t in enumerate(things)}
    rec = {
        'hud': inter.current_hud_message,
        'key': getattr(inter, 'current_hud_key_name', None),
        'keys': sorted(pr.collected_keys),
        'health': pr.player_health, 'armor': pr.player_armor,
        'collected': sorted(index.get(i, -1) for i in props.collected_ids),
        'held': index.get(id(props.held)) if props.held is not None else None,
        'respawn': {str(index.get(k, -1)): v['remaining'] for k, v in props.respawn_timers.items()},
        'fades': {str(index.get(k, -1)): v['remaining'] for k, v in props.respawn_fades.items()},
        'falling': len(props._falling),
        'weapon': combat.active_weapon, 'weapons': sorted(combat.weapons),
        'ammo': combat.player_ammo, 'switch': combat._switch,
        'hud_weapon': combat.hud_weapon, 'offset': combat.weapon_offset,
        'gui_lower': combat.gui_lower,
        'last_shot': combat._last_player_shot_time,
        'marks': [[float(v) for v in m['pos']] + [m['time']] for m in combat.bullet_marks],
        'noise': [[e['pos'], e['time'], e['source'], e['loudness']] for e in combat._gunfire_events],
        'proj': len(combat._monster_projectiles),
        'blood': int(getattr(combat.blood, 'count', 0)),
        'rand': random.getstate()[1][-1],
        'monster_health': {str(i): [t.properties.get('health'), t.properties.get('_wounds')]
                           for i, t in enumerate(things) if type(t).__name__ == 'Monster'
                           and ('_wounds' in t.properties or t.properties.get('dead'))},
    }
    return rec


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('map')
    parser.add_argument('--ticks', type=int, default=600)
    parser.add_argument('--out', default='-')
    args = parser.parse_args()
    os.chdir(REPO)
    sys.path.insert(0, REPO)
    sys.path.insert(0, HERE)
    import time
    import numpy as np
    from PyQt5.QtWidgets import QApplication
    import emit_trace_fixtures as etf
    from tests.helpers.session import FioTestSession
    app = QApplication.instance() or QApplication([])
    session = FioTestSession(app, args.map, size=(160, 120))
    out = sys.stdout if args.out == '-' else open(args.out, 'w')
    real = time.perf_counter, time.monotonic
    clock = [real[0]() + 1000.0]
    time.perf_counter = time.monotonic = lambda: clock[0]
    base = clock[0]
    random.seed(1234)
    np.random.seed(1234)
    session.publish()
    session.start_play()
    last = None
    for tick in range(1, args.ticks + 1):
        clock[0] += 1.0 / 60.0
        keys, mouse, shoot, use, _ = etf._inputs(tick)
        session.step(1, keys=keys, mouse=mouse, shoot=shoot, use=use)
        rec = record(session)
        for m in rec['marks']:
            m[3] -= base
        for e in rec['noise']:
            e[1] -= base
        if rec['last_shot'] != float('-inf'):
            rec['last_shot'] -= base
        else:
            rec['last_shot'] = None
        if rec != last:
            last = rec
            out.write(json.dumps(dict(rec, t=tick)) + '\n')
    out.flush()
    time.perf_counter, time.monotonic = real
    os._exit(0)


if __name__ == '__main__':
    main()
