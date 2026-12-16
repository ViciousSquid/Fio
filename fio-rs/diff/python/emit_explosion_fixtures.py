"""Emit the explosion fixtures for fio-diff: Play sessions in which explosive
Props (barrels) are shot, damaged, set burning and blown up, an Effect is
made to explode by its ``Explode`` input, and a rocket's blast falls off
with distance (``engine/explosions.py``).

Run from the Python Fio repository root:

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \\
        python fio-rs/diff/python/emit_explosion_fixtures.py

Writes, under ``fio-rs/diff/fixtures/explosions/``, per scenario:

* ``maps/<name>.json`` -- the level (built here with ``tests.helpers.worlds``);
* ``<name>.json`` -- the scripted input and, per tick, what the explosions
  did: ``{"t", "in", "io"?, "state"}``. ``state`` holds the numbers Rust
  must reproduce exactly -- the player's health, armour, position and
  velocity; each monster's health and position; each barrel's damage,
  whether it is burning (and when it goes), blown up or hidden; the
  explosions waiting; the Effects' rows (family, spawn time, phase,
  lifetime, position); the shakes; the session's things; the noises; the
  sounds, outputs and scorch marks of the tick; the next ``random.random()``
  the shared generator would give -- and, where the script asks, the saved
  game's ``explosions`` record (``capture``).

The clock is pinned to the Rust session's (``CLOCK_START`` 1024, a sixtieth
of a second added per tick), so every time is the same float on both sides.
Python's ``random`` is seeded (1234) after the editor's first projection and
before Play starts, as Rust's session seeds its generator.

Soma steps as in Play: a shot's jolt, a blast's push, a husk thrown and
debris flung move their bodies (the Rust port reaches Soma through
``fio_sim::explosions::seam``). Soma is held to the owner's rule for Rust
Fio that a drum meets other bodies as its cylinder, never as its mesh
(``emit_soma_step_fixtures.drums_as_cylinders``).
"""
import json
import math
import os
import random
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
OUT = os.path.normpath(os.path.join(HERE, '..', 'fixtures', 'explosions'))
#: `fio_sim::session::CLOCK_START`.
CLOCK_START = 1024.0
TICK = 1.0 / 60.0
#: The outputs explosions fire.
OUTPUTS = ('OnBurn', 'OnExplode', 'OnExplodeFinished', 'OnChanged')
SOUNDS = ('assets/sounds/explode.mp3', 'assets/sounds/fireloop.mp3')


# -- the levels -------------------------------------------------------------

def _barrel(name, pos, **props):
    from engine.prop_entity import Prop
    from tests.helpers.worlds import make_thing
    settings = {'model_path': 'Oil_Drum.obj', 'explosive': True,
                'explosive_health': 20, 'explosion_damage': 40,
                'explosion_radius': 200.0, 'explosion_force': 400.0,
                'wreck': 'pieces', 'debris': 0, 'scorch': False,
                'impact_damage': False, 'burn_time': 0.0,
                'no_collision': True, 'io_enabled': True}
    settings.update(props)
    return make_thing(Prop, name, pos, **settings)


def _start(pos, **props):
    from editor.things import PlayerStart
    from tests.helpers.worlds import make_thing
    return make_thing(PlayerStart, 'spawn', pos, **props)


def _monster(name, pos, **props):
    from editor.things import Monster
    from tests.helpers.worlds import make_thing
    settings = {'health': 300, 'awake': False}
    settings.update(props)
    return make_thing(Monster, name, pos, **settings)


def _effect(name, pos, **props):
    from engine.effect_entity import Effect
    from tests.helpers.worlds import make_thing
    settings = {'effect_type': 'FIRE', 'io_enabled': True}
    settings.update(props)
    return make_thing(Effect, name, pos, **settings)


