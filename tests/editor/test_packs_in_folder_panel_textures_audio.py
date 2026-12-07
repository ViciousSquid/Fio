"""The Textures and Audio tabs' ☰ panels list packed files as Models' does.

Below a tab's folders, one entry per .fiopak holding that tab's kind of file
under its root (user packs and category archives such as music.fiopak; never
editor.fiopak, whose files are the editor's own under assets/editor). The
root lists everything of the kind, loose and packed; a pack only its own.
"""

import zipfile

import pytest

pytest.importorskip("PyQt5", reason="the Asset Browser is a Qt widget")

from editor.asset_browser import AssetBrowser, pack_entry_icon      # noqa: E402
from engine import asset_archives                                    # noqa: E402
from engine.asset_archives import prepare_asset_archives             # noqa: E402

pytestmark = pytest.mark.qt

PNG = bytes.fromhex(
    '89504e470d0a1a0a0000000d49484452000000010000000108060000001f15c489'
    '0000000d49444154789c6360f8cfc0f01f0005000201a5f1a8a40000000049454e44ae426082')
TRI = "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n"


@pytest.fixture
def project(tmp_path):
    for rel in ("textures/Walls", "models", "sounds/ui", "music"):
        (tmp_path / "assets" / rel).mkdir(parents=True)
    (tmp_path / "assets/textures/top.png").write_bytes(PNG)
    (tmp_path / "assets/textures/Walls/brick.png").write_bytes(PNG)
    (tmp_path / "assets/sounds/beep.wav").write_bytes(b"")
    (tmp_path / "assets/sounds/ui/tick.wav").write_bytes(b"")
    with zipfile.ZipFile(tmp_path / "assets/Decor.fiopak", "w") as archive:
        archive.writestr("Decor/textures/flower.png", PNG)
        archive.writestr("Decor/textures/Patterns/dots.png", PNG)
    with zipfile.ZipFile(tmp_path / "assets/Noises.fiopak", "w") as archive:
        archive.writestr("sounds/door.ogg", b"")
        archive.writestr("sounds/ui/click.wav", b"")
    with zipfile.ZipFile(tmp_path / "assets/Furniture.fiopak", "w") as archive:
        archive.writestr("models/sofa.obj", TRI)                      # models only
    with zipfile.ZipFile(tmp_path / "assets/editor.fiopak", "w") as archive:
        archive.writestr("assets/editor/logo.png", PNG)               # editor's own
    with zipfile.ZipFile(tmp_path / "assets/music.fiopak", "w") as archive:
        archive.writestr("assets/music/theme.mp3", b"")               # category archive
    with zipfile.ZipFile(tmp_path / "assets/Tunes.fiopak", "w") as archive:
        archive.writestr("music/jingle.ogg", b"")                    # a user pack's music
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


def _names(tab):
    return sorted(item.name_text for item in tab.items)


def _top(model):
    """``[(text, pack)]`` of the panel's top level."""
    return [(model.index(r, 0).data(), model.packOf(model.index(r, 0)))
            for r in range(model.rowCount())]


def _click_pack(tab, pack):
    model = tab.dir_model
    row = next(r for r in range(model.rowCount()) if model.packOf(model.index(r, 0)) == pack)
    tab.on_tree_clicked(model.index(row, 0))
    return model.index(row, 0)


def test_textures_panel_lists_folders_and_the_packs_holding_textures(browser):
    tab = browser.tab_textures
    top = _top(tab.dir_model)
    # Plain rows: the loose subfolders only (Patterns is only in Decor).
    assert [text for text, pack in top if pack is None] == ["Walls"]
    assert [pack for _text, pack in top if pack] == ["Decor.fiopak"]    # not editor, models, audio
    assert ("Decor", "Decor.fiopak") in top
    entry = tab.dir_model.item(next(r for r, (_t, p) in enumerate(top) if p))
    assert entry.icon().cacheKey() == pack_entry_icon().cacheKey()


def test_textures_root_lists_loose_and_packed_and_a_pack_only_its_own(browser, project):
    tab = browser.tab_textures
    assert _names(tab) == ["brick.png", "dots.png", "flower.png", "top.png"]
    pack = _click_pack(tab, "Decor.fiopak")
    assert _names(tab) == ["dots.png", "flower.png"]
    tab.on_tree_clicked(tab.dir_model.index(0, 0, pack))                # its Patterns folder
    assert _names(tab) == ["dots.png"]
    tab.on_tree_clicked(tab.dir_model.index(str(project / "assets/textures/Walls")))
    assert _names(tab) == ["brick.png"] and tab.current_pack is None
    tab.go_to_root()
    assert _names(tab) == ["brick.png", "dots.png", "flower.png", "top.png"]


def test_audio_panel_lists_folders_and_the_packs_holding_sounds(browser):
    tab = browser.tab_audio
    top = _top(tab.dir_model)
    # ui is loose and in Noises: a plain row and a row under the pack.
    assert [text for text, pack in top if pack is None] == ["ui"]
    assert [pack for _text, pack in top if pack] == ["Noises.fiopak"]   # not Decor, editor
    assert tab.tree_toggle_btn.isEnabled()


def test_audio_root_lists_loose_and_packed_and_a_pack_only_its_own(browser):
    tab = browser.tab_audio
    assert _names(tab) == ["beep.wav", "door.ogg", "ui/click.wav", "ui/tick.wav"]
    pack = _click_pack(tab, "Noises.fiopak")
    assert _names(tab) == ["door.ogg", "ui/click.wav"]
    tab.on_tree_clicked(tab.dir_model.index(0, 0, pack))                # its ui folder
    assert _names(tab) == ["click.wav"]
    tab.on_tree_clicked(tab.dir_model.index(str(tab.root_path) + "/ui"))  # the loose ui
    assert _names(tab) == ["tick.wav"]
    tab.go_to_root()
    assert _names(tab) == ["beep.wav", "door.ogg", "ui/click.wav", "ui/tick.wav"]


def test_audio_over_the_music_archive_lists_it_as_a_pack(browser):
    """music.fiopak is authoritative for music (its audio is listed across
    folders, loose files ignored): the panel then lists the packs alone --
    the archive itself among them -- rather than being unavailable, and the
    root lists the archive's music and every user pack's."""
    tab = browser.tab_audio
    tab.set_audio_folder("music")
    # The root: everything -- the archive's music and the user packs'.
    assert _names(tab) == ["jingle.ogg", "theme.mp3"]
    assert tab.tree_toggle_btn.isEnabled()
    assert _top(tab.dir_model) == [("music", "music.fiopak"), ("Tunes", "Tunes.fiopak")]
    _click_pack(tab, "music.fiopak")
    assert _names(tab) == ["theme.mp3"] and tab.current_pack == "music.fiopak"
    _click_pack(tab, "Tunes.fiopak")
    assert _names(tab) == ["jingle.ogg"]
    tab.go_to_root()
    assert _names(tab) == ["jingle.ogg", "theme.mp3"]
