"""Missing files in the Debug Console: reported by the loaders and by the
scan made when a map loads and when Play starts, listed by ``missing``.

Real sessions (FioTestSession: MainWindow, the logic thread, the 3D view and
its audio), real loaders and the real console command handler.
"""

import os

import pytest

pytest.importorskip("PyQt5", reason="the console and the editor are Qt-tier")

from editor.console_commands import ConsoleCommandHandler      # noqa: E402
from editor.debug_console import get_debug_logger              # noqa: E402
from editor.things import PlayerStart, Speaker                 # noqa: E402
from engine import missing_files                               # noqa: E402
from engine.prop_entity import Prop                            # noqa: E402
from tests.helpers.worlds import box_brush, level_data, make_thing, room  # noqa: E402

pytestmark = pytest.mark.qt


def _missing_lines():
    """The missing-file toasts in the console history, in order: each a
    warning toast in the "Toasts" filter category."""
    from editor.debug_console import TOAST_CATEGORY, _toast_parts
    lines = []
    for category, message in get_debug_logger().get_buffer():
        if category != TOAST_CATEGORY:
            continue
        level, _serial, text = _toast_parts(message)
        if text.startswith("Missing "):
            assert level == "warning"
            lines.append(text)
    return lines


def _record(path):
    found = [r for r in missing_files.missing_files() if r.path == path]
    assert len(found) == 1, (path, missing_files.missing_files())
    return found[0]


def _world_with_missing_files():
    brushes = room()
    brushes.append(box_brush("crate", (100, 32, 100), (64, 64, 64),
                             textures={"north": "no_such_wall.png", "south": "Dev/512.jpg"}))
    things = [
        make_thing(PlayerStart, "start", (0, 8, 0)),
        make_thing(Prop, "billboard", (50, 16, 0), render_mode="billboard",
                   sprite_path="assets/sprites/no_such_sprite.png"),
        make_thing(Prop, "statue", (-50, 0, 0), model_path="no_such_statue.obj"),
        make_thing(Speaker, "radio", (0, 32, 50), sound_file="no_such_radio.wav"),
    ]
    return level_data(brushes=brushes, things=things)


def test_a_loaded_map_reports_each_missing_file_once_with_who_wants_it(fio_session):
    get_debug_logger().clear_buffer()
    session = fio_session(_world_with_missing_files())

    texture = _record("assets/textures/no_such_wall.png")
    assert (texture.kind, texture.wanted_by) == ("texture", ["brush crate (north)"])
    sprite = _record("assets/sprites/no_such_sprite.png")
    assert (sprite.kind, sprite.wanted_by) == ("sprite", ["prop 'billboard'"])
    model = _record("assets/models/no_such_statue.obj")
    assert (model.kind, model.wanted_by) == ("model", ["prop 'statue'"])
    sound = _record("assets/sounds/no_such_radio.wav")
    assert (sound.kind, sound.wanted_by) == ("sound", ["speaker 'radio'"])
    lines = _missing_lines()
    for path in ("assets/textures/no_such_wall.png", "assets/sprites/no_such_sprite.png",
                 "assets/models/no_such_statue.obj", "assets/sounds/no_such_radio.wav"):
        assert sum(path in line for line in lines) == 1, (path, lines)
    # Nothing that is there is said: the room's Dev/512.jpg, the start's sprite.
    assert not any("Dev/512.jpg" in line for line in lines)

    # Play scans again, and a repeat says nothing.
    session.start_play()
    session.step(2)
    assert _missing_lines() == lines


def test_the_play_scan_reports_an_item_sound_before_it_is_played(fio_session):
    session = fio_session(level_data(brushes=room(),
                                     things=[make_thing(PlayerStart, "start", (0, 8, 0))]))
    definitions = session.state.item_definitions
    cigarette = definitions.definition("custom1")
    cigarette["weapon"]["mode"] = "hitscan"
    cigarette["weapon"]["sound"] = "no_such_lighter.wav"
    definitions.set_custom("custom1", cigarette)
    assert not missing_files.is_reported("assets/sounds/no_such_lighter.wav")
    session.start_play()
    record = _record("assets/sounds/no_such_lighter.wav")
    assert record.kind == "sound"
    assert record.wanted_by == ["item custom1 (Cigarette) weapon sound"]
    # The engine's own sounds are looked for too: the weapon-switch sound,
    # first played at the first switch, is said now if it is not there.
    from engine.gameplay_sounds import WEAPON_SWITCH_SOUND
    switch = "assets/sounds/" + WEAPON_SWITCH_SOUND
    assert missing_files.is_reported(switch) == (not os.path.exists(switch))
    if not os.path.exists(switch):
        assert _record(switch).wanted_by == ["engine sound WEAPON_SWITCH_SOUND"]


