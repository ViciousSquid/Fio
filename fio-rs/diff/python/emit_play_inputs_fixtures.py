"""Emit the Play input fixtures for fio-diff: scripted Play sessions of what
the entities' inputs do and what moves by itself -- lights and decals carried
by movers (``engine/logic_parenting.py``), lights on paths
(``engine/light_paths.py``), Props that Rotate, are collected, brought back,
put down and fall (``engine/prop_runtime.py``), Effect, Shake and decal inputs
(``editor/io_handlers.py``) and the dolly zoom (``engine/dolly_zoom.py``).

Run from the Python Fio repository root:

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \\
        python fio-rs/diff/python/emit_play_inputs_fixtures.py [name ...]

Writes, under ``fio-rs/diff/fixtures/play_inputs/``, ``maps/<name>.json`` (the
level) and ``<name>.json``: ``frames``, one per tick, each ``{"t", "in",
"do"?, "set", "out"?}``. ``set`` holds the values that are not what they were
the tick before (all of them on tick 0): ``<thing>.pos``, ``<thing>.<key>``
for the settings in ``WATCH``, ``rot.<thing>`` (a Rotate's progress), ``path``
(the lights' journeys, as a saved game keeps them), ``player``, ``health``,
``held``, ``collected``, ``dolly``, ``shakes``, ``marks`` (the bullet marks),
``hurt`` (the explosive Props' damage), ``fx.<thing>`` (an Effect's
row). ``out`` lists the outputs fired in the tick and by what is done after
it (``do``), in order.

The clock is pinned to the Rust session's as in ``emit_explosion_fixtures``. Physics
Props placed in the map fire OnRest, which Python forgets (PARITY.md).
"""
import json
import math
import os
import random
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
OUT = os.path.normpath(os.path.join(HERE, '..', 'fixtures', 'play_inputs'))
CLOCK_START = 1024.0
TICK = 1.0 / 60.0

WATCH = ('rotation', 'yaw', 'pitch', 'roll', 'hidden', 'disabled',
         'collect_collected', 'collect_value', 'effect_type', 'preview', 'width',
         'height', 'fire_texture', 'orb_texture', 'custom_gif', 'custom_loop',
         'emitter', 'text', 'text_colour', 'font', 'tint', 'state')


def _make(cls, name, pos, **props):
    from tests.helpers.worlds import make_thing
    props.setdefault('io_enabled', True)
    return make_thing(cls, name, pos, **props)


