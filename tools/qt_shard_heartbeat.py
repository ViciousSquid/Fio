"""pytest plugin for tools/run_qt_suite_shard.py: a sign of life per test.

Touches the file named by ``FIO_SHARD_HEARTBEAT`` as every test starts and
as it ends. The runner reads the file's age: a test that has not ended
TEST_HANG_SECONDS after it started is hung, and its process is stopped.
Nothing is done without the variable, so the plugin is inert elsewhere.
"""

import os

_PATH = os.environ.get("FIO_SHARD_HEARTBEAT")


def beat(path=_PATH):
    if not path:
        return
    try:
        with open(path, "a"):
            pass
        os.utime(path, None)
    except OSError:
        pass


def pytest_runtest_logstart(nodeid, location):
    beat()


def pytest_runtest_logfinish(nodeid, location):
    beat()
