#!/usr/bin/env python3
"""Run a marked pytest suite as isolated test-module processes across shards.

The Windows Qt suite shares a QApplication and several native Qt objects when
run as one process. A native Qt failure can terminate that process before the
remaining tests execute. This runner keeps every selected test, balances whole
test modules across independent CI jobs, and runs each module in a fresh
Python process so one module cannot corrupt or terminate another.

A module whose process hangs -- a test that never ends, which is not the
same as a test that fails -- is stopped and run once more in a fresh process
(HANG_RETRIES). On the Windows ARM64 runners the main thread now and then
stops inside Qt's native ``processEvents`` in a window fixture, in a
different module each time and never on x64; a second run of the module
passes. A failing test is never run again: it fails the shard, and so does a
module that hangs after one of its tests has failed.
"""

from __future__ import annotations

import argparse
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import xml.etree.ElementTree as ET

# Opt-in tiers (benchmark, soak) are deselected rather than collected and
# skipped: each selected module costs this runner a whole interpreter start.
DEFAULT_MARKER = "qt and not gl and not benchmark and not soak"

#: Wall-clock limit for one module's pytest process. The slowest module on
#: the Windows ARM64 runners takes ~23 min; a hung test otherwise holds the
#: whole shard until the job timeout and every later module goes unreported.
MODULE_TIMEOUT_SECONDS = 30 * 60

#: A single test running this long gets every thread's stack dumped (pytest's
#: faulthandler_timeout; it does not stop the test), so a hang names its
#: cause. The slowest single tests take well under a minute.
TEST_STACK_DUMP_SECONDS = 5 * 60

#: A single test (setup, call and teardown) still running this long is hung:
#: its process is stopped (after TEST_STACK_DUMP_SECONDS has dumped its
#: stacks), so a hang costs minutes, not MODULE_TIMEOUT_SECONDS. The slowest
#: tests on the Windows ARM64 runners average ~13 s.
TEST_HANG_SECONDS = 6 * 60

#: Times a module whose process hung is run again, in a fresh process.
HANG_RETRIES = 1

#: The pytest plugin that tells the runner each test started and ended.
HEARTBEAT_PLUGIN = "tools.qt_shard_heartbeat"

#: Marks a test module that shows real QMessageBoxes (pytest.ini).
NATIVE_MESSAGE_BOX_MARKER = "native_message_box"

#: The first Qt whose offscreen platform has a native interface (0x050F0A).
OFFSCREEN_NATIVE_INTERFACE_QT = (5, 15, 10)


def message_boxes_need_native_platform(platform=None, qpa=None, qt_version=None):
    """Whether modules marked ``native_message_box`` must leave offscreen.

    On Windows, ``QMessageBox::showEvent`` asks the platform's native
    interface for the window's handle (to grey out the title bar's Close
    item) without checking it has one. Qt 5.15.2's offscreen platform has
    none -- Qt 5.15.10 added it -- so every message box shown there is an
    access violation that kills the module's process. 5.15.2 is the Qt every
    Windows x64 install of PyQt5 gets (PyQt5-Qt5 publishes no newer Windows
    x64 wheel). The editor runs on the ``windows`` platform, which has the
    interface; such a module runs on it here too, every test as written.
    """
    platform = sys.platform if platform is None else platform
    qpa = os.environ.get("QT_QPA_PLATFORM", "") if qpa is None else qpa
    if platform != "win32" or qpa.split(":")[0] != "offscreen":
        return False
    if qt_version is None:
        try:
            from PyQt5.QtCore import QT_VERSION_STR
        except ImportError:
            return False
        qt_version = QT_VERSION_STR
    parts = tuple(int(p) for p in str(qt_version).split(".")[:3] if p.isdigit())
    return parts < OFFSCREEN_NATIVE_INTERFACE_QT


