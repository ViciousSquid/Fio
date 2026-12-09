"""A quick tap can go down and up within one event pump (adb taps always
do; fingers do when a heavy world drops the frame rate). The touch controls
only see the fingers down when a frame samples them, so such a tap must
still press its button for one frame."""

from types import SimpleNamespace

import pytest

from player.input.state import ACTION_PAUSE, InputState
from player.platform.android import AndroidHost
from player.platform.base import FrameCallbacks, HostConfig
from player.platform.desktop import DesktopHost

FINGERDOWN, FINGERUP, FINGERMOTION, QUIT = 1, 2, 3, 99


def _finger(kind, x, y, finger=7):
    return SimpleNamespace(type=kind, finger_id=finger, x=x, y=y)


class _Events:
    def __init__(self):
        self.queue = []

    def get(self):
        events, self.queue = self.queue, []
        return events


@pytest.fixture(params=[AndroidHost, DesktopHost])
def host(request):
    host = request.param(HostConfig(), FrameCallbacks())
    host.width, host.height = 2400, 1080
    host._pg = SimpleNamespace(FINGERDOWN=FINGERDOWN, FINGERUP=FINGERUP, FINGERMOTION=FINGERMOTION,
                               QUIT=QUIT, VIDEORESIZE=98, MOUSEBUTTONDOWN=97, MOUSEMOTION=96,
                               event=_Events())
    host.input_state = InputState()
    return host


def _frame(host, *events):
    """One iteration of the host loop's input half."""
    host._pg.event.queue.extend(events)
    host.input_state.begin_frame()
    host._lift_quick_taps()
    host._pump_events()
    host.touch.apply(host.input_state, host._pointers, host.width, host.height)
    return host.input_state


def test_a_tap_within_one_pump_presses_pause_once(host):
    x, y = .95, .07          # the Pause button's centre (player/input/touch.py)
    state = _frame(host, _finger(FINGERDOWN, x, y), _finger(FINGERUP, x, y))
    assert state.just_pressed(ACTION_PAUSE)
    state = _frame(host)
    assert not state.is_down(ACTION_PAUSE)
    assert host._pointers == {}


def test_a_held_finger_is_lifted_when_it_lifts(host):
    x, y = .95, .07
    assert _frame(host, _finger(FINGERDOWN, x, y)).just_pressed(ACTION_PAUSE)
    assert _frame(host).is_down(ACTION_PAUSE)
    state = _frame(host, _finger(FINGERUP, x, y))
    assert not state.is_down(ACTION_PAUSE)
    assert host._pointers == {}


def test_a_new_touch_after_a_quick_tap_stays_down(host):
    x, y = .95, .07
    _frame(host, _finger(FINGERDOWN, x, y), _finger(FINGERUP, x, y), _finger(FINGERDOWN, x, y))
    assert _frame(host).is_down(ACTION_PAUSE)