def scenarios():
    """``(name, brushes, things, ticks, script)``. *script*: tick -> actions
    done after it (``('input', target, input, parameter)``, ``('gravity',
    units)``: the physics' own gravity), ``'keys'`` -> [(first, last, keys)],
    ``'mouse'`` -> [(first, last, dx, dy)], ``'use'`` -> ticks, ``'setup'`` ->
    [(thing, setting, value)] written once the level is loaded (a level cannot
    hold a prop_physics whose physics is off)."""
    from editor.things import Decal, Light, Monster, PathNode, PlayerStart, Shake
    from engine.effect_entity import Effect
    from engine.prop_entity import Prop, prop_physics
    from tests.helpers.worlds import box_brush, room
    out = []

    # Lights and decals carried by a lift and by a wheel that spins.
    lift = dict(is_mover=True, start_on=True, speed=96.0, distance=160.0,
                direction=[0, 1, 0], io_enabled=True)
    wheel = dict(is_mover=True, start_on=True, rotate=True, rot_axis=[0, 0, 1],
                 speed=90.0, distance=0.0, io_enabled=True)
    out.append(('parented', room(size=1600.0) + [
        box_brush('lift', (300, 16, 0), (128, 32, 128), **lift),
        box_brush('wheel', (-300, 96, 0), (128, 128, 16), **wheel),
        box_brush('tilted', (0, 96, 400), (128, 32, 64), is_mover=True, start_on=True,
                  rotate=True, rot_axis=[0.3, 0.8, -0.4], speed=70.0, distance=0.0),
    ], [
        _make(PlayerStart, 'spawn', (0.0, 40.0, 0.0)),
        _make(Light, 'on_lift', (320.0, 80.0, 10.0), parent_mover='lift'),
        _make(Light, 'given', (300.0, 90.0, 0.0), parent_mover='lift',
              parent_offset=[8.0, 24.0, -4.0]),
        _make(Light, 'on_wheel', (-260.0, 96.0, 0.0), parent_mover='wheel'),
        _make(Light, 'lost', (0.0, 90.0, 0.0), parent_mover='nowhere'),
        _make(Decal, 'sign', (300.0, 60.0, -64.0), parent_mover='lift', yaw=-90.0, pitch=0.0),
        _make(Decal, 'spoke', (-260.0, 96.0, -8.0), parent_mover='wheel', yaw=90.0,
              pitch=0.0, roll=0.0),
        _make(Decal, 'askew', (20.0, 112.0, 410.0), parent_mover='tilted', yaw=35.0,
              pitch=-50.0, roll=20.0),
    ], 200, {60: [('input', 'wheel', 'Toggle', '')], 90: [('input', 'wheel', 'Toggle', '')],
             110: [('input', 'lift', 'Reverse', '')]}))

    # Lights on paths: a loop with waits and speeds, one that ends, one that
    # waits to be started, one standing on its node.
    out.append(('light_paths', room(size=1600.0), [
        _make(PlayerStart, 'spawn', (0.0, 40.0, 0.0)),
        _make(PathNode, 'a', (200.0, 100.0, 0.0), next_node='b', wait_time=0.2),
        _make(PathNode, 'b', (200.0, 140.0, 90.0), next_node='c', speed=2.0),
        _make(PathNode, 'c', (120.0, 60.0, 90.0), next_node='a'),
        _make(PathNode, 'd', (-200.0, 100.0, 30.0), next_node='e', speed=0.5),
        _make(PathNode, 'e', (-203.0, 101.0, 33.0), next_node='f'),
        _make(PathNode, 'f', (-220.0, 101.0, 33.0), next_node=''),
        _make(Light, 'loop', (150.0, 90.0, -50.0), path_target='a', path_speed=130.0),
        _make(Light, 'ends', (-180.0, 100.0, 0.0), path_target='d', path_speed=200.0),
        _make(Light, 'waits', (0.0, 100.0, 300.0), path_target='c', path_start_on=False,
              path_speed=90.0),
        _make(Light, 'stands', (200.0, 100.0, 0.0), path_target='a'),
        _make(Light, 'lost', (0.0, 90.0, 0.0), path_target='nowhere'),
    ], 300, {20: [('input', 'loop', 'StopPath', '')],
             35: [('input', 'loop', 'StartPath', ''), ('input', 'waits', 'TogglePath', '')],
             80: [('input', 'waits', 'TogglePath', ''), ('input', 'lost', 'StartPath', '')],
             95: [('input', 'waits', 'TogglePath', '')],
             200: [('input', 'ends', 'StartPath', '')],
             230: [('input', 'ends', 'TogglePath', '')]}))

    # Rotating models under every input.
    def turning(name, x, **props):
        return _make(Prop, name, (x, 40.0, 200.0), render_mode='model',
                     model_path='Oil_Drum.obj', no_collision=True, rotate_enabled=True,
                     **props)
    script = {}
    for tick, name, inputs in (
            (5, 'on', 'StopRotate'), (30, 'off', 'StartRotate'), (31, 'off', 'StartRotate'),
            (60, 'on', 'ToggleRotate'), (70, 'on', 'ReverseRotate'),
            (90, 'on', 'SetRotateSpeed:200'), (120, 'on', 'ToggleRotate'),
            (100, 'swing', 'StopRotate'), (180, 'swing', 'StartRotate'),
            (190, 'swing', 'ReverseRotate'), (15, 'turn', 'StartRotate'),
            (40, 'turn', 'ReverseRotate'), (120, 'turn', 'ReverseRotate'),
            (200, 'turn', 'StopRotate'), (210, 'plain', 'StartRotate'),
            (150, 'on', 'SetRotateSpeed:fast')):
        kind, _, value = inputs.partition(':')
        script.setdefault(tick, []).append(('input', name, kind, value))
    out.append(('rotates', room(size=1600.0), [
        _make(PlayerStart, 'spawn', (0.0, 40.0, -200.0)),
        turning('on', -200.0, rotate_autostart=True, rotate_speed=90.0),
        turning('off', 0.0, rotate_speed=60.0, rotate_axis='x', rotate_ease=0.5),
        turning('swing', 200.0, rotate_mode='Swing', rotate_autostart=True,
                rotate_angle=40.0, rotate_speed=120.0),
        turning('turn', 400.0, rotate_mode='Turn', rotate_angle=70.0, rotate_speed=90.0),
        _make(Prop, 'plain', (500.0, 40.0, 200.0), render_mode='model',
              model_path='Oil_Drum.obj', no_collision=True),
    ], 280, script))

    # Props collected and brought back by inputs, switched off and on, told
    # their value, one out of the hands by its Drop input.
    def pickup(name, pos, **props):
        settings = dict(collect_enabled=True, collect_type='health', collect_value=10,
                        physics_enabled=False, carry_enabled=False)
        settings.update(props)
        return _make(prop_physics, name, pos, **settings)
    out.append(('collects', room(size=1600.0), [
        _make(PlayerStart, 'spawn', (0.0, 40.0, 0.0), health=40),
        pickup('potion', (300.0, 40.0, 0.0)),
        pickup('comes_back', (300.0, 40.0, 100.0), collect_respawns=True,
               collect_respawn_time=0.5),
        pickup('key', (300.0, 40.0, 200.0), collect_type='key', collect_key_name='red'),
        pickup('off', (300.0, 40.0, 300.0), disabled=True),
        pickup('not_one', (300.0, 40.0, 400.0), collect_enabled=False),
        pickup('box', (-60.0, 60.0, 0.0), collect_enabled=False, carry_enabled=True,
               no_collision=True),
    ], 200, {5: [('input', 'potion', 'SetValue', '35'), ('input', 'key', 'SetValue', 'x')],
             8: [('input', 'potion', 'Collect', ''), ('input', 'off', 'Collect', '')],
             10: [('input', 'potion', 'Collect', ''), ('input', 'comes_back', 'Collect', ''),
                  ('input', 'not_one', 'Collect', '')],
             15: [('input', 'potion', 'Respawn', ''), ('input', 'key', 'Collect', '')],
             20: [('input', 'potion', 'Disable', ''), ('input', 'off', 'Enable', '')],
             22: [('input', 'potion', 'Collect', ''), ('input', 'off', 'Collect', '')],
             'use': (60,), 'setup': [('box', 'physics_enabled', False)],
             90: [('input', 'box', 'Drop', '')]}))

    # Effect, Shake and decal inputs.
    out.append(('looks', room(size=1600.0), [
        _make(PlayerStart, 'spawn', (0.0, 40.0, 0.0)),
        _make(Effect, 'fx', (200.0, 60.0, 0.0), effect_type='FIRE'),
        _make(Effect, 'gif', (200.0, 60.0, 90.0), effect_type='CUSTOM'),
        _make(Shake, 'quake', (0.0, 60.0, 90.0), intensity=0.4, duration=0.5),
        _make(Shake, 'still', (0.0, 60.0, 190.0), disabled=True),
        _make(Decal, 'words', (0.0, 60.0, 300.0), text='hello'),
    ], 90, {4: [('input', 'fx', 'SetType', ' orb '), ('input', 'fx', 'SetType', 'ORB'),
                ('input', 'fx', 'SetType', 'ghost')],
            8: [('input', 'fx', 'SetFireTexture', '3'), ('input', 'fx', 'SetOrbTexture', '5'),
                ('input', 'fx', 'SetOrbTexture', '9')],
            12: [('input', 'fx', 'SetType', 'particles'), ('input', 'fx', 'SetEmitter', 'steam'),
                 ('input', 'fx', 'SetEmitter', 'steam'), ('input', 'fx', 'SetEmitter', 'soot')],
            16: [('input', 'gif', 'SetCustomGif', ' assets\\effects\\..\\x//y.gif '),
                 ('input', 'gif', 'SetLoop', 'no'), ('input', 'gif', 'SetLoop', 'maybe')],
            20: [('input', 'fx', 'SetType', 'explosion')],
            24: [('input', 'quake', 'Shake', ''), ('input', 'still', 'Shake', ''),
                 ('input', 'quake', 'Shake', '0.9'), ('input', 'quake', 'Shake', '7'),
                 ('input', 'quake', 'Shake', 'hard')],
            40: [('input', 'quake', 'Stop', '')],
            50: [('input', 'words', 'SetTint', '255,128,0'), ('input', 'words', 'SetTextColor', 'red'),
                 ('input', 'words', 'SetFont', 'nonesuch'), ('input', 'words', 'SetText', 'bye')],
            55: [('input', 'words', 'SetTint', '#336699'),
                 ('input', 'words', 'SetTextColor', '#12AbCd'),
                 ('input', 'words', 'SetFont', '')],
            60: [('input', 'words', 'SetTint', 'puce'), ('input', 'words', 'SetTextColor', '')]}))

    # Dolly zooms: along a corridor (its walk direction found), looking
    # away and back, out at the far end; then one with a set direction and
    # quick settings the player goes back through the wrong way.
    def zoom(name, x, wide, **props):
        return box_brush(name, (x, 64, 0), (wide, 128, 400), is_trigger=True,
                         dolly_zoom=True, trigger_type='Multiple', io_enabled=True, **props)
    out.append(('dolly', room(size=1600.0) + [
        zoom('long', -200, 300, dolly_strength=1.5),
        zoom('short', -560, 160, dolly_direction='west', dolly_strength=3.0,
             dolly_max_fov=150.0, dolly_ease_in=0.0, dolly_return_time=0.2),
        box_brush('end', (-740, 64, 0), (40, 128, 200)),
    ], [
        _make(PlayerStart, 'spawn', (0.0, 40.0, 0.0)),
    ], 330, {'keys': [(5, 170, 'W'), (175, 300, 'S')],
             'mouse': [(30, 40, 60.0, 0.0), (50, 60, -60.0, 0.0)]}))

    # Props put down in gravity volumes: falling along east and up, drifting
    # in zero-g, by a fifth, and by the physics' own gravity as it is changed.
    def chamber(name, x, way, strength):
        return box_brush(name, (x, 128, 0), (300, 256, 600), is_gravity_volume=True,
                         gravity_direction=way, gravity_strength=strength,
                         gravity_blend_time=0.0, gravity_affects_player=False, io_enabled=True)
    for name, way, strength in (('east', 'east', 1.0), ('up', 'up', 0.6),
                                ('float', 'up', 1.0), ('light', 'down', 0.2)):
        script = {'use': (20, 60), 'setup': [('box', 'physics_enabled', False)]}
        if name == 'float':
            script[75] = [('input', 'zone', 'SetStrength', '0')]
            script[180] = [('input', 'zone', 'SetStrength', '1')]
        if name == 'light':
            script[70] = [('gravity', -1600.0)]
        out.append(('fall_' + name, room(size=1600.0) + [
            box_brush('shelf', (60, 128, 0), (4, 256, 600)),
            chamber('zone', 0, way, strength)], [
            _make(PlayerStart, 'spawn', (0.0, 40.0, 100.0)),
            # (Its own collision would stay where it was: it has none.)
            pickup('box', (-60.0, 60.0, 100.0), collect_enabled=False, carry_enabled=True,
                   no_collision=True),
        ] + ([_make(Prop, 'post', (-56.0, 0.0, 100.0), render_mode='model',
                    model_path='Oil_Drum.obj', no_collision=False)] if name == 'light' else []),
            260, script))
    # Bodies dropped on Props that collide as their Mesh or Simplified
    # triangles: standing still, turning, carried by a lift; and on a curve.
    def solid(name, pos, model, shape, **props):
        return _make(Prop, name, pos, render_mode='model', model_path=model,
                     no_collision=False, collision_shape=shape, **props)

    def crate(name, pos, **props):
        settings = dict(physics_enabled=True, carry_enabled=False, collect_enabled=False,
                        no_collision=False, render_mode='model',
                        model_path='Oil_Drum.obj', scale=[0.5, 0.5, 0.5])
        settings.update(props)
        return _make(prop_physics, name, pos, **settings)
    out.append(('stands_on_meshes', room(size=1600.0) + [
        dict(box_brush('lift', (0, 16, 500), (160, 32, 160), **lift), brush_group='g1'),
    ], [
        _make(PlayerStart, 'spawn', (0.0, 40.0, -400.0)),
        solid('table', (0.0, 0.0, 0.0), 'Coffee_Table.obj', 'mesh', scale=[2.0, 2.0, 2.0]),
        solid('sofa', (-300.0, 0.0, 0.0), '1970s/breakroom/Sofa_Lime_70s.obj', 'simple'),
        solid('wheel', (300.0, 40.0, 0.0), 'Coffee_Table.obj', 'mesh', scale=[2.0, 2.0, 2.0],
              rotate_enabled=True, rotate_autostart=True, rotate_speed=30.0, rotate_axis='y'),
        dict_group(solid('riding', (0.0, 32.0, 500.0), 'Coffee_Table.obj', 'mesh'), 'g1'),
        crate('on_table', (5.0, 160.0, 3.0)),
        crate('on_sofa', (-290.0, 160.0, -4.0)),
        crate('on_wheel', (320.0, 200.0, 10.0)),
        crate('on_riding', (4.0, 180.0, 505.0)),
    ], 240, {}))

    # A monster whose sight of the player a Mesh Prop, then a crate, stops:
    # it sees him when he has walked past; and shots that scenery Props
    # stop.
    out.append(('behind_props', room(size=1600.0), [
        _make(PlayerStart, 'spawn', (300.0, 40.0, 0.0), starting_weapon='gun1'),
        solid('screen', (0.0, 0.0, 0.0), '1970s/Reception_Desk_70s.obj', 'mesh',
              scale=[2.0, 6.0, 2.0], rotation=[0.0, 90.0, 0.0]),
        solid('cabinet', (150.0, 0.0, 0.0), '1970s/Filing_Cabinet_70s.obj', 'aabb',
              scale=[2.0, 2.0, 2.0]),
        _make(Monster, 'guard', (-300.0, 64.0, 0.0), yaw=0.0),
    ], 260, {'shoot': (10, 60, 150), 'keys': [(65, 140, 'A'), (155, 200, 'W')]}))

    # Barrels that fall and barrels hit: hurt by how hard they knock.
    def barrel(name, pos, **props):
        settings = dict(explosive=True, explosive_health=20.0, burn_time=0.6, scale=1.0,
                        explosion_shake=0.0)
        settings.update(props)
        return crate(name, pos, **settings)
    out.append(('impacts', room(size=1600.0, height=2400.0), [
        _make(PlayerStart, 'spawn', (0.0, 40.0, -700.0)),
        barrel('low', (0.0, 120.0, 0.0)),
        barrel('half', (-400.0, 300.0, 500.0)),
        barrel('lit', (-400.0, 420.0, -400.0)),
        barrel('high', (400.0, 700.0, 0.0)),
        barrel('sturdy', (400.0, 1200.0, 500.0), explosive_health=400.0),
        barrel('proof', (0.0, 900.0, 500.0), impact_damage=False),
        barrel('under', (-400.0, 0.0, 0.0)),
        crate('weight', (-400.0, 1400.0, 2.0), scale=[1.0, 1.0, 1.0], mass=200.0),
    ], 260, {}))
    return out


