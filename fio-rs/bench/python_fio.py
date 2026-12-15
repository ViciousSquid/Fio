"""Python Fio's half of the comparative benchmark suite (``fio-rs/bench``).

    xvfb-run -a python fio-rs/bench/python_fio.py MAP --out OUT.json [--frames N]

Measures the same workloads, under the same names, as Rust Fio's
``fio-app --map MAP --bench-suite OUT.json --suite-frames N``
(``fio-rs/crates/fio-app/src/bench_suite.rs``), through the real editor:
``MainWindow`` from ``tools/bench_compare.py``'s ``Bench``, with the logic
thread stopped so every phase runs on this thread, one step at a time, and
two runs do the same work. See ``fio-rs/bench/README.md`` for what each
number means and where the two engines' work differs.

``settings.ini`` is restored afterwards (the editor writes its layout there).
"""
from __future__ import annotations

import argparse
import faulthandler
import gc
import json
import os
import statistics
import sys
import tempfile
import threading
import time

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))


def stats(values):
    """median / p95 / mean / min / n, as Rust's ``bench_suite::stats``."""
    if not values:
        return {"median": 0.0, "p95": 0.0, "mean": 0.0, "min": 0.0, "n": 0}
    ordered = sorted(values)
    p95 = ordered[min(len(ordered) - 1, int(round(0.95 * (len(ordered) - 1))))]
    return {"median": round(statistics.median(ordered), 3), "p95": round(p95, 3),
            "mean": round(sum(ordered) / len(ordered), 3), "min": round(ordered[0], 3),
            "n": len(ordered)}


def mem_mb():
    """(resident, peak resident) of this process, in MB (tools/proc_stats.py:
    /proc on Linux, Mach on macOS)."""
    import proc_stats
    return round(proc_stats.rss_mb(), 1), round(proc_stats.peak_rss_mb(), 1)


#: Seconds a phase may take before the run is taken for hung: every thread's
#: stack is printed and the process exits (a dialog waiting for a click, a
#: GL context that never came).
PHASE_LIMIT = 300


def phase(name):
    print("bench: %s" % name, flush=True)
    faulthandler.dump_traceback_later(PHASE_LIMIT, exit=True)


