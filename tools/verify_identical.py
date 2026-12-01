"""Prove a change to Fio draws the same frames from the same tables.

    xvfb-run -a python tools/verify_identical.py --base OTHER_CHECKOUT
        [--renderers Classic,HD_High] [--maps Office_Corridor,_SHOWCASE,...]
        [--hd-sky procedural] [--out DIR]

Each checkout (this one and ``--base``) is run in a process of its own. For
every stock map of ``tests.helpers.golden.MAPS`` and each renderer, the real
editor loads the map (``FioTestSession``: ``MainWindow``, the logic thread,
``QtGameView.paintGL``), draws it from a fixed editor camera and then in Play
on a stepped clock with seeded RNGs, and at every shot records:

* the frame's pixels;
* **Debug Tables' export** (``tools/debug_tables.py``, the Debug menu's
  instrument): every column of the RenderTable, EntityTable, MonsterTable and
  TerrainTable at full capacity, the visible brush slots and the Key
  Microscope's arrays -- the dense state the frame was drawn from -- and the
  pipeline's counters (rows, draw calls, triangles, monster rays).

The two checkouts are then compared: every pixel and every byte of every
table must be the same. Counters that are *work done* rather than state
(draw calls, rows read) are listed when they differ and do not fail the run:
doing less work for the same result is what an optimisation is.

HD_High is drawn with what makes its frames a matter of timing held still:
its clock starts with the stepped clock, the material maps a view asks for
are all in before a shot is taken (they are decoded on worker threads and
uploaded a few a frame), and the depth prepass is on rather than decided by
a query's arrival. Run with ``FIO_RENDER_ORACLE=1`` every kept result is
also checked against a fresh one as it is used.
"""

import argparse
import hashlib
import io
import json
import os
import subprocess
import sys
import zipfile

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)

#: pipeline.json fields that are state (must match) and work (reported).
STATE_FIELDS = ("render_rows", "render_capacity", "entity_rows", "entity_capacity",
                "is_play_mode", "renderer", "monster_rows", "monster_capacity",
                "monster_pass", "terrain_resident", "terrain_rows_allocated",
                "terrain_drawn", "terrain_culled", "terrain_drawn_triangles",
                "terrain_built_triangles", "visible_triangles")
WORK_FIELDS = ("render_draw_calls", "batched_draws", "shadow_draw_calls",
               "monster_rays_cast", "monster_python_rows")
#: Columns that hold the wall clock: an effect's spawn time is read when the
#: map loads, before the stepped clock starts, and differs between two runs
#: of one checkout. Not compared (and said so in the report).
WALL_CLOCK_ARRAYS = ("EntityTable/effect_spawn_time",)


#: Renderer switches that turn a table draw back into one draw an object.
ONE_AT_A_TIME_SWITCHES = ("batch_lit_geometry", "batch_geo_casters",
                          "instance_model_casters")


def _settle_hd(renderer, session, clock, real_sleep):
    """Hold still what makes an HD_High frame depend on timing."""
    if not getattr(renderer, "hd", False):
        return
    renderer.depth_prepass = "on"
    # Material maps arrive from worker threads: draw until they are all in.
    # Play draws Textured whatever the display mode, bar Wireframe and
    # Overlay (QtGameView._draw_frame): the wait follows what is drawn.
    mode = os.environ.get("FIO_VERIFY_DISPLAY_MODE", "Textured")
    if getattr(session.view, "play_mode", False) and mode not in ("Wireframe", "Overlay"):
        mode = "Textured"
    textured = mode == "Textured"
    for _ in range(2000 if textured else 40):
        session.paint()
        if (not getattr(renderer, "_material_loading", None)
                and not renderer.__dict__.get("_material_pending")):
            break
        real_sleep(0.005)
    else:
        # A display mode that binds no texture never asks for the maps of
        # the ones still queued, and does not draw with them either.
        if textured:
            raise RuntimeError("HD_High material maps did not finish loading")
    # However many paints that took, the frame's own clocks start here.
    renderer._env_started = clock[0]
    renderer._env_openness = None
    renderer._env_openness_time = None
    renderer._env_openness_frame = 0
    renderer._env_map_age = 0
    renderer._env_map_key = None
    renderer._env_skylight_built = -1.0e9


def _export_tables(instrument, path):
    """Debug Tables' own export of the frame now published."""
    from unittest import mock
    instrument.refresh()
    with mock.patch("tools.debug_tables.QFileDialog.getSaveFileName",
                    return_value=(path, "")):
        instrument.export_snapshot()
    status = instrument.status.text()
    if "EXPORT FAILED" in status or not os.path.exists(path):
        raise RuntimeError("Debug Tables export failed: %s" % status)


