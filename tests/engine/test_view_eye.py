"""The eye a view looks from, for shading that depends on it (no GL).

In Play the renderer is handed the player's position as ``camera_pos``
(logic_render: ``player.pos``, the middle of the hull), which the distance fog,
the terrain's detail and the culling follow. The eye is elsewhere: 40 units
higher in first person, far above and behind in the overhead camera. The
water, glass, fog volumes and wet decals are shaded from the eye the view
matrix holds (``VisibilityMixin._view_eye``), in both renderers.
"""

import math

import glm
import pytest

from engine.renderer.core.visibility import VisibilityMixin


def _close(a, b, tol=0.05):           # float32 rounding far out
    return all(abs(float(x) - float(y)) <= tol for x, y in zip(a, b))


def _first_person(player_pos, angle, pitch, view_height=40.0):
    """The first-person view matrix, built as logic_render builds it."""
    cam = player_pos + glm.vec3(0.0, view_height, 0.0)
    direction = glm.vec3(math.sin(angle) * math.cos(pitch), math.sin(pitch),
                         math.cos(angle) * math.cos(pitch))
    return cam, glm.lookAt(cam, cam + direction, glm.vec3(0, 1, 0))


@pytest.mark.parametrize("angle, pitch", [(0.0, 0.0), (1.2, -0.6), (-2.5, 0.4)])
def test_first_person_the_eye_is_40_above_the_hulls_middle(angle, pitch):
    player = glm.vec3(320.0, 50.0, -75.0)
    cam, view = _first_person(player, angle, pitch)
    eye = VisibilityMixin._view_eye(view, player)
    assert _close(eye, cam)
    assert _close(eye, (320.0, 90.0, -75.0))                 # not the hull's middle


def test_ducked_the_eye_is_where_the_view_is():
    player = glm.vec3(0.0, 25.0, 0.0)
    cam, view = _first_person(player, 0.3, 0.0, view_height=-3.5)
    assert _close(VisibilityMixin._view_eye(view, player), cam)


@pytest.mark.parametrize("orientation, tilt", [("north", 0.0), ("north", 35.0),
                                               ("player", 50.0)])
def test_overhead_the_eye_is_the_overhead_camera_far_above_the_player(orientation, tilt):
    from editor.editor_state import EditorState
    pytest.importorskip("PyQt5")
    from engine.logic_thread import LogicThread
    from engine.threaded_game_state import ThreadedGameState
    logic = LogicThread(ThreadedGameState(), EditorState())
    try:
        camera = logic.camera
        camera.overhead_orientation = orientation
        camera.overhead_tilt = tilt
        player = glm.vec3(500.0, 50.0, -200.0)
        cam_pos, direction, up = camera._overhead_camera(player, 0.7)
        view = glm.lookAt(cam_pos, cam_pos + direction, up)
        eye = VisibilityMixin._view_eye(view, player)
        assert _close(eye, cam_pos, tol=0.1)
        assert eye.y - player.y > 100.0                       # far above the player
    finally:
        logic.stop()


def test_a_cutscene_camera_is_its_own_eye():
    cam = glm.vec3(-40.0, 300.0, 900.0)
    view = glm.lookAt(cam, glm.vec3(0.0, 0.0, 0.0), glm.vec3(0, 1, 0))
    assert _close(VisibilityMixin._view_eye(view, cam), cam)


def test_without_a_usable_view_the_frames_centre_is_used():
    assert _close(VisibilityMixin._view_eye(None, (1.0, 2.0, 3.0)), (1.0, 2.0, 3.0))
    broken = glm.mat4(0.0)                                     # no inverse
    assert _close(VisibilityMixin._view_eye(broken, glm.vec3(4.0, 5.0, 6.0)), (4.0, 5.0, 6.0))


@pytest.mark.parametrize("name", ["Forward", "HD_High"])
def test_both_renderers_have_the_eye(name):
    pytest.importorskip("PyQt5")
    from engine.renderer.forward.renderer import ForwardRenderer
    from engine.renderer.hd_high.renderer import HDHighRenderer
    cls = ForwardRenderer if name == "Forward" else HDHighRenderer
    _cam, view = _first_person(glm.vec3(0.0, 50.0, 0.0), 0.0, 0.0)
    assert _close(cls._view_eye(view, glm.vec3(0.0, 50.0, 0.0)), (0.0, 90.0, 0.0))
