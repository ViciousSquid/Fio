"""The Audio tab as a list: name, length and a play/stop button.

Lengths come from the file headers; the preview plays through
pygame.mixer.music (faked here, so no audio device is needed).
"""

import io
import struct
import types
import wave

import pytest

pytest.importorskip("PyQt5", reason="the Asset Browser is a Qt widget")

from PyQt5.QtCore import QEvent, QPoint, Qt                   # noqa: E402
from PyQt5.QtGui import QMouseEvent                           # noqa: E402

from editor import audio_list                                 # noqa: E402
from editor.asset_browser import AssetBrowser                 # noqa: E402
from editor.audio_list import (LENGTH, NAME, PREVIEW, AudioListView,  # noqa: E402
                               audio_length, button_rect, format_length)

pytestmark = pytest.mark.qt


def _wav(seconds, rate=8000):
    out = io.BytesIO()
    with wave.open(out, 'wb') as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(rate)
        w.writeframes(b'\0\0' * int(seconds * rate))
    return out.getvalue()


def _ogg_page(granule, payload):
    return b'OggS' + bytes([0, 0]) + struct.pack('<q', granule) + b'\0' * 13 + payload


def _ogg_vorbis(seconds, rate=44100):
    ident = b'\x01vorbis' + b'\0\0\0\0' + b'\x02' + struct.pack('<I', rate) + b'\0' * 16
    return _ogg_page(0, ident) + b'\x55' * 3000 + _ogg_page(int(seconds * rate), b'')


def _mp3_cbr(seconds):
    """128 kbit/s MPEG-1 layer III at 44.1 kHz: 417-byte frames."""
    header = struct.pack('>I', 0xFFFB9000)
    frame = header + b'\0' * 413
    frames = int(seconds * 44100 / 1152)
    return frame * frames


def _mp3_xing(frames):
    header = struct.pack('>I', 0xFFFB9000)
    xing = b'Xing' + struct.pack('>II', 1, frames)
    first = header + b'\0' * 32 + xing
    first += b'\0' * (417 - len(first))
    return first + (header + b'\0' * 413) * 3


def test_lengths_come_from_the_headers(tmp_path):
    cases = {'a.wav': (_wav(2.5), 2.5), 'b.ogg': (_ogg_vorbis(3.0), 3.0),
             'c.mp3': (_mp3_cbr(4.0), 4.0), 'd.mp3': (_mp3_xing(383), 383 * 1152 / 44100)}
    for name, (data, seconds) in cases.items():
        path = tmp_path / name
        path.write_bytes(data)
        assert audio_length(str(path)) == pytest.approx(seconds, abs=0.05), name
    (tmp_path / 'e.ogg').write_bytes(b'not audio')
    assert audio_length(str(tmp_path / 'e.ogg')) is None
    assert audio_length(str(tmp_path / 'missing.wav')) is None


def test_lengths_read_as_minutes_and_seconds():
    assert format_length(None) == ""
    assert format_length(0.4) == "0.4s"
    assert format_length(2.4) == "0:02"
    assert format_length(125) == "2:05"


@pytest.fixture
def tab(tmp_path, main_window, monkeypatch):
    assets = tmp_path / "assets"
    for rel in ("textures", "sounds", "music"):
        (assets / rel).mkdir(parents=True)
    (assets / "sounds" / "beep.wav").write_bytes(_wav(1.5))
    (assets / "sounds" / "zap.wav").write_bytes(_wav(0.5))
    monkeypatch.setattr(main_window, "root_dir", str(tmp_path))
    browser = AssetBrowser(str(assets / "textures"), editor=main_window)
    tab = browser.tab_audio
    tab.resize(500, 300)
    yield tab
    tab.stop_previews()
    browser.deleteLater()


def _wait_for_lengths(tab):
    from PyQt5.QtCore import QThreadPool
    from PyQt5.QtWidgets import QApplication
    QThreadPool.globalInstance().waitForDone(5000)
    QApplication.processEvents()


