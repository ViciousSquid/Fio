"""Emit the I/O table: every class of object x every input, played in Python.

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \
        python3 fio-rs/diff/python/emit_io_table_fixtures.py [CASE-PREFIX ...]

Writes ``fio-rs/diff/fixtures/io_table/<class>.json``. For each class (each
type of ``IO_REGISTRY``, and the kinds of brush and entity it does not list)
one or more *targets* ``T``, and for each target scripted sessions in which a
relay ``SRC`` fires outputs, each wired (by UUID) to one input of ``T`` with
one parameter. Every input the class declares, every generic input and a
bogus one are fired, each with every parameter of its type
(:data:`PARAMS`, :data:`WORDS`), twice or more, in shuffled order, so each
meets many states of the target.

Every output ``T`` declares is wired back to a relay ``R`` twice -- at once
with ``<output>:{value}`` and, blank, after 0.1 s -- and ``R`` writes a
LogicState ``S``: value pass-through, delays and nesting are in every case.

A fixture::

    {"class": "door", "cases": [
       {"name": "door/plain/0", "level": {...},
        "steps": [{"out": "S3", "input": "Open", "param": "", "ticks": 2,
                   "fired": [[tick, source, output, value], ...],
                   "world": {uuid: {key: value or {"-": 1}}},
                   "new": ["Prop", ...], "extra": {...}}]}]}

``fired`` is every ``fire_output`` since the step before, in order, with the
tick (0: before the first tick of the step). ``world`` is what changed on
each object since the step before (``{"-": 1}``: the key went), with
``pos`` for a thing and ``*data`` for a LogicState's values. ``extra`` holds
what is kept beside the records (:func:`extra`), whole, when it changed.
``wiring.json`` is not of a class: its cases (:func:`wirings`) are chains,
delays, the queue, loops, groups, names against ids, gates and odd records.

``playing.json`` neither (:func:`playings`): a player walks, uses, carries,
shoots and dies, monsters see, hunt and patrol, and movers, lights and the
camera travel, for the outputs no input fires. A step may there have no
output (``"out": null``) and has ``play``: the ``keys`` and ``mouse`` held
through its ticks, ``use`` and ``shoot`` pressed at its first.

Read by ``fio-rs/crates/fio-diff/tests/io_table.rs``.
"""
import copy
import json
import os
import random
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
OUT = os.path.join(REPO, 'fio-rs', 'diff', 'fixtures', 'io_table')
os.chdir(REPO)
sys.path[:0] = [REPO, HERE]

#: ``fio_sim``'s clock at Play start: whether an explosion is over at one tick
#: or the next hangs on the last bit of it.
CLOCK_START = 1024.0

FACES = ('north', 'south', 'east', 'west', 'top', 'down')

#: Parameters by an input's declared type.
PARAMS = {
    '': ['', 'junk'],
    'float': ['0.5', '-3', 'abc', 'nan', '1e999', ' 2 ', '1_0.5', ''],
    'int': ['7', '-1', '3.9', 'x', '', '1_000', '99999999999999999999'],
    'color': ['10 20 30', '300 -5 7', '300 -5 1.5', ' +1  0x2 3', '1 2', 'red', '9 8 7 6', ''],
    'bool': ['1', 'off', 'maybe', ' TRUE ', ''],
    'string': ['', 'zzz', ' N1 '],
}

