"""The assets rule for cutscene images (engine/cutscene_images.py): one
function decides, and everything it refuses stays refused."""

import os

import pytest

from engine.cutscene_images import (
    CutsceneImageError, asset_path_from_file, cutscene_image_bytes,
    filter_image_events, image_opacity, image_rect, normalise_image_event,
    validate_cutscene_image,
)
from tests.helpers.cutscene_project import make_project


@pytest.fixture
def project(tmp_path):
    return make_project(tmp_path / "project")


def _needs_symlinks(project):
    if not project["symlinks"]:
        pytest.skip("symbolic links are not available here")


def test_an_image_in_assets_is_allowed_in_the_repository_convention(project):
    root = project["root"]
    assert validate_cutscene_image("assets/cutscene/title.png", root) == "assets/cutscene/title.png"
    # Windows separators and a leading ./ are the same path, stored the one way.
    assert validate_cutscene_image("assets\\cutscene\\title.png", root) == "assets/cutscene/title.png"
    assert validate_cutscene_image("./assets/cutscene/title.png", root) == "assets/cutscene/title.png"
    assert cutscene_image_bytes("assets/cutscene/title.png", root) == project["title"].read_bytes()


@pytest.mark.parametrize("path, reason", [
    ("assets/../outside.png", ".."),
    ("assets/cutscene/../../outside.png", ".."),
    ("../outside.png", ".."),
    ("outside.png", "inside the assets/ folder"),
    ("cutscenes/title.png", "inside the assets/ folder"),
    ("assets/notes.txt", "not a supported image"),
    ("assets/cutscene/title.gif", "not a supported image"),
    ("assets/cutscene/title.png.exe", "not a supported image"),
    ("https://example.com/assets/title.png", "URL"),
    ("file:///etc/assets/title.png", "URL"),
    ("data:image/png;base64,iVBORw0KGgo=", "URL"),
    ("C:\\Fio\\assets\\title.png", "drive"),
    ("D:assets/title.png", "drive"),
    ("\\\\server\\share\\assets\\title.png", "network"),
    ("//server/share/assets/title.png", "network"),
    ("assets/cutscene/missing.png", "not in the assets/ folder"),
    ("assets", "inside the assets/ folder"),
    ("", "no image"),
])
def test_refused_paths(project, path, reason):
    with pytest.raises(CutsceneImageError, match=None) as caught:
        validate_cutscene_image(path, project["root"])
    assert reason in str(caught.value)
    assert cutscene_image_bytes(path, project["root"]) is None


def test_an_absolute_path_is_refused_even_into_assets(project):
    for path in (project["outside"], project["title"]):
        with pytest.raises(CutsceneImageError, match="absolute"):
            validate_cutscene_image(str(path), project["root"])
        assert cutscene_image_bytes(str(path), project["root"]) is None


def test_a_symbolic_link_out_of_assets_is_refused(project):
    _needs_symlinks(project)
    root = project["root"]
    for path in ("assets/cutscene/escape.png", "assets/linked/secret.png"):
        with pytest.raises(CutsceneImageError, match="outside the assets/ folder"):
            validate_cutscene_image(path, root)
        assert cutscene_image_bytes(path, root) is None


def test_a_non_text_path_is_refused(project):
    for path in (None, 42, ["assets/cutscene/title.png"]):
        with pytest.raises(CutsceneImageError):
            validate_cutscene_image(path, project["root"])


def test_the_picker_takes_only_files_inside_assets(project):
    root = project["root"]
    assert asset_path_from_file(project["title"], root) == "assets/cutscene/title.png"
    with pytest.raises(CutsceneImageError, match="assets/ folder"):
        asset_path_from_file(project["outside"], root)
    with pytest.raises(CutsceneImageError):
        asset_path_from_file(root / "assets" / "notes.txt", root)
    if project["symlinks"]:
        with pytest.raises(CutsceneImageError, match="assets/ folder"):
            asset_path_from_file(root / "assets" / "cutscene" / "escape.png", root)


class _Package:
    """The surface of a played FioPackage the rule uses."""
    def __init__(self, names):
        self._names = dict(names)

    def member(self, path):
        raw = str(path).replace("\\", "/")
        return raw if raw in self._names and ".." not in raw.split("/") else None

    def read_asset(self, path):
        return self._names.get(path)


