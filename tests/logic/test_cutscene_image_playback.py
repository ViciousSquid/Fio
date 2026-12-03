"""Cutscene image events through the production LogicThread and CutsceneRuntime:
shown and hidden on time, and only from the project's assets/ folder -- at
load and again at playback."""

import json
import os

import pytest

pytest.importorskip("PyQt5", reason="LogicThread owns editor-backed entities")

import engine.cutscene_runtime as cutscene_runtime  # noqa: E402
from editor.editor_state import EditorState  # noqa: E402
from editor.things import Thing  # noqa: E402
from engine.logic_thread import LogicThread  # noqa: E402
from engine.threaded_game_state import ThreadedGameState  # noqa: E402
from tests.helpers.cutscene_project import make_project, write_png  # noqa: E402
from tests.helpers.worlds import make_thing  # noqa: E402

pytestmark = pytest.mark.qt

TITLE = "assets/cutscene/title.png"


@pytest.fixture
def project(tmp_path):
    return make_project(tmp_path / "project")


@pytest.fixture
def logged(monkeypatch):
    messages = []
    monkeypatch.setattr(cutscene_runtime, "debug_log",
                        lambda category, message: messages.append((category, message)))
    return messages


@pytest.fixture
def logic(request, project):
    runtime = LogicThread(ThreadedGameState(), EditorState())
    request.addfinalizer(runtime.stop)
    runtime.root_dir = str(project["root"])
    camera = make_thing(Thing, "Camera", (0.0, 0.0, 0.0), id="camera-1", type="thing")
    runtime.editor_state.things[:] = [camera]
    runtime.editor_state.brushes[:] = []
    runtime.world_runtime.build_entity_caches()
    runtime._test_camera = camera
    return runtime


def _write(project, events, name="images.json"):
    data = {
        "version": 2, "id": "t", "name": "Images", "actors": [],
        "camera": [{"time": 0.0, "pos": [0, 0, 0], "yaw": 0.0, "pitch": 0.0, "fov": 90.0}],
        "actor_tracks": {}, "events": events, "settings": {},
    }
    path = project["root"] / "cutscenes" / name
    path.write_text(json.dumps(data), encoding="utf-8")
    return f"cutscenes/{name}"


def _start(logic, filename):
    runtime = logic.cutscene_runtime
    data = runtime._load_cutscene_file(filename)
    assert data is not None
    assert runtime._start_json_cutscene(logic._test_camera, filename, data)
    return runtime, data


def _step_to(runtime, seconds):
    delta = seconds - float(runtime.state["elapsed"])
    runtime._update_json_cutscene(delta)


def test_a_valid_image_shows_and_hides_on_time(logic, project, logged):
    filename = _write(project, [
        {"time": 1.0, "type": "image", "image": TITLE, "duration": 2.0,
         "fade_in": 0.5, "fade_out": 0.5, "placement": "top_right", "size": 0.3},
    ])
    runtime, data = _start(logic, filename)
    assert [e["type"] for e in data["events"]] == ["image"]
    assert runtime.state["duration"] == pytest.approx(3.0)   # time + duration

    _step_to(runtime, 0.5)
    assert runtime.visible_images == ()
    _step_to(runtime, 1.25)
    (image, placement, size, opacity), = runtime.visible_images
    assert (image, placement, size) == (TITLE, "top_right", 0.3)
    assert opacity == pytest.approx(0.5)
    _step_to(runtime, 2.0)
    assert runtime.visible_images[0][3] == pytest.approx(1.0)
    _step_to(runtime, 2.9)
    assert 0.0 < runtime.visible_images[0][3] < 0.5
    _step_to(runtime, 3.0)
    assert runtime.state is None                 # finished at the image's end
    assert runtime.visible_images == ()
    assert not [m for _c, m in logged if "WARNING" in m]


def test_bad_image_events_are_dropped_at_load_with_a_warning(logic, project, logged):
    bad = [
        "assets/../outside.png",
        str(project["outside"]),
        "assets/notes.txt",
        "https://example.com/title.png",
        "file:///tmp/assets/title.png",
    ]
    if project["symlinks"]:
        bad += ["assets/cutscene/escape.png", "assets/linked/secret.png"]
    events = [{"time": 0.0, "type": "image", "image": path, "duration": 1.0} for path in bad]
    events.append({"time": 0.0, "type": "image", "image": TITLE, "duration": 1.0})
    events.append({"time": 0.5, "type": "message", "text": "still here"})
    filename = _write(project, events)

    runtime, data = _start(logic, filename)
    assert [e.get("image") for e in data["events"] if e["type"] == "image"] == [TITLE]
    assert [e["type"] for e in data["events"]] == ["image", "message"]
    warnings = [m for _c, m in logged if "dropped image event" in m]
    assert len(warnings) == len(bad)
    _step_to(runtime, 0.25)
    assert [entry[0] for entry in runtime.visible_images] == [TITLE]


