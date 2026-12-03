"""The three-barrel trial (tools/barrel_trial.py) in the Qt tier: one barrel
of each wreck set off in the real game, and what is around it pushed."""

import importlib.util
import os

import pytest

pytest.importorskip("PyQt5")

pytestmark = [pytest.mark.qt, pytest.mark.integration, pytest.mark.slow]

_TOOL = os.path.join(os.path.dirname(__file__), "..", "..", "tools", "barrel_trial.py")


def _trial():
    spec = importlib.util.spec_from_file_location("barrel_trial", _TOOL)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def test_one_barrel_of_each_wreck_pushes_what_is_around_it(qt_app):
    trial = _trial()
    report = trial.run_trial(qt_app)
    assert [b["wreck"] for b in report["barrels"]] == ["pieces", "husk", "launched"]
    assert report["passed"], trial.markdown(report)
