"""The Asset Browser shows what end users' own .fiopak packs hold.

A pack in assets/ (any name but the built-in archives') adds its textures,
models and sounds to the Textures, Models and Audio tabs beside the loose
files, read in place. A pack dropped in while the editor runs appears when
assets/ changes. The Textures and Models home views leave packed files out
by default ([AssetBrowser] HideFiopakTextures / HideFiopakModels); the
pack's entry in the folder panel shows them.
"""

import os
import zipfile

import pytest

pytest.importorskip("PyQt5", reason="the Asset Browser is a Qt widget")

from editor.asset_browser import AssetBrowser               # noqa: E402
from engine import asset_archives                           # noqa: E402
from engine.asset_archives import prepare_asset_archives     # noqa: E402

pytestmark = pytest.mark.qt

PNG = bytes.fromhex(
    '89504e470d0a1a0a0000000d49484452000000010000000108060000001f15c489'
    '0000000d49444154789c6360f8cfc0f01f0005000201a5f1a8a40000000049454e44ae426082')


@pytest.fixture
def project(tmp_path):
    for rel in ("textures", "models", "sounds", "music"):
        (tmp_path / "assets" / rel).mkdir(parents=True)
    (tmp_path / "assets/textures/loose.png").write_bytes(PNG)
    (tmp_path / "assets/sounds/beep.wav").write_bytes(b"")
    with zipfile.ZipFile(tmp_path / "assets/MyPack.fiopak", "w") as archive:
        archive.writestr("MyPack/textures/Brick/wall.png", PNG)
        archive.writestr("MyPack/textures/top.png", PNG)
        archive.writestr("MyPack/models/crate.obj", "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n")
        archive.writestr("MyPack/sounds/door.ogg", b"")
    return tmp_path


@pytest.fixture
def browser(project, main_window, monkeypatch):
    saved = dict(asset_archives._state)
    monkeypatch.setattr(main_window, "root_dir", str(project))
    if not main_window.config.has_section("AssetBrowser"):
        main_window.config.add_section("AssetBrowser")
    prepare_asset_archives(project)
    b = AssetBrowser(str(project / "assets" / "textures"), editor=main_window)
    yield b
    b.deleteLater()
    asset_archives._state.update(saved)


def _names(tab):
    return sorted(item.name_text for item in tab.items)


def test_pack_textures_models_and_sounds_are_listed(browser, project):
    textures = browser.tab_textures
    config = browser.editor.config
    # By default the root shows loose textures only.
    assert _names(textures) == ["loose.png"]
    # With the setting off, every folder's textures, loose and packed.
    config.set("AssetBrowser", "HideFiopakTextures", "False")
    textures.load_directory(textures.root_path)
    assert _names(textures) == ["loose.png", "top.png", "wall.png"]
    config.set("AssetBrowser", "HideFiopakTextures", "True")
    textures.load_directory(textures.root_path, pack="MyPack.fiopak")
    assert _names(textures) == ["top.png", "wall.png"]
    textures.load_directory(str(project / "assets/textures/Brick"))   # a pack folder
    assert _names(textures) == ["wall.png"]
    model = textures.dir_model
    rows = [model.index(r, 0) for r in range(model.rowCount())]
    # Brick is only inside the pack: no plain (loose) folder row for it,
    # but a folder under the pack's entry.
    folders = [model.filePath(i) for i in rows if model.packOf(i) is None]
    assert folders == []
    packs = [i for i in rows if model.packOf(i)]
    assert [model.packOf(i) for i in packs] == ["MyPack.fiopak"]
    assert [os.path.basename(model.filePath(model.index(r, 0, packs[0])))
            for r in range(model.rowCount(packs[0]))] == ["Brick"]

    models = browser.tab_models
    # Archive-backed models are hidden from the home view by default.
    assert _names(models) == []
    # Turning the setting off restores the complete home listing.
    config.set("AssetBrowser", "HideFiopakModels", "False")
    models.load_directory(models.root_path)
    assert _names(models) == ["crate.obj"]
    # A deliberate selection of the pack still shows its models.
    config.set("AssetBrowser", "HideFiopakModels", "True")
    models.load_directory(models.root_path, pack="MyPack.fiopak")
    assert _names(models) == ["crate.obj"]
    assert _names(browser.tab_audio) == ["beep.wav", "door.ogg"]
    door = next(i for i in browser.tab_audio.items if i.name_text == "door.ogg")
    browser.tab_audio.select_item(door)
    assert browser.tab_audio.selected_speaker_sound() == "assets/sounds/door.ogg"


def test_a_pack_dropped_in_while_the_editor_runs_appears(browser, project):
    tab = browser.tab_textures
    browser.editor.config.set("AssetBrowser", "HideFiopakTextures", "False")
    tab.load_directory(tab.root_path)
    with zipfile.ZipFile(project / "assets/Later.fiopak", "w") as archive:
        archive.writestr("textures/late.png", PNG)
    # What QFileSystemWatcher reports when a file lands in assets/.
    tab._on_asset_directory_changed(str(project / "assets"))
    assert _names(tab) == ["late.png", "loose.png", "top.png", "wall.png"]
    (project / "assets/Later.fiopak").unlink()
    tab._on_asset_directory_changed(str(project / "assets"))
    assert _names(tab) == ["loose.png", "top.png", "wall.png"]
    browser.editor.config.set("AssetBrowser", "HideFiopakTextures", "True")


def test_the_default_texture_view_leaves_out_the_engines_own_images(browser, project):
    """Decals and blood stains, light cookies and terrain layers are not
    brush textures: the Textures tab's root does not list them, and opening
    their folder does. The effects (fire, orbs, the explosion) are never
    listed, even with their folder opened."""
    for rel in ("decals/blood_floor_01.png", "effects/fire01.png",
                "effects/explosion.png", "cookies/Spot.png", "terrain/grass.png",
                "Walls/brick.png"):
        path = project / "assets/textures" / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(PNG)
    textures = browser.tab_textures
    textures.load_directory(textures.root_path)
    assert _names(textures) == ["brick.png", "loose.png"]
    textures.load_directory(str(project / "assets/textures/effects"))
    assert _names(textures) == []