def test_data_handed_straight_to_start_meets_the_rule_too(logic, project, logged):
    runtime = logic.cutscene_runtime
    data = {"camera": [{"time": 0.0, "pos": [0, 0, 0]}],
            "events": [{"time": 0.0, "type": "image", "image": "../outside.png", "duration": 1.0},
                       {"time": 0.0, "type": "image", "image": TITLE, "duration": 1.0}]}
    assert runtime._start_json_cutscene(logic._test_camera, "inline", data)
    assert [e["image"] for e in runtime.state["image_events"]] == [TITLE]
    assert any("dropped image event" in m for _c, m in logged)


def test_playback_asks_again_before_showing(logic, project, logged):
    """A file that was fine at load and is swapped for a way out of assets/
    before it shows is not shown, and neither the game view nor the player
    can open it."""
    from engine.cutscene_images import cutscene_image_bytes
    if not project["symlinks"]:
        pytest.skip("symbolic links are not available here")
    later = write_png(project["root"] / "assets" / "cutscene" / "later.png")
    filename = _write(project, [
        {"time": 1.0, "type": "image", "image": "assets/cutscene/later.png", "duration": 1.0},
        {"time": 1.0, "type": "image", "image": TITLE, "duration": 1.0},
    ])
    runtime, _data = _start(logic, filename)
    assert len(runtime.state["image_events"]) == 2
    later.unlink()
    os.symlink(project["outside"], later)        # now leads out of assets/

    _step_to(runtime, 1.5)
    assert [entry[0] for entry in runtime.visible_images] == [TITLE]
    assert any("refused at playback" in m for _c, m in logged)
    assert cutscene_image_bytes("assets/cutscene/later.png", runtime.image_root()) is None


def test_a_deleted_image_is_not_shown_at_playback(logic, project, logged):
    gone = write_png(project["root"] / "assets" / "cutscene" / "gone.png")
    filename = _write(project, [
        {"time": 0.0, "type": "image", "image": "assets/cutscene/gone.png", "duration": 1.0},
    ])
    runtime, _data = _start(logic, filename)
    gone.unlink()
    _step_to(runtime, 0.5)
    assert runtime.visible_images == ()
    assert any("refused at playback" in m for _c, m in logged)


def test_the_game_view_overlay_draws_the_image(logic, project, qt_app):
    from PyQt5.QtGui import QColor, QImage, QPainter
    from engine.cutscene_image_overlay import CutsceneImageOverlay
    filename = _write(project, [
        {"time": 0.0, "type": "image", "image": TITLE, "duration": 1.0, "placement": "fullscreen"},
    ])
    runtime, _data = _start(logic, filename)
    _step_to(runtime, 0.5)
    target = QImage(80, 40, QImage.Format_ARGB32)
    target.fill(QColor(0, 0, 0, 0))
    painter = QPainter(target)
    overlay = CutsceneImageOverlay()
    overlay.paint(painter, runtime, 80, 40)
    painter.end()
    assert target.pixelColor(40, 20).getRgb() == (255, 0, 0, 255)   # the red title card
    # The overlay opened the file through the rule: a refused image is cached
    # as nothing to draw.
    runtime.state["image_events"][0]["image"] = "assets/../outside.png"
    runtime.state["checked_images"].add("assets/../outside.png")
    _step_to(runtime, 0.6)
    target.fill(QColor(0, 0, 0, 0))
    painter = QPainter(target)
    overlay.paint(painter, runtime, 80, 40)
    painter.end()
    assert target.pixelColor(40, 20).alpha() == 0


def test_the_player_opens_images_only_through_the_rule(logic, project):
    from types import SimpleNamespace
    world_module = pytest.importorskip("player.world")
    filename = _write(project, [
        {"time": 0.0, "type": "image", "image": TITLE, "duration": 1.0, "placement": "bottom"},
    ])
    runtime, _data = _start(logic, filename)
    _step_to(runtime, 0.5)
    world = SimpleNamespace(logic=logic, package=None)
    (name, image, placement, _size, _opacity), = world_module.PlayerWorld.cutscene_images(world)
    assert (name, placement, image.size) == (TITLE, "bottom", (8, 4))
    # Swapped for something refused after it was checked: not opened.
    runtime.state["image_events"][0]["image"] = "assets/notes.txt"
    runtime.state["checked_images"].add("assets/notes.txt")
    _step_to(runtime, 0.6)
    assert world_module.PlayerWorld.cutscene_images(world) == ()