def test_the_audio_tab_is_a_list_with_name_length_and_preview(tab):
    assert isinstance(tab.view, AudioListView)
    model = tab.model
    assert [model.headerData(c, Qt.Horizontal) for c in range(3)] == ["Path", "Length", ""]
    _wait_for_lengths(tab)
    rows = [(model.index(r, NAME).data(), model.index(r, LENGTH).data())
            for r in range(model.rowCount())]
    assert rows == [("sounds/beep.wav", "0:02"), ("sounds/zap.wav", "0.5s")]


class _FakeMusic:
    def __init__(self):
        self.busy = False
        self.loaded = None

    def load(self, source, hint):
        self.loaded = hint

    def play(self):
        self.busy = True

    def stop(self):
        self.busy = False

    def unload(self):
        self.loaded = None

    def get_busy(self):
        return self.busy


@pytest.fixture
def music(monkeypatch):
    fake = _FakeMusic()
    mixer = types.SimpleNamespace(music=fake, get_init=lambda: True)
    pygame = types.SimpleNamespace(mixer=mixer, error=RuntimeError)
    monkeypatch.setattr(audio_list.SoundPreview, "_mixer", staticmethod(lambda: pygame))
    import sys
    monkeypatch.setitem(sys.modules, "pygame", pygame)
    return fake


def _click(view, row, column, double=False):
    rect = view.visualRect(view.model().index(row, column))
    pos = button_rect(rect).center() if column == PREVIEW else rect.center()
    kind = QEvent.MouseButtonDblClick if double else QEvent.MouseButtonPress
    event = QMouseEvent(kind, pos, Qt.LeftButton, Qt.LeftButton, Qt.NoModifier)
    (view.mouseDoubleClickEvent if double else view.mousePressEvent)(event)


def test_the_button_plays_and_then_stops_the_sound(tab, music):
    tab.show()
    beep, zap = tab.items
    _click(tab.view, 0, PREVIEW)
    assert tab.is_playing(beep) and music.busy and music.loaded == "wav"
    assert tab.model.index(0, PREVIEW).data(Qt.ToolTipRole) == "Stop"
    _click(tab.view, 0, PREVIEW)                       # the stop button
    assert not tab.is_playing(beep) and not music.busy
    assert tab.model.index(0, PREVIEW).data(Qt.ToolTipRole) == "Play"

    _click(tab.view, 0, PREVIEW)
    _click(tab.view, 1, PREVIEW)                       # another: one at a time
    assert tab.is_playing(zap) and not tab.is_playing(beep)


def test_the_button_turns_back_to_play_when_the_sound_ends(tab, music):
    tab.show()
    _click(tab.view, 0, PREVIEW)
    music.busy = False                                 # it played to the end
    tab.sound_preview._poll()
    assert not tab.is_playing(tab.items[0])


def test_leaving_the_tab_stops_the_sound(tab, music):
    browser = tab.parent_browser
    browser.show()
    browser.tabs.setCurrentWidget(tab)
    _click(tab.view, 0, PREVIEW)
    assert tab.is_playing(tab.items[0])
    browser.tabs.setCurrentIndex(0)                    # Textures
    assert not tab.is_playing(tab.items[0]) and not music.busy


def test_double_clicking_the_button_does_not_assign_to_speakers(tab, music, monkeypatch):
    tab.show()
    assigned = []
    monkeypatch.setattr(tab, "activate_item", assigned.append)
    _click(tab.view, 0, PREVIEW, double=True)
    assert assigned == []
    _click(tab.view, 0, NAME, double=True)
    assert assigned == [tab.items[0]]