#: ... and for the inputs whose text means something.
WORDS = {
    ('trigger', 'settargetnode'): ['N1', 'N2', '', 'nowhere'],
    ('trigger', 'teleport'): ['', 'N1', 'nowhere', 'P'],
    ('gravity', 'setgravity'): ['up', 'down', 'North', ' east ', '0 1 0.2', '0 0 0', 'x', ''],
    ('mover', 'followpath'): ['N1', '', 'nowhere'],
    ('mover', 'movetopathnode'): ['N2', '', 'nowhere'],
    ('mover', 'setpathtarget'): ['N2', '', 'N1'],
    ('light', 'fadein'): ['0.1', '', 'abc', '0', '-1'],
    ('light', 'fadeout'): ['0.1', '', 'abc', '0', 'inf'],
    ('monster', 'settarget'): [' T2 ', '', 'nobody'],
    ('monster', 'respawn'): ['', '55', '12.7', 'x', 'nan'],
    ('monster', 'sethealth'): ['55', '12.7', 'x', '', '-4', '1e400'],
    ('logic_command', 'runcommand'): ['', 'cam 2', '  echo hi  '],
    ('logic_command', 'trigger'): ['', 'cam 1'],
    ('logic_command', 'setcommand'): [' echo x ', ''],
    ('logic_camera', 'lookat'): ['N2', 'n2', '', 'nobody', 'n1'],
    ('logic_camera', 'setspeed'): ['50', '0', 'x', ''],
    ('logic_spawner', 'settargetnode'): ['N2', '', 'nowhere'],
    ('logic_spawner', 'setspawntype'): ['light', ' Path Node ', 'nope', '', 'PROP', 'Speaker'],
    ('logic_spawner', 'setspawncount'): ['2', '1.9', '0', 'x', '', ' 3 ', 'nan', 'inf'],
    ('logic_spawner', 'setmaxspawn'): ['4', '-2', '', '9.9'],
    ('levelchanger', 'changelevel'): ['', 'Other', '../x', 'maps/A.json'],
    ('levelchanger', 'trigger'): ['', 'Other'],
    ('portal', 'settarget'): ['P2', 'P3', '', ' P2 ', 'nowhere'],
    ('portal', 'setwidth'): ['100', '3', 'x', 'nan', ''],
    ('effect', 'settype'): ['ORB', ' fire ', 'PARTICLES', 'nope', 'CUSTOM', 'EXPLOSION', ''],
    ('effect', 'setfiretexture'): ['1', ' 5 ', '6', '', 'x'],
    ('effect', 'setorbtexture'): ['2', '3', '0', ''],
    # (Not '': it stores '.', normpath of nothing; Rust ignores it.)
    ('effect', 'setcustomgif'): ['assets\\gifs\\x.gif', 'a//b/../c.gif'],
    ('effect', 'setemitter'): ['smoke', 'NONE', 'nope', 'Steam', ''],
    ('decal', 'settext'): ['Hello {value}', 'a\\nb', '', 'é'],
    ('decal', 'setfont'): ['fio ui', 'nope', ''],
    ('decal', 'settextcolor'): ['white', 'BLACK', 'red', ''],
    ('decal', 'settint'): ['255 0 0', '#00ff80', '0.5 0.5 0.5', 'x', '', 'white'],
    ('logic_timer', 'settime'): ['0.2', '0', '-1', 'x', '0.05'],
    ('logic_timer', 'setscreentext'): ['Boom in', ''],
    ('logic_gate', 'trigger'): ['', 'a', ' b ', 'a'],
    ('logic_gate', 'clearinput'): ['', 'a', 'b'],
    ('logic_gate', 'toggleinput'): ['', 'a', 'c'],
    ('prop', 'damage'): ['', '5', 'x', '200', '-5', 'nan'],
    ('shake', 'shake'): ['', '0.5', '7', 'x'],
    ('logic_state', 'setvalue'): ['a=1', 'a = 2.50', 'flag', 'b:int=7', 'b:int=x', 'n:bool=off',
                                  's:string=12', 'x=1e999', 'e=', '=5', '', 'big=123456789012345678901',
                                  'q=true', 'q=null', 'j=a=b'],
    ('logic_state', 'getvalue'): ['a', ' word ', 'none', '', 'f', 'flag'],
    ('logic_state', 'clearkey'): ['a', 'none', '', ' word '],
    ('logic_state', 'copyfrom'): ['other', 'nostore', '', ' other '],
    ('logic_state', 'copyvalue'): ['a,z', 'other.k,z', 'none,z', 'a', '', 'nostore.k,z', 'other.none,z'],
    ('logic_state', 'increment'): ['a', 'a,2.5', 'fresh', 'word,3', 'a,x', '', 'a,1e999', ',2'],
    ('logic_state', 'decrement'): ['a', 'a,2', 'a,x', 'fresh', ''],
    ('logic_state', 'add'): ['a,3', 'f,0.1', 'a', ''],
    ('logic_state', 'subtract'): ['a,3', 'f,0.1', 'a,-1'],
    ('logic_state', 'multiply'): ['a,3', 'f,0.1', 'a', 'a,x'],
    ('logic_state', 'divide'): ['a,3', 'a,0', 'f,0.1', 'a', 'a,2'],
    ('logic_state', 'min'): ['a,3', 'a', 'f,0.1'],
    ('logic_state', 'max'): ['a,30', 'a', 'f,9.5', 'fresh,2'],
    ('logic_state', 'clamp'): ['a,0,3', 'a,1', 'f,1,2', 'a,9,1', 'fresh,2,4', ''],
    ('logic_state', 'toggle'): ['a', 'flag', 'fresh', 'word', ''],
    ('logic_state', 'compare'): ['a>=1', 'a==1', 'a!=1', 'a<3', 'a > 3', 'word==hello', 'word<z',
                                 'none==1', 'a', '', 'flag==true', 'f==1.5', 'f<=x', 'a=1'],
    ('logic_state', 'testvalue'): ['a>=1', 'word!=hello'],
    ('logic_state', 'exists'): ['a', 'none', ''],
    ('logic_state', 'missing'): ['a', 'none', ''],
    ('logic_state', 'setobjectvalue'): ['seen=1', 'seen', 'x=1e999', ''],
    ('logic_state', 'getobjectvalue'): ['seen', 'none', ''],
    ('gui', 'setguitext'): ['Title,Hello', 'Title', 'nope,x', '', 'Title,a\\nb'],
    ('gui', 'showelement'): ['Title', 'nope', ''],
    ('gui', 'hideelement'): ['Title', 'Go', ''],
    ('gui', 'toggleelement'): ['Title', 'Go'],
    ('gui', 'enableelement'): ['Go', 'Menu'],
    ('gui', 'disableelement'): ['Go', 'Menu'],
    ('gui', 'setguibackground'): ['Dev/512.jpg', ''],
    ('gui', 'selectlistitem'): ['Menu,1', 'Menu,Two', 'Menu,9', 'Menu,x', 'Menu', ''],
    ('gui', 'setguiparam'): ['p=5', 'p', '', 'q=a=b'],
    ('gui', 'setguipage'): ['Second', 'Main', 'nope', ''],
    ('gui', 'presselement'): ['Go', 'Menu,1', 'Menu', 'nope', '', 'Menu,Two', 'Title'],
    ('gui', 'setlistitems'): ['Menu,A|B|C', 'Menu,', 'nope,A', 'Menu,A => Second|B'],
    ('gui', 'addlistitem'): ['Menu,Four', 'nope,x', 'Menu'],
    ('gui', 'clearlist'): ['Menu', 'nope'],
}

SOUND = 'sounds/activate.wav'


def brush(name, pos, size, uid=None, texture='Dev/512.jpg', **extra):
    return dict({'id': uid or name.lower(), 'name': name, 'pos': list(pos), 'size': list(size),
                 'textures': {f: texture for f in FACES}, 'is_trigger': False}, **extra)


def thing(kind, name, pos=(600, 64, 0), uid=None, io=(), **props):
    return {'type': kind, 'pos': list(pos), 'io_connections': list(io),
            'properties': dict({'type': kind, 'name': name, 'id': uid or name.lower()}, **props)}


def wire(output, target, target_id, name, parameter='', delay=0.0, once=False):
    return {'output': output, 'target': target, 'input': name, 'parameter': parameter,
            'delay': delay, 'fire_once': once, 'target_id': target_id}


GUI = {'pages': ['Main', 'Second'], 'page': 'Main', 'elements': [
    {'type': 'label', 'name': 'Title', 'text': 'Hi {param.p}', 'rect': [0.1, 0.1, 0.8, 0.1]},
    {'type': 'button', 'name': 'Go', 'text': 'Go', 'output': 'OnGo', 'value': 'v7',
     'rect': [0.1, 0.3, 0.3, 0.1]},
    {'type': 'list', 'name': 'Menu', 'items': ['One', 'Two', 'Three'], 'output': 'OnPick',
     'rect': [0.1, 0.5, 0.5, 0.4]}]}

BOX = ((600, 64, 0), (64, 64, 64))
HERE_BOX = ((0, 64, 0), (128, 128, 128))


