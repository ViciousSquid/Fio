"""Fixtures for fio-app's lens_water.rs from engine/lens_water.py: what
chance has no part in. Run from the repository's root:

    python3 fio-rs/diff/python/emit_lens_water_fixtures.py
"""
import json
import os
import random
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))))
sys.path.insert(0, ROOT)
from engine import lens_water as lw  # noqa: E402

rs = [0.002, 0.0109, 0.011, 0.02, 0.031, 0.045, 0.05, 0.07, 0.2]
functions = [[r, lw.run_speed(r), lw._slip(r * 100.0), lw._wander(r, r * 50.0)] for r in rs]
rng = random.Random(4)
start = []
lens = lw.LensWater(rng)
for k in range(14):
    row = [0.07 * k + 0.02, (0.37 * k) % 0.9, 0.005 + 0.004 * k, 0.9 * k, 7.3 * k, 1.5 + 0.3 * k]
    start.append(row)
    d = lw.Drop(*row[:3], 1.0, rng=rng)
    d.phase, d.seed, d.deadline, d.gap = row[3], row[4], row[5], 1.0e9
    lens.drops.append(d)
steps = []
for _ in range(60):
    lens.update(0.05, (0.6, -1.4))
    steps.append(lens.frame())
out = os.path.join(ROOT, "fio-rs", "diff", "fixtures", "water", "lens.json")
with open(out, "w") as f:
    json.dump({"functions": functions, "start": start, "steps": steps}, f)
    f.write("\n")
print([len(s) for s in steps][::10])
