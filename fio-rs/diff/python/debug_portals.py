"""Debug aid: print the player's state per tick around a portal transit.

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \
        python fio-rs/diff/python/debug_portals.py maps/Portal_Test.json 190 215
"""
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))


def main():
    level, lo, hi = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
    os.chdir(REPO)
    sys.path.insert(0, REPO)
    sys.path.insert(0, HERE)
    import random, time
    import numpy as np
    from PyQt5.QtWidgets import QApplication
    import emit_trace_fixtures as etf
    from tests.helpers.session import FioTestSession
    from engine import logic_portals, player as player_mod, portal_holes
    app = QApplication.instance() or QApplication([])
    session = FioTestSession(app, level, size=(160, 120))
    clock = [time.perf_counter() + 1000.0]
    time.perf_counter = time.monotonic = lambda: clock[0]
    random.seed(1234)
    np.random.seed(1234)
    session.publish()
    session.start_play()
    tick = [0]
    orig = logic_portals.LogicPortals._execute_player_transit

    def transit(self, a, b, hit=None, delta=None):
        p = self.logic.player_runtime.player
        print('  TRANSIT', a.properties.get('name'), '->', b.properties.get('name'),
              'hit', hit, 'from', tuple(p.pos), tuple(p.velocity), p.angle, p.pitch)
        orig(self, a, b, hit=hit, delta=delta)
        print('  after', tuple(p.pos), tuple(p.velocity), p.angle, p.pitch)
    logic_portals.LogicPortals._execute_player_transit = transit
    orig_carve = portal_holes.carve_gathered

    def carve(aabb, mesh, shapes, holes):
        out = orig_carve(aabb, mesh, shapes, holes)
        if lo <= tick[0] <= hi:
            print('  carve', len(aabb), len(mesh), '->', len(out[0]), len(out[1]),
                  [(h.lo, h.hi) for h in holes])
            for b in out[0]:
                print('     ', b.get('pos'), b.get('size'), '_portal_hole_piece' in b)
        return out
    player_mod.carve_gathered = carve
    for t in range(1, hi + 1):
        tick[0] = t
        clock[0] += 1.0 / 60.0
        keys, mouse, shoot, use, _ = etf._inputs(t)
        if lo <= t <= hi:
            print('tick', t)
        session.step(1, keys=keys, mouse=mouse, shoot=shoot, use=use)
        p = session.logic.player_runtime.player
        if lo <= t <= hi:
            print(' ', repr(tuple(p.pos)), repr(tuple(p.velocity)), p.angle, p.on_ground)
    sys.stdout.flush()
    os._exit(0)


if __name__ == '__main__':
    main()