def scenarios():
    """``(name, brushes, things, ticks, script)``: *script* maps a tick to
    what is done after it -- ``('input', target, input, parameter)``,
    ``('capture',)`` -- and ``'shoot'`` ticks to the fire button."""
    from tests.helpers.worlds import box_brush, room
    out = []

    # A barrel shot with the pistol (25 a shot, 40 health) until it goes,
    # a monster beside it and the player in its blast; it leaves a scorch.
    # (The player faces -x.)
    out.append(('barrel_shot', room(size=1600.0), [
        _start((0.0, 40.0, 0.0), starting_weapon='gun1'),
        _barrel('b1', (-260.0, 0.0, 0.0), scale=1.5, explosive_health=40,
                explosion_radius=320.0, scorch=True),
        _monster('m1', (-300.0, 40.0, 150.0), sight=10.0),
    ], 150, {'shoot': (20, 53, 86)}))

    # A chain: three barrels, the third behind a wall from the other two.
    # The first is damaged by its Damage input; the second goes
    # CHAIN_DELAY after it; the third stands; then it is blown up by its
    # Explode input.
    brushes = room(size=1600.0) + [
        box_brush('screen', (220.0, 64.0, -400.0), (32.0, 128.0, 400.0))]
    out.append(('barrel_chain', brushes, [
        _start((0.0, 40.0, 300.0)),
        _barrel('c1', (0.0, 0.0, -400.0), explosive_health=25),
        _barrel('c2', (120.0, 0.0, -400.0)),
        _barrel('c3', (320.0, 0.0, -400.0)),
    ], 160, {10: [('input', 'c1', 'Damage', '30')],
             12: [('capture',)],
             100: [('input', 'c3', 'Explode', ''), ('capture',)]}))

    # Effects made to explode by their Explode input: a FIRE that returns
    # to itself, beside the player and a monster, and one that becomes an
    # EXPLOSION for good.
    out.append(('effect_explode', room(size=1600.0), [
        _start((0.0, 40.0, 0.0)),
        _monster('m1', (0.0, 40.0, -220.0)),
        _effect('fx1', (0.0, 60.0, -90.0), explosion_damage=30,
                explosion_radius=300.0, explosion_force=300.0, lifetime=0.6),
        _effect('fx2', (300.0, 60.0, 0.0), explosion_damage=10,
                explosion_radius=250.0, explosion_force=0.0,
                return_after_explosion=False),
    ], 120, {5: [('input', 'fx1', 'Explode', '')],
             40: [('input', 'fx2', 'Explode', '')],
             70: [('input', 'fx1', 'Explode', '')]}))

    # The rocket: one into a barrel (the projectile's own hit damages it,
    # and its blast and the barrel's go off together), then one at a
    # monster (its blast falls off with distance, hurting a second monster
    # and setting off a barrel near it).
    out.append(('rocket', room(size=1600.0), [
        _start((0.0, 40.0, 0.0), starting_weapon='gun3'),
        _barrel('r2', (-300.0, 0.0, 0.0), scale=1.5, explosive_health=30,
                explosion_radius=120.0, scorch=True),
        _monster('m1', (-560.0, 40.0, 0.0), health=400),
        _monster('m2', (-600.0, 40.0, 110.0), health=400),
        _barrel('r1', (-530.0, 0.0, -100.0), explosive_health=30, scorch=True),
    ], 180, {'shoot': (10, 90)}))

    # Fuses: a barrel the Damage input sets burning (the damage fuse),
    # hurried by more damage; one that burns its whole fixed time; the
    # player standing in the first one's flame.
    out.append(('barrel_fuse', room(size=1600.0), [
        _start((0.0, 40.0, 0.0)),
        _barrel('f1', (6.0, 0.0, -10.0), burn_time=2.0, explosion_damage=15,
                explosion_radius=150.0),
        _barrel('f2', (-400.0, 0.0, -400.0), burn_time=1.0, fuse='fixed'),
        _barrel('f3', (400.0, 0.0, -400.0), burn_time=3.0),
        _monster('m1', (380.0, 40.0, -380.0)),
    ], 260, {5: [('input', 'f1', 'Damage', '16'), ('input', 'f2', 'Damage', '25'),
                 ('input', 'f3', 'Damage', '17')],
             30: [('capture',)],
             60: [('input', 'f3', 'Damage', '2')],
             90: [('input', 'f1', 'Damage', ''), ('capture',)],
             150: [('input', 'f3', 'Damage', '20')]}))
    return out


# -- recording --------------------------------------------------------------