def test_right_click_copies_the_path_for_a_speaker(tab, main_window, monkeypatch):
    from PyQt5.QtGui import QContextMenuEvent
    from PyQt5.QtWidgets import QApplication
    toasts = []
    monkeypatch.setattr(main_window, "show_toast", lambda *a, **k: toasts.append(a))
    tab.show()
    view = tab.view
    QApplication.clipboard().setText("")
    pos = view.visualRect(tab.model.index(1, NAME)).center()
    view.contextMenuEvent(QContextMenuEvent(QContextMenuEvent.Mouse, pos))
    path = QApplication.clipboard().text()
    assert path == "sounds/zap.wav" and toasts and path in toasts[0][0]
    from engine.speaker_audio import speaker_sound_path
    assert speaker_sound_path(path) == "assets/sounds/zap.wav"   # a Speaker takes it


def test_an_unreadable_file_has_no_length_and_does_not_stop_the_others(tmp_path, monkeypatch):
    good = tmp_path / "good.wav"
    good.write_bytes(_wav(1.0))
    bad = str(tmp_path / "bad.wav")

    def read(path):
        if path == bad:
            raise PermissionError(path)
        return good.read_bytes()

    monkeypatch.setattr(audio_list, "asset_bytes", read)
    signals = audio_list._LengthSignals()
    got = []
    signals.read.connect(lambda generation, found: got.extend(found))
    audio_list._LengthJob([(bad, 1), (str(good), 2)], 0, signals).run()
    assert [(p, s, None if l is None else round(l, 2)) for p, s, l in got] == \
        [(bad, 1, None), (str(good), 2, 1.0)]


def test_a_changed_file_is_measured_again(tab):
    _wait_for_lengths(tab)
    model = tab.model
    assert model.index(0, LENGTH).data() == "0:02"
    path = tab.items[0].file_path
    with open(path, "wb") as handle:                   # now 5 s, and a new size
        handle.write(_wav(5.0))
    tab.load_directory(tab.current_asset_folder)
    assert tab.model.index(0, LENGTH).data() == ""     # not the old 0:02
    _wait_for_lengths(tab)
    assert tab.model.index(0, LENGTH).data() == "0:05"


def test_an_older_measurement_finishing_late_does_not_overwrite_a_newer_one(tab):
    _wait_for_lengths(tab)
    model = tab.model
    path = tab.items[0].file_path
    old_stamp = model._stamps[path]
    with open(path, "wb") as handle:                   # now 5 s, and a new size
        handle.write(_wav(5.0))
    tab.load_directory(tab.current_asset_folder)
    _wait_for_lengths(tab)
    model = tab.model
    assert model.index(0, LENGTH).data() == "0:05"
    # A measurement asked before the file changed reports only now.
    model._lengths_read(model._generation - 1, [(path, old_stamp, 2.0)])
    assert model.length(path) == 5.0
    assert model.index(0, LENGTH).data() == "0:05"


def test_the_arrow_keys_move_the_selected_sound(tab):
    from PyQt5.QtGui import QKeyEvent
    tab.show()
    view = tab.view
    _click(view, 0, NAME)
    assert tab.selected_item is tab.items[0]
    view.keyPressEvent(QKeyEvent(QEvent.KeyPress, Qt.Key_Down, Qt.NoModifier))
    assert tab.selected_item is tab.items[1]           # what Give to Speaker uses
    tab.load_directory(tab.current_asset_folder)       # a refresh selects nothing
    assert tab.selected_item is None


def test_a_loose_file_streams_from_disk(tab, music, monkeypatch):
    sources = []
    monkeypatch.setattr(music, "load", lambda source, hint: sources.append(source))
    tab.show()
    _click(tab.view, 0, PREVIEW)
    assert sources == [tab.items[0].file_path]         # its path, not its bytes


def test_an_unreadable_file_does_not_play(tab, music, monkeypatch):
    def unreadable(path):
        raise PermissionError(path)
    monkeypatch.setattr(audio_list, "asset_source", unreadable)
    tab.show()
    _click(tab.view, 0, PREVIEW)
    assert not tab.is_playing(tab.items[0]) and not music.busy