def dict_group(thing, group):
    thing.properties['brush_group'] = group
    return thing


# -- recording --------------------------------------------------------------


def _plain(v):
    if isinstance(v, bool) or v is None or isinstance(v, (int, str)):
        return v
    if isinstance(v, (list, tuple)):
        return [_plain(x) for x in v]
    if isinstance(v, dict):
        return {k: _plain(x) for k, x in v.items()}
    v = float(v)
    assert math.isfinite(v)
    return v


def _name(thing):
    if isinstance(thing, dict):
        return thing.get('name', '')
    return thing.properties.get('name', '')


def _state(session):
    logic = session.logic
    out = {}
    for thing in logic.editor_state.things:
        name = _name(thing)
        out[name + '.pos'] = _plain([float(v) for v in thing.pos])
        for key in WATCH:
            if key in thing.properties:
                out[name + '.' + key] = _plain(thing.properties[key])
    props = logic.prop_runtime
    for prop, motion in props.rotations.values():
        out['rot.' + _name(prop)] = _plain([
            motion.angle, motion.velocity, motion.amount, motion.phase, motion.turned,
            motion.direction, motion.speed, motion.running])
    out['path'] = _plain(logic.light_path_runtime.snapshot())
    player = logic.player_runtime.player
    out['player'] = _plain([float(player.pos.x), float(player.pos.y), float(player.pos.z),
                            float(player.angle), float(player.pitch)])
    out['health'] = float(logic.player_runtime.player_health)
    out['held'] = _name(props.held) if props.held is not None else None
    out['collected'] = sorted(_name(p) for p in props.props if id(p) in props.collected_ids)
    out['keys'] = sorted(str(k) for k in logic.player_runtime.collected_keys)
    out['dolly'] = float(logic.trigger_runtime.dolly.extra)
    out['marks'] = [_plain([float(v) for v in m['pos']])
                    for m in logic.combat_runtime.bullet_marks]
    blasts = logic.explosion_runtime
    named = {id(t): _name(t) for t in logic.editor_state.things}
    out['hurt'] = {named[k]: float(v) for k, v in blasts.damage_taken.items() if k in named}
    out['shakes'] = _plain(logic.shake_runtime.shakes)
    store = logic.session_runtime.effect_store
    for thing in logic.editor_state.things:
        index = store.index_of(thing)
        if index >= 0:
            out['fx.' + _name(thing)] = [
                int(store.family_id[index]), float(store.spawn_time[index]),
                float(store.phase[index]), float(store.lifetime[index]),
                bool(store.active[index])]
    return out


