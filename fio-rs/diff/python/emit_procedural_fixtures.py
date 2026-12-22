"""Emit the Procedural Map Generator's fixtures: maps the real
``create_map_data`` makes, and what ``sanitize_params`` makes of odd settings.

    QT_QPA_PLATFORM=offscreen \\
        python fio-rs/diff/python/emit_procedural_fixtures.py

``maps``: ``[params, seed, length, crc32]`` of each map's compact JSON (the
settings as given; the map is made from them sanitised, as a LevelChanger's
are). ``whole``: one small map in full. ``settings``: ``[given, sanitised]``.

Writes ``fio-rs/diff/fixtures/procedural/maps.json``; read by
``fio-rs/crates/fio-app/tests/procedural.rs``.
"""
import contextlib
import io
import json
import os
import random
import sys
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
OUT = os.path.join(REPO, 'fio-rs', 'diff', 'fixtures', 'procedural')
os.chdir(REPO)
sys.path.insert(0, REPO)

from editor.procedural_generator import create_map_data, sanitize_params  # noqa: E402


def make(params, seed):
    random.seed(seed)
    with contextlib.redirect_stdout(io.StringIO()):
        return create_map_data(sanitize_params(params))


def compact(v):
    return json.dumps(v, separators=(',', ':'))


pick = random.Random(20261222)
cases = [({}, s) for s in range(12)]
for i in range(140):
    n = pick.randint
    cases.append(({
        'room_count': n(8, 24), 'min_room': n(192, 320), 'max_room': n(256, 512),
        'world_width': pick.choice([1024, 1024, 2048, 4096]),
        'world_height': pick.choice([1024, 1024, 2048, 4096]),
        'random_wall_texture': pick.random() < .4,
        'random_floor_texture': pick.random() < .4,
        'wall_tex': pick.choice(['default.png', 'concrete02.png', 'no_such.png']),
        'spawn_monsters': pick.random() < .7, 'monster_count': n(1, 64),
        'spawn_health': pick.random() < .7, 'health_count': n(1, 64),
        'enable_floors': pick.random() < .6, 'floor_room_count': n(0, 16),
        'floor_height': pick.choice([128, 128, 128, n(16, 256)]),
    }, n(0, 999999)))

maps = []
for params, seed in cases:
    text = compact(make(params, seed))
    maps.append([params, seed, len(text), zlib.crc32(text.encode())])

odd = [
    None, 'text', [1, 2], {},
    {'room_count': -5, 'min_room': 10 ** 9, 'max_room': 'lots', 'monster_count': 10 ** 30,
     'health_count': None, 'floor_room_count': 99, 'floor_height': -1,
     'world_width': 10 ** 12, 'wall_tex': '../../etc/passwd', 'floor_tex': 'C:/x.png',
     'spawn_monsters': 1, 'other': 'dropped'},
    {'room_count': '12', 'min_room': 300.9, 'max_room': 256, 'monster_count': True,
     'world_width': '1600', 'world_height': 1536, 'wall_tex': ' Dev\\128.jpg ',
     'floor_tex': '/abs.png', 'enable_floors': 'yes', 'spawn_health': ''},
    {'room_count': ' 9 ', 'min_room': '2x', 'world_width': 'inf', 'world_height': 'nan',
     'wall_tex': 5, 'floor_tex': 'a/../b.png', 'random_wall_texture': []},
]
whole = {'world_width': 1024, 'world_height': 1024, 'room_count': 8, 'spawn_monsters': True,
         'monster_count': 3, 'health_count': 2, 'enable_floors': True, 'floor_room_count': 1,
         'floor_height': 64}
os.makedirs(OUT, exist_ok=True)
with open(os.path.join(OUT, 'maps.json'), 'w') as f:
    json.dump({'maps': maps, 'whole': [whole, 5, make(whole, 5)],
               'settings': [[p, sanitize_params(p)] for p in odd]}, f, separators=(',', ':'))
    f.write('\n')
print(len(maps), 'maps', sum(m[2] for m in maps), 'bytes')
