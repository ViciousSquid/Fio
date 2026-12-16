"""Write cardboard_demo.json: cardboard box brushes (physics, AABB) on a floor.

    python3 fio-rs/diff/demo/make_cardboard_demo.py

The boxes use the cardboard textures (fio-rs/tools/make_cardboard_textures.py):
Cardboard_Side on the long (z-facing) sides, Cardboard_End on the x-facing
ends, Cardboard_Top on top and plain Cardboard underneath, each fitted to
its face.
"""
import json
import os
import uuid

HERE = os.path.dirname(os.path.abspath(__file__))
NS = uuid.UUID('0c7b0c7b-0000-4000-8000-000000000042')


def uid(name):
    return str(uuid.uuid5(NS, name))


def wall(name, pos, size, tex):
    return {'id': uid(name), 'name': name, 'pos': pos, 'size': size,
            'textures': {k: tex for k in ('east', 'west', 'top', 'down', 'north', 'south')}}


def box(name, x, y, z, sx, sy, sz, mass_density=0.15):
    return {'id': uid(name), 'name': name, 'pos': [x, y + sy / 2, z], 'size': [sx, sy, sz],
            'textures': {'east': 'Cardboard_End.png', 'west': 'Cardboard_End.png',
                         'north': 'Cardboard_Side.png', 'south': 'Cardboard_Side.png',
                         'top': 'Cardboard_Top.png', 'down': 'Cardboard.png'},
            'is_physics': True, 'physics_density': mass_density, 'physics_collision': 'aabb',
            'physics_solid': True, 'physics_gravity': True, 'physics_friction': 0.7,
            'physics_bounciness': 0.05, 'physics_linear_damping': 0.08,
            'physics_angular_damping': 0.12, 'physics_rolls': False, 'physics_topples': True}


brushes = [
    wall('floor', [0.0, -16.0, 0.0], [1600.0, 32.0, 1600.0], 'Stone_09-512x512.png'),
    wall('back', [0.0, 256.0, -400.0], [1600.0, 512.0, 32.0], 'Tile_03-512x512.png'),
    wall('side', [-500.0, 256.0, 0.0], [32.0, 512.0, 800.0], 'Tile_03-512x512.png'),
]
# A pallet-ish stack against the back wall, a small pile, a lone box.
brushes += [
    box('stack_a', -200, 0, -300, 96, 64, 72),
    box('stack_b', -100, 0, -300, 96, 64, 72),
    box('stack_c', -150, 64, -300, 96, 64, 72),
    box('stack_d', -150, 128, -296, 64, 48, 48),
    box('pile_a', 120, 0, -260, 64, 48, 56),
    box('pile_b', 196, 0, -250, 48, 40, 40),
    box('pile_c', 150, 48, -262, 48, 40, 40),
    box('long', 40, 0, -60, 128, 40, 48),
    box('cube', -60, 0, 40, 48, 48, 48),
]
lights = [
    {'type': 'light', 'pos': [150.0, 420.0, 150.0],
     'properties': {'name': 'lamp', 'id': uid('lamp'), 'type': 'light', 'intensity': 1.6,
                    'radius': 1500.0, 'colour': [255, 244, 228], 'state': 'on'}, 'io_connections': []},
    {'type': 'light', 'pos': [-350.0, 220.0, 250.0],
     'properties': {'name': 'fill', 'id': uid('fill'), 'type': 'light', 'intensity': 0.7,
                    'radius': 1100.0, 'colour': [220, 230, 255], 'state': 'on'}, 'io_connections': []},
]
start = {'type': 'playerstart', 'pos': [0.0, 40.0, 110.0],
         'properties': {'name': 'spawn', 'id': uid('spawn'), 'type': 'playerstart',
                        'angle': 90.0, 'primary': True}, 'io_connections': []}
with open(os.path.join(HERE, 'cardboard_demo.json'), 'w') as f:
    json.dump({'brushes': brushes, 'things': [start] + lights}, f, indent=1)
print('wrote', os.path.join(HERE, 'cardboard_demo.json'))