def _f(v):
    return float(v)


def _vec(v):
    return [float(v[0]), float(v[1]), float(v[2])]


def _name(thing):
    return str(thing.properties.get('name') or '')


def _next_random():
    probe = random.Random()
    probe.setstate(random.getstate())
    return probe.random()


def _state(session, log):
    logic = session.logic
    ex = logic.explosion_runtime
    store = logic.session_runtime.effect_store
    runtime = logic.player_runtime
    player = runtime.player
    things = logic.editor_state.things
    barrels = {}
    for thing in things:
        props = thing.properties
        if not props.get('explosive'):
            continue
        key = id(thing)
        burning = ex.burning.get(key)
        barrels[_name(thing)] = {
            'damage': _f(ex.damage_taken.get(key, 0.0)),
            'burning': _f(burning[1]) if burning is not None else None,
            'fire': _name(burning[2]) if burning is not None else None,
            'exploded': key in ex.exploded,
            'hidden': bool(props.get('hidden', False)),
        }
    effects = {}
    for thing in things:
        index = store.index_of(thing)
        if index < 0:
            continue
        returning = store._returns.get(id(thing))
        effects[_name(thing)] = {
            'family': int(store.family_id[index]),
            'spawn_time': _f(store.spawn_time[index]),
            'phase': _f(store.phase[index]),
            'lifetime': _f(store.lifetime[index]),
            'active': bool(store.active[index]),
            'pos': _vec(store.pos[index]),
            'returns': ([returning[1], _f(returning[2])]
                        if returning is not None else None),
            'type': str(thing.properties.get('effect_type')),
        }
    monsters = {}
    for thing in logic.world_runtime.monster_things:
        props = thing.properties
        monsters[_name(thing)] = {
            'health': props.get('health'),
            'pos': _vec(thing.pos),
            'dead': bool(props.get('dead', False)),
            'awake': bool(props.get('awake', False)),
        }
    state = {
        'rng': _next_random(),
        'player': {
            'health': _f(runtime.player_health),
            'armor': _f(runtime.player_armor),
            'pos': _vec(player.pos),
            'vel': _vec(player.velocity),
        },
        'monsters': monsters,
        'barrels': barrels,
        'pending': [[_f(when), _name(prop)] for when, prop in ex.pending],
        'effects': effects,
        'shakes': [[_f(a), _f(b), _f(c)] for a, b, c in logic.shake_runtime.shakes],
        # A rocket's light (not ported) left out.
        'things': sorted(_name(t) for t in logic.session_runtime.session_things
                         if not _name(t).startswith('projectile_light_')),
        'noise': [[_vec(e['pos']), e['source'], _f(e['loudness']), _f(e['time'])]
                  for e in logic.combat_runtime._gunfire_events],
        'serial': ex._serial,
        'sounds': log['sounds'],
        'outputs': log['outputs'],
        'scorches': log['scorches'],
    }
    log['sounds'], log['outputs'], log['scorches'] = [], [], []
    return state


def _hooks(session, log):
    """Record the sounds, outputs and scorch marks explosions make."""
    logic = session.logic
    game_state = session.game_state
    queue_sound = game_state.queue_sound

    def sound(request):
        if request.get('file') in SOUNDS or request.get('action') == 'stop':
            entity = request.get('entity_id')
            log['sounds'].append({
                'action': request.get('action'),
                'file': request.get('file'),
                'volume': request.get('volume'),
                'position': (_vec(request['position'])
                             if request.get('position') is not None else None),
                'looping': bool(request.get('looping', False)),
                'radius': request.get('radius'),
                'entity': entity is not None,
            })
        return queue_sound(request)
    game_state.queue_sound = sound

    io = logic.io_manager
    fire_output = io.fire_output

    def output(source, name, value=None, activator=None):
        if name in OUTPUTS:
            log['outputs'].append([_name(source), name, value])
        return fire_output(source, name, value, activator)
    io.fire_output = output

    # The decal table has slots: its class's method is wrapped.
    table = type(logic.combat_runtime.blood)
    add = table.add

    def scorch(self, centre, forward, width, depth, layer, now, turn, **kw):
        from engine.decal_table import IMAGE
        if kw.get('kind') == IMAGE:
            log['scorches'].append({'centre': _vec(centre), 'width': _f(width),
                                    'depth': _f(depth), 'born': _f(now),
                                    'roll': _f(turn)})
        return add(self, centre, forward, width, depth, layer, now, turn, **kw)
    table.add = scorch