def hear_rests(logic):
    """As ``emit_io_table_fixtures.hear_rests``: a physics Prop placed in the
    map fires OnRest, as Python means it to and Rust does."""
    world = logic.session_runtime.physics_world
    for prop in logic.prop_runtime.props if world is not None else ():
        body = world.get_body(prop)
        if body is not None and body.rest_callback is None:
            world.set_rest_callback(prop, logic.prop_runtime._on_rest)


def run(app, name, level, ticks, script):
    import time
    import numpy as np
    from PyQt5.QtCore import Qt
    from tests.helpers.session import FioTestSession
    qt = {'W': Qt.Key_W, 'S': Qt.Key_S, 'A': Qt.Key_A, 'D': Qt.Key_D}
    session = FioTestSession(app, level, size=(160, 120))
    real_clocks = time.perf_counter, time.monotonic
    clock = [CLOCK_START]
    frames = []
    outputs = []
    before = {}

    def changes():
        nonlocal before
        now = _state(session)
        out = {k: v for k, v in now.items() if k not in before or before[k] != v}
        for gone in before.keys() - now.keys():
            out[gone] = {'gone': True}
        before = now
        return out

    try:
        time.perf_counter = time.monotonic = lambda: clock[0]
        for thing, key, value in script.get('setup', ()):
            for t in session.logic.editor_state.things:
                if _name(t) == thing:
                    t.properties[key] = value
        session.publish()
        random.seed(1234)
        np.random.seed(1234)
        session.start_play()
        logic = session.logic
        io = logic.io_manager
        fire_output = io.fire_output

        def output(source, out_name, value=None, activator_entity=None):
            outputs.append([_name(source), out_name, value])
            return fire_output(source, out_name, value=value, activator_entity=activator_entity)
        io.fire_output = output

        frames.append({'t': 0, 'set': changes()})
        for tick in range(1, ticks + 1):
            clock[0] += TICK
            keys = ''.join(k for a, b, k in script.get('keys', ()) if a <= tick <= b)
            mouse = (0.0, 0.0)
            for a, b, dx, dy in script.get('mouse', ()):
                if a <= tick <= b:
                    mouse = (dx, dy)
            use = tick in script.get('use', ())
            shoot = tick in script.get('shoot', ())
            hear_rests(logic)
            session.step(1, keys=[qt[k] for k in keys], mouse=mouse, use=use, shoot=shoot)
            frame = {'t': tick, 'in': {'keys': keys, 'mouse': list(mouse),
                                       'shoot': shoot, 'use': use}}
            done = script.get(tick, ())
            for action in done:
                if action[0] == 'input':
                    io._execute_input(action[1], action[2], action[3], 'console')
                elif action[0] == 'gravity':
                    logic.session_runtime.physics_world.gravity = action[1]
            if done:
                frame['do'] = [list(a) for a in done]
            frame['set'] = changes()
            if outputs:
                frame['out'] = list(outputs)
                outputs.clear()
            frames.append(frame)
    finally:
        time.perf_counter, time.monotonic = real_clocks
        try:
            session.close()
        except AssertionError:
            pass
    return {'map': level, 'name': name, 'ticks': ticks,
            'setup': [list(a) for a in script.get('setup', ())], 'frames': frames}


def main():
    os.chdir(REPO)
    sys.path.insert(0, REPO)
    from PyQt5.QtWidgets import QApplication
    from tests.helpers.worlds import level_data
    app = QApplication.instance() or QApplication([])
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
        fired = [o for f in result['frames'] for o in f.get('out', ())]
        print('%-14s %4d ticks  %d outputs: %s' % (
            name, ticks, len(fired), ' '.join('%s.%s' % (a, b) for a, b, _ in fired[:24])))
    return 0


if __name__ == '__main__':
    code = main()
    sys.stdout.flush()
    os._exit(code)
