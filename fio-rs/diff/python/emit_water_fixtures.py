"""Write ``fio-rs/diff/fixtures/water/joins.json``: scattered water boxes on
a coarse grid (so that many touch), with what ``engine.water_joins`` finds:
each side's partner and stretch, the bodies they make and the reflection
probe each body reflects.

    python3 fio-rs/diff/python/emit_water_fixtures.py
"""
import json
import os
import random
import sys

import numpy as np

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), '..', '..', '..'))
sys.path.insert(0, ROOT)

from engine import render_table, water_joins  # noqa: E402

OUT = os.path.join(ROOT, 'fio-rs', 'diff', 'fixtures', 'water', 'joins.json')


class Table:
    """What ``water_bodies`` reads of a RenderTable."""

    def __init__(self, boxes):
        rows = np.asarray(boxes, dtype=np.float64)
        self.count = len(rows)
        self.bounds = rows[:, :6]
        self.rot = np.zeros((len(rows), 3))
        self.hidden = np.zeros(len(rows), dtype=bool)
        self.class_bits = np.where(
            rows[:, 6] != 0, render_table.CLASS_WATER,
            render_table.CLASS_WATER | render_table.CLASS_HAS_GEOMETRY).astype(np.int64)


def main():
    rng = random.Random(4)
    cases = []
    for count in (1, 2, 5, 12, 24, 40):
        boxes = []
        for _ in range(count):
            size = [rng.choice((32, 64, 96, 3)) for _ in range(3)]
            low = [rng.randrange(6) * 32, 0, rng.randrange(6) * 32]
            top = rng.choice((64, 64, 64, 64.5, 80))
            half = [s / 2 for s in size]
            boxes.append([low[0] + half[0] + rng.choice((0, 0, 0.75)), top - half[1],
                          low[2] + half[2], *half, int(rng.random() > 0.1)])
        rows = np.asarray(boxes, dtype=np.float64)
        joins = water_joins.find_joins(rows[:, :3], rows[:, 3:6], rows[:, 6] != 0)
        water_joins._KEPT.clear()
        body, lows, highs = water_joins.water_bodies(Table(boxes))
        probes = [[rng.uniform(-50, 250), rng.uniform(0, 120), rng.uniform(-50, 250),
                   rng.uniform(5, 90)] for _ in range(4)]
        at = np.asarray(probes)
        picks = water_joins.body_probes(lows, highs, at[:, :3], at[:, 3], np.ones(4, dtype=bool))
        cases.append({
            'boxes': boxes,
            'joins': [[[int(joins.partner[i, s]), float(joins.lo[i, s]), float(joins.hi[i, s])]
                       for s in range(4)] for i in range(count)],
            'probes': probes,
            'bodies': [{'brushes': sorted(k for k, v in body.items() if v == b),
                        'lo': lows[b].tolist(), 'hi': highs[b].tolist(), 'probe': int(picks[b])}
                       for b in range(len(lows))],
        })
    os.makedirs(os.path.dirname(OUT), exist_ok=True)
    with open(OUT, 'w', encoding='utf-8') as handle:
        json.dump(cases, handle, separators=(',', ':'))
        handle.write('\n')


if __name__ == '__main__':
    main()
