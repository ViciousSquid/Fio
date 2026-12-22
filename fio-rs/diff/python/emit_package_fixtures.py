"""Emit game packages as Python makes and opens them: fio-diff's ``packages``
test.

Run from the Python Fio repository root:

    QT_QPA_PLATFORM=offscreen python fio-rs/diff/python/emit_package_fixtures.py

Writes ``fio-rs/diff/fixtures/packages.json``:

* ``project``: a small project, ``{path: text}``; ``members``: what
  ``PackageExporter`` packs of it, ``{member: text}``; ``errors``: what it says
  was left out, the project's folder as ``<root>``;
* ``archives``: ``{method: base64}``, one archive in every compression zipfile
  has, each holding ``files``;
* ``hostile``: ``[[name, base64, what PackageSession says]]``.
"""
import base64
import io
import json
import os
import sys
import tempfile
import zipfile

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
OUT = os.path.normpath(os.path.join(HERE, '..', 'fixtures', 'packages.json'))


def project():
    def thing(kind, name, **props):
        return {'type': kind, 'pos': [0, 0, 0], 'properties': dict(props, type=kind, name=name)}

    def level(*things, **more):
        return dict({'version': 3, 'brushes': [], 'things': list(things)}, **more)

    files = {
        'maps/start.json': level(
            thing('player_start', 'spawn', sky_image='assets/backgrounds/day.webp'),
            thing('level_changer', 'on', target_map='second'),
            thing('level_changer', 'deep', target_map='maps/hub/lift.json'),
            thing('level_changer', 'gone', target_map='nowhere'),
            thing('level_changer', 'out', target_map='../settings'),
            thing('logic_camera', 'film', cutscene_file='cutscenes/intro.json'),
            thing('logic_camera', 'lost', cutscene_file='cutscenes/none.json'),
            thing('logic_camera', 'away', cutscene_file='maps/start.json'),
            thing('speaker', 'horn', sound_file='horn.wav'),
            thing('speaker', 'band', sound_file='assets/music/tune.ogg'),
            thing('prop', 'chair', render_mode='model', model_path='assets/models/chair.obj'),
            thing('prop', 'lost', render_mode='model', model_path='assets/models/lost.obj'),
            brushes=[{'pos': [0, 0, 0], 'size': [64, 64, 64], 'name': 'wall', 'textures': {
                'north': 'wall.png', 'south': 'sub/tile.png', 'east': 'none.png', 'top': '../../settings.json'}}]),
        'maps/second.json': level(thing('level_changer', 'back', target_map='start.json')),
        'maps/hub/lift.json': level(),
        'maps/unused.json': level(),
        'settings.json': {'not': 'yours'},
        'cutscenes/intro.json': {'actors': [
            {'id': 'a', 'definition': thing('prop', 'cup', render_mode='billboard', sprite_path='assets/sprites/cup.png')}],
            'events': []},
        'assets/backgrounds/day.webp': 'day',
        'assets/sounds/horn.wav': 'horn',
        'assets/music/tune.ogg': 'tune',
        'assets/music/unused.ogg': 'unused',
        'assets/textures/wall.png': 'wall',
        'assets/textures/sub/tile.png': 'tile',
        'assets/textures/unused.png': 'unused',
        'assets/textures/wood.png': 'wood',
        'assets/sprites/cup.png': 'cup',
        'assets/sprites/implicit.png': 'implicit',
        'assets/models/chair.obj': 'mtllib chair.mtl\nv 0 0 0\n',
        'assets/models/chair.mtl': 'newmtl a\nmap_Kd ../textures/wood.png\nmap_Bump gone.png\n',
        'assets/models/chair.collision.json': '{}',
    }
    return {p: v if isinstance(v, str) else json.dumps(v, indent=2) for p, v in files.items()}


def zipped(members, method=zipfile.ZIP_DEFLATED):
    out = io.BytesIO()
    with zipfile.ZipFile(out, 'w', method) as z:
        for name, text in members:
            z.writestr(zipfile.ZipInfo(name), text, method)
    return base64.b64encode(out.getvalue()).decode()


def main():
    sys.path.insert(0, REPO)
    from editor.package_exporter import PackageExporter
    from editor.package_session import PackageSession
    doc = {'project': project()}
    with tempfile.TemporaryDirectory() as root:
        root = os.path.realpath(root)
        for path, text in doc['project'].items():
            full = os.path.join(root, path)
            os.makedirs(os.path.dirname(full), exist_ok=True)
            with open(full, 'w', encoding='utf-8', newline='\n') as f:
                f.write(text)
        out = os.path.join(root, 'game.fiopak')
        ok, errors = PackageExporter(None, root).export(
            out, {'title': 'A game', 'author': 'me', 'version': '1.0.0', 'description': ''},
            os.path.join(root, 'maps', 'start.json'))
        assert ok, errors
        with zipfile.ZipFile(out) as z:
            doc['members'] = {n: z.read(n).decode() for n in sorted(z.namelist())}
        doc['errors'] = sorted(e.replace(root, '<root>') for e in errors)

        doc['files'] = {'assets/textures/a.png': 'a' * 5000, 'assets/sounds/b.wav': ''.join(
            chr(32 + i * i % 90) for i in range(4000)), 'assets/models/empty.obj': ''}
        doc['archives'] = {name: zipped(doc['files'].items(), method) for name, method in (
            ('stored', zipfile.ZIP_STORED), ('deflated', zipfile.ZIP_DEFLATED),
            ('bzip2', zipfile.ZIP_BZIP2), ('lzma', zipfile.ZIP_LZMA))}

        meta = ('metadata.json', '{"title": "x", "map_path": "maps/a.json"}')
        world = ('maps/a.json', '{"version": 3, "brushes": [], "things": []}')
        cases = {
            'good': [meta, world],
            'climbs': [meta, world, ('../out.txt', 'x')],
            'climbs inside': [meta, world, ('assets/../../out.txt', 'x')],
            'absolute': [meta, world, ('/etc/x', 'x')],
            'drive': [meta, world, ('C:/x', 'x')],
            'dotted': [meta, world, ('assets/./x.png', 'x')],
            'no start': [meta, ('maps/b.json', world[1]), ('maps/c.json', world[1])],
        }
        doc['hostile'] = []
        for name, members in cases.items():
            packed = zipped(members)
            path = os.path.join(root, 'case.fiopak')
            with open(path, 'wb') as f:
                f.write(base64.b64decode(packed))
            try:
                PackageSession(path)
                said = None
            except Exception as exc:
                said = str(exc).replace(root, '<root>')
            doc['hostile'].append([name, packed, said])
    with open(OUT, 'w', encoding='utf-8', newline='\n') as f:
        json.dump(doc, f, indent=1, sort_keys=True)
        f.write('\n')


if __name__ == '__main__':
    main()
