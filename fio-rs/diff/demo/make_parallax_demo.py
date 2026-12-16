"""Write ``parallax_demo.json``: a lit room of stock textures that have
material maps (normal + height, ORM) for checking Advanced's normal and
parallax mapping: a Stone_09 floor, Tile_03 and Metal_08 walls, a Tile_03
wall with its texture turned, scaled and shifted, and a WoodenCrate_512 box.

    python3 fio-rs/diff/demo/make_parallax_demo.py
"""
import json
import os
import uuid

OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'parallax_demo.json')
FACES = ('east', 'west', 'top', 'down', 'north', 'south')


def uid(name):
    return str(uuid.uuid5(uuid.NAMESPACE_URL, 'fio-parallax-demo/' + name))


def brush(name, pos, size, texture):
    faces = {f: texture for f in FACES}
    return {'id': uid(name), 'name': name, 'pos': pos, 'size': size, 'textures': faces, 'is_trigger': False}


def light(name, pos, intensity, radius):
    return {'type': 'light', 'pos': pos, 'properties': {
        'type': 'light', 'name': name, 'id': uid(name), 'intensity': intensity, 'radius': radius,
        'colour': [255, 244, 228], 'state': 'on', 'io_enabled': True, 'casts_shadows': False},
        'io_connections': []}


def main():
    # Turned 30 degrees, scaled and shifted (per-face UV fields).
    right = brush('wall_turned', [1024.0, 256.0, 0.0], [32.0, 512.0, 2048.0], 'Tile_03-512x512.png')
    right['uv_angle'] = {f: 30.0 for f in FACES}
    right['uv_scale'] = {f: [3.0, 1.5] for f in FACES}
    right['uv_shift'] = {f: [0.25, 0.1] for f in FACES}
    doc = {
        'version': 5,
        'mass_unit': 'kg',
        'brushes': [
            brush('floor', [0.0, -16.0, 0.0], [2048.0, 32.0, 2048.0], 'Stone_09-512x512.png'),
            brush('wall_tile', [0.0, 256.0, -1040.0], [2048.0, 512.0, 32.0], 'Tile_03-512x512.png'),
            brush('wall_metal', [-1040.0, 256.0, 0.0], [32.0, 512.0, 2048.0], 'Metal_08-512x512.png'),
            right,
            brush('crate', [-300.0, 64.0, -600.0], [128.0, 128.0, 128.0], 'WoodenCrate_512.jpg'),
        ],
        'things': [
            {'type': 'playerstart', 'pos': [0.0, 0.0, 600.0], 'properties': {
                'type': 'playerstart', 'name': 'PlayerStart', 'primary': True, 'angle': 0, 'id': uid('start')},
             'io_connections': []},
            light('key', [0.0, 260.0, -700.0], 1.4, 1400.0),
            light('low', [-500.0, 90.0, -800.0], 1.0, 800.0),
            light('floor', [200.0, 120.0, 100.0], 1.0, 900.0),
            light('east', [760.0, 300.0, 0.0], 1.3, 1000.0),
            light('west', [-760.0, 300.0, 250.0], 1.3, 1000.0),
        ],
    }
    with open(OUT, 'w') as f:
        json.dump(doc, f, indent=2)
        f.write('\n')


if __name__ == '__main__':
    main()
