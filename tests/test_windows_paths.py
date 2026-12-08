"""Every tracked path can be checked out on Windows.

A colon (or any of ``<>"|?*``, a control character, a trailing dot or space,
or a reserved device name) in one path made every Windows job fail at
checkout, before a test ran.
"""

import re
import shutil
import subprocess

import pytest

from tests.helpers.paths import REPO_ROOT

_INVALID = re.compile(r'[<>:"|?*\x00-\x1f]')
_RESERVED = re.compile(r'^(con|prn|aux|nul|com[0-9]|lpt[0-9])(\..*)?$', re.IGNORECASE)


def _tracked():
    if shutil.which("git") is None:
        pytest.skip("git is not installed")
    result = subprocess.run(["git", "ls-files", "-z"], cwd=REPO_ROOT,
                            capture_output=True)
    if result.returncode != 0:
        pytest.skip("not a git checkout")
    return [p for p in result.stdout.decode("utf-8").split("\0") if p]


def test_every_tracked_path_is_a_valid_windows_path():
    bad = [path for path in _tracked()
           if any(_INVALID.search(part) or _RESERVED.match(part)
                  or part.endswith((".", " ")) for part in path.split("/"))]
    assert bad == []
