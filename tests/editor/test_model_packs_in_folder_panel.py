"""The Models tab's ☰ folder panel lists the .fiopak packs holding models.

Beside the models folder's subfolders, one entry per user pack that holds a
model under assets/models (named after it with a parcel icon, its folders
under it); clicking
it lists only that pack's models, read in place from the archive index.
Packs without models -- and the built-in archives such as editor.fiopak,
whose playerstart.obj lives under assets/editor -- are not listed.
"""

import os
import zipfile

import pytest

pytest.importorskip("PyQt5", reason="the Asset Browser is a Qt widget")

from editor.asset_browser import AssetBrowser, AssetFolderModel   # noqa: E402
from engine import asset_archives                                  # noqa: E402
from engine.asset_archives import prepare_asset_archives           # noqa: E402

pytestmark = pytest.mark.qt

PNG = bytes.fromhex(
    '89504e470d0a1a0a0000000d49484452000000010000000108060000001f15c489'
    '0000000d49444154789c6360f8cfc0f01f0005000201a5f1a8a40000000049454e44ae426082')
TRI = "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n"


@pytest.fixture
def project(tmp_path):
    for rel in ("textures", "models/Props", "sounds", "music"):
        (tmp_path / "assets" / rel).mkdir(parents=True)
    (tmp_path / "assets/models/loose.obj").write_text(TRI)
    (tmp_path / "assets/models/Props/chair.obj").write_text(TRI)
    with zipfile.ZipFile(tmp_path / "assets/Furniture.fiopak", "w") as archive:
        archive.writestr("Furniture/models/sofa.obj", TRI)
        archive.writestr("Furniture/models/lamp.glb", b"glTF")
        archive.writestr("Furniture/models/sofa.mtl", "newmtl a\n")
        archive.writestr("Furniture/models/Kitchen/fridge.obj", TRI)
        archive.writestr("Furniture/textures/wood.png", PNG)
    with zipfile.ZipFile(tmp_path / "assets/Bricks.fiopak", "w") as archive:
        archive.writestr("textures/brick.png", PNG)                   # no models
    with zipfile.ZipFile(tmp_path / "assets/editor.fiopak", "w") as archive:
        archive.writestr("assets/editor/playerstart.obj", TRI)       # built-in
    return tmp_path


@pytest.fixture
def browser(project, main_window, monkeypatch):
    saved = dict(asset_archives._state)
    monkeypatch.setattr(main_window, "root_dir", str(project))
    prepare_asset_archives(project)
    b = AssetBrowser(str(project / "assets" / "textures"), editor=main_window)
    yield b
    b.deleteLater()
    asset_archives._state.update(saved)


def _entries(model, parent=None):
    """``[(text, path, pack, [children...])]`` of the panel, top down."""
    from PyQt5.QtCore import QModelIndex
    parent = parent if parent is not None else QModelIndex()
    out = []
    for row in range(model.rowCount(parent)):
        index = model.index(row, 0, parent)
        out.append((index.data(), model.filePath(index), model.packOf(index),
                    _entries(model, index)))
    return out


def _names(tab):
    return sorted(item.name_text for item in tab.items)


def test_the_panel_lists_subfolders_and_exactly_the_packs_holding_models(browser, project):
    tab = browser.tab_models
    models = str(project / "assets" / "models")
    entries = _entries(tab.dir_model)
    folders = [(text, pack) for text, _path, pack, _kids in entries if pack is None]
    packs = [(text, pack) for text, _path, pack, _kids in entries if pack is not None]
    # Plain rows are the loose subfolders only: Kitchen is only in the pack.
    assert folders == [("Props", None)]
    assert packs == [("Furniture", "Furniture.fiopak")]       # not Bricks, editor
    # A pack entry, not a folder: its archive role, the parcel icon.
    from editor.asset_browser import pack_entry_icon
    row = next(r for r in range(tab.dir_model.rowCount())
               if tab.dir_model.packOf(tab.dir_model.index(r, 0)))
    entry = tab.dir_model.item(row)
    assert entry.data(AssetFolderModel.PACK_ROLE) == "Furniture.fiopak"
    assert entry.icon().cacheKey() == pack_entry_icon().cacheKey()
    props = tab.dir_model.itemFromIndex(tab.dir_model.index(str(project / "assets/models/Props")))
    assert props.icon().cacheKey() != pack_entry_icon().cacheKey()
    furniture = next(e for e in entries if e[2] == "Furniture.fiopak")
    assert furniture[1] == models
    assert [(t, p, pk) for t, p, pk, _ in furniture[3]] == [
        ("Kitchen", os.path.join(models, "Kitchen"), "Furniture.fiopak")]
    # The Textures tab lists the packs holding textures instead.
    assert [pack for _t, _p, pack, _k in _entries(browser.tab_textures.dir_model) if pack] \
        == ["Bricks.fiopak", "Furniture.fiopak"]