def targets():
    """``class -> {variant: record of T}``. A brush record has ``size``."""
    def b(box=BOX, **extra):
        return brush('T', *box, uid='t', **extra)

    def t(kind, **props):
        return thing(kind, 'T', uid='t', **props)
    door = {'is_door': True, 'door_direction': 'up', 'door_distance': 64, 'door_speed': 300,
            'open_time': 0.3}
    mover = {'is_mover': True, 'direction': [1, 0, 0], 'distance': 40, 'speed': 200}
    return {
        'trigger': {
            'inside_once': b(HERE_BOX, is_trigger=True, trigger_type='Once', target_node='N1'),
            'inside_multiple': b(HERE_BOX, is_trigger=True, trigger_type='Multiple', target_node='N2'),
            'away': b(is_trigger=True, trigger_type='Multiple'),
            'disabled': b(HERE_BOX, is_trigger=True, trigger_type='Once', disabled=True)},
        'gravity': {
            'plain': b(is_gravity_volume=True),
            'round_player': b(HERE_BOX, is_gravity_volume=True, gravity_direction='up',
                              gravity_strength=0.5),
            'off': b(is_gravity_volume=True, disabled=True)},
        'door': {'plain': b(**door), 'locked': b(door_locked=True, **door),
                 'swing': b(**dict(door, door_mode='swing', door_swing_angle=90)),
                 'glow': b(shader='Glow', **door)},
        'mover': {'plain': b(**mover), 'running': b(start_on=True, **mover),
                  'path': b(path_target='N1', start_on=True, **mover),
                  'once': b(**dict(mover, move_once=True, start_on=True))},
        'light': {'plain': t('light'), 'off': t('light', state='off', intensity=0.0),
                  'shadows': t('light', casts_shadows='yes', intensity=3),
                  'path': t('light', path_target='N1', path_speed=500, path_start_on=True)},
        'speaker': {'plain': t('speaker', sound_file=SOUND), 'none': t('speaker'),
                    'global': t('speaker', sound_file=SOUND, **{'global': True, 'looping': True,
                                                                 'state': 'on'})},
        'prop': {
            'item': t('prop', render_mode='billboard', sprite_path='assets/sprites/bluekey.png',
                      collect_enabled=True, collect_value=3, respawn_enabled=True, respawn_time=0.2),
            'barrel': t('prop', render_mode='model', model_path='assets/models/Oil_Drum.obj',
                        explosive=True, health=100),
            'rotor': t('prop', render_mode='model', model_path='assets/models/Oil_Drum.obj',
                       rotate_enabled=True, rotate_mode='continuous', rotate_speed=90),
            'physics': t('prop_physics', render_mode='model', model_path='assets/models/Oil_Drum.obj',
                         physics_enabled=False, mass=20, carry_enabled=True)},
        'logic_relay': {'plain': t('logic_relay'), 'once': t('logic_relay', fire_once=True),
                        'off': t('logic_relay', disabled=True)},
        'logic_timer': {'plain': t('logic_timer', interval=0.2),
                        'running': t('logic_timer', interval=0.15, timer_enabled=True),
                        'one_shot': t('logic_timer', interval=0.1, timer_enabled=True, one_shot=True)},
        'playerstart': {'plain': t('playerstart')},
        'monster': {'dormant': t('monster', triggered=True, wake_on_sight=False, health=80),
                    'sleeper': t('monster', wake_on_sight=True, sight=16),
                    'friend': t('monster', wake_on_sight=False, non_hostile=True, health='90')},
        'decal': {'plain': t('decal', texture='assets/decals/Arrow.png', width=64, height=64),
                  'text': t('decal', text='Old', font='Fio UI', tint=[1, 2, 3])},
        'clip': {'plain': brush('T', *BOX, uid='t', texture='tools/clip.png')},
        'nodraw': {'plain': brush('T', *BOX, uid='t', texture='tools/nodraw.png')},
        'brush': {'plain': b(), 'glow': b(shader='Glow'), 'hidden': b(hidden=True, tint=[1, 2, 3]),
                  'physics': b(is_physics=True, physics_topples=True)},
        'water': {'plain': b(is_water=True)},
        'fog': {'plain': b(is_fog=True)},
        'ladder': {'plain': b(is_ladder=True)},
        'logic_gate': {k.lower(): t('logic_gate', logic_type=k)
                       for k in ('AND', 'OR', 'XOR', 'NAND', 'NOR', 'nope')},
        'levelchanger': {
            'plain': t('levelchanger', target_map='NextMap', destination_spawn='Lobby'),
            'empty': t('levelchanger')},
        'path_node': {'plain': t('path_node'), 'off': t('path_node', disabled=True)},
        'logic_camera': {'path': t('logic_camera', path_target='N1', speed=900),
                         'nowhere': t('logic_camera', path_target='zz')},
        'logic_command': {'plain': t('logic_command', command='echo one'), 'empty': t('logic_command')},
        'effect': {'fire': t('effect'), 'orb': t('effect', effect_type='ORB'),
                   'stays': t('effect', effect_type='FIRE', return_after_explosion=False)},
        'portal': {'pair': t('portal', portal_target='P2', active=True),
                   'closed': t('portal', portal_target='P2', active=False),
                   'alone': t('portal')},
        'logic_spawner': {'plain': t('logic_spawner', spawn_type='Prop'),
                          'node': t('logic_spawner', spawn_type='light', target_node='N1',
                                    max_spawn=9, spawn_count=2,
                                    spawn_properties={'name': 'Kid', 'intensity': 4}),
                          'capped': t('logic_spawner', spawn_type='light', max_spawn=1),
                          'bad': t('logic_spawner', spawn_type='Nope', target_node='zz'),
                          'off': t('logic_spawner', spawn_type='Prop', disabled=True)},
        'shake': {'plain': t('shake'), 'off': t('shake', disabled=True)},
        'logic_state': {
            'plain': t('logic_state', store_name='store', initial_data={'a': 1, 'word': 'hello', 'f': 1.5}),
            'full': t('logic_state', store_name='tiny', initial_data={'a': 1, 'word': 'hello'},
                      max_entries=3, capacity=3)},
        # A brush with a GUI on a face, and a Prop with one on its screen.
        'gui': {'brush': brush('T', *BOX, uid='t', texture='tools/gui.png',
                               gui_faces={'north': copy.deepcopy(GUI)})},
        # Types with no I/O of their own, and one Fio has never heard of.
        'lightvolume': {'plain': t('lightvolume')},
        'reflectionprobe': {'plain': t('reflectionprobe')},
        'unknown': {'plain': t('futuristicthing', weird=[1, None])},
        # Out of the I/O altogether.
        'io_off': {'light': t('light', io_enabled=False), 'door': b(io_enabled=False, **door)},
    }


#: The I/O type a class here is asked as (else itself).
IO_TYPE = {'io_off': 'light', 'gui': 'brush'}


def level(target, wires):
    things = [
        thing('playerstart', 'P', (0, 64, 0), 'p', primary=True, creation_index=0, angle=0),
        thing('path_node', 'N1', (600, 64, 300), 'n1', next_node='N2'),
        thing('path_node', 'N2', (900, 64, 300), 'n2'),
        thing('portal', 'P2', (0, 200, 900), 'p2', portal_target='T'),
        thing('portal', 'P3', (300, 200, 900), 'p3', portal_target=''),
        thing('logic_state', 'O', (0, 9, 0), 'o', store_name='other', initial_data={'k': 'v', 'n': 3}),
        thing('logic_state', 'S', (0, 9, 0), 's', store_name='log'),
        thing('logic_relay', 'R', (0, 9, 0), 'r', io=[
            wire('OnTrigger', 'S', 's', 'SetValue', 'last={value}'),
            wire('OnTrigger', '', 's', 'Increment', 'count')]),
        thing('logic_relay', 'SRC', (0, 9, 0), 'src', io=wires),
    ]
    brushes = [brush('Floor', (0, -8, 0), (4096, 16, 4096))]
    (brushes if 'size' in target else things).append(target)
    return {'version': 5, 'mass_unit': 'kg', 'brushes': brushes, 'things': things}


def inputs_of(kind):
    from editor.io_system import IOManager, get_inputs
    from engine.gui_surface import GUI_INPUTS
    out = [(d.name, d.param_type) for d in get_inputs(IO_TYPE.get(kind, kind))]
    if kind == 'gui':
        out = [(n, (rest[1] if len(rest) > 1 else '')) for n, *rest in GUI_INPUTS]
    have = {n.lower() for n, _ in out}
    for name in sorted(IOManager.GENERIC_INPUTS):
        if name not in have:
            out.append((name.upper(), 'color' if name == 'settint' else ''))
    return out + [('Bogus', '')]


