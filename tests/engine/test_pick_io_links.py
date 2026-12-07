"""The console's ``pick`` shows the picked entity's I/O wires
(engine/view_io_links.py, editor/io_system.resolve_entity_links).

Picking an entity resolves, once, every wire into and out of it; the play view
draws each as a dotted line whose dots scroll from the output's source to its
target, on the real clock, with a repaint timer that runs only while wires are
shown. Nothing is resolved, drawn or timed without a pick.
"""

import time

import glm
import numpy as np
import pytest

pytest.importorskip("PyQt5", reason="the console and the play view are Qt")

from PyQt5.QtGui import QColor, QImage, QPainter     # noqa: E402

import editor.io_system as io_system                 # noqa: E402
from editor.io_system import (OutputConnection, IOLink,  # noqa: E402
                              resolve_entity_links)
from tests.engine.test_console_pick import (          # noqa: E402,F401
    EYE, _click_centre, _close_console, _console, _door, _monster, play)
from tests.helpers.worlds import box_brush            # noqa: E402

pytestmark = pytest.mark.qt


def _wired_world():
    """A trigger wired to the door in front of the eye, and the door wired to
    a monster by name only (the legacy fallback)."""
    door = _door("door1", (300, 64, 0))
    monster = _monster("monster7", (500, 64, 400))
    trigger = box_brush("trig1", (300, 64, -600), (32, 32, 32), is_trigger=True)
    trigger['_io_connections'] = [OutputConnection(
        output_name="OnStartTouch", target_name="door1", input_name="Open",
        target_id=door['id'])]
    door['_io_connections'] = [OutputConnection(
        output_name="OnFullyOpen", target_name="monster7", input_name="Kill")]
    return door, monster, trigger


def _pick(host, view):
    _console(host, "pick")
    _close_console(view)
    _click_centre(view)


def _count_resolves(monkeypatch):
    calls = []
    real = io_system.resolve_entity_links

    def counting(*args, **kwargs):
        calls.append(args[0])
        return real(*args, **kwargs)

    monkeypatch.setattr(io_system, "resolve_entity_links", counting)
    return calls


def test_picking_resolves_wires_both_ways_from_source_to_target(play):
    door, monster, trigger = _wired_world()
    host, view, logic = play([monster], [door, trigger])
    _pick(host, view)
    assert host.console_handler.pick_selected is door
    links = {(link.output_name, link.input_name): (link, outgoing)
             for link, outgoing in view.io_links.links}
    assert set(links) == {("OnStartTouch", "Open"), ("OnFullyOpen", "Kill")}
    # Into the door: from the trigger to the door.
    wire, outgoing = links[("OnStartTouch", "Open")]
    assert wire.source is trigger and wire.target is door and not outgoing
    # Out of the door: from the door to the monster it names.
    wire, outgoing = links[("OnFullyOpen", "Kill")]
    assert wire.source is door and wire.target is monster and outgoing
    assert view.io_links.animating


def test_the_dots_scroll_from_the_trigger_to_the_door(play, qt_app):
    door, monster, trigger = _wired_world()
    door['_io_connections'] = []
    host, view, logic = play([monster], [door, trigger])
    _pick(host, view)
    # Wider, so the wire has room beside its label: the trigger at the left,
    # the door in the middle, on one screen row.
    view.resize(800, 200)
    qt_app.processEvents()
    view.projection_matrix = glm.perspective(glm.radians(60.0), 4.0, 1.0, 10000.0)
    overlay = view.io_links
    (link, outgoing), = overlay.links
    assert link.source is trigger and not outgoing
    start = view._world_to_screen(trigger['pos'])
    end = view._world_to_screen(door['pos'])
    assert start.x() < end.x() - 200 and abs(start.y() - end.y()) <= 1

    def row(elapsed):
        image = QImage(view.width(), view.height(), QImage.Format_RGB888)
        image.fill(QColor(0, 0, 0))
        painter = QPainter(image)
        overlay._started = time.perf_counter() - elapsed
        overlay.paint(painter)
        painter.end()
        stride = image.bytesPerLine()
        pixels = np.frombuffer(image.bits().asstring(image.byteCount()), np.uint8)
        line = pixels.reshape(view.height(), stride)[start.y(), :view.width() * 3]
        blue = line.reshape(view.width(), 3)[:, 2] > 150
        return blue[start.x() + 16:start.x() + 80].astype(float)

    before, after = row(0.0), row(0.1)       # 0.1 s apart: 6 px along
    assert before.any() and not before.all()
    lags = range(-7, 8)
    score = [np.dot(np.roll(before, lag)[8:-8], after[8:-8]) for lag in lags]
    shift = list(lags)[int(np.argmax(score))]
    assert shift > 0, f"dots moved {shift} px: towards the trigger, not the door"


