"""Comparative benchmark: Python Fio and Rust Fio on the same maps and workloads.

    python fio-rs/bench/run.py [--maps M ...] [--frames 300] [--seconds 12]
                               [--out DIR] [--skip-python] [--skip-rust]

Every run is a fresh process on this machine. On macOS and Windows the runs
open their windows on the desktop; on Linux they need ``$DISPLAY`` (a
desktop, or ``Xvfb :99 &`` and ``DISPLAY=:99``). Each run's output is shown
as it comes and kept in ``--out`` as ``MAP.RENDERER.RUN.log``. For each map:

1. ``fio-rs/bench/python_fio.py``: Python Fio's suite (load, save, editor
   frame, 2D drawing, the Play tick and render frame, memory);
2. ``fio-app --bench-suite``: the same suite in Rust Fio;
3. ``tools/audit_play.py --loop``: Python Fio playing the map as shipped
   (its own threads and frame loop) for ``--seconds``: CPU by thread, memory;
4. ``fio-app --play-audit``: the same for Rust Fio.

Writes ``report.json`` (every raw result, plus the machine) and
``report.md`` (a table per map: Python, Rust, Python/Rust) to ``--out``.
``settings.ini`` and the maps are checked to be unchanged afterwards.
Build Rust Fio first: ``cargo build --release -p fio-app`` in ``fio-rs``.
"""
from __future__ import annotations

import argparse
import json
import os
import platform
import re
import subprocess
import sys
import threading
import time

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", ".."))
RUST = os.path.join(ROOT, "fio-rs", "target", "release", "fio-app")

DEFAULT_MAPS = ["MonsterTest.json", "_SHOWCASE.json", "conference_room.json",
                "Office_Floor.json", "Office_1970s.json"]  # in assets/theme_1970s.fiopak: unzip its maps/ for Python

# (label, what it tells, key in the suite results); lower is better.
SUITE_ROWS = [
    ("Map loading (ms)", "geometry and parsing", "load_ms"),
    ("Map saving (ms)", "serialisation", "save_ms"),
    ("Editor frame (ms)", "cost of keeping the editor up", "editor_frame_ms"),
    ("Editor frame, UI thread CPU (ms)", "", "editor_frame_cpu_ms"),
    ("2D drawing, 3 views (ms)", "orthographic drawing", "draw_2d_ms"),
    ("Play tick (ms)", "simulation", "play_tick_ms"),
    ("Render frame (ms)", "end-to-end rendering", "render_frame_ms"),
]


ARENAS = os.path.join(ROOT, "fio-rs", "diff", "maps")


def place_arena(size):
    """Copy diff/maps/Monster_Arena_<size>.json (teams x monsters per team,
    written by diff/python/make_monster_arena.py) into maps/ for the run:
    a sealed room where the teams fight to the last, the player walled off.
    Returns the file name in maps/."""
    src = os.path.join(ARENAS, "Monster_Arena_%s.json" % size)
    if not os.path.isfile(src):
        have = sorted(n[len("Monster_Arena_"):-5] for n in os.listdir(ARENAS) if n.startswith("Monster_Arena_"))
        sys.exit("run.py: no arena %s (have %s)" % (size, ", ".join(have)))
    name = "_bench_arena_%s.json" % size
    path = os.path.join(ROOT, "maps", name)
    if os.path.exists(path):
        sys.exit("run.py: %s exists; remove it first" % os.path.relpath(path, ROOT))
    with open(src, "rb") as f, open(path, "wb") as g:
        g.write(f.read())
    return name


def run(cmd, timeout, env=None, log=None, quiet=False):
    """Run *cmd*, its output shown as it comes (indented) and kept in *log*.
    Raises RuntimeError on a non-zero exit or after *timeout* seconds."""
    started = time.perf_counter()
    tail = []
    with open(log or os.devnull, "w", encoding="utf-8") as sink:
        proc = subprocess.Popen(cmd, cwd=ROOT, env=env, stdout=subprocess.PIPE,
                                stderr=subprocess.STDOUT, text=True, errors="replace")

        def pump():
            for line in proc.stdout:
                sink.write(line)
                tail.append(line.rstrip("\n"))
                del tail[:-40]
                if not quiet:
                    print("    " + line.rstrip("\n"), flush=True)

        reader = threading.Thread(target=pump, daemon=True)
        reader.start()
        try:
            code = proc.wait(timeout)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()
            reader.join(5)
            raise RuntimeError("%s timed out after %.0fs:\n%s" % (
                os.path.basename(cmd[1] if cmd[0] == sys.executable else cmd[0]),
                timeout, "\n".join(tail[-20:])))
        reader.join(5)
    took = time.perf_counter() - started
    if code != 0:
        raise RuntimeError("%s exited %d after %.1fs:\n%s" % (
            os.path.basename(cmd[1] if cmd[0] == sys.executable else cmd[0]),
            code, took, "\n".join(tail[-20:])))
    return took


def load(path):
    with open(path, encoding="utf-8") as f:
        return json.load(f)


