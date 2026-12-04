"""Image events in the real CutsceneWizard: a picker rooted at assets/ that
refuses anything else, and a save/load round trip that keeps good image
events and drops the rest."""

import json

import pytest

pytest.importorskip("PyQt5", reason="the cutscene wizard uses Qt")

from PyQt5 import QtWidgets  # noqa: E402

import editor.cutscene_wizard as cutscene_wizard  # noqa: E402
from editor.cutscene_wizard import CutsceneWizard  # noqa: E402
from tests.helpers.cutscene_project import make_project  # noqa: E402

pytestmark = pytest.mark.qt

TITLE = "assets/cutscene/title.png"


@pytest.fixture
def project(tmp_path):
    return make_project(tmp_path / "project")


@pytest.fixture
def wizard(main_window, qt_app, project, monkeypatch):
    monkeypatch.setattr(main_window, "root_dir", str(project["root"]))
    window = CutsceneWizard(main_window)
    window.show()
    qt_app.processEvents()
    try:
        yield window
    finally:
        window._saved_signature = window._cutscene_signature()
        window.close()
        window.deleteLater()
        qt_app.processEvents()


@pytest.fixture
def warnings(monkeypatch):
    seen = []
    monkeypatch.setattr(cutscene_wizard, "_warn", seen.append)
    return seen


def _pick(monkeypatch, filename):
    opened = []

    def dialog(parent, caption, directory, file_filter):
        opened.append((directory, file_filter))
        return str(filename), file_filter
    monkeypatch.setattr(QtWidgets.QFileDialog, "getOpenFileName", staticmethod(dialog))
    return opened


def test_the_picker_opens_at_assets_and_takes_an_image_there(wizard, project, monkeypatch):
    opened = _pick(monkeypatch, project["title"])
    assert wizard._pick_image_file() == TITLE
    directory, file_filter = opened[0]
    assert directory == str(project["root"] / "assets")
    assert "*.png" in file_filter and "*.gif" not in file_filter


def test_the_picker_refuses_a_file_outside_assets(wizard, project, monkeypatch, modal_dialogs):
    _pick(monkeypatch, project["outside"])
    assert wizard._pick_image_file() is None
    assert any(kind == "QMessageBox.warning" for kind, _detail in modal_dialogs)
    if project["symlinks"]:
        modal_dialogs.clear()
        _pick(monkeypatch, project["root"] / "assets" / "cutscene" / "escape.png")
        assert wizard._pick_image_file() is None
        assert any(kind == "QMessageBox.warning" for kind, _detail in modal_dialogs)


def test_adding_a_typed_path_outside_assets_is_refused(wizard, modal_dialogs):
    for path in ("../outside.png", "/etc/title.png", "https://example.com/t.png",
                 "assets/notes.txt"):
        wizard.image_path.setText(path)
        wizard._add_image()
    assert [e for e in wizard.events if e.get("type") == "image"] == []
    assert sum(kind == "QMessageBox.warning" for kind, _ in modal_dialogs) == 4


def test_an_image_event_round_trips_through_save_and_load(wizard, project, warnings):
    wizard.camera_keys = [{"time": 0.0, "pos": [0, 0, 0], "yaw": 0.0, "pitch": 0.0, "fov": 90.0}]
    wizard.image_time.setValue(1.5)
    wizard.image_path.setText("assets\\cutscene\\title.png")
    wizard.image_duration.setValue(4.0)
    wizard.image_fade_in.setValue(0.5)
    wizard.image_fade_out.setValue(1.0)
    wizard.image_placement.setCurrentIndex(wizard.image_placement.findData("bottom_left"))
    wizard.image_size.setValue(40)
    wizard._add_image()
    expected = {"time": 1.5, "type": "image", "image": TITLE, "duration": 4.0,
                "fade_in": 0.5, "fade_out": 1.0, "placement": "bottom_left", "size": 0.4}
    assert wizard.events == [expected]
    assert "title.png" in wizard.event_list.item(0).text()

    # An event that slipped in some other way is never written.
    wizard.events.append({"time": 2.0, "type": "image", "image": "../outside.png"})
    assert wizard._write_cutscene("images.json")
    saved = json.loads((project["root"] / "cutscenes" / "images.json").read_text(encoding="utf-8"))
    assert saved["events"] == [expected]
    assert len(warnings) == 1 and "../outside.png" in warnings[0]

    # A file edited by hand: its bad image events are dropped on load.
    saved["events"] += [
        {"time": 3.0, "type": "image", "image": str(project["outside"])},
        {"time": 3.0, "type": "image", "image": "assets/cutscene/escape.png"},
        {"time": 3.0, "type": "image", "image": "data:image/png;base64,AAAA"},
        {"time": 3.5, "type": "message", "line": "message", "text": "kept"},
    ]
    path = project["root"] / "cutscenes" / "edited.json"
    path.write_text(json.dumps(saved), encoding="utf-8")
    warnings.clear()
    wizard._load_cutscene(str(path))
    assert [e for e in wizard.events if e["type"] == "image"] == [expected]
    assert [e["type"] for e in wizard.events] == ["image", "message"]
    assert len(warnings) == 3
