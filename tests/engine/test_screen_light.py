"""Emissive screens light what is in front of them (engine.screen_light)."""
import json
import subprocess
import sys

import numpy as np
import pytest

from engine import gui_models
from engine import screen_light as sl
from tests.helpers.paths import REPO_ROOT, repo_path

pytestmark = pytest.mark.qt


@pytest.fixture
def qapp():
    from PyQt5.QtWidgets import QApplication
    return QApplication.instance() or QApplication([])


@pytest.fixture
def terminals(tmp_path):
    """Generate the email-terminal room without adding it to shipped maps."""
    from editor.things import Thing

    out = tmp_path / 'Email_Terminals_Test.json'
    subprocess.run([
        sys.executable, repo_path('tools', 'make_email_terminals_test_map.py'),
        '--out', str(out),
    ], check=True, cwd=REPO_ROOT, capture_output=True)
    data = json.loads(out.read_text(encoding='utf-8'))
    return [Thing.from_dict(t) for t in data['things']]


def _settle(lights, things, batch):
    sl_batch, sl.BATCH = sl.BATCH, batch
    try:
        out = None
        for tick in range(200):
            out = lights.lights([], things, structure=1)
            if out is not None and not lights._waiting:
                break
        return out
    finally:
        sl.BATCH = sl_batch


def test_the_shipped_screen_models_are_marked_emissive():
    for path in ('assets/models/1970s/Terminal_70s.obj', 'assets/models/Retro_CRT_Monitor.obj',
                 'assets/models/Flat_Panel_Monitor.obj', 'assets/models/Info_Kiosk.obj'):
        screens = gui_models.screens(path)
        assert screens and all(s.emissive for s in screens.values()), path


def test_green_terminals_cast_green_light_in_front_of_them(qapp, terminals):
    lights = sl.ScreenLights()
    out = _settle(lights, terminals, batch=False)
    assert out is not None and len(out[0]) == 40
    colours = out[1]
    assert (colours[:, 1] > colours[:, 0]).all() and (colours[:, 1] > colours[:, 2]).all()
    # A light volume, lit from just in front of the screen.
    assert (out[6][:, 0] > 0).all() and (out[6][:, 3] == 1.0).all()
    # One look for many pages: far fewer measurements than screens.
    assert lights.measured < 40


def test_batching_makes_a_few_lights_of_forty_terminals(qapp, terminals):
    out = _settle(sl.ScreenLights(), terminals, batch=True)
    assert out is not None and 1 <= len(out[0]) <= 10


def test_a_prop_can_switch_its_screen_off(qapp, terminals):
    things = terminals
    for thing in things:
        thing.properties['emissive'] = False
    assert _settle(sl.ScreenLights(), things, batch=True) is None


def test_the_answer_is_the_same_tuple_while_nothing_changes(qapp, terminals):
    lights = sl.ScreenLights()
    things = terminals
    first = _settle(lights, things, batch=True)
    assert lights.lights([], things, structure=1) is first


def test_light_colour_keeps_its_hue():
    c = sl.light_colour([10, 200, 40])
    assert c.max() == pytest.approx(1.0)
    assert np.argmax(c) == 1
    assert sl.light_colour([0, 0, 0]).max() == 0.0


def test_joined_with_the_brushes_lights():
    base = (np.zeros((2, 3)), np.ones((2, 3), np.float32), np.ones((2, 2), np.float32),
            np.ones(2, bool), np.zeros(2, np.float32))
    screens = (np.ones((1, 3)), np.ones((1, 3), np.float32), np.ones((1, 2), np.float32),
               np.ones(1, bool), np.zeros(1, np.float32), np.zeros((1, 4), np.float32),
               np.ones((1, 4), np.float32), np.ones((1, 3)))
    joined = sl.join(base, screens)
    assert len(joined) == 8 and len(joined[0]) == 3
    assert (joined[6][:2] == 0).all() and (joined[6][2] == 1).all()
