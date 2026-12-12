"""Bullet marks: one draw call, rebuilt only when a mark is made or expires.

Each mark used to be republished every frame as a dict and drawn with its own
model matrix and draw call. The combat runtime now publishes one read-only
positions array that stays the same object while the marks do; the renderer
uploads their cubes when that array changes and draws them all at once.
"""

import time

import glm
import numpy as np
import pytest

pytest.importorskip("PyQt5")

from editor.things import PlayerStart                          # noqa: E402
from tests.helpers.worlds import level_data, make_thing, room  # noqa: E402

pytestmark = [pytest.mark.qt, pytest.mark.integration]


def _session(fio_session):
    level = level_data(brushes=room(size=1024.0, height=512.0),
                       things=[make_thing(PlayerStart, "spawn", (0.0, 40.0, 0.0), angle=0.0)])
    return fio_session(level, size=(200, 160)).start_play()


def _ring(combat, eye, count=64, radius=60.0):
    """*count* marks in a ring about *eye*: some are in view whichever way
    the player faces."""
    now = time.perf_counter()
    for k in range(count):
        a = 2.0 * np.pi * k / count
        combat.bullet_marks.append({
            'pos': glm.vec3(eye[0] + radius * np.sin(a), eye[1], eye[2] + radius * np.cos(a)),
            'time': now})
    combat.bullet_marks_version += 1


def test_the_published_marks_change_only_when_a_mark_does(fio_session):
    session = _session(fio_session)
    combat = session.logic.combat_runtime
    empty = combat.mark_positions()
    assert empty.shape == (0, 3)
    _ring(combat, (0.0, 40.0, 0.0), count=3)
    first = combat.mark_positions()
    assert first.shape == (3, 3) and not first.flags.writeable
    session.step(5)
    with session.render_state() as frame:
        assert frame.bullet_marks is first, "republished unchanged"

    combat.bullet_marks[0]['time'] -= combat.BULLET_FADE_TIME + 1.0
    session.step(1)
    with session.render_state() as frame:
        assert frame.bullet_marks.shape == (2, 3)
        assert frame.bullet_marks is combat.mark_positions()


@pytest.mark.gl
def test_marks_are_drawn_in_one_call_and_uploaded_once(fio_session, monkeypatch):
    from engine.renderer.core import overlays

    session = _session(fio_session)
    combat = session.logic.combat_runtime
    eye = session.logic.player_runtime.player.pos
    session.publish()
    before = session.paint()

    _ring(combat, (float(eye[0]), float(eye[1]), float(eye[2])))
    session.publish()
    renderer = session.view.renderer
    uploads = renderer.bullet_mark_uploads
    draws = []
    real = overlays.gl.glDrawArrays

    def counted(mode, first, count):
        draws.append(count)
        return real(mode, first, count)

    monkeypatch.setattr(overlays.gl, "glDrawArrays", counted)
    after = session.paint()
    session.publish()
    session.paint()
    monkeypatch.undo()

    assert renderer.bullet_mark_uploads == uploads + 1, "uploaded once, then reused"
    assert draws.count(64 * 36) == 2, "one draw per frame for every mark"
    assert draws.count(36) == 0
    darker = (after.astype(int).sum(axis=2) + 30) < before.astype(int).sum(axis=2)
    assert darker.sum() > 20, "the marks are drawn (dark), not left invisible"