def machine():
    info = {"platform": platform.platform(), "python": platform.python_version(),
            "cores": os.cpu_count()}
    try:
        with open("/proc/cpuinfo") as f:
            for line in f:
                if line.startswith("model name"):
                    info["cpu"] = line.split(":", 1)[1].strip()
                    break
        with open("/proc/meminfo") as f:
            info["mem_total_mb"] = round(int(f.readline().split()[1]) / 1024.0)
    except OSError:
        pass
    try:
        info["rustc"] = subprocess.run(["rustc", "--version"], stdout=subprocess.PIPE,
                                       text=True, check=False).stdout.strip()
    except OSError:
        pass
    return info


def snapshot():
    """settings.ini and the maps' bytes, to prove a run left them alone."""
    paths = [os.path.join(ROOT, "settings.ini")]
    maps = os.path.join(ROOT, "maps")
    paths += [os.path.join(maps, n) for n in sorted(os.listdir(maps))]
    out = {}
    for p in paths:
        if os.path.isfile(p):
            with open(p, "rb") as f:
                out[p] = f.read()
    return out


def set_renderer(name):
    """settings.ini's ``[Renderer] renderer`` line, set to *name*."""
    path = os.path.join(ROOT, "settings.ini")
    with open(path, encoding="utf-8") as f:
        text = f.read()
    text, n = re.subn(r"(?m)^renderer = .*$", "renderer = " + name, text, count=1)
    if n != 1:
        raise SystemExit("run.py: settings.ini has no renderer line")
    with open(path, "w", encoding="utf-8") as f:
        f.write(text)


def median(result, key):
    value = result.get(key) if result else None
    return value.get("median") if isinstance(value, dict) else None


def cores_total(audit):
    if not audit:
        return None
    if "cpu_cores_total" in audit:
        return audit["cpu_cores_total"]
    return round(sum(audit.get("cpu_cores_by_thread", {}).values()), 3)


def fmt(v):
    return "-" if v is None else ("%.3g" % v if abs(v) < 100 else "%.0f" % v)


def ratio(py, rs):
    return "-" if not py or not rs else "%.2fx" % (py / rs)


