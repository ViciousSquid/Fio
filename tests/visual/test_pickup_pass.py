"""Weapon pickups on screen (engine/renderer/core/pickup_pass.py).

* Flat without Rotates and not lit by the world is the classic pickup: the
  frame is pixel for pixel the one a plain billboard Prop with the same
  sprite and size draws, and the pickup program is never compiled.
* Lit by world, a pickup in a dark corner draws darker than the same pickup
  drawn full bright.
* Rotating, the picture changes as Play runs and stands still while the
  world is paused.
* The look is applied live: setting the view's pickup look redraws them.
"""

import numpy as np
import pytest

pytest.importorskip("PyQt5")
pytest.importorskip("OpenGL")

pytestmark = pytest.mark.gl

SIZE = (240, 160)


def _level(things, lamp=(0.0, 200.0, -150.0)):
    from editor.things import Light, PlayerStart
    from tests.helpers.worlds import level_data, make_thing, room
    lights = []
    if lamp is not None:
        lights.append(make_thing(Light, "lamp", lamp, radius=500.0, intensity=1.4,
                                 colour=[255, 240, 210]))
    # PlayerStart angle 270 faces +Z, towards the pickups.
    start = make_thing(PlayerStart, "spawn", (0.0, 40.0, -300.0), angle=270.0, primary=True)
    return level_data(brushes=room(size=1200.0, height=400.0),
                      things=[start] + lights + list(things))


def _pickup(name="Shotgun", item="gun2", pos=(0.0, 50.0, -200.0), **props):
    from engine.prop_entity import prop_physics
    from tests.helpers.worlds import make_thing
    return make_thing(prop_physics, name, pos, collect_enabled=True,
                      collect_type="item", collect_item=item,
                      render_mode="billboard", sprite_size=[32.0, 32.0],
                      gravity=False, no_collision=True, **props)


def _poster(name="Poster", item="gun2", pos=(0.0, 50.0, -200.0)):
    """A plain scenery billboard wearing the same badge: what a pickup was
    drawn as before the pickup look."""
    from engine.prop_entity import Prop
    from tests.helpers.worlds import make_thing
    return make_thing(Prop, name, pos, render_mode="billboard",
                      sprite_path="assets/sprites/%s.png" % item, sprite_size=[32.0, 32.0])


def _open(fio_session, things, look, **level):
    import glm
    session = fio_session(_level(things, **level), size=SIZE)
    session.view.sysmon.set_active(False)
    config = session.view.editor.config
    if not config.has_section("Display"):
        config.add_section("Display")
    config.set("Display", "show_fps", "False")
    session.view.pickup_look = look
    session.logic.camera.set_editor_camera(glm.vec3(0.0, 50.0, -320.0), 90.0, 0.0, 90.0)
    return session


def _loaded_pickup(session):
    """The pickup as the session loaded it (the level's things are copies)."""
    found = [t for t in session.state.things if t.properties.get("collect_enabled")]
    assert len(found) == 1
    return found[0]


def _frame(session):
    session.publish()
    session.paint()
    session.publish()
    return session.paint().astype(np.int32)


def _shaders(session):
    return session.view.renderer.shaders


def test_flat_without_rotates_and_unlit_is_the_classic_billboard(fio_session):
    from engine.pickup_look import CLASSIC_LOOK
    pickup = _open(fio_session, [_pickup(collect_lit=False)], CLASSIC_LOOK)
    drawn = _frame(pickup)
    poster = _open(fio_session, [_poster()], CLASSIC_LOOK)
    expected = _frame(poster)
    # The badge is on screen at all...
    empty = _open(fio_session, [], CLASSIC_LOOK)
    assert (np.abs(_frame(empty) - expected).sum(axis=2) > 0).sum() > 50
    # ...and the pickup is exactly it.
    np.testing.assert_array_equal(drawn, expected)
    assert "sprite_pickup" not in _shaders(pickup)