def outputs_of(kind):
    from editor.io_system import get_outputs
    from engine.gui_surface import GUI_COMMON_OUTPUTS
    out = [d.name for d in get_outputs(IO_TYPE.get(kind, kind))]
    if kind == 'gui':
        out = [n for n, _ in GUI_COMMON_OUTPUTS] + ['OnGo', 'OnPick']
    return out


def scripts(kind, rng):
    """``[[(input, param), ...], ...]``: the sessions of one target."""
    steps = []
    for name, param_type in inputs_of(kind):
        words = WORDS.get((kind, name.lower())) or PARAMS[param_type]
        # An input that puts the target away for good would hide the rest.
        repeat = 1 if name.lower() in ('kill', 'bogus') else 2
        steps += [(name, word) for word in words * repeat]
    rng.shuffle(steps)
    return [steps[i:i + 40] for i in range(0, len(steps), 40)]


def build_cases(kind, variants):
    for variant, record in variants.items():
        rng = random.Random('%s/%s' % (kind, variant))
        for n, script in enumerate(scripts(kind, rng)):
            target = copy.deepcopy(record)
            back = []
            for output in outputs_of(kind):
                back.append(wire(output, 'R', 'r', 'Trigger', output + ':{value}'))
                back.append(wire(output, 'R', 'r', 'Trigger', '', 0.1))
            target['io_connections'] = back
            wires, steps = [], []
            for i, (name, param) in enumerate(script):
                delay = rng.choice((0.0, 0.0, 0.0, 0.05))
                once = rng.random() < 0.1
                wires.append(wire('S%d' % i, 'T', 't', name, param, delay, once))
                steps.append({'out': 'S%d' % i, 'input': name, 'param': param,
                              'ticks': rng.choice((0, 1, 2, 4, 9))})
            steps[-1]['ticks'] = 40
            yield {'name': '%s/%s/%d' % (kind, variant, n),
                   'level': level(target, wires), 'steps': steps}


# -- wiring: chains, queues, groups and names, not single inputs -------------

def relay(name, uid, *wires, **props):
    return thing('logic_relay', name, (0, 9, 0), uid, io=list(wires), **props)


def go(name, uid, delay=0.0, once=False, param='', out='OnTrigger', inp='Trigger'):
    """A wire to the relay-like *name* / *uid*."""
    return wire(out, name, uid, inp, param, delay, once)


def note(word, delay=0.0, out='OnTrigger'):
    """Count *word* in the store S, which keeps no order: `fired` does."""
    return wire(out, 'S', 's', 'Increment', word, delay)


