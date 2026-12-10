"""What the Asset Browser's Textures tab shows.

* The effects' animations -- fire and orbs, assets/textures/effects -- in
  no view at all: not the home view, not the folder opened by path, not the
  folder panel. An Effect entity picks them with its own control.
* Decals and a model pack's textures not in the home view, from the moment
  the tab opens: the decals folder and the pack's orange entry in the
  folder panel show them."""

import os

import pytest

pytest.importorskip("PyQt5")

from editor.asset_browser import AssetBrowser, never_listed  # noqa: E402

pytestmark = pytest.mark.qt

TEXTURES = os.path.abspath(os.path.join("assets", "textures"))
EFFECTS = os.path.join(TEXTURES, "effects")


def _effect(path):
    return "/effects/" in path.replace("\\", "/").casefold() + "/"


@pytest.fixture
def browser(qt_app):
    b = AssetBrowser(TEXTURES)
    yield b
    b.deleteLater()


def _folders(model):
    seen = []

    def walk(parent):
        for row in range(model.rowCount(parent)):
            index = model.index(row, 0, parent)
            seen.append(index.data(0x0100) or "")      # Qt.UserRole: its path
            walk(index)
    from PyQt5.QtCore import QModelIndex
    walk(QModelIndex())
    return seen


def test_fire_and_orbs_are_never_listed():
    for name in ("fire01.gif", "fire05.gif", "orb01.gif", "orb05.gif", "firesheet.png"):
        assert never_listed(os.path.join(EFFECTS, name)), name
    assert never_listed(EFFECTS)
    assert not never_listed(os.path.join(TEXTURES, "ScreenFrame.jpg"))
    assert not never_listed(os.path.abspath(os.path.join("assets", "sprites", "fire.png")))


def test_not_in_the_home_view_nor_the_opened_folder(browser):
    tab = browser.tab_textures
    tab.load_directory(TEXTURES)
    assert tab.items, "the home view lists textures"
    assert not [i for i in tab.items if _effect(i.file_path)]
    tab.load_directory(EFFECTS)
    assert [i.name_text for i in tab.items] == []


def test_not_in_the_folder_panel(browser):
    paths = _folders(browser.tab_textures.dir_model)
    assert paths, "the folder panel lists folders"
    assert not [p for p in paths if _effect(p)]


def test_decals_are_not_in_the_first_view_but_their_folder_shows_them(browser):
    """Decals stay out of the Textures tab from the moment it opens; the
    decals folder, picked in the ☰ folder panel, lists them."""
    tab = browser.tab_textures
    assert tab.items, "the first view lists textures"
    assert not [i for i in tab.items if "/decals/" in i.file_path.replace("\\", "/")]
    assert not [i for i in tab.items if _effect(i.file_path)]
    decals = os.path.join(TEXTURES, "decals")
    assert any(os.path.normcase(p) == os.path.normcase(decals)
               for p in _folders(tab.dir_model)), "the folder panel offers decals"
    tab.load_directory(decals)
    assert tab.items and all("/decals/" in i.file_path.replace("\\", "/")
                             for i in tab.items)


def _config(hide):
    import configparser
    config = configparser.ConfigParser()
    config.optionxform = str
    config.add_section("AssetBrowser")
    config.set("AssetBrowser", "HideFiopakTextures", str(hide))
    return config


def test_pack_textures_only_through_their_pack_entry_by_default(browser):
    """By default the home view lists loose textures only; a pack's orange
    entry in the folder panel lists that pack's."""
    from engine.asset_archives import asset_archive_name
    from editor.asset_browser import AssetFolderModel
    tab = browser.tab_textures
    assert tab.items
    assert {asset_archive_name(i.file_path) for i in tab.items} == {None}
    model = tab.dir_model
    named = [model.item(row).data(AssetFolderModel.PACK_ROLE)
             for row in range(model.rowCount())]
    for pack in ("models_1970s_halls.fiopak", "1970s.fiopak"):
        assert pack in named
        tab.load_directory(TEXTURES, pack=pack)
        assert tab.items
        assert {asset_archive_name(i.file_path) for i in tab.items} == {pack}


def test_the_setting_lists_the_packs_textures_in_the_home_view(
        browser, main_window, monkeypatch):
    """[AssetBrowser] HideFiopakTextures = False (Settings: Show .fiopak
    textures in the Textures tab): the packs' textures join the home view --
    still no decals, effects or the other folders it leaves out."""
    from engine.asset_archives import asset_archive_name
    tab = browser.tab_textures
    loose = len(tab.items)
    monkeypatch.setattr(main_window, "config", _config(False))
    tab.editor = main_window
    tab.reload()
    packs = {asset_archive_name(i.file_path) for i in tab.items}
    assert {"1970s.fiopak", "models_1970s_halls.fiopak"} <= packs
    assert len(tab.items) > loose
    assert not [i for i in tab.items if "/decals/" in i.file_path.replace("\\", "/")]
    assert not [i for i in tab.items if _effect(i.file_path)]
    monkeypatch.setattr(main_window, "config", _config(True))
    tab.reload()
    assert len(tab.items) == loose


def test_the_settings_box_reads_and_writes_the_setting(main_window):
    from editor.SettingsWindow import SettingsWindow
    config = main_window.config
    if config.has_section("AssetBrowser"):
        config.remove_option("AssetBrowser", "HideFiopakTextures")
    window = SettingsWindow(config, main_window)
    try:
        box = window.show_pack_textures_checkbox
        assert box.isChecked() is False
        box.setChecked(True)
        window._save_settings()
        assert config.getboolean("AssetBrowser", "HideFiopakTextures") is False
    finally:
        window.close()
        window.deleteLater()
