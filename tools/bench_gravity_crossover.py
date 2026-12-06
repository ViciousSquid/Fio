"""Measure the small-N crossover of GravityVolumes.gravity_boxes: Python per
point against NumPy per cell, on a real SpatialGrid with a few volumes.

    python tools/bench_gravity_crossover.py

Set engine.gravity_volumes.VECTORISE_FROM from what it prints."""
import sys
import timeit
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import numpy as np
from engine import gravity_volumes as gv
from engine.spatial_grid import SpatialGrid
from tests.helpers.worlds import box_brush

def vol(name, pos, size, d):
    return box_brush(name, pos, size, is_gravity_volume=True, gravity_direction=d)

for label, brushes, spread in (
        ('1 volume, points in it', [vol('A', (0, 384, 0), (768, 768, 768), 'up')], 380),
        ('3 volumes, 2 nested, points over 4 cells', [
            vol('A', (0, 384, 0), (1024, 768, 1024), 'up'),
            vol('B', (100, 200, 100), (256, 256, 256), 'east'),
            vol('C', (-300, 300, -300), (200, 200, 200), 'north')], 600)):
    grid = SpatialGrid()
    grid.populate(brushes)
    rt = gv.GravityVolumes(); rt.sync(grid)
    rng = np.random.default_rng(1)
    print(label)
    print('   N   python us   numpy us')
    cross = None
    for n in (1, 2, 4, 6, 8, 12, 16, 24, 32, 48, 64, 96, 128):
        pts = rng.uniform(-spread, spread, (n, 3)); pts[:, 1] = rng.uniform(10, 750, n)
        res = {}
        for name, vf in (('py', 10**9), ('np', 0)):
            gv.VECTORISE_FROM = vf
            reps = max(200, 20000 // n)
            t = min(timeit.repeat(lambda: rt.gravity_boxes(pts), number=reps, repeat=5)) / reps
            res[name] = t * 1e6
        # same answers
        gv.VECTORISE_FROM = 10**9; a = rt.gravity_boxes(pts)
        gv.VECTORISE_FROM = 0; b = rt.gravity_boxes(pts)
        assert all(np.array_equal(x, y) for x, y in zip(a, b)), 'paths disagree'
        if cross is None and res['np'] < res['py']:
            cross = n
        print('%4d  %9.1f  %9.1f' % (n, res['py'], res['np']))
    print('   numpy faster from N =', cross)
