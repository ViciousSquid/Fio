"""tools/run_qt_suite_shard.py: one module cannot hold a whole shard hostage.

A Windows ARM64 shard once hung in a single test until the 90-min job limit,
and the 25 modules after it never ran. The runner now stops a module's
process after MODULE_TIMEOUT_SECONDS, counts it as failed and carries on.

A test that makes no progress for TEST_HANG_SECONDS is hung: its process is
stopped then, and the module is run once more in a fresh process (on the
ARM64 runners the main thread now and then stops inside Qt's native
processEvents, a different module each time). A failing module is not.

A module that shows real message boxes (marked native_message_box) runs on
the windows platform where offscreen cannot show one: Windows with Qt 5.15.2.
"""

import os
import subprocess
import sys
import time
from pathlib import Path

import tools.run_qt_suite_shard as runner
from tools.qt_shard_heartbeat import failures_path
from tools.run_qt_suite_shard import (HEARTBEAT_PLUGIN, MODULE_TIMEOUT_SECONDS,
                                      TEST_HANG_SECONDS, TEST_STACK_DUMP_SECONDS,
                                      collect_modules, message_boxes_need_native_platform,
                                      partition_modules, run_module)

ROOT = Path(runner.__file__).resolve().parents[1]


def test_a_module_that_finishes_reports_its_exit_code(tmp_path):
    assert run_module([sys.executable, "-c", "raise SystemExit(3)"], tmp_path,
                      poll=0.05) == (3, None)
    assert run_module([sys.executable, "-c", "pass"], tmp_path, poll=0.05) == (0, None)


def test_a_module_that_hangs_is_stopped_and_reported(tmp_path):
    started = time.monotonic()
    returncode, stopped = run_module(
        [sys.executable, "-c", "import time; time.sleep(60)"], tmp_path,
        timeout=1, poll=0.05)
    assert returncode is None and "still running" in stopped
    assert time.monotonic() - started < 30


def test_a_test_that_makes_no_progress_is_stopped_long_before_the_module_limit(tmp_path):
    started = time.monotonic()
    returncode, stopped = run_module(
        [sys.executable, "-c", "import time; time.sleep(60)"], tmp_path,
        heartbeat=tmp_path / "beat", hang_after=1, poll=0.05)
    assert returncode is None and "no progress" in stopped
    assert time.monotonic() - started < 30


def test_a_module_whose_tests_keep_ending_is_not_stopped(tmp_path):
    beat = tmp_path / "beat"
    child = ("import os, time\n"
             "for _ in range(15):\n"
             "    open(%r, 'a').close(); os.utime(%r, None); time.sleep(0.2)\n"
             % (str(beat), str(beat)))
    assert run_module([sys.executable, "-c", child], tmp_path, heartbeat=beat,
                      hang_after=1, poll=0.05) == (0, None)


def test_the_heartbeat_plugin_marks_each_test(tmp_path):
    (tmp_path / "test_two.py").write_text(
        "import os\n"
        "def test_a():\n    assert os.path.exists(os.environ['FIO_SHARD_HEARTBEAT'])\n"
        "def test_b(): pass\n")
    beat = tmp_path / "beat"
    env = dict(os.environ, FIO_SHARD_HEARTBEAT=str(beat),
               PYTHONPATH=os.pathsep.join([str(ROOT), os.environ.get("PYTHONPATH", "")]))
    result = subprocess.run(
        [sys.executable, "-m", "pytest", "-q", "-p", HEARTBEAT_PLUGIN,
         "-p", "no:cacheprovider", "test_two.py"],
        cwd=tmp_path, env=env, capture_output=True, text=True, timeout=120)
    assert result.returncode == 0, result.stdout + result.stderr
    assert beat.is_file()


def test_stacks_are_dumped_before_a_hung_test_is_stopped():
    assert 0 < TEST_STACK_DUMP_SECONDS < TEST_HANG_SECONDS < MODULE_TIMEOUT_SECONDS / 2


def _run_shard(monkeypatch, outcomes):
    """main() on one module of 2 tests, whose runs end as *outcomes* says, in
    order: "pass", "fail", "hang" or "fail, then hang". Returns (exit code,
    runs made)."""
    runs = []

    def fake_run_module(command, cwd, env=None, heartbeat=None, **kwargs):
        outcome = outcomes[len(runs)]
        runs.append(outcome)
        if outcome == "fail, then hang":
            with open(failures_path(heartbeat), "w") as out:
                out.write("tests/test_m.py::test_a\n")
            outcome = "hang"
        if outcome == "hang":
            return None, "had a test that made no progress for 6 min"
        report = Path(command[command.index("--junitxml") + 1])
        report.write_text('<testsuite tests="2"></testsuite>')
        return (0 if outcome == "pass" else 1), None

    monkeypatch.setattr(runner, "collect_modules",
                        lambda root, marker, native=None: {"tests/test_m.py": 2})
    monkeypatch.setattr(runner, "run_module", fake_run_module)
    monkeypatch.setattr(sys, "argv", ["run", "--shard-count", "1", "--shard-index", "0"])
    monkeypatch.chdir(ROOT)
    return runner.main(), runs


