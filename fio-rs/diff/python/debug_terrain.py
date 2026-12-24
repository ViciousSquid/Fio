"""Debug aid: what the terrain answers under the player, tick by tick.

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \
        python fio-rs/diff/python/debug_terrain.py fio-rs/diff/fixtures/maps/BigWorld_streaming_test.json 1 20
"""
import math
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
    app = QApplication.instance() or QApplication([])
    session = FioTestSession(app, level, size=(160, 120))
    clock = [time.perf_counter() + 1000.0]
    time.perf_counter = time.monotonic = lambda: clock[0]
    random.seed(1234)
    np.random.seed(1234)
    session.publish()
    session.start_play()
    logic = session.logic
    terrain = logic.world_runtime.terrain
    print('terrain', type(terrain).__name__, 'BACKGROUND_BUILDS', getattr(terrain, 'BACKGROUND_BUILDS', None),
          'streaming', terrain.streaming, terrain.stream_radius,
          'bounds', terrain.min_chunk_x, terrain.max_chunk_x, terrain.min_chunk_z, terrain.max_chunk_z,
          'mesh_scale', terrain.mesh_scale, 'gain', terrain.height_gain, terrain.height_bias,
          'terrace', terrain.appearance.terrace_mode, 'weld', bool(terrain._weld_members),
          'holes', terrain._holes, 'LOD', terrain.LOD_RESOLUTIONS)
    bw = logic.plugins.services.get('bigworld') if hasattr(logic.plugins, 'services') else None
    if bw is not None:
        print('bigworld radii', bw.manager.activation_radius, bw.manager.deactivation_radius,
              'fit', bw._fit, 'horizon', bw._visual_horizon)
    for t in range(1, hi + 1):
        clock[0] += 1.0 / 60.0
        keys, mouse, shoot, use, _ = etf._inputs(t)
        session.step(1, keys=keys, mouse=mouse, shoot=shoot, use=use)
        p = logic.player_runtime.player
        if lo <= t <= hi:
            x, z = float(p.pos.x), float(p.pos.z)
            cx = int(math.floor((x - terrain.offset_x) / terrain.chunk_size))
            cz = int(math.floor((z - terrain.offset_z) / terrain.chunk_size))
            table = terrain.table
            built = table.height_at(cx, cz, x, z)
            slots = table.live_slots()
            print('tick', t, 'pos', tuple(p.pos), 'vel', tuple(p.velocity), 'ground', p.on_ground,
                  'chunk', (cx, cz), 'table', built, 'scalar', terrain._get_height_scalar(x, z),
                  'live', len(slots), 'built', int(table.built[slots].sum()))
            if bw is not None and (bw.manager.activation_radius != 2048.0):
                print('   radii', bw.manager.activation_radius, bw.manager.deactivation_radius)
    sys.stdout.flush()
    os._exit(0)


if __name__ == '__main__':
    main()
