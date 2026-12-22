"""Write ``fio-rs/diff/fixtures/materials/generated.json``: the maps
``engine.material_maps.generate`` derives from a few small pictures with its
default parameters (all the renderer asks for), as SHA-256 of the two RGBA
arrays with a few texels spelt out, and ``cache_key`` of a few byte strings.

The pictures are made by a formula both sides know (``picture``).

    python3 fio-rs/diff/python/emit_material_gen_fixtures.py
"""
import hashlib
import json
import os
import sys

import numpy as np

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), '..', '..', '..'))
sys.path.insert(0, ROOT)

from engine import material_maps  # noqa: E402

OUT = os.path.join(ROOT, 'fio-rs', 'diff', 'fixtures', 'materials', 'generated.json')


def picture(width, height, seed, kind):
    """An LCG's bytes over a checker (``kind`` 0 opaque, 1 with alpha,
    2 one flat colour, 3 wholly transparent)."""
    state = seed & 0xffffffff
    out = np.zeros((height, width, 4), np.uint8)
    for y in range(height):
        for x in range(width):
            state = (state * 1664525 + 1013904223) & 0xffffffff
            noise = state >> 24
            if kind == 2:
                out[y, x] = (90, 120, 30, 255)
                continue
            base = 180 if ((x // 8) + (y // 8)) % 2 else 60
            out[y, x] = (min(255, base + noise // 8), min(255, base // 2 + noise // 4),
                         noise, 255 if kind == 0 else 0 if kind == 3 else (state >> 16) & 255)
    return out


def main():
    cases = []
    for width, height, seed, kind in ((64, 64, 1, 0), (48, 20, 7, 0), (32, 64, 3, 1),
                                      (16, 16, 0, 2), (8, 8, 5, 3), (5, 3, 9, 0), (1, 1, 2, 0)):
        normal, material = material_maps.generate(picture(width, height, seed, kind))
        cases.append({
            'width': width, 'height': height, 'seed': seed, 'kind': kind,
            'normal': hashlib.sha256(normal.tobytes()).hexdigest(),
            'material': hashlib.sha256(material.tobytes()).hexdigest(),
            'normal_first': normal.reshape(-1).tolist()[:16],
            'material_first': material.reshape(-1).tolist()[:16],
        })
    keys = [[text, material_maps.cache_key(text.encode('utf-8'))] for text in ('', 'abc', 'Fio')]
    with open(OUT, 'w', encoding='utf-8') as handle:
        json.dump({'cases': cases, 'keys': keys}, handle, indent=1)
        handle.write('\n')


if __name__ == '__main__':
    main()