def wirings():
    """``{name: (things, brushes, visgroups, wires of SRC, [ticks after each])}``:
    each wire's output is fired in turn, in its order here."""
    def to(name, uid='', inp='Trigger', param='', delay=0.0, once=False):
        return (name, uid, inp, param, delay, once)
    r, g = relay, go
    lamp = dict(state='on')
    crew = [
        thing('light', 'L1', (0, 90, 0), 'l1', brush_group='crew', **lamp),
        thing('light', 'L2', (0, 90, 9), 'l2', brush_group='crew', io_enabled=False, **lamp),
        r('GR', 'gr', note('gr'), brush_group='crew'),
    ]
    crew_door = brush('GD', (500, 64, 0), (16, 128, 64), uid='gd', is_door=True, door_mode='swing',
                      brush_group='crew', door_speed=90)
    yield 'resolve', (
        [r('Twin', 'tw1', note('tw1')), r('Twin', 'tw2', note('tw2')),
         r('twin', 'tw3', note('tw3')), r('Now', 'was', note('was')),
         r('Old', 'old', note('old')), r('', 'nameless', note('nameless')),
         r('tw1', 'other', note('named_as_id'))],
        [brush('Twin', (900, 64, 0), (64, 64, 64), uid='twb', is_trigger=True),
         brush('Both', (900, 64, 200), (64, 64, 64), uid='both')], [],
        [to('Twin'), to('Twin', 'tw1'), to('TWIN'), to('twin'), to('Old', 'was'), to('Old', 'gone'),
         to('nowhere', 'gone'), to('', 'nameless'), to(''), to('tw1'), to('', 'tw1'), to('Now'),
         to(' Now '), to('Twin', 'twb', 'Hide'), to('Both', '', 'Hide'), to('nowhere', '', 'Hide')],
        [1] * 16)
    yield 'groups', (
        crew + [r('Lights', 'namesake', note('namesake')), r('VR', 'vr', note('vr'))],
        [crew_door, brush('Loose', (700, 64, 0), (32, 32, 32), uid='loose')],
        [{'id': 'vg1', 'name': 'Lights', 'ids': ['l1', 'vr', 'loose', 'gone']},
         {'id': 'vg2', 'name': 'crew', 'ids': ['vr']},
         {'id': 'vg3', 'name': 'Empty', 'ids': []},
         {'id': 'l1', 'name': 'Odd', 'ids': ['l2', 'vr']}],
        [to('crew'), to('crew', '', 'Toggle'), to('crew', '', 'Hide'), to('crew', '', 'Show'),
         to('Lights'), to('Lights', 'vg1'), to('renamed', 'vg1', 'Hide'), to('x', 'vg2'),
         to('x', 'vg2', 'Hide'), to('Empty'), to('Now', 'vg3'), to('Odd'), to('Odd', 'l1', 'Toggle'),
         to('crew', '', 'Open'), to('crew', '', 'Kill', '', 0.05), to('crew'), to('crew', '', 'Show')],
        [1] * 13 + [20, 9, 2, 2])
    yield 'nesting', (
        [r('A', 'a', g('B', 'b'), note('a1'), g('C', 'c', 0.05), g('B', 'b', 0.05), note('a2')),
         r('B', 'b', g('C', 'c', param='via {value} b'), note('b', 0.05), g('D', 'd')),
         r('C', 'c', note('c'), g('D', 'd', 0.05), wire('OnTrigger', 'S', 's', 'SetValue', 'c={value}')),
         r('D', 'd', note('d'), wire('OnTrigger', 'S', 's', 'SetValue', 'd={value}{value}'))], [], [],
        [to('A', 'a', 'Trigger', 'x'), to('A', 'a', 'Trigger', ''), to('A', 'a', 'Trigger', 'late', 0.1),
         to('B', 'b', 'Trigger', 'y', 0.05), to('A', 'a', 'Trigger', 'z', -1.0)],
        [0, 1, 3, 9, 20])
    yield 'once', (
        [r('A', 'a', g('B', 'b', once=True), g('A2', 'a2', 0.05, True), note('a')),
         r('A2', 'a2', g('A', 'a', once=True), g('B', 'b')),
         r('B', 'b', note('b'), wire('OnTrigger', 'S', 's', 'Increment', 'only', 0.0, True)),
         r('L', 'l', g('L', 'l', once=True), note('l'))], [], [],
        [to('A', 'a'), to('A', 'a'), to('A2', 'a2', once=True), to('L', 'l'), to('L', 'l'),
         to('A', 'a', 'Reset'), to('A', 'a')], [1, 9, 9, 1, 1, 1, 9])
    yield 'loops', (
        [r('Self', 'self', note('self'), g('Self', 'self'), note('after')),
         r('P', 'p1', g('Q', 'q1'), note('p')), r('Q', 'q1', note('q'), g('P', 'p1'), note('q_late', 0.05)),
         r('Slow', 'slow', note('slow'), g('Slow', 'slow', 0.05)),
         r('Fan', 'fan', g('Fan', 'fan'), g('P', 'p1'), g('Ok', 'ok', 0.05)), r('Ok', 'ok', note('ok')),
         r('Two', 'two', g('Self', 'self'), g('Ok', 'ok'))], [], [],
        [to('Self', 'self'), to('Ok', 'ok'), to('P', 'p1'), to('Ok', 'ok'), to('Slow', 'slow'),
         to('Fan', 'fan'), to('Two', 'two'), to('Slow', 'slow', 'Disable'), to('Ok', 'ok')],
        [1, 1, 6, 1, 9, 9, 1, 9, 2])
    yield 'explosions', (
        [thing('effect', 'E1', (3000, 64, 0), 'e1', effect_type='EXPLOSION',
               io=[wire('OnExplode', 'E2', 'e2', 'Explode'), note('e1', out='OnExplode'),
                   wire('OnExplodeFinished', 'Ok', 'ok', 'Trigger')]),
         thing('effect', 'E2', (3000, 64, 900), 'e2', effect_type='EXPLOSION',
               io=[wire('OnExplode', 'Ok', 'ok', 'Trigger', 'boom'), wire('OnExplode', 'E1', 'e1', 'Explode'),
                   note('e2', out='OnExplode'), wire('OnExplode', 'Ok', 'ok', 'Trigger', 'late', 0.05)]),
         r('Ok', 'ok', wire('OnTrigger', 'S', 's', 'SetValue', 'ok={value}'), note('ok')),
         r('Pair', 'pair', wire('OnTrigger', 'E2', 'e2', 'Explode', '', 0.0, True), note('pair'),
           wire('OnTrigger', 'nobody', '', 'Explode'), g('Ok', 'ok'))], [], [],
        [to('Pair', 'pair'), to('Ok', 'ok'), to('E1', 'e1', 'Explode', '', 0.05), to('Pair', 'pair')],
        [3, 1, 9, 30])
    yield 'queue', (
        [r('A', 'a', *[note('n%d' % i, 0.05) for i in range(3)], g('Ok', 'ok', 0.2)),
         r('Ok', 'ok', note('ok')),
         r('Cancel', 'cancel', wire('OnTrigger', 'A', 'a', 'CancelPending'), note('cancel', 0.05)),
         r('K', 'k', g('Ok', 'ok', 0.1), note('k', 0.1))], [], [],
        [to('A', 'a'), to('A', 'a', 'CancelPending'), to('A', 'a'), to('Cancel', 'cancel', delay=0.05),
         to('A', 'a', delay=0.05), to('A', 'a', 'CancelPending', delay=0.05), to('K', 'k'),
         to('K', 'k', 'Kill'), to('K', 'k'), to('Ok', 'ok', 'Kill', '', 0.0333), to('Ok', 'ok', delay=0.05),
         to('A', 'a', 'Disable'), to('A', 'a'), to('A', 'a', 'Enable', '', 0.1), to('A', 'a', delay=0.1)],
        [1, 6, 2, 9, 0, 9, 2, 9, 2, 1, 9, 1, 2, 0, 30])
    yield 'gates', (
        [thing('logic_gate', 'And', (0, 9, 0), 'and', logic_type='AND', io=[
            note('and_t'), note('and_f', out='OnFalse')]),
         thing('logic_gate', 'Xor', (0, 9, 0), 'xor', logic_type='XOR', io=[
             note('xor_t'), note('xor_f', out='OnFalse')]),
         r('R1', 'r1', g('And', 'and'), g('Xor', 'xor', inp='ToggleInput')),
         r('R2', 'r2', g('And', 'and'), g('Xor', 'xor', inp='ToggleInput')),
         r('R3', 'r3', g('R1', 'r1'), g('R2', 'r2', 0.05), g('And', 'and'))], [], [],
        [to('R1', 'r1'), to('R2', 'r2'), to('And', 'and', 'Evaluate'), to('And', 'and', 'Reset'),
         to('R3', 'r3'), to('And', 'and', 'ClearInput', 'R1'), to('And', 'and', 'Evaluate'),
         to('Xor', 'xor', 'Evaluate')], [1, 1, 1, 1, 9, 1, 1, 1])
    odd = r('Odd', 'odd')
    odd['io_connections'] = [
        {'output': 'ontrigger', 'target': 'Ok', 'input': 'TRIGGER', 'parameter': '5', 'delay': 0, 'fire_once': 0},
        {'output': 'OnTrigger', 'target': 'Ok', 'input': 'Trigger'},
        {'output': 'OnTrigger', 'target': 'Ok', 'input': 'Trigger', 'delay': '0.05', 'extra': 1},
        {'output': 'OnTrigger', 'target': 'Ok', 'input': 'Trigger', 'target_id': None, 'fire_once': 1},
        {'output': ' OnTrigger', 'target': 'Ok', 'input': 'Trigger'},
        {'output': 'OnTrigger', 'target': 'Ok', 'input': ' Trigger '}]
    yield 'forms', (
        [odd, r('Ok', 'ok', note('ok'), wire('OnTrigger', 'S', 's', 'SetValue', 'ok={value}'))], [], [],
        [to('Odd', 'odd'), to('Odd', 'odd', 'Trigger', 'v'), to('Odd', 'odd', 'trigger')], [9, 9, 9])
    yield 'spawned', (
        [thing('logic_spawner', 'Sp', (900, 64, 0), 'sp', spawn_type='light', spawn_count=1, max_spawn=2,
               io=[note('spawned', out='OnSpawn'), note('full', out='OnMaxReached')]),
         r('A', 'a', wire('OnTrigger', 'Sp', 'sp', 'Spawn'), note('a'))], [], [],
        [to('A', 'a'), to('A', 'a'), to('A', 'a'), to('Sp', 'sp', 'ResetCount'), to('A', 'a'),
         to('Sp', 'sp', 'Kill'), to('A', 'a')], [2, 2, 2, 1, 2, 1, 2])