def run(app, name, level, ticks, script):
    import time
    import numpy as np
    from PyQt5.QtCore import Qt  # noqa: F401
    from tests.helpers.session import FioTestSession
    session = FioTestSession(app, level, size=(160, 120))
    real_clocks = time.perf_counter, time.monotonic
    clock = [CLOCK_START]
    shots = set(script.get('shoot', ()))
    frames = []
    log = {'sounds': [], 'outputs': [], 'scorches': []}
    try:
        time.perf_counter = time.monotonic = lambda: clock[0]
        session.publish()
        random.seed(1234)
        np.random.seed(1234)
        session.start_play()
        _hooks(session, log)
        logic = session.logic
        frames.append({'t': 0, 'state': _state(session, log)})
        for tick in range(1, ticks + 1):
            clock[0] += TICK
            shoot = tick in shots
            session.step(1, shoot=shoot)
            frame = {'t': tick, 'in': {'keys': '', 'mouse': [0.0, 0.0],
                                       'shoot': shoot, 'use': False}}
            done = []
            for action in script.get(tick, ()):
                if action[0] == 'input':
                    _kind, target, input_name, parameter = action
                    logic.io_manager._execute_input(target, input_name, parameter, 'console')
                    done.append([target, input_name, parameter])
            if done:
                frame['io'] = done
            frame['state'] = _state(session, log)
            if any(action[0] == 'capture' for action in script.get(tick, ())):
                frame['state']['capture'] = logic.explosion_runtime.capture(clock[0])
            frames.append(frame)
    finally:
        time.perf_counter, time.monotonic = real_clocks
        try:
            session.close()
        except AssertionError:
            pass
    return {'map': level, 'name': name, 'ticks': ticks, 'frames': frames}


def drums_as_cylinders():
    """The owner's rule for Rust Fio (as in emit_soma_step_fixtures.py): a
    drum meets other bodies as its cylinder, never as its model's mesh.
    Python is the reference and is not edited: its Soma is held to the rule
    here, for these fixtures only."""
    from engine.physics import soma as soma_mod
    from engine.physics.rigid import CYLINDER
    standing = soma_mod.Soma._standing_meshes

    def _standing_meshes(self):
        meshes = standing(self)
        if meshes:
            meshes = {i: m for i, m in meshes.items() if self._rows.kind[i] != CYLINDER} or None
        return meshes

    soma_mod.Soma._standing_meshes = _standing_meshes


def main():
    os.chdir(REPO)
    sys.path.insert(0, REPO)
    from PyQt5.QtWidgets import QApplication
    from tests.helpers.worlds import level_data
    app = QApplication.instance() or QApplication([])
    drums_as_cylinders()
    os.makedirs(os.path.join(OUT, 'maps'), exist_ok=True)
    only = set(sys.argv[1:])
    for name, brushes, things, ticks, script in scenarios():
        if only and name not in only:
            continue
        map_path = os.path.join(OUT, 'maps', name + '.json')
        with open(map_path, 'w', encoding='utf-8', newline='\n') as handle:
            json.dump(level_data(brushes=brushes, things=things), handle, indent=1)
            handle.write('\n')
        level = os.path.relpath(map_path, REPO).replace(os.sep, '/')
        result = run(app, name, level, ticks, script)
        path = os.path.join(OUT, name + '.json')
        with open(path, 'w', encoding='utf-8', newline='\n') as handle:
            json.dump(result, handle, separators=(',', ':'))
            handle.write('\n')
        last = result['frames'][-1]['state']
        print("%-16s %4d ticks  player %.1f  barrels %s" % (
            name, ticks, last['player']['health'],
            {k: v['exploded'] for k, v in last['barrels'].items()}))
    return 0


if __name__ == '__main__':
    code = main()
    sys.stdout.flush()
    os._exit(code)
