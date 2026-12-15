"""Write ``fio-rs/diff/fixtures/entities/render_kind.json``: Python's entity
render classification (``engine.entity_table._RENDER_KIND``), every masked
``class_bits`` word for (show ordinary entities, hidden), as one digit a
word (bit 0: the model pass, bit 1: the sprite pass).

    python3 fio-rs/diff/python/emit_render_kind_fixture.py
"""
import json
import os
import sys

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), '..', '..', '..'))
sys.path.insert(0, ROOT)

from engine import entity_table  # noqa: E402

OUT = os.path.join(ROOT, 'fio-rs', 'diff', 'fixtures', 'entities', 'render_kind.json')


def main():
    table = entity_table._RENDER_KIND
    mask = int(entity_table._CLASSIFY_BITS)
    words = []
    for show in (0, 1):
        for hidden in (0, 1):
            words.append(''.join(str(int(table[show, hidden, w & mask]))
                                 for w in range(table.shape[2])))
    with open(OUT, 'w') as f:
        json.dump({'mask': mask, 'kinds': words}, f)
        f.write('\n')


if __name__ == '__main__':
    main()