def wiring_cases():
    for name, (things, brushes, visgroups, fires, ticks) in wirings():
        wires = [wire('S%d' % i, *f) for i, f in enumerate(fires)]
        doc = level(brush('Target', *BOX, uid='t'), wires)
        doc['things'][-1:-1] = things
        doc['brushes'] += brushes
        if visgroups:
            doc['visgroups'] = visgroups
        yield {'name': 'wiring/%s' % name, 'level': doc,
               'steps': [{'out': 'S%d' % i, 'input': f[2], 'param': f[3], 'ticks': ticks[i]}
                         for i, f in enumerate(fires)]}


# -- playing: the outputs a player, a monster or a journey fires -------------

def heard(kind, record):
    """*record* with every output of its class wired back to R, at once with
    the value and a little later without."""
    record['io_connections'] = [w for output in outputs_of(kind) for w in (
        wire(output, 'R', 'r', 'Trigger', output + ':{value}'),
        wire(output, 'R', 'r', 'Trigger', '', 0.1))]
    return record


def playings():
    """``(name, things, brushes, steps, player)``; a step is ``(fire, ticks,
    play)`` with *fire* an SRC wire or None, and *ticks* a number or
    ``(output, most)``: until *output* fires."""
    def to(name, uid, inp, param='', delay=0.0, once=False):
        return (name, uid, inp, param, delay, once)

    def do(ticks=1, fire=None, **play):
        return (fire, ticks, play)

    def prop(name, pos, **props):
        return heard('prop', thing('prop', name, pos, **dict(
            dict(render_mode='billboard', sprite_path='assets/sprites/bluekey.png'), **props)))

    def body(name, pos, **props):
        return heard('prop', thing('prop_physics', name, pos, **dict(
            dict(render_mode='model', model_path='assets/models/Oil_Drum.obj', physics_enabled=True,
                 mass=20, no_collision=False, carry_enabled=True), **props)))

    def monster(name, pos, **props):
        return heard('monster', thing('monster', name, pos, **dict(
            dict(monster_type='human', health=300, damage=5, awake=True, wake_on_sight=False,
                 sprite_width=128, sprite_height=192, sight=1024, variant='variant1'), **props)))

    def node(name, pos, **props):
        return heard('path_node', thing('path_node', name, pos, **dict(dict(radius=48.0), **props)))

    door = dict(is_door=True, door_direction='up', door_distance=128, door_speed=300, open_time=0.3)
    yield ('door', [], [heard('door', brush('T', (0, 64, 80), (128, 128, 16), uid='t', door_locked=True, **door))],
           [do(9), do(2, use=1), do(5), do(2, use=1), do(2, to('T', 't', 'Unlock')), do(40, use=1), do(80),
            do(2, to('T', 't', 'Lock')), do(9, use=1), do(40, to('T', 't', 'Open')), do(20)], {})
    yield ('level_end', [heard('levelchanger', thing(
        'levelchanger', 'T', (0, 64, 90), 't', target_map='NextMap', destination_spawn='Lobby', radius=128, usable=True))], [],
           [do(9), do(3, use=1), do(9)], {})
    yield ('carry', [prop('K', (0, 80, 70), carry_enabled=True)], [],
           [do(9), do(9, use=1), do(9, mouse=[6, 0]), do(60, to('K', 'k', 'Drop')), do(4, mouse=[0, 60]),
            do(9, use=1), do(9, mouse=[-6, -20]), do(60, use=1)], {})
    yield ('carry_body', [body('B', (0, 30, 80), carry_reach=200)], [],
           [do(60), do(3, mouse=[0, 60]), do(9, use=1), do(30), do(120, use=1), do(4, mouse=[0, 60]),
            do(20, use=1), do(120, to('B', 'b', 'Drop')), do(20, use=1), do(4, mouse=[0, -60]),
            do(240, shoot=1)], {})
    yield ('pickups', [prop('H', (0, 64, 120), collect_enabled=True, collect_type='ammo', collect_value=7,
                            collect_respawns=True, collect_respawn_time=0.5),
                       prop('U', (0, 90, 560), collect_enabled=True, collect_type='key', collect_key_name='Red',
                            collect_activation='use')], [],
           [do(4), do(60, keys='W'), do(9), do(60, keys='S'), do(150, keys='W'), do(5, use=1), do(9, use=1)], {})
    yield ('barrel', [prop('D', (0, 40, 260), render_mode='model', model_path='assets/models/Oil_Drum.obj',
                           explosive=True, explosive_health=60, burn_time=1.0)], [],
           [do(9)] + [do(25, shoot=1)] * 2 + [do(('OnExplode', 600)), do(60)], {'starting_weapon': 'gun1'})
    yield ('hunted', [monster('M', (0, 96, 420))], [],
           [do(30)] + [do(25, shoot=1)] * 6 + [do(60)], {'starting_weapon': 'gun1'})
    yield ('killed', [monster('M', (0, 96, 420), health=25)], [],
           [do(9)] + [do(25, shoot=1)] * 5 + [do(30, to('M', 'm', 'Respawn')), do(25, shoot=1), do(9)],
           {'starting_weapon': 'gun1'})
    yield ('seen', [monster('M', (0, 96, 420), sight=440, triggered=False),
                    monster('F', (300, 160, -500), monster_type='flying', sight=560, sprite_height=128),
                    node('Far', (-1700, 64, -1700)), node('Near', (0, 64, 100))],
           [heard('trigger', brush('Tp', (900, 64, -900), (64, 64, 64), uid='tp', is_trigger=True))],
           [do(20), do(60, keys='S'), do(40, to('Tp', 'tp', 'Teleport', 'Far')), do(60, keys='D'),
            do(40, to('Tp', 'tp', 'Teleport', 'N1')), do(60, to('Tp', 'tp', 'Teleport', 'Near')),
            do(20, to('M', 'm', 'Disable')), do(60, to('M', 'm', 'Enable'))], {})
    yield ('dies', [monster('M', (0, 96, 220), damage=45)], [], [do(('OnPlayerDeath', 1200))], {})
    yield ('patrol', [
        monster('M', (900, 96, 900), sight=16, patrol=True, patrol_target='Q1', patrol_mode='ping_pong'),
        monster('F', (1500, 160, 900), monster_type='flying', sprite_height=128, sight=16, patrol=True,
                patrol_target='Q1', patrol_mode='loop'),
        node('Q1', (900, 64, 1100), next_node='Q2', wait_time=0.4),
        node('Q2', (1150, 64, 1100), next_node='Q3', speed=2.0), node('Q3', (1150, 64, 900), wait_time=0.1)], [],
           [do(200)] * 4 + [do(60, to('M', 'm', 'Disable')), do(60, to('M', 'm', 'Enable'))], {})
    yield ('travel', [
        node('Q1', (600, 64, 300), next_node='Q2', wait_time=0.2), node('Q2', (700, 64, 300), next_node='Q3'),
        node('Q3', (700, 164, 300)),
        heard('light', thing('light', 'L', (600, 64, 200), path_target='Q1', path_speed=300, path_start_on=True)),
        heard('logic_camera', thing('logic_camera', 'C', (500, 64, 200), path_target='Q1', speed=300))],
        [heard('mover', brush('Mv', (600, 64, 200), (64, 16, 64), uid='mv', is_mover=True, path_target='Q1',
                              start_on=True, speed=200, direction=[1, 0, 0], distance=40))],
        [do(60), do(30), do(90, to('C', 'c', 'Play')), do(60, to('C', 'c', 'Stop')), do(60, to('Mv', 'mv', 'Stop')),
         do(120, to('Mv', 'mv', 'MoveToPathNode', 'Q1')), do(60)], {})
    pair = dict(width=200, height=256, active=True)
    yield ('portals', [
        heard('portal', thing('portal', 'A', (0, 128, 160), portal_target='B', rotation=[180, 0, 0], angle=180, **pair)),
        heard('portal', thing('portal', 'B', (1000, 128, 160), portal_target='A', rotation=[0, 0, 0], **pair)),
        monster('M', (1000, 96, 900), sight=16)],
        [heard('trigger', brush('Tp', (1000, 64, 600), (400, 128, 200), uid='tp', is_trigger=True,
                                trigger_type='Multiple', trigger_action='teleport', target_node='N1'))],
        [do(9), do(60, keys='W'), do(9, to('A', 'a', 'Disable')), do(160, keys='W'), do(9)], {})
    # A runtime writes a row in the tick an input does: neither is lost.
    ride = dict(is_mover=True, start_on=True, direction=[1, 0, 0], distance=200, speed=100)
    yield ('ridden', [
        heard('portal', thing('portal', 'A', (600, 128, 300), portal_target='B', parent_mover='Mv', **pair)),
        heard('portal', thing('portal', 'B', (1000, 128, 160), portal_target='A', **pair)),
        heard('light', thing('light', 'L', (600, 90, 300), parent_mover='Mv')),
        heard('light', thing('light', 'L2', (640, 90, 300), path_target='N1', path_speed=90, path_start_on=True)),
        heard('decal', thing('decal', 'Dc', (600, 90, 320), texture='assets/decals/Arrow.png', parent_mover='Mv')),
        prop('Sp', (0, 64, 900), render_mode='model', model_path='assets/models/Oil_Drum.obj',
             rotate_enabled=True, rotate_mode='continuous', rotate_speed=90),
        body('Bd', (600, 100, 300))],
        [heard('mover', brush('Mv', (600, 64, 300), (128, 16, 128), uid='mv', **ride))],
        [do(9)] + [do(3, to(n, u, i, p)) for n, u, i, p in (
            ('B', 'b', 'Disable', ''), ('B', 'b', 'Enable', ''), ('A', 'a', 'Close', ''), ('A', 'a', 'Open', ''),
            ('B', 'b', 'Hide', ''), ('A', 'a', 'SetWidth', '64'), ('L', 'l', 'TurnOff', ''),
            ('L', 'l', 'Hide', ''), ('L', 'l', 'TurnOn', ''), ('L2', 'l2', 'TurnOff', ''), ('L2', 'l2', 'Hide', ''),
            ('L2', 'l2', 'Show', ''), ('Dc', 'dc', 'Hide', ''), ('Dc', 'dc', 'Show', ''), ('Sp', 'sp', 'Hide', ''),
            ('Sp', 'sp', 'StopRotate', ''), ('Sp', 'sp', 'Show', ''), ('Sp', 'sp', 'StartRotate', ''),
            ('Bd', 'bd', 'Hide', ''), ('Bd', 'bd', 'Show', ''), ('Bd', 'bd', 'Disable', ''),
            ('Bd', 'bd', 'Enable', ''), ('Mv', 'mv', 'Hide', ''), ('Mv', 'mv', 'Stop', ''), ('Mv', 'mv', 'Show', ''))]
        + [do(40)], {})
    # ... and what the runtime goes by is the input's word: a gate carried by
    # a mover, shut or opened as it rides, is walked at.
    for case, active, word in (('ridden_shut', True, 'Disable'), ('ridden_opened', False, 'Enable')):
        gate = dict(pair, active=active)
        yield (case, [
            heard('portal', thing('portal', 'A', (0, 128, 160), portal_target='B', parent_mover='Mv',
                                  rotation=[180.0, 0.0, 0.0], angle=180.0, **gate)),
            heard('portal', thing('portal', 'B', (1000, 128, 160), portal_target='A', rotation=[0, 0, 0], **gate))],
            [heard('mover', brush('Mv', (0, 400, 160), (128, 16, 128), uid='mv', **dict(ride, speed=5)))],
            [do(9), do(3, to('A', 'a', word)), do(90, keys='W')], {})