def test_a_played_packages_assets_count_and_nothing_else_of_it(tmp_path):
    package = _Package({"assets/pack/shot.png": b"png-bytes",
                        "maps/shot.png": b"not-an-asset"})
    root = tmp_path / "empty"
    root.mkdir()
    assert validate_cutscene_image("assets/pack/shot.png", root, package) == "assets/pack/shot.png"
    assert cutscene_image_bytes("assets/pack/shot.png", root, package) == b"png-bytes"
    for path in ("maps/shot.png", "assets/../maps/shot.png", "/assets/pack/shot.png"):
        with pytest.raises(CutsceneImageError):
            validate_cutscene_image(path, root, package)

    class _Session(_Package):
        """The editor's PackageSession reads with ``read``."""
        read = _Package.read_asset
        read_asset = None

    session = _Session({"assets/pack/shot.png": b"session-bytes"})
    assert cutscene_image_bytes("assets/pack/shot.png", root, session) == b"session-bytes"


def test_events_are_normalised_and_the_bad_ones_dropped_with_a_warning(project):
    warnings = []
    events = [
        {"time": 1, "type": "message", "text": "kept as it is"},
        {"time": 2, "type": "image", "image": "assets/cutscene/title.png",
         "duration": 2, "fade_in": 3, "fade_out": 1, "placement": "nowhere", "size": 9},
        {"time": 3, "type": "image", "image": "assets/../outside.png"},
        {"time": 4, "type": "image", "image": "https://example.com/x.png"},
        {"time": 5, "type": "image", "image": str(project["outside"])},
        {"time": 6, "type": "image", "image": "assets/notes.txt"},
    ]
    kept = filter_image_events(events, project["root"], warn=warnings.append, source="t.json")
    assert kept[0] == events[0]
    assert kept[1] == {
        "time": 2.0, "type": "image", "image": "assets/cutscene/title.png",
        "duration": 2.0, "fade_in": 1.5, "fade_out": 0.5,   # fades fit the duration
        "placement": "center", "size": 1.0,
    }
    assert len(kept) == 2
    assert len(warnings) == 4
    assert all("dropped image event in 't.json'" in w for w in warnings)
    # A normalised event passes through unchanged.
    assert normalise_image_event(kept[1], project["root"]) == kept[1]


def test_an_image_shows_and_hides_on_time_with_its_fades():
    event = {"time": 2.0, "duration": 4.0, "fade_in": 1.0, "fade_out": 2.0}
    assert image_opacity(event, 1.99) == 0.0
    assert image_opacity(event, 2.0) == 0.0
    assert image_opacity(event, 2.5) == pytest.approx(0.5)
    assert image_opacity(event, 3.0) == pytest.approx(1.0)
    assert image_opacity(event, 4.0) == pytest.approx(1.0)
    assert image_opacity(event, 5.0) == pytest.approx(0.5)
    assert image_opacity(event, 6.0) == 0.0
    assert image_opacity({"time": 0.0, "duration": 1.0}, 0.0) == 1.0


def test_placement_keeps_proportions_inside_the_view():
    assert image_rect("fullscreen", 0.5, 200, 100, 800, 600) == (0, 100, 800, 400)
    x, y, w, h = image_rect("center", 0.5, 200, 100, 800, 600)
    assert (w, h) == (600, 300) and (x, y) == (100, 150)
    x, y, w, h = image_rect("bottom_right", 0.25, 100, 100, 800, 600)
    assert (w, h) == (150, 150) and x + w < 800 and y + h < 600 and x > 400
    x, y, w, h = image_rect("top_left", 1.0, 1000, 100, 800, 600)
    assert w <= 800 and x == 0 and y >= 0


def test_the_player_paints_images_placed_and_faded():
    from PIL import Image
    from player.render.hud import paint_cutscene_images
    red = Image.new("RGBA", (10, 10), (255, 0, 0, 255))
    canvas = Image.new("RGBA", (100, 100), (0, 0, 0, 0))
    paint_cutscene_images(canvas, (("assets/x.png", red, "center", 0.5, 1.0),))
    assert canvas.getpixel((50, 50)) == (255, 0, 0, 255)
    assert canvas.getpixel((5, 5)) == (0, 0, 0, 0)
    faded = Image.new("RGBA", (100, 100), (0, 0, 0, 0))
    paint_cutscene_images(faded, (("assets/x.png", red, "center", 0.5, 0.5),))
    assert 120 <= faded.getpixel((50, 50))[3] <= 135
    empty = Image.new("RGBA", (100, 100), (0, 0, 0, 0))
    paint_cutscene_images(empty, ())
    assert empty.getbbox() is None


def test_cwd_does_not_matter(project, monkeypatch, tmp_path):
    monkeypatch.chdir(tmp_path)
    assert validate_cutscene_image("assets/cutscene/title.png", project["root"])
    os.chdir(project["root"] / "assets")
    assert validate_cutscene_image("assets/cutscene/title.png", project["root"])