def test_nothing_is_resolved_or_animated_without_a_pick(play, monkeypatch):
    calls = _count_resolves(monkeypatch)
    door, monster, trigger = _wired_world()
    host, view, logic = play([monster], [door, trigger])
    overlay = view.io_links
    assert overlay.links == [] and overlay._timer is None
    view.update()
    _console(host, "pick")              # armed, nothing selected yet
    _close_console(view)
    assert calls == [] and overlay._timer is None and not overlay.active
    _click_centre(view)
    assert calls == [door]
    # Drawn again and again: resolved once, only the endpoints re-projected.
    image = QImage(200, 200, QImage.Format_RGB888)
    painter = QPainter(image)
    for _ in range(3):
        overlay.paint(painter)
    painter.end()
    assert calls == [door]


def test_an_entity_with_no_wires_starts_no_timer(play):
    monster = _monster("monster3", (500, 64, 0))
    host, view, logic = play([monster])
    _pick(host, view)
    assert host.console_handler.pick_selected is monster
    assert view.io_links.links == []
    assert not view.io_links.animating


@pytest.mark.parametrize("ending", ["console_closes", "pick_again", "click_nothing"])
def test_the_timer_stops_when_the_pick_ends(play, ending):
    door, monster, trigger = _wired_world()
    host, view, logic = play([monster], [door, trigger])
    _pick(host, view)
    overlay = view.io_links
    assert overlay.animating and overlay.active
    if ending == "console_closes":
        _console(host, "open")
        _close_console(view)
    elif ending == "pick_again":
        _console(host, "pick")
    else:
        host.console_handler.pick_clicked(None)
    assert host.console_handler.pick_selected is None
    assert overlay.links == [] and not overlay.animating


def test_picking_something_else_resolves_its_wires_instead(play, monkeypatch):
    calls = _count_resolves(monkeypatch)
    door, monster, trigger = _wired_world()
    host, view, logic = play([monster], [door, trigger])
    _pick(host, view)
    host.console_handler.pick_clicked(monster)
    assert calls == [door, monster]
    (link, outgoing), = view.io_links.links
    assert link.source is door and link.target is monster and not outgoing
    assert view.io_links.animating


def test_leaving_play_drops_the_wires(play):
    door, monster, trigger = _wired_world()
    host, view, logic = play([monster], [door, trigger])
    _pick(host, view)
    assert view.io_links.animating
    view.toggle_play_mode()                     # Play ends
    assert not view.play_mode
    assert not view.io_links.animating and not view.io_links.active


# ---------------------------------------------------------------------------
# the resolver alone
# ---------------------------------------------------------------------------

def test_resolver_expands_groups_skips_self_and_the_unresolved():
    door = _door("door1", (300, 64, 0))
    a = box_brush("a", (0, 0, 0), is_door=True)
    b = box_brush("b", (0, 0, 0), is_door=True)
    door['_io_connections'] = [
        OutputConnection("OnOpen", "doors", "Close"),            # a group
        OutputConnection("OnOpen", "door1", "Close"),            # itself
        OutputConnection("OnOpen", "nobody", "Close"),           # nothing
    ]
    legacy = box_brush("old", (0, 0, 0), is_trigger=True, target="door1")
    names = {"door1": door}
    links = resolve_entity_links(
        door, [door, a, b, legacy], [],
        find_by_id=lambda i: None, find_by_name=names.get,
        find_group=lambda name, gid: [a, b] if name == "doors" else None)
    assert links == [IOLink(door, a, "OnOpen", "Close"),
                     IOLink(door, b, "OnOpen", "Close"),
                     IOLink(legacy, door, "target", "")]