def playing_cases():
    for name, things, brushes, steps, player in playings():
        wires, out = [], []
        for i, (fire, ticks, play) in enumerate(steps):
            if fire:
                wires.append(wire('S%d' % i, *fire))
            out.append({'out': 'S%d' % i if fire else None, 'input': fire[2] if fire else '',
                        'param': fire[3] if fire else '', 'ticks': ticks, 'play': play})
        doc = level(brush('Target', *BOX, uid='t0'), wires)
        doc['things'][0]['properties'].update(player, angle=270)         # looking to +z
        heard('playerstart', doc['things'][0])
        doc['things'][-1:-1] = things
        doc['brushes'] += brushes
        yield {'name': 'playing/%s' % name, 'level': doc, 'steps': out}


# -- recording ---------------------------------------------------------------

KEYS = {'W': 0x57, 'S': 0x53, 'A': 0x41, 'D': 0x44}      # Qt.Key_*


def plain(value):
    """JSON-ready, or None for what is not data (a live object)."""
    try:
        return json.loads(json.dumps(value))
    except (TypeError, ValueError):
        return None


def snapshot(state):
    from editor.editor_state import _RENDERER_PRIVATE_KEYS
    world, new = {}, []
    for b in state.brushes:
        world[b['id']] = {k: plain(v) for k, v in b.items()
                          if k not in _RENDERER_PRIVATE_KEYS and k != '_io_connections'}
    for t in state.things:
        uid = t.properties['id']
        if len(uid) > 30:           # spawned in Play: a random id
            new.append([type(t).__name__, [float(v) for v in t.pos],
                        plain({k: v for k, v in t.properties.items()
                               if k not in ('_io_connections', 'id', 'name')})])
            continue
        entry = {k: plain(v) for k, v in t.properties.items() if k != '_io_connections'}
        entry['*pos'] = [float(v) for v in t.pos]
        if hasattr(t, '_runtime_data'):
            entry['*data'] = plain(t._runtime_data)
        world[uid] = entry
    return world, new


def changes(before, after):
    out = {}
    for uid, now in after.items():
        was = before.get(uid, {})
        d = {k: v for k, v in now.items() if json.dumps(was.get(k, '\0')) != json.dumps(v)}
        d.update({k: {'-': 1} for k in was if k not in now})
        if d:
            out[uid] = d
    return out


