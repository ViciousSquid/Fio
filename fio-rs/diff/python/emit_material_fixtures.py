"""Write ``fio-rs/diff/fixtures/materials/materials.json``: how Python's
Advanced renderer (HD_High) finds a brush texture's material maps.

* ``stock``: for every image under ``assets/textures`` (loose and in
  ``.fiopak`` archives) the real ``EnvironmentMixin._material_for`` is run on
  a stand-in renderer whose ``_material_decode`` records what it is handed --
  the normal map (and a separate height map), the material map, the relief
  depth (``parallax``, world units) and the emission gain -- or ``"made"``
  when the maps would be generated from the picture, or None (flat by
  intent: tool textures, cookies, effects, companions).
* ``sidecars``: the same function over a virtual asset folder, for sidecar
  values Python's ``float()`` reads in its own way (strings, booleans, null,
  malformed JSON, a normal map with no alpha, a separate height map).
* ``tool`` / ``surface``: ``material_maps.is_tool_texture`` and
  ``is_surface_texture`` on a list of names.
* ``luma``: PIL's ``convert('L')`` of a few colours (a height map's
  brightness).

    python3 fio-rs/diff/python/emit_material_fixtures.py
"""
import json
import os
import sys

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), '..', '..', '..'))
sys.path.insert(0, ROOT)
os.chdir(ROOT)

from engine import material_maps  # noqa: E402
from engine import asset_archives  # noqa: E402
from engine.renderer.hd_high.environment import EnvironmentMixin  # noqa: E402

OUT = os.path.join(ROOT, 'fio-rs', 'diff', 'fixtures', 'materials', 'materials.json')


class Stand:
    """Just what ``_material_for`` reads and writes."""

    def __init__(self, names):
        self.texture_manager = {name: i + 1 for i, name in enumerate(names)}
        self._material_maps = {}
        self._material_loading = {}
        self._material_names = {}
        self.calls = {}

    def _material_decode(self, texture, normal, material, parallax, emission):
        self.calls[texture] = {
            'normal': normal[0].replace(os.sep, '/'),
            'height': normal[1].replace(os.sep, '/') if normal[1] else None,
            'material': material[0].replace(os.sep, '/'),
            'parallax': parallax,
            'emission': emission,
        }
        return None

    def _material_collect(self, texture, loading):
        self.calls[texture] = 'made'
        return None


def resolve(names):
    stand = Stand(names)
    out = {}
    for name, texture in stand.texture_manager.items():
        EnvironmentMixin._material_for(stand, texture)
        out[name] = stand.calls.get(texture)
    return out


def stock():
    names = []
    for path in asset_archives.asset_files(os.path.join('assets', 'textures'),
                                           material_maps.IMAGE_EXTENSIONS):
        rel = os.path.relpath(path, os.path.join('assets', 'textures')).replace(os.sep, '/')
        names.append('textures/' + rel)
    return resolve(sorted(set(names)))