def capture(tree, renderer_name, names, out, sky=None):
    """Draw *names* with the checkout at *tree*; write each shot under *out*.
    *sky* (``hd_*`` properties) is put on each map's primary PlayerStart."""
    import random
    import time
    os.chdir(tree)
    sys.path.insert(0, tree)
    import glm
    import numpy as np
    from PyQt5.QtCore import Qt
    from PyQt5.QtWidgets import QApplication, QMessageBox
    app = QApplication.instance() or QApplication(sys.argv[:1])
    import engine.entity_table as entity_table
    import engine.terrain
    from tests.helpers import golden, settings_isolation
    from tests.helpers.session import FioTestSession
    from tools.debug_tables import DebugTablesWindow

    for name in ("warning", "information", "critical", "question"):
        setattr(QMessageBox, name, staticmethod(lambda *a, **k: QMessageBox.Ok))
    engine.terrain.Terrain.UPDATE_BUDGET_MS = 1e9
    engine.terrain.Terrain.MAX_UPDATES_PER_FRAME = 1 << 30
    origin = entity_table._CLOCK_ORIGIN
    real_clock, real_sleep = time.perf_counter, time.sleep
    os.makedirs(out, exist_ok=True)
    index = {"driver": None, "shots": []}

    def shot(session, instrument, label, pixels):
        stem = label.replace("/", "__")
        np.save(os.path.join(out, stem + ".npy"), pixels)
        _export_tables(instrument, os.path.join(out, stem + ".zip"))
        index["shots"].append(label)

    for name in names:
        # A map outside the golden set: its own camera, the usual two ticks.
        camera, ticks = golden.MAPS.get(name, (None, (2, 24)))
        random.seed(1234)
        np.random.seed(1234)
        import configparser
        import tempfile
        settings_isolation.install()
        handle, settings = tempfile.mkstemp(prefix="fio-verify-", suffix=".ini")
        os.close(handle)
        settings_isolation.fresh_copy(settings)
        parser = configparser.ConfigParser()
        parser.read(settings)
        if not parser.has_section("Renderer"):
            parser.add_section("Renderer")
        parser.set("Renderer", "renderer", renderer_name)
        parser.set("Renderer", "lowpower_mode", "False")
        with open(settings, "w") as handle:
            parser.write(handle)
        settings_isolation.use(settings)
        session = FioTestSession(app, "maps/%s.json" % name, size=golden.SIZE)
        instrument = None
        try:
            view = session.view
            if sky:
                start = session.state.resolve_player_start()
                if start is not None:
                    start.properties.update(sky)
                    session.window.sync_sky_image_from_map()
            view.sysmon.set_active(False)
            renderer = view.renderer
            renderer.occlusion_culling = False
            mode = os.environ.get("FIO_VERIFY_DISPLAY_MODE")
            if mode:
                view.brush_display_mode = mode
            if os.environ.get("FIO_VERIFY_ONE_AT_A_TIME"):
                # The paths the table draws are compared with: one draw an
                # object (--one-at-a-time).
                for switch in ONE_AT_A_TIME_SWITCHES:
                    if hasattr(type(renderer), switch):
                        setattr(type(renderer), switch, False)
                # A shadow map drawn before the switches changed (the view
                # may paint while it is being built) would be kept: its
                # signature does not hold the switches. Drawn again, by the
                # one-at-a-time paths.
                if isinstance(getattr(renderer, "_shadow_slot_sig", None), dict):
                    renderer._shadow_slot_sig.clear()
                elif getattr(renderer, "_shadow_slot_sig", None) is not None:
                    renderer._shadow_slot_sig = [None] * len(renderer._shadow_slot_sig)
                for name in ("_env_shadow_static_sig", "_env_shadow_dynamic_sig"):
                    if hasattr(renderer, name):
                        setattr(renderer, name, None)
            if index["driver"] is None:
                view.makeCurrent()
                index["driver"] = golden.driver_name()
                view.doneCurrent()
            config = view.editor.config
            if not config.has_section("Display"):
                config.add_section("Display")
            config.set("Display", "show_fps", "False")
            clock = [origin + 1000.0]
            time.perf_counter = lambda: clock[0]
            view.start_time = origin
            random.seed(1234)
            np.random.seed(1234)
            held = getattr(renderer, "_terrain_gl_state", None)
            if held is not None:
                held[1].grass_time = 0.0
                held[1]._grass_last_time = clock[0]
            instrument = DebugTablesWindow(session.window)
            instrument.timer.stop()

            x, y, z, yaw, pitch = camera or golden._default_camera(session.state)
            session.logic.camera.set_editor_camera(glm.vec3(x, y, z), yaw, pitch, 90.0)
            for _ in range(2):
                session.publish()
                session.paint()
            _settle_hd(renderer, session, clock, real_sleep)
            session.paint()
            shot(session, instrument, "%s/editor" % name, session.paint())

            if ticks:
                try:
                    session.start_play()
                except AssertionError:
                    if name in golden.MAPS:
                        # A map whose Play shots were asked for by name: two
                        # checkouts that both fail to start it would
                        # otherwise compare equal on the editor shot alone.
                        raise RuntimeError(
                            "Play did not start on %s: its Play shots cannot "
                            "be compared" % name)
                    # A map outside the golden set, given the usual ticks:
                    # it may simply have no PlayerStart. Said, not hidden.
                    print("note: Play did not start on %s (%s): editor shot only"
                          % (name, renderer_name), file=sys.stderr)
                    ticks = ()
            if ticks:
                _settle_hd(view.renderer, session, clock, real_sleep)
            for tick in range(1, (max(ticks) if ticks else 0) + 1):
                clock[0] += 1.0 / 60.0
                session.step(1, keys={Qt.Key_W} if tick > 4 else (),
                             mouse=(4.0, 0.0) if tick > 12 else (0.0, 0.0))
                if tick in ticks:
                    _settle_hd(view.renderer, session, clock, real_sleep)
                    view.renderer._env_started = clock[0] - tick / 60.0
                    session.paint()
                    shot(session, instrument, "%s/play%02d" % (name, tick), session.paint())
        finally:
            time.perf_counter = real_clock
            if instrument is not None:
                instrument.close()
            try:
                session.close()
            except AssertionError:
                pass
            settings_isolation.use(None)
            try:
                os.remove(settings)
            except OSError:
                pass
        print("  drew %s (%s)" % (name, renderer_name), flush=True)
    with open(os.path.join(out, "index.json"), "w") as handle:
        json.dump(index, handle)


