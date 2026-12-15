"""Writes fio-rs/diff/demo/physics_demo.json: a map for watching Soma --
balls rolling down a ramp into a pyramid of drums, drums dropped from
height, a tall stack, drums on their sides, and explosive barrels set off
by a timer in a chain.

Run: python3 fio-rs/diff/demo/make_physics_demo.py
"""
import json
import math
import os
import uuid

HERE = os.path.dirname(os.path.abspath(__file__))
NS = uuid.UUID('6f1c2a6e-0000-5000-8000-00000000f10d')


def uid(name):
    return str(uuid.uuid5(NS, name))


TEX = 'Dev/256.jpg'
textures = {f: TEX for f in ('east', 'west', 'top', 'down', 'north', 'south')}


def box(name, pos, size, tex='Dev/512.jpg'):
    return {'id': uid(name), 'name': name, 'pos': pos, 'size': size,
            'textures': {f: tex for f in textures}, 'is_trigger': False}


def ramp(name, x0, x1, top, z0, z1):
    """A wedge high at x0 (y = top), down to y 0 at x1 (> x0)."""
    run, rise = x1 - x0, top
    norm = math.hypot(run, rise)
    n = [rise / norm, run / norm, 0.0]
    d = n[0] * x1
    planes = [
        {'n': [1.0, 0.0, 0.0], 'd': float(x1), 'texture': TEX, 'face': 'east'},
        {'n': [-1.0, 0.0, 0.0], 'd': float(-x0), 'texture': TEX, 'face': 'west'},
        {'n': [0.0, 1.0, 0.0], 'd': float(top), 'texture': TEX, 'face': 'top'},
        {'n': [0.0, -1.0, 0.0], 'd': 0.0, 'texture': TEX, 'face': 'down'},
        {'n': [0.0, 0.0, 1.0], 'd': float(z1), 'texture': TEX, 'face': 'north'},
        {'n': [0.0, 0.0, -1.0], 'd': float(-z0), 'texture': TEX, 'face': 'south'},
        {'n': n, 'd': d, 'texture': TEX, 'uv_scale': [0.0078125, 0.0078125]},
    ]
    return {'id': uid(name), 'name': name, 'pos': [(x0 + x1) / 2, top / 2, (z0 + z1) / 2],
            'size': [x1 - x0, top, z1 - z0], 'textures': dict(textures),
            'geometry': {'planes': planes}, 'is_trigger': False}


def physics(name, model, pos, rotation=(0, 0, 0), **extra):
    props = {
        'type': 'prop_physics', 'name': name, 'id': uid(name), 'io_enabled': True,
        'model_path': model, 'render_mode': 'model', 'carry_enabled': True,
        'drop_velocity': 0.0, 'drop_angular_velocity': [0.0, 0.0, 0.0],
        'collect_enabled': False, 'mass': 20.0, 'collision_size': [0.0, 0.0, 0.0],
        'physics_enabled': True, 'no_collision': False, 'collision_shape': 'simple',
        'gravity': True, 'friction': 0.55, 'linear_damping': 0.08,
        'angular_damping': 0.12, 'disabled': False, 'rotation': list(rotation),
        'scale': [1.0, 1.0, 1.0], 'bounciness': 0.3,
    }
    if 'Oil_Drum' in model:
        props['topples'] = True
    if model.endswith('ball.obj'):
        props['bounciness'] = 0.5
    props.update(extra)
    return {'type': 'prop_physics', 'pos': list(pos), 'properties': props, 'io_connections': []}


EXPLOSIVE = {
    'explosive': True, 'explosive_health': 20, 'explosion_damage': 0,
    'explosion_radius': 320.0, 'explosion_force': 520.0, 'explosion_shake': 0.0,
    'burn_time': 2.5, 'fuse': 'fixed', 'wreck': 'husk', 'husk_time': 30.0,
    'debris': 6, 'scorch': True,
}
RED = 'assets/models/Oil_Drum.obj'
GREY = 'assets/models/Oil_Drum_Grey.obj'
BALL = 'assets/models/ball.obj'

