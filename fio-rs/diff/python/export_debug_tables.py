"""Export Python Fio's Debug Tables snapshot headlessly (the oracle side).

Opens a map in the real editor (``tests/helpers/session.FioTestSession``:
``MainWindow``, the halted logic thread stepped one fixed tick at a time),
optionally enters Play and runs N ticks of ``tools/trace_play.py``'s scripted
input with its clock and seeds, optionally selects an object, then opens
Debug > Debug Tables (``tools/debug_tables.DebugTablesWindow``) and runs its
own ``export_snapshot`` with the save dialog answered by ``--out``. Nothing
in the Python tree is edited: the dialog is the only thing replaced.

Run from the repository root, on an X server with GL (Xvfb + llvmpipe) or
with ``QT_QPA_PLATFORM=offscreen`` (no GL: the 3D view never paints, so the
renderer statistics read 0 and the terrain, built by the GL view, is
absent)::

    PYTHONHASHSEED=0 xvfb-run -a -s "-screen 0 1600x1000x24" \\
        /opt/fio-venv/bin/python fio-rs/diff/python/export_debug_tables.py \\
        --map maps/conference_room.json --ticks 120 --out /tmp/py.zip

The export is ``fio-debug-tables-v1`` (manifest.json, pipeline.json/.txt,
<Table>/<column>.npy at full capacity, memory.json/.txt, key_microscope.*,
follow_selection.txt, visible_brush_slots.npy). ``fio-app
--debug-tables-export`` writes the same layout from Rust, and
``fio-rs/diff/python/compare_debug_tables.py`` (or ``fio-diff tables``)
compares the two.
"""
import argparse
import os
import random
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))


def main():
    ap = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    ap.add_argument('--map', required=True, help='repo-relative map path')
    ap.add_argument('--out', required=True, help='the zip to write')
    ap.add_argument('--ticks', type=int, default=0,
                    help='enter Play and run N ticks of trace_play input (0: Edit only)')
    ap.add_argument('--size', default='160x120', help="the 3D view's size (trace_play's)")
    ap.add_argument('--select-id', help='select the object with this authored id')
    ap.add_argument('--select-brush', type=int, help='select brush row N')
    ap.add_argument('--select-thing', type=int, help='select thing row N')
    ap.add_argument('--camera', help='Edit camera x,y,z,yaw,pitch (degrees)')
    a = ap.parse_args()
    out = os.path.abspath(a.out)
    os.chdir(REPO)
    sys.path.insert(0, REPO)
    sys.path.insert(0, HERE)
    sys.path.insert(0, os.path.join(REPO, 'tools'))
    if os.environ.get('PYTHONHASHSEED') != '0':
        print('warning: PYTHONHASHSEED is not 0; set-ordered behaviour may differ '
              'from the trace fixtures', file=sys.stderr)

    import time
    import numpy as np
    from PyQt5.QtWidgets import QApplication, QFileDialog
    import emit_trace_fixtures as etf
    from tests.helpers.session import FioTestSession

    app = QApplication.instance() or QApplication([])
    w, h = (int(v) for v in a.size.split('x'))
    session = FioTestSession(app, a.map, size=(w, h))
    real = time.perf_counter, time.monotonic
    clock = [real[0]() + 1000.0]
    time.perf_counter = time.monotonic = lambda: clock[0]
    random.seed(1234)
    np.random.seed(1234)
    try:
        if a.camera:
            # The 3D view's camera, handed to the logic thread as the view
            # does (it only decides visible_brush_slots and the key
            # microscope, which Rust does not export).
            import glm
            x, y, z, yaw, pitch = (float(v) for v in a.camera.split(','))
            session.view.set_editor_camera(glm.vec3(x, y, z), yaw, pitch)
        session.publish()
        if a.ticks > 0:
            session.start_play()
            for tick in range(1, a.ticks + 1):
                clock[0] += 1.0 / 60.0
                keys, mouse, shoot, use, _ = etf._inputs(tick)
                session.step(1, keys=keys, mouse=mouse, shoot=shoot, use=use)
        state = session.state
        selected = None
        if a.select_brush is not None:
            selected = state.brushes[a.select_brush]
        elif a.select_thing is not None:
            selected = state.things[a.select_thing]
        elif a.select_id:
            for obj in list(state.brushes) + list(state.things):
                props = obj if isinstance(obj, dict) else getattr(obj, 'properties', {})
                if isinstance(props, dict) and props.get('id') == a.select_id:
                    selected = obj
                    break
            if selected is None:
                print(f'export: no object with id {a.select_id}', file=sys.stderr)
        if selected is not None:
            session.window.set_selected_objects([selected])
        # The renderer borrows the newest frame (the tables Debug Tables
        # copies are those of the published frame, as in the editor).
        session.game_state.try_swap()

        import debug_tables
        window = debug_tables.DebugTablesWindow(session.window)
        window.timer.stop()
        window.refresh()
        QFileDialog.getSaveFileName = staticmethod(lambda *args, **kw: (out, ''))
        window.export_snapshot()
        status = window.status.text()
        print(f'export: {status}', flush=True)
        if 'EXPORT' not in status or 'FAILED' in status or not os.path.exists(out):
            print(f'export: failed ({status})', file=sys.stderr)
            return 1
        # Each table's authored id per live row (its slot_of_id inverted),
        # so a comparison can match rows by object. Not part of Python's
        # export; fio-rs writes the same member.
        import json
        import zipfile
        row_ids = {}
        for label, table in window._tables():
            count = int(table.count)
            ids = [None] * count
            for ident, slot in table.slot_of_id.items():
                if 0 <= int(slot) < count and ident:
                    ids[int(slot)] = str(ident)
            row_ids[label] = ids
        with zipfile.ZipFile(out, 'a', compression=zipfile.ZIP_DEFLATED) as archive:
            archive.writestr('row_ids.json', json.dumps(row_ids, indent=2, sort_keys=True))
        print(f'export: wrote {out} ({os.path.getsize(out)} bytes)', flush=True)
        window.close()
        return 0
    finally:
        time.perf_counter, time.monotonic = real
        try:
            session.window.unsaved_changes = False
        except Exception:
            pass


if __name__ == '__main__':
    code = main()
    sys.stdout.flush()
    sys.stderr.flush()
    os._exit(code)