def frame_view(view, lo, hi, size):
    """Rust ``View2D::frame``: centre on the bounds, fit them at 90%."""
    from PyQt5.QtCore import QPointF
    view.pan_offset = QPointF((lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5)
    ex = max(hi[0] - lo[0], 64.0)
    ey = max(hi[1] - lo[1], 64.0)
    view.zoom_factor = min(size[0] / ex, size[1] / ey) * 0.9


def brush_bounds(brushes):
    """World bounds of the brushes (``pos`` is the centre, ``size`` the extent)."""
    lo, hi = [float("inf")] * 3, [float("-inf")] * 3
    for b in brushes:
        pos, size = b.get("pos"), b.get("size")
        if not pos or not size:
            continue
        for a in range(3):
            lo[a] = min(lo[a], pos[a] - abs(size[a]) * 0.5)
            hi[a] = max(hi[a], pos[a] + abs(size[a]) * 0.5)
    if lo[0] == float("inf"):
        return [0.0] * 3, [0.0] * 3
    return lo, hi


def run(map_path, out_path, frames):
    from PyQt5.QtCore import Qt
    from PyQt5.QtGui import QImage
    from OpenGL import GL
    sys.path.insert(0, os.path.join(ROOT, "tools"))
    import bench_compare as bc

    phase("starting the editor")
    app = bc.make_app(0)
    bench = bc.Bench(app)
    window, view = bench.window, bench.view
    logic = bench._halt_logic_thread()
    out = {"engine": "python", "map": os.path.basename(map_path)}
    try:
        GL_RENDERER = None
        view.makeCurrent()
        GL_RENDERER = GL.glGetString(GL.GL_RENDERER)
        view.doneCurrent()
        out["adapter"] = GL_RENDERER.decode() if GL_RENDERER else "?"
    except Exception:  # noqa: BLE001 - informational only
        out["adapter"] = "?"

    phase("map loading")
    # Map loading: the file to the editor's state and render tables
    # (textures were preloaded when the editor started).
    load = []
    for _ in range(3):
        gc.collect()
        t = time.perf_counter()
        window.load_level_file(map_path)
        load.append((time.perf_counter() - t) * 1000.0)
        app.processEvents()
    from engine import hd_graphics
    out["renderer"] = hd_graphics.renderer_from(window.config)
    out["renderer_class"] = type(view.renderer).__name__
    out["brushes"] = len(window.state.brushes)
    out["things"] = len(window.state.things)
    out["load_ms"] = stats(load)

    phase("map saving")
    # Map saving: encoded as the editor saves (indented JSON and the paint
    # file), written atomically, without the backup an explicit save keeps.
    from engine import terrain_stamp
    from engine.fileio import write_text_atomic
    tmp = os.path.join(tempfile.gettempdir(), "fio-bench-%d.json" % os.getpid())
    save = []
    for _ in range(3):
        t = time.perf_counter()
        text, stamps = window._map_texts(False)
        terrain_stamp.write_map_stamps(tmp, stamps)
        write_text_atomic(tmp, text)
        save.append((time.perf_counter() - t) * 1000.0)
    for path in (tmp, terrain_stamp.default_stamp_path(tmp)):
        if os.path.exists(path):
            os.remove(path)
    out["save_ms"] = stats(save)

    phase("editor frame")
    # The editor frame: the whole window repainted (UI, 2D views, 3D view)
    # with the map open and nothing changing.
    wall, cpu = [], []
    for i in range(150):
        t, c = time.perf_counter(), time.thread_time()
        window.repaint()
        view.makeCurrent()
        GL.glFinish()
        view.doneCurrent()
        app.processEvents()
        if i >= 30:
            wall.append((time.perf_counter() - t) * 1000.0)
            cpu.append((time.thread_time() - c) * 1000.0)
    out["editor_frame_ms"] = stats(wall)
    out["editor_frame_cpu_ms"] = stats(cpu)

    phase("2D drawing")
    # 2D drawing: Top, Front, Side at 640x480, framed on the whole map,
    # each panned (+2, +1 world units) and painted again every frame.
    lo, hi = brush_bounds(window.state.brushes)
    views = []
    for name, axes in (("view_top", (0, 2)), ("view_front", (0, 1)), ("view_side", (2, 1))):
        v = getattr(window, name, None)
        if v is None:
            continue
        frame_view(v, (lo[axes[0]], lo[axes[1]]), (hi[axes[0]], hi[axes[1]]), (640.0, 480.0))
        # The dock layout would size each view to its share of the window.
        v.setFixedSize(640, 480)
        views.append(v)
    app.processEvents()
    image = QImage(640, 480, QImage.Format_ARGB32_Premultiplied)
    draw2d = []
    from PyQt5.QtCore import QPointF
    for i in range(90):
        t = time.perf_counter()
        for v in views:
            v.pan_offset = QPointF(v.pan_offset.x() + 2.0, v.pan_offset.y() + 1.0)
            v.render(image)
        if i >= 10:
            draw2d.append((time.perf_counter() - t) * 1000.0)
    out["draw_2d_views"] = len(views)
    out["draw_2d_size"] = [views[0].width(), views[0].height()] if views else [0, 0]
    out["draw_2d_ms"] = stats(draw2d)
    for v in views:
        v.setMinimumSize(0, 0)
        v.setMaximumSize(16777215, 16777215)
    app.processEvents()

    phase("play")
    # Play, stepped one tick a frame (bench_compare): the tick (logic, the
    # monster AI every other tick), then the frame (publication, the 3D
    # view painted at 640x360 and finished).
    if window.state.resolve_player_start() is not None:
        window.enter_play_mode()
    played = bool(view.play_mode)
    ticks, renders = [], []
    if played:
        for thread in threading.enumerate():
            if thread.name == "MonsterAIThread":
                thread.stop()
                thread.join(5.0)
        monster_ai = logic.monster_ai
        state = view.game_state
        tick = logic.TICK_DURATION
        view.resize(640, 360)
        for i in range(30 + frames):
            keys, dx, dy, fire = bc._script(i, Qt.Key_W, Qt.Key_A)
            state.set_keys(keys)
            state.set_mouse_delta(dx, dy)
            if fire:
                state.queue_shot()
            t = time.perf_counter()
            logic._step_frame(tick)
            if i % 2 == 0:
                monster_ai.update(2.0 * tick)
            t1 = time.perf_counter()
            logic._publish_frame()
            if state.try_swap():
                view.makeCurrent()
                view.paintGL()
                GL.glFinish()
                view.doneCurrent()
            t2 = time.perf_counter()
            if i >= 30:
                ticks.append((t1 - t) * 1000.0)
                renders.append((t2 - t1) * 1000.0)
        out["view_3d"] = [view.width(), view.height()]
        window.enter_play_mode()
        app.processEvents()
    out["played"] = played
    out["play_tick_ms"] = stats(ticks)
    out["render_frame_ms"] = stats(renders)
    rss, peak = mem_mb()
    out["rss_end_mb"] = rss
    out["rss_peak_mb"] = peak
    faulthandler.cancel_dump_traceback_later()
    with open(out_path, "w", encoding="utf-8") as f:
        json.dump(out, f, indent=1)
    print(json.dumps(out))


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("map")
    ap.add_argument("--out", required=True)
    ap.add_argument("--frames", type=int, default=300)
    args = ap.parse_args()
    map_path = os.path.abspath(args.map)
    if not os.path.isfile(map_path):
        sys.exit("python_fio.py: no such map: %s" % map_path)
    out_path = os.path.abspath(args.out)
    os.chdir(ROOT)
    sys.path.insert(0, ROOT)
    # main.py's settings: no per-call glGetError, the shipped switch interval.
    if os.environ.get("FIO_GL_DEBUG") != "1":
        os.environ.setdefault("PYOPENGL_ERROR_CHECKING", "0")
    sys.setswitchinterval(0.001)
    settings = os.path.join(ROOT, "settings.ini")
    with open(settings, "rb") as f:
        saved = f.read()
    sys.path.insert(0, os.path.join(ROOT, "tools"))
    code = 0
    try:
        run(map_path, out_path, args.frames)
    except BaseException:  # noqa: BLE001 - reported, then a non-zero exit
        import traceback
        traceback.print_exc()
        code = 1
    finally:
        with open(settings, "wb") as f:
            f.write(saved)
        sys.stdout.flush()
        sys.stderr.flush()
    # Qt and the engine's threads would keep the process alive after a
    # failure (and can hang an orderly exit after success): leave now.
    os._exit(code)


if __name__ == "__main__":
    main()
