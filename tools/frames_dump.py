"""Draw the stock maps with one renderer and keep the frames, for comparing
two checkouts picture by picture on the same machine.

    xvfb-run -a python tools/frames_dump.py --tree PATH --out FRAMES.npz [--renderer HD_High]
    python tools/frames_dump.py --compare BEFORE.npz AFTER.npz [--again BEFORE2.npz]

The frames are ``tests/helpers/golden.py``'s: each stock map from its fixed
cameras, in the editor and at fixed ticks of Play, with the clock pinned.
``tools/hd_golden.py --base`` does this for Classic; HD_High's film grain
moves with a clock the renderer starts before that pin, so here it is drawn
with ``hd_grain`` 0 -- everything else as shipped.

HD_High does not draw every frame the same twice (material maps are made on
a worker thread, the exposure eases on the clock). ``--again`` names a second
set drawn from the *same* checkout as BEFORE: a frame that differs between
those two is reported as unrepeatable and not held against AFTER.
"""
import argparse
import os
import sys


def main():
    parser = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    parser.add_argument('--tree', default=None)
    parser.add_argument('--out', default=None)
    parser.add_argument('--renderer', default='HD_High')
    parser.add_argument('--maps', nargs='*', default=None)
    parser.add_argument('--compare', nargs=2, metavar=('BEFORE', 'AFTER'))
    parser.add_argument('--again', default=None, metavar='BEFORE2')
    args = parser.parse_args()
    import numpy as np
    if args.compare:
        before, after = (np.load(path) for path in args.compare)
        again = np.load(args.again) if args.again else None
        different = unrepeatable = 0
        for name in before.files:
            if again is not None and not (
                    name in again.files and before[name].shape == again[name].shape
                    and np.array_equal(before[name], again[name])):
                unrepeatable += 1
                print("unrepeatable  %s (differs between two runs of the first checkout)"
                      % name)
                continue
            if name not in after.files:
                print("MISSING    %s" % name)
                different += 1
                continue
            a, b = before[name], after[name]
            if a.shape == b.shape and np.array_equal(a, b):
                continue
            different += 1
            if a.shape != b.shape:
                print("DIFFERENT  %s: sizes %s and %s" % (name, a.shape, b.shape))
            else:
                step = np.abs(a.astype(np.int16) - b.astype(np.int16))
                print("DIFFERENT  %s: %d pixels differ (largest step %d)"
                      % (name, int((step.max(axis=2) > 0).sum()), int(step.max())))
        # A frame only AFTER drew (a map or camera the checkout adds) has
        # nothing to be compared with: said, and not a pass.
        added = [name for name in after.files if name not in before.files]
        for name in added:
            print("ADDED      %s (only in the second set)" % name)
        different += len(added)
        print("%d frames, %d unrepeatable, the rest %s" % (
            len(before.files), unrepeatable,
            "identical" if not different else "%d different" % different))
        return 1 if different else 0
    tree = os.path.abspath(args.tree or os.path.join(os.path.dirname(__file__), '..'))
    os.chdir(tree)
    sys.path.insert(0, tree)
    from PyQt5.QtWidgets import QApplication
    app = QApplication.instance() or QApplication([])
    from tests.helpers import golden
    classic = args.renderer in ('Classic', 'Forward')
    frames = golden.capture_frames(
        app, names=args.maps, renderer=None if classic else args.renderer,
        sky=None if classic else {'hd_grain': 0.0})
    np.savez_compressed(args.out, **frames)
    print("%d frames drawn with %s" % (len(frames), args.renderer))
    return 0


if __name__ == '__main__':
    code = main()
    sys.stdout.flush()
    os._exit(code)