def run_module(command, cwd, timeout=MODULE_TIMEOUT_SECONDS, env=None,
               heartbeat=None, hang_after=TEST_HANG_SECONDS, poll=1.0):
    """Run one module's pytest process; ``(returncode, stopped)``.

    *stopped* is None when the process ended by itself. Otherwise it was
    killed (returncode None) and *stopped* says why: it ran past *timeout*
    seconds in all, or -- given the *heartbeat* file the process touches as
    each test starts and ends -- it went *hang_after* seconds without
    touching it (the clock starts with the process, so a hang before the
    first test counts too).
    """
    process = subprocess.Popen(command, cwd=cwd,
                               env=os.environ.copy() if env is None else env)
    started = time.monotonic()
    started_wall = time.time()
    while True:
        try:
            return process.wait(timeout=poll), None
        except subprocess.TimeoutExpired:
            pass
        stopped = None
        if time.monotonic() - started > timeout:
            stopped = f"was still running after {timeout / 60:g} min"
        elif heartbeat is not None:
            try:
                last = max(os.path.getmtime(heartbeat), started_wall)
            except OSError:
                last = started_wall
            if time.time() - last > hang_after:
                stopped = (f"had a test that made no progress for "
                           f"{hang_after / 60:g} min")
        if stopped is not None:
            process.kill()
            process.wait()
            return None, stopped


def recorded_failures(heartbeat) -> list[str]:
    """The tests the heartbeat plugin saw fail in the run with *heartbeat*."""
    from tools.qt_shard_heartbeat import failures_path
    try:
        with open(failures_path(heartbeat), encoding="utf-8") as listed:
            return [line.strip() for line in listed if line.strip()]
    except OSError:
        return []


class _CollectedModules:
    def __init__(self, root: Path) -> None:
        self.root = root
        self.counts: dict[str, int] = {}
        #: Modules with a test marked native_message_box.
        self.native: set[str] = set()

    def pytest_collection_finish(self, session) -> None:
        for item in session.items:
            path = Path(str(item.path)).resolve()
            relative = path.relative_to(self.root).as_posix()
            self.counts[relative] = self.counts.get(relative, 0) + 1
            if item.get_closest_marker(NATIVE_MESSAGE_BOX_MARKER) is not None:
                self.native.add(relative)


def collect_modules(root: Path, marker: str, native=None) -> dict[str, int]:
    """Test counts by module; *native*, a set, gets the modules marked
    ``native_message_box``."""
    import pytest

    collector = _CollectedModules(root)
    result = pytest.main(
        ["--collect-only", "-q", "-m", marker],
        plugins=[collector],
    )
    if int(result) != 0:
        raise RuntimeError(f"pytest collection failed with exit code {int(result)}")
    if not collector.counts:
        raise RuntimeError(f"no tests collected for marker: {marker}")
    if native is not None:
        native.update(collector.native)
    return collector.counts


def partition_modules(
    counts: dict[str, int], shard_count: int
) -> list[list[tuple[str, int]]]:
    """Greedily balance whole modules by collected test count."""
    shards: list[list[tuple[str, int]]] = [[] for _ in range(shard_count)]
    loads = [0] * shard_count
    ordered = sorted(counts.items(), key=lambda pair: (-pair[1], pair[0]))
    for module, count in ordered:
        target = min(range(shard_count), key=lambda index: (loads[index], index))
        shards[target].append((module, count))
        loads[target] += count
    for shard in shards:
        shard.sort(key=lambda pair: pair[0])
    return shards