def markdown(report):
    lines = ["# Python Fio vs Rust Fio", ""]
    m = report["machine"]
    lines.append("Machine: %s, %s cores, %s MB; %s; Python %s; %s." % (
        m.get("cpu", "?"), m.get("cores"), m.get("mem_total_mb", "?"),
        m.get("platform"), m.get("python"), m.get("rustc", "rustc ?")))
    lines.append("Frames per Play run: %d; audit seconds: %g. Medians; Python/Rust "
                 "above 1 means Rust is faster (lower is better everywhere)."
                 % (report["frames"], report["seconds"]))
    lines.append("")
    for name, r in report["maps"].items():
        py, rs = r.get("python_suite"), r.get("rust_suite")
        pa, ra = r.get("python_audit"), r.get("rust_audit")
        lines.append("## %s" % name)
        if py or rs:
            any_ = py or rs
            lines.append("%s brushes, %s things. Adapters: Python %s; Rust %s." % (
                any_.get("brushes"), any_.get("things"),
                (py or {}).get("adapter", "-"), (rs or {}).get("adapter", "-")))
        lines.append("")
        lines.append("| Benchmark | What it tells | Python | Rust | Python/Rust |")
        lines.append("|---|---|---|---|---|")
        for label, tells, key in SUITE_ROWS:
            a, b = median(py, key), median(rs, key)
            lines.append("| %s | %s | %s | %s | %s |" % (label, tells, fmt(a), fmt(b), ratio(a, b)))
        a, b = median(rs, "load_with_textures_ms"), None
        lines.append("| Map loading with textures, Rust (ms) | Python preloads at start-up | - | %s | - |"
                     % fmt(median(rs, "load_with_textures_ms")))
        a, b = cores_total(pa), cores_total(ra)
        lines.append("| CPU utilisation, playing (cores busy) | are cores used | %s | %s | - |"
                     % (fmt(a), fmt(b)))
        a = (pa or {}).get("rss_mb", {}).get("playing")
        b = (ra or {}).get("rss_mb", {}).get("playing")
        lines.append("| Memory, playing (RSS MB) | memory overhead | %s | %s | %s |"
                     % (fmt(a), fmt(b), ratio(a, b)))
        a, b = (py or {}).get("rss_peak_mb"), (rs or {}).get("rss_peak_mb")
        lines.append("| Memory, suite peak (RSS MB) | | %s | %s | %s |" % (fmt(a), fmt(b), ratio(a, b)))
        for engine, audit in (("Python", pa), ("Rust", ra)):
            if audit:
                threads = ", ".join("%s %.2f" % kv for kv in audit.get("cpu_cores_by_thread", {}).items())
                lines.append("")
                lines.append("%s playing: %.1f ticks/s, %.1f paints/s; cores by thread: %s." % (
                    engine, audit.get("ticks_per_s", 0.0), audit.get("paints_per_s", 0.0), threads))
        for key, err in r.get("errors", {}).items():
            lines.append("")
            lines.append("**%s failed:** `%s`" % (key, err.splitlines()[0]))
        lines.append("")
    return "\n".join(lines) + "\n"


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--maps", nargs="*", default=DEFAULT_MAPS,
                    help="map file names in maps/")
    ap.add_argument("--arenas", nargs="*", default=[],
                    help="also run monster arenas, e.g. 4x12 8x64 8x128 (teams x "
                         "monsters per team, fighting; copied to maps/ for the run, "
                         "then removed)")
    ap.add_argument("--frames", type=int, default=300)
    ap.add_argument("--seconds", type=float, default=12.0)
    ap.add_argument("--out", default=os.path.join(HERE, "results"))
    ap.add_argument("--renderers", nargs="*", default=["Classic"],
                    help="Classic, HD_High: each map runs under each")
    ap.add_argument("--skip-python", action="store_true")
    ap.add_argument("--skip-rust", action="store_true")
    ap.add_argument("--skip-audit", action="store_true")
    ap.add_argument("--timeout", type=float, default=900.0,
                    help="seconds a run may take before it is stopped (plus 2x --seconds)")
    ap.add_argument("--quiet", action="store_true",
                    help="do not echo each run's output (it is still in the logs)")
    args = ap.parse_args()
    if sys.platform.startswith("linux") and "DISPLAY" not in os.environ:
        sys.exit("run.py: set DISPLAY (for example Xvfb :99 & export DISPLAY=:99)")
    if not args.skip_rust and not os.path.exists(RUST):
        sys.exit("run.py: build Rust Fio first (cargo build --release -p fio-app)")
    missing = [m for m in args.maps if not os.path.isfile(os.path.join(ROOT, "maps", m))]
    if missing:
        sys.exit("run.py: not in maps/: %s" % ", ".join(missing))
    os.makedirs(args.out, exist_ok=True)
    before = snapshot()
    crowds = []
    for size in args.arenas:
        crowds.append(place_arena(size))
    args.maps = list(args.maps) + crowds
    env = dict(os.environ)
    env.setdefault("PYOPENGL_ERROR_CHECKING", "0")
    py = sys.executable
    limit = args.timeout + 2 * args.seconds
    report = {"machine": machine(), "frames": args.frames, "seconds": args.seconds, "maps": {}}
    try:
        runs = [(n, r) for r in args.renderers for n in args.maps]
        for name, renderer in runs:
            # Both engines take the renderer from settings.ini (restored
            # below); Rust is also told on its command line.
            set_renderer(renderer)
            path = os.path.join(ROOT, "maps", name)
            stem = "%s.%s" % (os.path.splitext(name)[0], renderer)
            out = lambda kind, stem=stem: os.path.join(args.out, "%s.%s.json" % (stem, kind))
            jobs = []
            if not args.skip_python:
                jobs.append(("python_suite", [py, os.path.join(HERE, "python_fio.py"), path,
                                              "--out", out("python_suite"),
                                              "--frames", str(args.frames)]))
            if not args.skip_rust:
                jobs.append(("rust_suite", [RUST, "--map", path, "--renderer", renderer, "--bench-suite", out("rust_suite"),
                                            "--suite-frames", str(args.frames)]))
            if not args.skip_audit and not args.skip_python:
                jobs.append(("python_audit", [py, os.path.join(ROOT, "tools", "audit_play.py"), name,
                                              "--loop", "--seconds", str(args.seconds),
                                              "--json", out("python_audit")]))
            if not args.skip_audit and not args.skip_rust:
                jobs.append(("rust_audit", [RUST, "--map", path, "--renderer", renderer, "--play-audit", str(args.seconds),
                                            "--audit-json", out("rust_audit")]))
            entry = {"errors": {}}
            for key, cmd in jobs:
                print("%s [%s]: %s" % (name, renderer, key), flush=True)
                target = out(key)
                if os.path.exists(target):
                    os.remove(target)
                try:
                    log = os.path.join(args.out, "%s.%s.log" % (stem, key))
                    entry[key + "_s"] = round(run(cmd, limit, env, log, args.quiet), 1)
                    entry[key] = load(target)
                except (RuntimeError, subprocess.TimeoutExpired, OSError, ValueError) as e:
                    entry["errors"][key] = str(e)
                    print("  failed: %s" % str(e).splitlines()[0], flush=True)
            report["maps"]["%s [%s]" % (name, renderer)] = entry
    finally:
        for name in crowds:
            try:
                os.remove(os.path.join(ROOT, "maps", name))
            except OSError:
                pass
        after = snapshot()
        changed = [p for p in before if after.get(p) != before[p]]
        for p in changed:
            with open(p, "wb") as f:
                f.write(before[p])
        if changed:
            print("run.py: restored %s" % ", ".join(os.path.relpath(p, ROOT) for p in changed))
    with open(os.path.join(args.out, "report.json"), "w", encoding="utf-8") as f:
        json.dump(report, f, indent=1)
    with open(os.path.join(args.out, "report.md"), "w", encoding="utf-8") as f:
        f.write(markdown(report))
    print("run.py: wrote %s" % os.path.join(args.out, "report.md"))


if __name__ == "__main__":
    main()
