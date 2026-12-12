"""Brushes made prop_physics in the real game: they fall, land, are thrown
by a blast and are drawn where their bodies are; after play they are back
where they were built. And the tower trial (tools/physics_tower_trial.py):
a burning barrel blows the bottom out of a tower of crates."""
import importlib.util
import math
import os

import pytest

pytest.importorskip("PyQt5")

from engine import brush_placement                 # noqa: E402
from engine.physics import brush_body              # noqa: E402

pytestmark = [pytest.mark.qt, pytest.mark.integration]


def _level(*brushes):
    from editor.things import PlayerStart
    from tests.helpers.worlds import level_data, make_thing, room
    return level_data(brushes=room(size=1200.0, height=512.0) + list(brushes),
                      things=[make_thing(PlayerStart, 'spawn', (400.0, 40.0, 400.0))])


def _crate(name, pos, size=(64.0, 64.0, 64.0)):
    from tests.helpers.worlds import box_brush
    crate = box_brush(name, pos, size)
    brush_body.make(crate)
    return crate


def _named(session, name):
    return next(b for b in session.state.brushes if b.get('name') == name)


def _centre(brush):
    return list(brush_placement.world_box(brush)[:3])


def test_a_physics_brush_falls_lands_and_is_put_back_after_play(fio_session):
    session = fio_session(_level(_crate('crate', (0.0, 200.0, 0.0))))
    crate = _named(session, 'crate')
    session.start_play()
    physics = session.logic.session_runtime.physics_world
    body = physics.get_body(crate['_physics_entity'])
    assert body is not None
    session.step(120)
    centre = _centre(crate)
    assert centre[1] == pytest.approx(32.0, abs=1.5)          # on the floor
    assert centre == pytest.approx(list(body.centre), abs=0.5)  # drawn at its body
    session.stop_play()
    assert _centre(crate) == pytest.approx([0.0, 200.0, 0.0])
    assert not any(k in crate for k in brush_body.PLAY_KEYS)
    assert brush_placement.runtime_of(crate) is None


def test_a_small_brush_is_light_and_a_big_one_heavy(fio_session):
    session = fio_session(_level(_crate('small', (-200.0, 16.0, 0.0), (32.0, 32.0, 32.0)),
                                 _crate('big', (200.0, 64.0, 0.0), (128.0, 128.0, 128.0))))
    session.start_play()
    physics = session.logic.session_runtime.physics_world
    small = physics.get_body(_named(session, 'small')['_physics_entity'])
    big = physics.get_body(_named(session, 'big')['_physics_entity'])
    assert small.mass == pytest.approx(20.0 / 8.0)          # kg
    assert big.mass == pytest.approx(160.0)


def test_a_blast_throws_a_physics_brush(fio_session):
    session = fio_session(_level(_crate('crate', (0.0, 32.0, 0.0))))
    session.start_play()
    session.step(30)
    crate = _named(session, 'crate')
    before = _centre(crate)
    session.logic.explosion_runtime.blast((-80.0, 10.0, 0.0), 300.0, 0.0, 400.0)
    session.step(20)
    after = _centre(crate)
    assert after[0] - before[0] > 20.0                        # away from the blast
    assert math.dist(before, after) > 20.0


_TOOL = os.path.join(os.path.dirname(__file__), "..", "..", "tools", "physics_tower_trial.py")


@pytest.mark.slow
@pytest.mark.parametrize('wreck', ['husk', 'pieces'])
def test_a_burning_barrel_blows_the_bottom_out_of_the_tower(qt_app, wreck):
    spec = importlib.util.spec_from_file_location("physics_tower_trial", _TOOL)
    trial = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(trial)
    report = trial.run_trial(qt_app, wreck=wreck)
    assert report['passed'], report