@pytest.fixture
def dummy_mixer(monkeypatch):
    """A working (silent) audio device: SDL's dummy driver."""
    import pygame
    monkeypatch.setenv("SDL_AUDIODRIVER", "dummy")
    pygame.mixer.quit()
    pygame.mixer.init(frequency=44100, size=-16, channels=2, buffer=512)
    yield
    pygame.mixer.quit()


def test_a_sound_played_in_game_is_reported_once_as_its_requester_s(fio_session, dummy_mixer):
    session = fio_session(level_data(brushes=room(),
                                     things=[make_thing(PlayerStart, "start", (0, 8, 0))]))
    session.start_play()
    get_debug_logger().clear_buffer()
    audio = session.view.audio
    for _ in range(3):
        session.game_state.queue_sound({"file": "no_such_bang.wav", "entity_id": "barrel_7"})
        audio._process_sound_queue()
    record = _record("assets/sounds/no_such_bang.wav")
    assert (record.kind, record.wanted_by) == ("sound", ["entity barrel_7"])
    assert _missing_lines() == [
        "Missing sound assets/sounds/no_such_bang.wav (wanted by: entity barrel_7)"]


def test_a_model_s_missing_material_library_is_reported_by_the_obj_loader(tmp_path):
    from engine.obj_loader import OBJLoader
    model = tmp_path / "crate.obj"
    model.write_text("mtllib crate_gone.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n")
    for _ in range(2):
        assert OBJLoader().load(str(model))
    # The list keys a path as normalise() gives it ('/' on every platform).
    record = _record(missing_files.normalise(tmp_path / "crate_gone.mtl"))
    assert record.kind == "material library"
    assert record.wanted_by == [f"model {model}"]
    assert record.count == 2


def test_a_missing_image_loaded_through_qt_is_reported(qt_app):
    from engine.asset_qt import load_pixmap
    for _ in range(3):
        assert load_pixmap("assets/sprites/no_such_icon.png").isNull()
    record = _record("assets/sprites/no_such_icon.png")
    assert (record.kind, record.count) == ("sprite", 3)
    assert not load_pixmap("assets/sprites/health.png").isNull()
    assert not missing_files.is_reported("assets/sprites/health.png")


def test_the_missing_command_lists_and_clears(main_window):
    handler = ConsoleCommandHandler(main_window)
    logger = get_debug_logger()
    # This fixture's working directory is a temporary folder, so the editor's
    # own relative asset paths are not found from it: start from nothing.
    missing_files.clear_missing()
    logger.clear_buffer()
    handler.handle_command("missing")
    assert [m for _c, m in logger.get_buffer()] == ["[Info] No missing files."]

    missing_files.report_missing("assets/textures/zz.png", "texture", "brush b")
    missing_files.report_missing("assets/sounds/aa.wav", "sound", "speaker 's'")
    missing_files.report_missing("assets/sounds/aa.wav", "sound", "speaker 's'")
    logger.clear_buffer()
    handler.handle_command("missing")
    # One group, drawn in an outline: its title, then a line per file.
    from editor.debug_console import console_plain_text
    (entry,) = logger.get_buffer()
    assert console_plain_text(*entry).splitlines() == [
        "Missing files: 2",
        "sound: assets/sounds/aa.wav -- wanted by speaker 's' (asked for 2x)",
        "texture: assets/textures/zz.png -- wanted by brush b (asked for 1x)",
    ]
    console = main_window.debug_console
    line = console._format_message(*entry)
    assert line.startswith("<table") and line.count("<table") == 2, line   # one outline
    assert 'assets/sounds/<span style="font-weight: 700;">aa.wav</span>' in line

    logger.clear_buffer()
    handler.handle_command("missing clear")
    assert missing_files.missing_files() == []
    assert [m for _c, m in logger.get_buffer()] == [
        "[Info] Forgot 2 missing file(s): each is reported again the next time it is looked for."]
    assert missing_files.report_missing("assets/sounds/aa.wav", "sound") is True

    logger.clear_buffer()
    handler.handle_command("missing everything")
    assert [m for _c, m in logger.get_buffer()] == ["[Error] Usage: missing [clear]"]
    assert "missing" in handler.accepted_commands()
    assert any("missing" in names for _t, _i, entries in handler.help_sections()
               for names, _u in entries)


def test_a_stock_map_with_every_file_present_reports_nothing(fio_session):
    """_SHOWCASE names textures, sprites, models, decals, effects, sounds,
    a cutscene and level changers, all of which the repository has. What
    the engine itself is missing (said as the engine's) is not the map's."""
    get_debug_logger().clear_buffer()
    session = fio_session("maps/_SHOWCASE.json")
    from engine.missing_scan import scan_world
    missing_files.clear_missing()
    assert scan_world(session.state, engine=False) == 0
    assert missing_files.missing_files() == []
    session.start_play()
    assert all(requester.startswith("engine")
               for record in missing_files.missing_files()
               for requester in record.wanted_by), missing_files.missing_files()
