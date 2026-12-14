"""Emit the combat trace fixture for fio-diff: a Play session in which the
player picks things up, switches weapons, shoots, and kills a monster.

Run from the Python Fio repository root, as ``emit_trace_fixtures.py``:

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \
        python fio-rs/diff/python/emit_combat_fixtures.py [--ticks N]

Writes, under ``fio-rs/diff/fixtures/combat/``:

* ``maps/MonsterTest_armed.json`` -- ``maps/MonsterTest.json`` with the
  PlayerStart awarding the pistol (``starting_weapon``), the monster given
  200 health, and two walk-over pickups on the spawn: the shotgun (an item)
  and an armour (the ``custom1`` slot redefined in the map's ``items``) that
  respawns after two seconds;
* ``MonsterTest_armed.json`` -- the trace, in ``emit_trace_fixtures``'s
  layout (the same recorder, session, clock and seeds), plus, per frame,

      "in": {..., "slots": [2]}        # weapon slot keys pressed this tick
      "combat": {...}                  # when it changed: see ``_combat``

The input is not a formula of the tick: each tick the script turns toward
the nearest living monster (whole mouse counts), walks at it while it is
far, fires every 14th tick and presses a weapon slot key now and then. The
fixture records what was fed, so the Rust side replays it as data.
"""
import argparse
import json
import math
import os
import random
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
OUT = os.path.normpath(os.path.join(HERE, '..', 'fixtures', 'combat'))
SOURCE = 'maps/MonsterTest.json'
NAME = 'MonsterTest_armed'
SLOT_PRESSES = {150: 1, 215: 3, 260: 2, 330: 1}
#: The fire button's cadence, in ticks. Even, and no multiple of it is 48,
#: 60, 120 or 180 ticks: Python's clock in these sessions is a base that
#: differs per run plus a sixtieth of a second per tick, summed in floating
#: point, so an age of *exactly* a cooldown (0.8 s, 1 s), of the 2 s a noise
#: is heard for (the AI runs after odd ticks) or of the 3 s one is kept for
#: compares either way from one run to the next. A 12-tick cadence had the
#: shotgun's 1 s cooldown end on the 60th or the 72nd tick depending on the
#: machine's uptime; this one never asks.
SHOT_EVERY = 14


def _pickup(name, pos, extra):
    props = {
        'type': 'prop_physics', 'io_enabled': True, 'name': name,
        'render_mode': 'billboard', 'sprite_path': 'assets/sprites/gun2.png',
        'sprite_size': [32.0, 32.0], 'carry_enabled': False,
        'collect_enabled': True, 'collect_activation': 'walk_over',
        'collect_collected': False, 'collect_respawns': False,
        'physics_enabled': True, 'no_collision': True, 'gravity': False,
    }
    props.update(extra)
    return {'type': 'prop_physics', 'pos': list(pos), 'properties': props,
            'io_connections': []}


def build_map():
    """The derived map (deterministic: no ids or dates are generated)."""
    with open(os.path.join(REPO, SOURCE), encoding='utf-8') as handle:
        level = json.load(handle)
    spawn = None
    for thing in level['things']:
        if thing['type'] == 'playerstart':
            thing['properties']['starting_weapon'] = 'gun1'
            spawn = thing['pos']
        elif thing['type'] == 'monster':
            thing['properties']['health'] = 200
    level['things'].append(_pickup('ArmedShotgun', spawn, {
        'collect_type': 'item', 'collect_item': 'gun2'}))
    # A custom slot redefined as a pickup: armour that comes back.
    level['items'] = {'custom1': {
        'name': 'Vest', 'kind': 'pickup',
        'pickup': {'effect': 'armor', 'amount': 15, 'respawns': True,
                   'respawn_time': 2.0}}}
    level['things'].append(_pickup('ArmedVest', spawn, {
        'collect_type': 'item', 'collect_item': 'custom1'}))
    return level


#: Noises are listed while younger than this many ticks. Python drops one at
#: 3 seconds of its clock -- a base that differs per run plus a sixtieth per
#: tick -- which is 180 ticks in one run and 181 in another; inside 170 the
#: list is the same every run.
NOISE_TICKS = 170


def _combat(session, tick, heard):
    """The player's combat and Prop state, in fixture form. *heard* maps a
    noise event's clock time to the tick it was first seen on."""
    logic = session.logic
    combat = logic.combat_runtime
    props = logic.prop_runtime
    things = session.state.things
    index = {id(t): i for i, t in enumerate(things)}
    marks = combat.bullet_marks
    last = marks[-1] if marks else None
    return {
        'weapon': combat.active_weapon,
        'weapons': sorted(combat.weapons),
        'ammo': int(combat.player_ammo),
        'switch': combat._switch,
        'hud_weapon': combat.hud_weapon,
        'offset': float(combat.weapon_offset),
        'marks': len(marks),
        'marks_version': int(combat.bullet_marks_version),
        'last_mark': None if last is None else [float(v) for v in last['pos']],
        'noise': [[float(v) for v in e['pos']] for e in combat._gunfire_events
                  if tick - heard.setdefault(e['time'], tick) < NOISE_TICKS],
        'projectiles': len(combat._monster_projectiles),
        'armor': float(logic.player_runtime.player_armor),
        'collected': sorted(index.get(i, -1) for i in props.collected_ids),
        'hud': logic.interaction_runtime.current_hud_message or '',
        'monsters': {
            str(i): [t.properties.get('health'), t.properties.get('_wounds', 0),
                     bool(t.properties.get('dead'))]
            for i, t in enumerate(things) if type(t).__name__ == 'Monster'},
        'random': int(random.getstate()[1][-1]),
    }