def _differing(a, b):
    return np.abs(a - b).sum(axis=2) > 0


def _middle(frame):
    """Around the pickup, clear of the Play hints fading out at the bottom.

    In view pixels: on a high-DPI screen (a Retina Mac draws at 2x) the frame
    has that many device pixels per view pixel.
    """
    s = frame.shape[1] // SIZE[0]
    return frame[30 * s:110 * s, 70 * s:170 * s]


def test_a_lit_pickup_in_a_dark_corner_is_darker_than_an_unlit_one(fio_session):
    from engine.pickup_look import CLASSIC_LOOK
    # The lamp is far behind the camera: where the pickup is, it is dark.
    pickup = _pickup(pos=(0.0, 50.0, -200.0))
    session = _open(fio_session, [pickup], CLASSIC_LOOK, lamp=(500.0, 200.0, 500.0))
    lit = _frame(session)
    assert "sprite_pickup" in _shaders(session)

    pickup = _loaded_pickup(session)
    pickup.properties["collect_lit"] = False
    session.state.mark_world_changed([pickup])     # as the property editor does
    unlit = _frame(session)
    changed = _differing(lit, unlit)
    assert changed.sum() > 50
    assert lit[changed].sum() < 0.5 * unlit[changed].sum()

    # Unlit is the classic draw again.
    poster = _open(fio_session, [_poster()], CLASSIC_LOOK, lamp=(500.0, 200.0, 500.0))
    np.testing.assert_array_equal(unlit, _frame(poster))


def test_a_lit_pickup_beside_a_lamp_is_lit(fio_session):
    from engine.pickup_look import CLASSIC_LOOK
    pickup = _pickup(pos=(0.0, 50.0, -200.0))
    session = _open(fio_session, [pickup], CLASSIC_LOOK, lamp=(0.0, 90.0, -230.0))
    lit = _frame(session)
    pickup = _loaded_pickup(session)
    pickup.properties["collect_lit"] = False
    session.state.mark_world_changed([pickup])     # as the property editor does
    unlit = _frame(session)
    changed = _differing(lit, unlit)
    # Clamped at full bright: next to a lamp it is at most a touch darker.
    assert lit[changed].sum() > 0.8 * unlit[changed].sum()


def _play(fio_session, look):
    session = _open(fio_session, [_pickup(collect_lit=False)], look)
    session.start_play()
    return session


def test_the_spin_turns_with_play_and_stops_while_paused(fio_session):
    from engine.pickup_look import PickupLook
    session = _play(fio_session, PickupLook("neon", True))
    session.step(2)
    first = _middle(_frame(session))
    session.step(12)
    second = _middle(_frame(session))
    assert _differing(first, second).sum() > 20
    assert "sprite_pickup" in _shaders(session)

    session.logic.session_runtime.set_world_paused("test", True)
    session.step(12)
    np.testing.assert_array_equal(_middle(_frame(session)), second)
    session.logic.session_runtime.set_world_paused("test", False)
    session.step(12)
    assert _differing(_middle(_frame(session)), second).sum() > 20


def test_the_flat_coin_spins_too(fio_session):
    from engine.pickup_look import PickupLook
    session = _play(fio_session, PickupLook("flat", True))
    session.step(2)
    first = _middle(_frame(session))
    session.step(12)
    assert _differing(first, _middle(_frame(session))).sum() > 20


def test_the_look_is_applied_live(fio_session):
    from engine.pickup_look import CLASSIC_LOOK, PickupLook
    session = _open(fio_session, [_pickup(collect_lit=False)], CLASSIC_LOOK)
    flat = _frame(session)
    session.view.pickup_look = PickupLook("neon", False)
    neon = _frame(session)
    assert _differing(flat, neon).sum() > 50
    session.view.pickup_look = CLASSIC_LOOK
    np.testing.assert_array_equal(_frame(session), flat)