def junit_test_count(path: Path) -> int:
    root = ET.parse(path).getroot()
    if root.get("tests") is not None:
        return int(root.get("tests", "0"))
    return sum(int(suite.get("tests", "0")) for suite in root.findall(".//testsuite"))


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--shard-count", type=int, required=True)
    parser.add_argument("--shard-index", type=int, required=True)
    parser.add_argument("--marker", default=DEFAULT_MARKER)
    args = parser.parse_args()

    if args.shard_count < 1:
        parser.error("--shard-count must be at least 1")
    if not 0 <= args.shard_index < args.shard_count:
        parser.error("--shard-index must be between 0 and --shard-count - 1")

    root = Path(__file__).resolve().parents[1]
    os.chdir(root)
    os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")

    native_modules: set[str] = set()
    try:
        counts = collect_modules(root, args.marker, native_modules)
    except Exception as exc:
        print(f"ERROR: {exc}", file=sys.stderr)
        return 2

    shards = partition_modules(counts, args.shard_count)
    selected = shards[args.shard_index]
    expected_total = sum(count for _, count in selected)
    all_total = sum(counts.values())
    print(
        f"Collected {all_total} tests in {len(counts)} modules; "
        f"shard {args.shard_index + 1}/{args.shard_count}: "
        f"{expected_total} tests in {len(selected)} modules.",
        flush=True,
    )

    if not selected:
        print("This shard has no assigned test modules.", flush=True)
        return 0

    failed_modules: list[str] = []
    hung_modules: list[str] = []
    executed_total = 0
    native_platform = message_boxes_need_native_platform()

    with tempfile.TemporaryDirectory(prefix="fio-qt-shard-") as temp_dir:
        temp_root = Path(temp_dir)
        for module_index, (module, expected_count) in enumerate(selected, start=1):
            print(
                f"\n[{module_index}/{len(selected)}] {module} "
                f"({expected_count} tests)",
                flush=True,
            )
            env = dict(os.environ)
            if native_platform and module in native_modules:
                env["QT_QPA_PLATFORM"] = "windows"
                print("  on the windows platform: it shows message boxes, which "
                      "Qt 5.15.2's offscreen platform cannot (see "
                      "message_boxes_need_native_platform)", flush=True)
            for attempt in range(HANG_RETRIES + 1):
                report = temp_root / f"module-{module_index:04d}-{attempt}.xml"
                heartbeat = temp_root / f"module-{module_index:04d}-{attempt}.beat"
                env["FIO_SHARD_HEARTBEAT"] = str(heartbeat)
                command = [
                    sys.executable,
                    "-m",
                    "pytest",
                    "-q",
                    "-p",
                    HEARTBEAT_PLUGIN,
                    "-m",
                    args.marker,
                    "-o",
                    f"faulthandler_timeout={TEST_STACK_DUMP_SECONDS}",
                    "--junitxml",
                    str(report),
                    module,
                ]
                returncode, stopped = run_module(command, root, env=env,
                                                 heartbeat=heartbeat)
                if stopped is None:
                    break
                print(
                    f"ERROR: {module} {stopped} and was stopped; the stack "
                    f"dump above shows where it was.",
                    flush=True,
                )
                failed_first = recorded_failures(heartbeat)
                if failed_first:
                    print(
                        f"Not running {module} again: before it hung, "
                        f"{len(failed_first)} test(s) failed:",
                        flush=True,
                    )
                    for nodeid in failed_first:
                        print(f"  {nodeid}", flush=True)
                    break
                if attempt < HANG_RETRIES:
                    if module not in hung_modules:
                        hung_modules.append(module)
                    print(
                        f"Running {module} again in a fresh process: it hung, "
                        f"it did not fail (see HANG_RETRIES).",
                        flush=True,
                    )

            observed_count = 0
            if report.is_file():
                try:
                    observed_count = junit_test_count(report)
                except (ET.ParseError, OSError, ValueError) as exc:
                    print(f"ERROR: could not read JUnit report: {exc}", flush=True)
            else:
                print("ERROR: pytest did not produce a JUnit report.", flush=True)

            executed_total += observed_count
            if observed_count != expected_count:
                print(
                    f"ERROR: expected {expected_count} tests, "
                    f"JUnit reports {observed_count}.",
                    flush=True,
                )
                failed_modules.append(module)
            if stopped is not None:
                if module not in failed_modules:
                    failed_modules.append(module)
            elif returncode != 0:
                print(
                    f"ERROR: pytest process exited with code {returncode}.",
                    flush=True,
                )
                if module not in failed_modules:
                    failed_modules.append(module)

    print(
        f"\nShard summary: {executed_total}/{expected_total} tests reported; "
        f"{len(failed_modules)} module(s) failed.",
        flush=True,
    )
    if hung_modules:
        print("Modules that hung and were run again:", flush=True)
        for module in hung_modules:
            print(f"  - {module}", flush=True)
            if os.environ.get("GITHUB_ACTIONS") == "true":
                print(f"::warning title=Hung test module::{module} hung and "
                      f"was run again in a fresh process", flush=True)
    if failed_modules:
        print("Failed modules:", flush=True)
        for module in failed_modules:
            print(f"  - {module}", flush=True)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