def _script(session, tick, every):
    """This tick's input, from the world as it stands."""
    from PyQt5.QtCore import Qt
    logic = session.logic
    player = logic.player_runtime.player
    px, pz = float(player.pos.x), float(player.pos.z)
    target, best = None, None
    for thing in session.state.things:
        if type(thing).__name__ != 'Monster' or thing.properties.get('dead'):
            continue
        dx, dz = float(thing.pos[0]) - px, float(thing.pos[2]) - pz
        dist = math.hypot(dx, dz)
        if best is None or dist < best:
            target, best = (dx, dz), dist
    keys, names, mouse = set(), '', 0.0
    if target is not None:
        want = math.atan2(target[0], target[1])
        diff = (want - float(player.angle) + math.pi) % (2.0 * math.pi) - math.pi
        mouse = float(max(-25, min(25, round(-diff / 0.002))))
        if tick > 4 and best > 320.0:
            keys.add(Qt.Key_W)
            names += 'W'
    elif tick % 40 < 20:
        keys.add(Qt.Key_W)
        names += 'W'
    shoot = tick > 20 and tick % every == 0
    slots = [SLOT_PRESSES[tick]] if tick in SLOT_PRESSES else []
    fixture = {'keys': names, 'mouse': [mouse, 0.0], 'shoot': shoot, 'use': False}
    if slots:
        fixture['slots'] = slots
    return keys, (mouse, 0.0), shoot, slots, fixture


def trace(app, level, ticks, columns, every=SHOT_EVERY):
    import time
    import numpy as np
    import emit_trace_fixtures as etf
    from tests.helpers.session import FioTestSession
    session = FioTestSession(app, level, size=(160, 120))
    recorder = etf.Recorder(columns)
    result = {'map': level, 'ticks': ticks, 'play': True, 'marks': [], 'frames': []}
    real_clocks = time.perf_counter, time.monotonic
    clock = [real_clocks[0]() + 1000.0]
    heard = {}
    last = None
    try:
        time.perf_counter = time.monotonic = lambda: clock[0]
        random.seed(1234)
        np.random.seed(1234)
        session.publish()
        result['things'] = [
            {'cls': type(thing).__name__, 'id': getattr(thing, 'id', None),
             'name': getattr(thing, 'name', None)}
            for thing in session.state.things]
        result['frames'].append(recorder.frame(session, 0))
        session.start_play()
        for tick in range(1, ticks + 1):
            clock[0] += 1.0 / 60.0
            keys, mouse, shoot, slots, fixture = _script(session, tick, every)
            for slot in slots:
                session.game_state.queue_weapon_slot(slot)
            session.step(1, keys=keys, mouse=mouse, shoot=shoot, use=False)
            frame = recorder.frame(session, tick, fixture)
            combat = _combat(session, tick, heard)
            if combat != last:
                last = combat
                frame['combat'] = combat
            result['frames'].append(frame)
            if tick % 100 == 0:
                result['marks'].append(recorder.digest.hexdigest()[:16])
    finally:
        time.perf_counter, time.monotonic = real_clocks
        try:
            session.close()
        except AssertionError:
            pass
    result['digest'] = recorder.digest.hexdigest()
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    parser.add_argument('--ticks', type=int, default=600)
    parser.add_argument('--out', default=OUT)
    parser.add_argument('--shot-every', type=int, default=SHOT_EVERY,
                        help="the fire cadence in ticks (see SHOT_EVERY; other "
                             "values are for studying the clock, not for fixtures)")
    args = parser.parse_args()
    os.chdir(REPO)
    sys.path.insert(0, REPO)
    sys.path.insert(0, HERE)
    sys.path.insert(0, os.path.join(REPO, 'tools'))
    import trace_play
    from PyQt5.QtWidgets import QApplication
    app = QApplication.instance() or QApplication([])
    os.makedirs(os.path.join(args.out, 'maps'), exist_ok=True)
    map_path = os.path.join(args.out, 'maps', NAME + '.json')
    with open(map_path, 'w', encoding='utf-8', newline='\n') as handle:
        json.dump(build_map(), handle, indent=1)
        handle.write('\n')
    level = os.path.relpath(map_path, REPO).replace(os.sep, '/')
    result = trace(app, level, args.ticks, trace_play.COLUMNS, args.shot_every)
    path = os.path.join(args.out, NAME + '.json')
    with open(path, 'w', encoding='utf-8', newline='\n') as handle:
        json.dump(result, handle, separators=(',', ':'))
        handle.write('\n')
    print("%s  %s  (%d bytes)" % (result['digest'][:16], level, os.path.getsize(path)))
    return 0


if __name__ == '__main__':
    code = main()
    sys.stdout.flush()
    os._exit(code)