def test_clicking_a_pack_lists_only_its_models(browser, project):
    tab = browser.tab_models
    # The home view shows loose models; packed models are opened via their pack entry.
    assert _names(tab) == ["chair.obj", "loose.obj"]
    model = tab.dir_model
    pack_row = next(r for r in range(model.rowCount())
                    if model.packOf(model.index(r, 0)) == "Furniture.fiopak")
    pack = model.index(pack_row, 0)
    tab.on_tree_clicked(pack)                                          # all the pack holds
    assert _names(tab) == ["fridge.obj", "lamp.glb", "sofa.obj"]
    assert tab.current_pack == "Furniture.fiopak"
    tab.on_tree_clicked(model.index(0, 0, pack))                       # its Kitchen folder
    assert _names(tab) == ["fridge.obj"]
    props = model.index(str(project / "assets/models/Props"))
    tab.on_tree_clicked(props)                                         # a folder, as today
    assert _names(tab) == ["chair.obj"] and tab.current_pack is None
    tab.go_to_root()
    assert _names(tab) == ["chair.obj", "loose.obj"]


def test_the_panel_follows_packs_added_and_removed(browser, project):
    tab = browser.tab_models
    with zipfile.ZipFile(project / "assets/Garden.fiopak", "w") as archive:
        archive.writestr("models/gnome.obj", TRI)
    tab._on_asset_directory_changed(str(project / "assets"))
    packs = [pack for _t, _p, pack, _k in _entries(tab.dir_model) if pack]
    assert packs == ["Furniture.fiopak", "Garden.fiopak"]
    model = tab.dir_model
    row = next(r for r in range(model.rowCount())
               if model.packOf(model.index(r, 0)) == "Garden.fiopak")
    tab.on_tree_clicked(model.index(row, 0))
    assert _names(tab) == ["gnome.obj"]
    (project / "assets/Garden.fiopak").unlink()
    tab._on_asset_directory_changed(str(project / "assets"))
    assert [pack for _t, _p, pack, _k in _entries(tab.dir_model) if pack] == ["Furniture.fiopak"]
    # Returning home applies HideFiopakModels=True: only loose models
    # are shown there; pack contents remain available through pack entries.
    assert tab.current_pack is None and _names(tab) == ["chair.obj", "loose.obj"]


def test_the_shipped_packs_holding_models(qt_app):
    root = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
    prepare_asset_archives(root)
    model = AssetFolderModel()
    model.pack_extensions = {'.obj', '.glb', '.gltf'}
    model.setRootPath(os.path.join(root, "assets", "models"))
    packs = {pack: len(held) for pack, held in model._packs()}
    # models_office.fiopak: the office furniture, CRT, keyboards, flat panel,
    # kiosk, 1052 printer-keyboards, tape mainframes, reels and the reel rack;
    # models_IBM360.fiopak: 8 System/360-era machines; models_plants.fiopak:
    # every plant (20 from tools/make_70s_plants.py, its two planters and
    # the rubber plant); 1970s.fiopak: the late-1970s furniture and fittings;
    # models_1970s_lift.fiopak: the lift landing surround (and the lift's textures).
    # models_1970s_halls.fiopak: the 1970s halls' own models
    # (tools/make_70s_halls_models.py).
    # models_1970s_sounds.fiopak: its ceiling PA grille and hi-fi speaker.
    assert packs == {"models_catwalks.fiopak": 5, "models_office.fiopak": 25,
                     "models_IBM360.fiopak": 8, "models_railings.fiopak": 3,
                     "models_plants.fiopak": 23, "1970s.fiopak": 229,
                     "models_1970s_lift.fiopak": 1, "models_1970s_halls.fiopak": 35,
                     "models_1970s_sounds.fiopak": 2}