def extra(session):
    """What Play keeps beside the records."""
    from editor.io_system import get_connections
    logic, state = session.logic, session.state
    player = logic.player_runtime.player
    out = {'player': [float(v) for v in (*player.pos, *player.velocity)],
           'health': float(logic.player_runtime.player_health),
           'pending': [[round(e.fire_time, 9), e.target_name, e.input_name, e.parameter,
                        e.source_name, e.target_id, e.source_id, e.activator_id]
                       for e in logic.io_manager.pending_events],
           'fired': [[uid, i] for uid, obj in
                     [(b['id'], b) for b in state.brushes]
                     + [(t.properties['id'], t) for t in state.things]
                     for i, c in enumerate(get_connections(obj)) if c._fired],
           'gates': {k: sorted(v) for k, v in logic.io_manager.gate_inputs.items() if v},
           'commands': list(session.commands), 'levels': list(session.levels)}
    movers = logic.mover_runtime
    index = next((i for i, b in enumerate(state.brushes) if b['id'] == 't'), None)
    if index is not None:
        s = movers.door_states[index] if index in movers.door_states else None
        if s is not None:
            out['door'] = [s['state'], float(s['progress']), float(s['open_timer'])]
        s = movers.mover_states[index] if index in movers.mover_states else None
        if s is not None:
            out['mover'] = [float(s['progress']), bool(s.get('forward', True))]
        s = movers.mover_path_states[index] if index in movers.mover_path_states else None
        if s is not None:
            out['path'] = [s['current_node'], float(s['lerp_t']), [float(v) for v in s['origin']],
                           bool(s['waiting']), bool(s.get('stop_here', False))]
    cs = logic.cutscene_runtime.state
    if cs is not None:
        out['camera'] = [bool(cs.get('paused')), float(cs['speed']), cs['current_node'],
                         float(cs['lerp_t']), float(cs['elapsed']),
                         cs.get('lookat_return_remaining')]
    return out


def hear_rests(logic):
    """``PropSession._adopt`` asks every body to tell ``_on_rest``, but at Play
    start there is no physics world yet, so a physics Prop placed in the map
    never fires OnRest. Rust does as it means to; so does Python here."""
    world = logic.session_runtime.physics_world
    for prop in logic.prop_runtime.props if world is not None else ():
        body = world.get_body(prop)
        if body is not None and body.rest_callback is None:
            world.set_rest_callback(prop, logic.prop_runtime._on_rest)


def wake(entity, param, logic):
    """A Prop's Wake: Python only marks the Prop (``_physics_awake``), which
    nothing reads; Rust wakes the body, as Show does. So does Python here."""
    from editor.io_system import _wake_physics_body
    entity.properties['_physics_awake'] = True
    _wake_physics_body(logic, entity)


def play(session, case):
    window = session.window
    assert window._load_level(copy.deepcopy(case['level'])), case['name']
    session.commands, session.levels = [], []
    session.tick_index = 0
    session.start_play()
    logic, state = session.logic, session.state
    fired, tick = [], [0]
    manager = logic.io_manager
    real_fire = type(manager).fire_output
    manager.register_input_handler('prop', 'wake', wake)

    def fire(source, output, value=None, activator_entity=None):
        name = source.get('name', '') if isinstance(source, dict) else source.name
        uid = source.get('id') if isinstance(source, dict) else source.properties['id']
        fired.append([tick[0], name if len(uid) < 30 else '*', output, value])
        return real_fire(manager, source, output, value, activator_entity)
    manager.fire_output = fire
    real_queue = session.game_state.queue_console_command
    session.game_state.queue_console_command = lambda c: session.commands.append(c)
    had = logic.__dict__.get('request_level_change')
    logic.request_level_change = lambda target, spawn=None: session.levels.append([target, spawn])
    try:
        world, _new = snapshot(state)
        beside = None
        src = next(t for t in state.things if t.properties['id'] == 'src')
        for step in case['steps']:
            tick[0] = 0
            if step['out']:
                manager.fire_output(src, step['out'])
            held = step.get('play', {})
            until, most = step['ticks'] if isinstance(step['ticks'], tuple) else (None, step['ticks'])
            step['ticks'] = 0
            for n in range(most):
                tick[0] = step['ticks'] = n + 1
                hear_rests(logic)
                session.step(1, keys=tuple(KEYS[k] for k in held.get('keys', '')),
                             mouse=tuple(held.get('mouse', (0, 0))),
                             use=not n and bool(held.get('use')), shoot=not n and bool(held.get('shoot')))
                if until and any(f[2] == until for f in fired):
                    break
            if until and not any(f[2] == until for f in fired):
                print('%s: no %s' % (case['name'], until), file=sys.stderr)
            now, new = snapshot(state)
            step['fired'] = list(fired)
            fired.clear()
            step['world'] = changes(world, now)
            if new:
                step['new'] = new
            world = now
            e = extra(session)
            if e != beside:
                step['extra'] = beside = e
    finally:
        del manager.fire_output
        session.game_state.queue_console_command = real_queue
        if had is None:
            logic.__dict__.pop('request_level_change', None)
        else:
            logic.request_level_change = had
        session.stop_play()


def main():
    import time
    import numpy as np
    from PyQt5.QtWidgets import QApplication
    from tests.helpers.session import FioTestSession
    from engine.prop_runtime import PropSession
    from emit_soma_play_fixtures import rust_throw
    PropSession.throw = rust_throw          # the owner's throw, slower: see there
    app = QApplication.instance() or QApplication([])
    only = sys.argv[1:]
    session = FioTestSession(app, {'version': 5, 'brushes': [], 'things': []}, size=(160, 120))
    real_clocks = time.perf_counter, time.monotonic
    clock = [CLOCK_START]
    os.makedirs(OUT, exist_ok=True)
    step_frame = session.logic._step_frame

    def ticking(dt):
        clock[0] += 1.0 / 60.0
        return step_frame(dt)
    session.logic._step_frame = ticking
    total = 0
    for kind, variants in [*targets().items(), ('wiring', wiring_cases), ('playing', playing_cases)]:
        cases = list(variants() if callable(variants) else build_cases(kind, variants))
        if only:
            cases = [c for c in cases if any(c['name'].startswith(p) for p in only)]
        if not cases:
            continue
        for case in cases:
            clock[0] = CLOCK_START
            time.perf_counter = time.monotonic = lambda: clock[0]
            random.seed(1234)
            np.random.seed(1234)
            try:
                play(session, case)
            finally:
                time.perf_counter, time.monotonic = real_clocks
            total += len(case['steps'])
        if not only or only == [kind + '/']:
            with open(os.path.join(OUT, kind + '.json'), 'w', encoding='utf-8', newline='\n') as f:
                json.dump({'class': kind, 'cases': cases}, f, separators=(',', ':'), ensure_ascii=False)
                f.write('\n')
        else:
            json.dump({'class': kind, 'cases': cases}, sys.stdout, indent=1)
        print('%s: %d sessions' % (kind, len(cases)), file=sys.stderr)
    print('%d inputs fired' % total, file=sys.stderr)


if __name__ == '__main__':
    main()
    sys.stdout.flush()
    os._exit(0)