def test_a_module_that_hung_once_is_run_again_and_can_pass(monkeypatch, capsys):
    code, runs = _run_shard(monkeypatch, ["hang", "pass"])
    assert (code, runs) == (0, ["hang", "pass"])
    assert "hung and were run again" in capsys.readouterr().out


def test_a_module_that_hangs_every_time_fails_the_shard(monkeypatch):
    assert _run_shard(monkeypatch, ["hang"] * (runner.HANG_RETRIES + 1)) \
        == (1, ["hang"] * (runner.HANG_RETRIES + 1))


def test_a_module_that_failed_and_then_hung_is_not_run_again(monkeypatch, capsys):
    """A retry would run the failed test again, and could pass."""
    assert _run_shard(monkeypatch, ["fail, then hang", "pass"]) == (1, ["fail, then hang"])
    assert "tests/test_m.py::test_a" in capsys.readouterr().out


def test_the_heartbeat_plugin_lists_the_tests_that_fail(tmp_path):
    (tmp_path / "test_mixed.py").write_text(
        "def test_ok(): pass\ndef test_bad(): assert False\n")
    beat = tmp_path / "beat"
    env = dict(os.environ, FIO_SHARD_HEARTBEAT=str(beat),
               PYTHONPATH=os.pathsep.join([str(ROOT), os.environ.get("PYTHONPATH", "")]))
    subprocess.run(
        [sys.executable, "-m", "pytest", "-q", "-p", HEARTBEAT_PLUGIN,
         "-p", "no:cacheprovider", "test_mixed.py"],
        cwd=tmp_path, env=env, capture_output=True, text=True, timeout=120)
    assert runner.recorded_failures(beat) == ["test_mixed.py::test_bad"]


def test_a_failing_module_is_not_run_again(monkeypatch):
    assert _run_shard(monkeypatch, ["fail", "pass"]) == (1, ["fail"])


def test_partition_keeps_every_module_exactly_once():
    counts = {"m%02d.py" % i: (i * 7) % 23 + 1 for i in range(40)}
    shards = partition_modules(counts, 6)
    placed = [module for shard in shards for module, _ in shard]
    assert sorted(placed) == sorted(counts)


def test_message_boxes_leave_offscreen_only_where_qt_5_15_2_cannot_show_them():
    need = message_boxes_need_native_platform
    # Windows x64 (PyQt5-Qt5 5.15.2): QMessageBox's show dereferences the
    # offscreen platform's missing native interface.
    assert need("win32", "offscreen", "5.15.2")
    assert need("win32", "offscreen:fontengine=freetype", "5.15.2")
    # Qt 5.15.10 gave the offscreen platform a native interface (ARM64's
    # wheel, Linux and macOS have a newer Qt); on a real platform there is one.
    assert not need("win32", "offscreen", "5.15.10")
    assert not need("win32", "offscreen", "5.15.16")
    assert not need("win32", "windows", "5.15.2")
    assert not need("linux", "offscreen", "5.15.2")
    assert not need("darwin", "offscreen", "5.15.2")


def test_a_module_can_be_run_with_its_own_environment(tmp_path):
    import os
    probe = [sys.executable, "-c",
             "import os; raise SystemExit(0 if os.environ.get('QT_QPA_PLATFORM') "
             "== 'windows' else 5)"]
    assert run_module(probe, tmp_path, env=dict(os.environ, QT_QPA_PLATFORM="windows")) \
        == (0, None)
    assert run_module(probe, tmp_path, env=dict(os.environ, QT_QPA_PLATFORM="offscreen")) \
        == (5, None)


def test_modules_that_show_message_boxes_are_found_by_their_marker(tmp_path, monkeypatch):
    (tmp_path / "pytest.ini").write_text(
        "[pytest]\nmarkers =\n    qt: q\n    native_message_box: m\n")
    (tmp_path / "test_boxes.py").write_text(
        "import pytest\npytestmark = [pytest.mark.qt, pytest.mark.native_message_box]\n"
        "def test_a(): pass\ndef test_b(): pass\n")
    (tmp_path / "test_plain.py").write_text(
        "import pytest\npytestmark = pytest.mark.qt\ndef test_c(): pass\n")
    monkeypatch.chdir(tmp_path)
    native = set()
    counts = collect_modules(tmp_path, "qt", native)
    assert counts == {"test_boxes.py": 2, "test_plain.py": 1}
    assert native == {"test_boxes.py"}


def test_the_desktop_style_module_is_marked():
    import ast
    from tests.helpers.paths import repo_path
    tree = ast.parse(open(repo_path("tests", "editor", "test_desktop_style.py")).read())
    marks = [node.attr for node in ast.walk(tree)
             if isinstance(node, ast.Attribute) and isinstance(node.value, ast.Attribute)
             and node.value.attr == "mark"]
    assert "native_message_box" in marks
