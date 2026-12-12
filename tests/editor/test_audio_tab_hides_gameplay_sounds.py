"""The Audio tab never lists the sounds the engine plays by itself.

Gunshots, splashes, wading, pain and death cries, hits, explosions, doors
and the weapon switch
(engine/gameplay_sounds.py, gathered from where the engine names them) are
not for a mapper to place: every Audio view (root, folder, pack, and over an
authoritative sounds.fiopak) leaves them out. Ambience, drones, machine hums
and fireloop.mp3 (a fire a mapper places) stay.
"""

import zipfile

import pytest

pytest.importorskip("PyQt5", reason="the Asset Browser is a Qt widget")

from editor.asset_browser import AssetBrowser                       # noqa: E402
from engine import asset_archives                                    # noqa: E402
from engine.asset_archives import prepare_asset_archives             # noqa: E402
from engine.gameplay_sounds import gameplay_sounds, is_gameplay_sound  # noqa: E402

pytestmark = pytest.mark.qt

HIDDEN = ["shoot.wav", "shoot2.wav", "shoot_flying.wav", "RPG.mp3", "enterwater.wav", "exitwater.wav",
          "waterwalk.wav", "pain01.mp3", "pain02.mp3", "pain03.mp3", "death.mp3",
          "explode.mp3", "hit.mp3", "weaponswitch.mp3", "gui_beep.wav",
          "door_swing_open.wav", "door_slide.wav"]
KEPT = ["Ambient_Loop01.wav", "Drone_Loop01.wav", "engine-room.wav", "fireloop.mp3"]


def test_the_set_is_what_the_engine_plays():
    from engine.explosions import EXPLOSION_SOUND, FIRE_LOOP_SOUND
    from engine.items import DEFAULT_DEFINITIONS
    from engine.monster_constants import MONSTER_SHOOT_SOUNDS
    from engine.logic_triggers import LogicTriggers
    for name in [EXPLOSION_SOUND, LogicTriggers.DEATH_SOUND, *MONSTER_SHOOT_SOUNDS.values(),
                 DEFAULT_DEFINITIONS['gun1']['weapon']['sound']]:
        assert is_gameplay_sound(name), name
    assert all(is_gameplay_sound(name) for name in HIDDEN)
    assert not any(is_gameplay_sound(name) for name in KEPT)
    assert not is_gameplay_sound(FIRE_LOOP_SOUND)
    # Only those exact paths: a sound of the same name elsewhere is the mapper's.
    assert not is_gameplay_sound("assets/sounds/ui/shoot.wav")
    assert not is_gameplay_sound("assets/music/shoot.wav")
    assert len(gameplay_sounds()) == len(HIDDEN)


def _project(tmp_path, archive):
    for rel in ("textures", "models", "sounds/Ambient", "music"):
        (tmp_path / "assets" / rel).mkdir(parents=True)
    sounds = tmp_path / "assets" / "sounds"
    loose = ["shoot.wav", "enterwater.wav", "pain01.mp3", "explode.mp3",
             "engine-room.wav", "fireloop.mp3"]
    for name in loose:
        (sounds / name).write_bytes(b"")
    (sounds / "Ambient" / "Ambient_Loop01.wav").write_bytes(b"")
    with zipfile.ZipFile(tmp_path / "assets/Guns.fiopak", "w") as pack:
        pack.writestr("sounds/shoot2.wav", b"")
        pack.writestr("sounds/shoot_flying.wav", b"")
        pack.writestr("sounds/Drone_Loop01.wav", b"")
    if archive:
        with zipfile.ZipFile(tmp_path / "assets/sounds.fiopak", "w") as cat:
            for name in ["exitwater.wav", "waterwalk.wav", "pain02.mp3", "hit.mp3",
                         "fireloop.mp3", "engine-room.wav", "Ambient/Ambient_Loop01.wav"]:
                cat.writestr(f"assets/sounds/{name}", b"")
    return tmp_path


@pytest.fixture(params=[False, True], ids=["loose", "sounds_fiopak"])
def browser(request, tmp_path, main_window, monkeypatch):
    project = _project(tmp_path, request.param)
    saved = dict(asset_archives._state)
    monkeypatch.setattr(main_window, "root_dir", str(project))
    prepare_asset_archives(project)
    b = AssetBrowser(str(project / "assets" / "textures"), editor=main_window)
    yield b
    b.deleteLater()
    asset_archives._state.update(saved)


def _basenames(tab):
    return sorted(item.name_text.rsplit("/", 1)[-1] for item in tab.items)


def _views(tab):
    """Every view the panel offers: the root, each row (folders, packs and
    the folders under packs)."""
    from PyQt5.QtCore import QModelIndex
    tab.go_to_root()
    yield "root", _basenames(tab)
    model = tab.dir_model
    stack = [QModelIndex()]
    while stack:
        parent = stack.pop()
        for row in range(model.rowCount(parent)):
            index = model.index(row, 0, parent)
            tab.on_tree_clicked(index)
            yield index.data(), _basenames(tab)
            stack.append(index)


def test_no_audio_view_lists_a_gameplay_sound(browser):
    tab = browser.tab_audio
    views = dict(_views(tab))
    assert {"root", "Guns"} <= set(views)
    for view, names in views.items():
        assert not set(names) & set(HIDDEN), (view, names)
    # The mapper's sounds are still there.
    assert set(KEPT) <= set(views["root"])
    assert views["Guns"] == ["Drone_Loop01.wav"]