def _archive(path):
    """``({array name: bytes digest}, pipeline dict)`` of a Debug Tables export."""
    arrays, pipeline = {}, {}
    with zipfile.ZipFile(path) as archive:
        for member in archive.namelist():
            if member.endswith(".npy"):
                import numpy as np
                value = np.load(io.BytesIO(archive.read(member)), allow_pickle=False)
                arrays[member[:-4]] = (str(value.dtype), value.shape,
                                       hashlib.sha256(value.tobytes()).hexdigest())
            elif member == "pipeline.json":
                pipeline = json.loads(archive.read(member))
    return arrays, pipeline


def compare(base, this):
    """``(problems, work notes, totals)`` between two capture directories."""
    import numpy as np
    with open(os.path.join(base, "index.json")) as handle:
        base_index = json.load(handle)
    with open(os.path.join(this, "index.json")) as handle:
        this_index = json.load(handle)
    problems, work = [], []
    totals = {"shots": 0, "pixels": 0, "arrays": 0, "bytes": 0}
    if base_index["shots"] != this_index["shots"]:
        problems.append("the shots differ: %s" % sorted(
            set(base_index["shots"]) ^ set(this_index["shots"])))
    for label in base_index["shots"]:
        if label not in this_index["shots"]:
            continue
        stem = label.replace("/", "__")
        a = np.load(os.path.join(base, stem + ".npy"))
        b = np.load(os.path.join(this, stem + ".npy"))
        totals["shots"] += 1
        totals["pixels"] += int(a.size // 3)
        if a.shape != b.shape:
            problems.append("%s: frame size %s, was %s" % (label, b.shape, a.shape))
        elif a.tobytes() != b.tobytes():
            differ = (a != b).any(axis=-1)
            problems.append("%s: %d pixels differ (largest step %d)" % (
                label, int(differ.sum()),
                int(np.abs(a.astype(np.int16) - b.astype(np.int16)).max())))
        arrays_a, pipeline_a = _archive(os.path.join(base, stem + ".zip"))
        arrays_b, pipeline_b = _archive(os.path.join(this, stem + ".zip"))
        for name in sorted(set(arrays_a) | set(arrays_b)):
            if name not in arrays_a or name not in arrays_b:
                problems.append("%s: table array %s is in one export only" % (label, name))
                continue
            if name in WALL_CLOCK_ARRAYS:
                continue
            totals["arrays"] += 1
            if arrays_a[name] != arrays_b[name]:
                problems.append("%s: table array %s differs (%s %s, was %s %s)" % (
                    label, name, arrays_b[name][0], arrays_b[name][1],
                    arrays_a[name][0], arrays_a[name][1]))
        for field in STATE_FIELDS:
            if pipeline_a.get(field) != pipeline_b.get(field):
                problems.append("%s: %s is %r, was %r" % (
                    label, field, pipeline_b.get(field), pipeline_a.get(field)))
        for field in WORK_FIELDS:
            if pipeline_a.get(field) != pipeline_b.get(field):
                work.append("%s: %s %r -> %r" % (
                    label, field, pipeline_a.get(field), pipeline_b.get(field)))
    for directory in (base, this):
        for entry in os.listdir(directory):
            if entry.endswith(".zip"):
                with zipfile.ZipFile(os.path.join(directory, entry)) as archive:
                    totals["bytes"] += sum(i.file_size for i in archive.infolist()
                                           if i.filename.endswith(".npy"))
    totals["bytes"] //= 2
    return problems, work, totals, (base_index["driver"], this_index["driver"])


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--base", help="the checkout to compare this one with")
    parser.add_argument("--renderers", default="Classic,HD_High")
    parser.add_argument("--maps", help="comma-separated (default: every golden map)")
    parser.add_argument("--out", help="keep what was captured here")
    parser.add_argument("--hd-sky", choices=("procedural", "panorama", "none"),
                        help="give every map this HD sky (procedural: the sun, its "
                             "shadow map, clouds and the sky light volume, which no "
                             "stock map switches on)")
    parser.add_argument("--display-mode",
                        help="the 3D view's brush display mode for every shot "
                             "(Textured, Solid Lit, Wireframe)")
    parser.add_argument("--one-at-a-time", action="store_true",
                        help="compare this checkout with itself drawing one "
                             "object a draw where it has a table draw (%s), "
                             "instead of with --base" % ", ".join(ONE_AT_A_TIME_SWITCHES))
    parser.add_argument("--dump", help=argparse.SUPPRESS)       # internal
    parser.add_argument("--tree", default=ROOT, help=argparse.SUPPRESS)
    parser.add_argument("--renderer", help=argparse.SUPPRESS)
    args = parser.parse_args(argv)

    if os.environ.get("PYTHONHASHSEED") != "0":
        environment = dict(os.environ, PYTHONHASHSEED="0")
        environment.setdefault("PYOPENGL_ERROR_CHECKING", "0")
        return subprocess.call([sys.executable, os.path.abspath(__file__)]
                               + list(sys.argv[1:] if argv is None else argv),
                               env=environment)
    if args.dump:
        tree = os.path.abspath(args.tree)
        sys.path.insert(0, tree)
        from tests.helpers import golden
        names = args.maps.split(",") if args.maps else list(golden.MAPS)
        capture(tree, args.renderer, names, args.dump,
                {"hd_sky": args.hd_sky} if args.hd_sky else None)
        sys.stdout.flush()
        os._exit(0)
    if args.one_at_a_time:
        args.base = ROOT
    if not args.base:
        parser.error("--base is required")
    if args.display_mode:
        os.environ["FIO_VERIFY_DISPLAY_MODE"] = args.display_mode
    if args.out:
        # Each checkout is captured from its own directory: a relative
        # --out would put the base's shots under the base checkout.
        args.out = os.path.abspath(args.out)

    import tempfile
    failed = False
    with tempfile.TemporaryDirectory(prefix="fio-verify-") as scratch:
        for renderer in args.renderers.split(","):
            directories = []
            for label, tree in (("base", os.path.abspath(args.base)), ("this", ROOT)):
                directory = os.path.join(args.out or scratch, renderer, label)
                command = [sys.executable, os.path.abspath(__file__), "--dump", directory,
                           "--tree", tree, "--renderer", renderer]
                if args.maps:
                    command += ["--maps", args.maps]
                if args.hd_sky:
                    command += ["--hd-sky", args.hd_sky]
                environment = dict(os.environ)
                if args.one_at_a_time and label == "base":
                    environment["FIO_VERIFY_ONE_AT_A_TIME"] = "1"
                status = subprocess.call(command, cwd=tree, env=environment,
                                         stdout=subprocess.DEVNULL
                                         if not os.environ.get("FIO_VERIFY_VERBOSE") else None)
                if status:
                    print("%s: capture of %s failed (%d)" % (renderer, label, status))
                    return 2
                directories.append(directory)
            problems, work, totals, drivers = compare(*directories)
            print("%s%s (%s)" % (renderer, " with a %s sky" % args.hd_sky
                                 if args.hd_sky else "", drivers[1]))
            for line in problems:
                print("  DIFFERENT  " + line)
            for line in work:
                print("  work       " + line)
            print("  not compared (wall clock): %s" % ", ".join(WALL_CLOCK_ARRAYS))
            print("  %s: %d shots, %s pixels, %d table arrays (%s bytes) compared" % (
                "identical" if not problems else "%d differences" % len(problems),
                totals["shots"], format(totals["pixels"], ","), totals["arrays"],
                format(totals["bytes"], ",")))
            failed = failed or bool(problems)
    return 1 if failed else 0


if __name__ == "__main__":
    status = main()
    sys.stdout.flush()
    os._exit(status)