# A virtual assets folder: name -> bytes.
VIRTUAL = {
    'textures/v/plain.png': b'',
    'textures/v/plain_n.png': b'', 'textures/v/plain_m.png': b'',
    'textures/v/deep.png': b'', 'textures/v/deep_n.webp': b'', 'textures/v/deep_m.webp': b'',
    'textures/v/deep.mat.json': b'{"parallax": 2.5, "emission": 3}',
    'textures/v/text.png': b'', 'textures/v/text_n.png': b'', 'textures/v/text_m.png': b'',
    'textures/v/text.mat.json': b'{"parallax": " 0.75 ", "emission": "1e1"}',
    'textures/v/flag.png': b'', 'textures/v/flag_n.png': b'', 'textures/v/flag_m.png': b'',
    'textures/v/flag.mat.json': b'{"parallax": true, "emission": false}',
    'textures/v/null.png': b'', 'textures/v/null_n.png': b'', 'textures/v/null_m.png': b'',
    'textures/v/null.mat.json': b'{"parallax": null, "emission": 2}',
    'textures/v/bademit.png': b'', 'textures/v/bademit_n.png': b'', 'textures/v/bademit_m.png': b'',
    'textures/v/bademit.mat.json': b'{"parallax": 2, "emission": "bright"}',
    'textures/v/broken.png': b'', 'textures/v/broken_n.png': b'', 'textures/v/broken_m.png': b'',
    'textures/v/broken.mat.json': b'{"parallax": 2,',
    'textures/v/jpgnormal.png': b'', 'textures/v/jpgnormal_n.jpg': b'', 'textures/v/jpgnormal_m.jpg': b'',
    'textures/v/jpgnormal.mat.json': b'{"parallax": 3}',
    'textures/v/sep.jpg': b'', 'textures/v/sep_n.jpg': b'', 'textures/v/sep_m.png': b'',
    'textures/v/sep_h.png': b'',
    'textures/v/order.png': b'', 'textures/v/order_n.jpg': b'', 'textures/v/order_n.webp': b'',
    'textures/v/order_n.png': b'', 'textures/v/order_m.jpg': b'',
    'textures/v/onlyn.png': b'', 'textures/v/onlyn_n.png': b'',
    'textures/v/inf.png': b'', 'textures/v/inf_n.png': b'', 'textures/v/inf_m.png': b'',
    'textures/v/inf.mat.json': b'{"parallax": "inf", "emission": 1}',
    'textures/v/under.png': b'', 'textures/v/under_n.png': b'', 'textures/v/under_m.png': b'',
    'textures/v/under.mat.json': b'{"parallax": "1_5", "emission": 1}',
    'textures/v/big.png': b'', 'textures/v/big_n.png': b'', 'textures/v/big_m.png': b'',
    'textures/v/big.mat.json': b'{"parallax": 12345678901234567890, "emission": 1}',
    'textures/nodraw.png': b'', 'textures/nodraw_n.png': b'', 'textures/nodraw_m.png': b'',
    'textures/cookies/c.png': b'', 'textures/cookies/c_n.png': b'', 'textures/cookies/c_m.png': b'',
}


def sidecars():
    def key(path):
        rel = os.path.relpath(path, 'assets').replace(os.sep, '/')
        return rel

    saved = (asset_archives.asset_exists, asset_archives.asset_bytes)
    asset_archives.asset_exists = lambda path: key(path) in VIRTUAL
    asset_archives.asset_bytes = lambda path: VIRTUAL[key(path)]
    try:
        names = sorted(n for n in VIRTUAL if not n.endswith('.mat.json')
                       and material_maps.is_surface_texture(n[len('textures/'):]) is not None
                       and not os.path.splitext(n)[0].endswith(('_n', '_m', '_h')))
        return resolve(names)
    finally:
        asset_archives.asset_exists, asset_archives.asset_bytes = saved


NAMES = [
    'Stone_09-512x512.png', 'Dev/256.jpg', 'dev/x.png', 'a/dev/x.png', 'tools/x.png', 'Tools/x.png',
    'nodraw.jpg', 'sub/nodrawish.png', 'trigger_x.png', 'clip.png', 'gravity_up.png', 'default.png',
    'sub/default.png', 'black.jpeg', 'Black.JPEG', 'water_normal.png', 'cookies/x.png', 'a/Effects/x.png',
    'x_n.png', 'x_m.webp', 'x_h.jpg', 'x_e.png', 'x.mat.json', 'x.txt', 'x.TGA', './x.png',
    '\\a\\b.png', 'x_N.PNG', 'devx/y.png', 'effects.png', 'anim.gif',
]


def luma():
    from PIL import Image
    colours = [(0, 0, 0), (255, 255, 255), (255, 0, 0), (0, 255, 0), (0, 0, 255),
               (12, 200, 77), (128, 128, 128), (1, 2, 3), (250, 10, 128), (99, 99, 98)]
    out = []
    for c in colours:
        image = Image.new('RGB', (1, 1), c)
        out.append([list(c), image.convert('L').getpixel((0, 0))])
    return out


def main():
    data = {
        'stock': stock(),
        'sidecars': sidecars(),
        'tool': {n: material_maps.is_tool_texture(n) for n in NAMES},
        'surface': {n: material_maps.is_surface_texture(n) for n in NAMES if not n.endswith('.gif')},
        'luma': luma(),
    }
    os.makedirs(os.path.dirname(OUT), exist_ok=True)
    with open(OUT, 'w') as f:
        json.dump(data, f, indent=1, sort_keys=True)
        f.write('\n')


if __name__ == '__main__':
    main()