brushes = [
    box('floor', [0.0, -16.0, 0.0], [3200.0, 32.0, 3200.0]),
    box('back_wall', [0.0, 160.0, 900.0], [2400.0, 320.0, 32.0]),
    ramp('ramp', -760.0, -160.0, 260.0, -140.0, 140.0),
    box('ramp_rail_n', [-460.0, 150.0, 156.0], [600.0, 300.0, 32.0]),
    box('ramp_rail_s', [-460.0, 150.0, -156.0], [600.0, 300.0, 32.0]),
]

things = [{
    'type': 'playerstart', 'pos': [60.0, 40.0, -1150.0],
    'properties': {'type': 'playerstart', 'name': 'PlayerStart', 'primary': True,
                   'angle': 0, 'id': uid('PlayerStart')}, 'io_connections': []}]

for name, pos, intensity in (('key', [-200.0, 700.0, -500.0], 1.6),
                             ('fill', [500.0, 420.0, 300.0], 1.0)):
    things.append({'type': 'light', 'pos': pos, 'properties': {
        'type': 'light', 'name': name, 'id': uid(name), 'intensity': intensity,
        'radius': 2600.0, 'colour': [255, 244, 228], 'state': 'on', 'io_enabled': True,
        'casts_shadows': False}, 'io_connections': []})

# Balls at the top of the ramp, a little apart so they arrive one by one.
for i, (x, z) in enumerate(((-720, -70), (-700, 60), (-660, 0), (-730, 10))):
    things.append(physics('ball%d' % i, BALL, [x, 290.0 + 40 * i, z]))

# A pyramid of upright drums at the foot of the ramp: 3, 2, 1.
step, h = 47.0, 65.5
row = 0
for layer, count in enumerate((3, 2, 1)):
    for k in range(count):
        z = (k - (count - 1) / 2) * step
        things.append(physics('pyr%d' % row, GREY if layer % 2 else RED,
                              [40.0, layer * h, z]))
        row += 1

# A tall stack of four drums to topple.
for k in range(4):
    things.append(physics('stack%d' % k, RED if k % 2 else GREY, [420.0, k * h, -40.0]))

# Drums lying on their sides, and two dropped from height, turned.
things.append(physics('side0', GREY, [260.0, 23.0, 260.0], rotation=(90, 0, 0)))
things.append(physics('side1', RED, [330.0, 23.0, 300.0], rotation=(90, 30, 0)))
things.append(physics('drop0', RED, [180.0, 520.0, 120.0], rotation=(20, 0, 35)))
things.append(physics('drop1', GREY, [230.0, 700.0, 60.0], rotation=(60, 10, 0)))

# Explosive barrels: a timer sets the first off, its blast chains to the next.
things.append(physics('bomb0', RED, [300.0, 0.0, 110.0], **EXPLOSIVE))
things.append(physics('bomb1', RED, [520.0, 0.0, 60.0], **EXPLOSIVE))
things.append({
    'type': 'logic_timer', 'pos': [0.0, 40.0, -600.0],
    'properties': {'type': 'logic_timer', 'name': 'boom_timer', 'id': uid('boom_timer'),
                   'interval': 5.0, 'timer_enabled': True, 'start_on': True,
                   'one_shot': True, 'io_enabled': True, 'show_on_screen': False,
                   'screen_text': ''},
    'io_connections': [{'output': 'OnTimer', 'target': 'bomb0', 'input': 'Explode',
                        'parameter': '', 'delay': 0, 'fire_once': True,
                        'target_id': uid('bomb0')}]})

level = {'version': 5, 'mass_unit': 'kg', 'brushes': brushes, 'things': things}
with open(os.path.join(HERE, 'physics_demo.json'), 'w') as f:
    json.dump(level, f, indent=1)
print('physics_demo.json:', len(brushes), 'brushes,', len(things), 'things')
