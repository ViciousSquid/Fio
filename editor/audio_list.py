"""The Asset Browser's Audio tab as a list: path, length, preview.

Sounds have nothing to show as a thumbnail, so the Audio tab lists them in
three columns instead of a grid: the name, the length, and a button that
plays the sound and becomes a stop button while it plays.

Lengths come from the file headers, read off the UI thread when the folder
is listed, and are kept per file so a revisited folder reads nothing.  The
preview streams through ``pygame.mixer.music``, which the game itself does
not use, so a long piece of music starts at once and never meets a game
sound's channel.
"""

import io
import os
import struct
import wave

from PyQt5.QtCore import (QAbstractTableModel, QModelIndex, QObject, QPointF, QRect,
                          QRunnable, QThreadPool, QTimer, Qt, pyqtSignal)
from PyQt5.QtGui import QColor, QFont, QFontMetrics, QPainter, QPen, QPolygonF
from PyQt5.QtWidgets import (QAbstractItemView, QApplication, QHeaderView, QStyle,
                             QStyledItemDelegate, QTreeView)

from engine.asset_archives import asset_bytes, asset_source, asset_stamp

NAME, LENGTH, PREVIEW = range(3)
HEADERS = ("Path", "Length", "")

#: Enough of a file's end to hold its last Ogg page.
_OGG_TAIL = 65536


# -- lengths from headers ----------------------------------------------------

def _wav_length(data):
    with wave.open(io.BytesIO(data), 'rb') as w:
        rate = w.getframerate()
        return w.getnframes() / rate if rate else None


def _ogg_length(data):
    """Vorbis or Opus: the last page's granule position over the rate."""
    head = data[:4096]
    vorbis = head.find(b'\x01vorbis')
    opus = head.find(b'OpusHead')
    if vorbis >= 0:
        rate = struct.unpack_from('<I', head, vorbis + 12)[0]
        skip = 0
    elif opus >= 0:
        rate = 48000                                  # Opus granules are 48 kHz
        skip = struct.unpack_from('<H', head, opus + 10)[0]
    else:
        return None
    tail = data[-_OGG_TAIL:]
    last = tail.rfind(b'OggS')
    if last < 0 or last + 14 > len(tail) or not rate:
        return None
    granule = struct.unpack_from('<q', tail, last + 6)[0]
    return max(0, granule - skip) / rate if granule >= 0 else None


_MP3_BITRATES = {
    # (MPEG-1?, layer) -> kbit/s by index
    (True, 3): (0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320),
    (True, 2): (0, 32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384),
    (True, 1): (0, 32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448),
    (False, 3): (0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160),
    (False, 2): (0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160),
    (False, 1): (0, 32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256),
}
_MP3_RATES = {3: (44100, 48000, 32000), 2: (22050, 24000, 16000), 0: (11025, 12000, 8000)}


def _mp3_length(data):
    """From the Xing/Info or VBRI frame count, else the bit rate (CBR)."""
    start = 0
    if data[:3] == b'ID3' and len(data) >= 10:
        size = data[6:10]
        start = 10 + ((size[0] << 21) | (size[1] << 14) | (size[2] << 7) | size[3])
    end = min(len(data) - 4, start + 65536)
    pos = start
    while pos < end:
        if data[pos] == 0xFF and (data[pos + 1] & 0xE0) == 0xE0:
            h = struct.unpack_from('>I', data, pos)[0]
            version = (h >> 19) & 3                    # 3 MPEG-1, 2 MPEG-2, 0 MPEG-2.5
            layer = 4 - ((h >> 17) & 3)                # 1, 2 or 3
            bitrate_index = (h >> 12) & 15
            rate_index = (h >> 10) & 3
            if version != 1 and layer != 4 and 0 < bitrate_index < 15 and rate_index < 3:
                break
        pos += 1
    else:
        return None
    mpeg1 = version == 3
    rate = _MP3_RATES[version][rate_index]
    kbps = _MP3_BITRATES[(mpeg1, layer)][bitrate_index]
    samples = 384 if layer == 1 else (1152 if layer == 2 or mpeg1 else 576)
    mono = ((h >> 6) & 3) == 3
    side = (17 if mono else 32) if mpeg1 else (9 if mono else 17)
    frames = None
    xing = pos + 4 + side
    if data[xing:xing + 4] in (b'Xing', b'Info'):
        flags = struct.unpack_from('>I', data, xing + 4)[0]
        if flags & 1:
            frames = struct.unpack_from('>I', data, xing + 8)[0]
    elif data[pos + 36:pos + 40] == b'VBRI':
        frames = struct.unpack_from('>I', data, pos + 50)[0]
    if frames:
        return frames * samples / rate
    return (len(data) - pos) * 8 / (kbps * 1000) if kbps else None


def audio_length(path, data=None):
    """Seconds of audio in *path* (a loose file or an archive member), or
    None when it cannot be told from the file."""
    if data is None:
        try:
            data = asset_bytes(path)
        except OSError:                               # unreadable: no length
            return None
    if not data:
        return None
    ext = os.path.splitext(path)[1].lower()
    try:
        if ext == '.wav':
            return _wav_length(data)
        if ext == '.ogg':
            return _ogg_length(data)
        if ext == '.mp3':
            return _mp3_length(data)
    except (wave.Error, struct.error, EOFError, IndexError, KeyError, ValueError):
        return None
    return None


def format_length(seconds):
    """'0.4s' under a second, else 'm:ss'; blank while unknown."""
    if seconds is None:
        return ""
    if seconds < 1:
        return f"{seconds:.1f}s"
    minutes, secs = divmod(int(round(seconds)), 60)
    return f"{minutes}:{secs:02d}"


class _LengthSignals(QObject):
    read = pyqtSignal(int, object)          # generation, [(path, stamp, seconds)]


class _LengthJob(QRunnable):
    def __init__(self, paths, generation, signals):
        super().__init__()
        self.paths, self.generation, self.signals = paths, generation, signals

    def run(self):
        found = [(path, stamp, audio_length(path)) for path, stamp in self.paths]
        try:
            self.signals.read.emit(self.generation, found)
        except RuntimeError:                          # the browser went away
            pass


# -- the list ----------------------------------------------------------------

class AudioListModel(QAbstractTableModel):
    """The Audio tab's files: name, length, preview button. The same
    ``entries`` / ``row_of`` / ``refresh_path`` as the grid's model."""

    def __init__(self, tab):
        super().__init__(tab)
        self.tab = tab
        self.entries = []
        self._rows = {}
        self._paths = {}
        #: (stamp, seconds) per file path, kept across folders: a revisit
        #: reads nothing unless the file changed (its stamp, from a stat).
        self.lengths = {}
        self._stamps = {}
        self._generation = 0
        # The stamp of the newest measurement asked of each path: one of an
        # older version of the file that finishes later must not overwrite
        # it, and a listing made again while it is still being read (a
        # folder watcher's refresh) does not ask for it twice.
        self._asked = {}
        self._signals = _LengthSignals()
        self._signals.read.connect(self._lengths_read)

    def set_entries(self, entries):
        self.beginResetModel()
        self.entries = entries
        self._rows = {}
        for row, item in enumerate(entries):
            self._rows.setdefault(item.file_path, []).append(row)
        # Each file from its sounds or music folder: 'sounds/ui/click.wav',
        # which a Speaker's sound file takes as it is. Worked out once per
        # listing.
        self._paths = {item.file_path: self._asset_path(item) for item in entries}
        self._stamps = {item.file_path: asset_stamp(item.file_path) for item in entries}
        self.endResetModel()
        self._generation += 1
        unknown = [(path, stamp) for path, stamp in self._stamps.items()
                   if (self.lengths.get(path, (None,))[0] != stamp or stamp is None)
                   and not (stamp is not None and self._asked.get(path) == stamp)]
        if unknown:
            for path, stamp in unknown:
                self._asked[path] = stamp
            QThreadPool.globalInstance().start(
                _LengthJob(unknown, self._generation, self._signals))

    def _asset_path(self, item):
        root = getattr(self.tab.editor, 'root_dir', None)
        if root:
            rel = os.path.relpath(item.file_path, root).replace('\\', '/')
            if rel.startswith('assets/'):
                return rel[len('assets/'):]
        return item.name_text

    def _lengths_read(self, generation, found):
        for path, stamp, seconds in found:
            # Kept when it is of the version of the file last asked about
            # (another listing's result is still worth having), dropped when
            # the file has changed since.
            if self._asked.get(path) == stamp:
                del self._asked[path]
                self.lengths[path] = (stamp, seconds)
            elif path not in self._asked and stamp == self._stamps.get(path):
                self.lengths[path] = (stamp, seconds)
        for path, _stamp, _seconds in found:
            self.refresh_path(path, LENGTH)

    def length(self, path):
        """Seconds of *path* as listed now, or None (unknown, unreadable, or
        read from a version of the file that has since changed)."""
        stamp, seconds = self.lengths.get(path, (None, None))
        return seconds if stamp is not None and stamp == self._stamps.get(path) else None

    def rowCount(self, parent=QModelIndex()):
        return 0 if parent.isValid() else len(self.entries)

    def columnCount(self, parent=QModelIndex()):
        return 0 if parent.isValid() else len(HEADERS)

    def headerData(self, section, orientation, role=Qt.DisplayRole):
        if orientation == Qt.Horizontal and role == Qt.DisplayRole:
            return HEADERS[section]
        return None

    def data(self, index, role=Qt.DisplayRole):
        if not index.isValid():
            return None
        item = self.entries[index.row()]
        column = index.column()
        if role == Qt.DisplayRole:
            if column == NAME:
                return self._paths.get(item.file_path, item.name_text)
            if column == LENGTH:
                return format_length(self.length(item.file_path))
            return None
        if role == Qt.TextAlignmentRole and column == LENGTH:
            return int(Qt.AlignRight | Qt.AlignVCenter)
        if role == Qt.ToolTipRole:
            if column == PREVIEW:
                return "Stop" if self.tab.is_playing(item) else "Play"
            return item.file_path
        if role == Qt.UserRole:
            return item
        return None

    def row_of(self, item):
        for row in self._rows.get(item.file_path, ()):
            if self.entries[row] is item:
                return row
        return -1

    def refresh_path(self, path, column=None):
        first = 0 if column is None else column
        last = len(HEADERS) - 1 if column is None else column
        for row in self._rows.get(path, ()):
            self.dataChanged.emit(self.index(row, first), self.index(row, last))


class _PathDelegate(QStyledItemDelegate):
    """The Path column: the folders in plain white, the file name in bold
    white. Too narrow, the folders give way (elided from the left)."""

    FOLDER = QColor('#ffffff')
    NAME = QColor('#ffffff')
    PAD = 6

    def paint(self, painter, option, index):
        if option.state & QStyle.State_Selected:
            painter.fillRect(option.rect, QColor('#444'))
        elif option.state & QStyle.State_MouseOver:
            painter.fillRect(option.rect, QColor('#333'))
        path = index.data() or ""
        folder, slash, name = path.rpartition('/')
        folder += slash
        rect = option.rect.adjusted(self.PAD, 0, -self.PAD, 0)
        bold = QFont(option.font)
        bold.setBold(True)
        name_width = QFontMetrics(bold).horizontalAdvance(name)
        room = max(0, rect.width() - name_width)
        folder = QFontMetrics(option.font).elidedText(folder, Qt.ElideLeft, room)
        folder_width = QFontMetrics(option.font).horizontalAdvance(folder)
        painter.save()
        painter.setFont(option.font)
        painter.setPen(self.FOLDER)
        painter.drawText(rect, int(Qt.AlignLeft | Qt.AlignVCenter), folder)
        painter.setFont(bold)
        painter.setPen(self.NAME)
        painter.drawText(rect.adjusted(folder_width, 0, 0, 0),
                         int(Qt.AlignLeft | Qt.AlignVCenter), name)
        painter.restore()


class _PreviewDelegate(QStyledItemDelegate):
    """The preview column: a ▶ button, a ■ while that file plays."""

    def __init__(self, tab):
        super().__init__(tab)
        self.tab = tab

    def paint(self, painter, option, index):
        if index.column() != PREVIEW:
            return super().paint(painter, option, index)
        if option.state & QStyle.State_Selected:
            painter.fillRect(option.rect, QColor('#444'))     # as the row's other cells
        item = index.data(Qt.UserRole)
        playing = self.tab.is_playing(item)
        box = button_rect(option.rect)
        painter.save()
        painter.setRenderHint(QPainter.Antialiasing)
        painter.setPen(QPen(QColor('#F08000' if playing else '#5a5a5a'), 1))
        painter.setBrush(QColor('#4a3418' if playing else '#3a3a3a'))
        painter.drawRoundedRect(box, 3, 3)
        painter.setPen(Qt.NoPen)
        painter.setBrush(QColor('#F08000' if playing else '#e0e0e0'))
        c = box.center()
        if playing:
            painter.drawRect(QRect(c.x() - 4, c.y() - 4, 9, 9))
        else:
            painter.drawPolygon(QPolygonF([QPointF(c.x() - 3, c.y() - 5),
                                           QPointF(c.x() - 3, c.y() + 6),
                                           QPointF(c.x() + 6, c.y() + 0.5)]))
        painter.restore()


def button_rect(cell):
    side = min(cell.height() - 4, 22)
    return QRect(cell.center().x() - side // 2, cell.center().y() - side // 2, side, side)


class AudioListView(QTreeView):
    """The Audio tab's list. Click a row to select it, double-click to give
    it to the selected Speakers, click its button to play or stop it, and
    right-click it to copy its path."""

    PREVIEW_WIDTH = 40

    def __init__(self, tab):
        super().__init__()
        self.tab = tab
        self.setRootIsDecorated(False)
        self.setUniformRowHeights(True)
        self.setItemsExpandable(False)
        self.setAllColumnsShowFocus(True)
        self.setSelectionMode(QAbstractItemView.SingleSelection)
        self.setSelectionBehavior(QAbstractItemView.SelectRows)
        self.setEditTriggers(QAbstractItemView.NoEditTriggers)
        self.setItemDelegateForColumn(NAME, _PathDelegate(self))
        self.setItemDelegateForColumn(PREVIEW, _PreviewDelegate(tab))
        self.setStyleSheet("""
            QTreeView { background-color: #252525; color: #ddd; border: none; }
            QTreeView::item { padding: 4px; }
            QTreeView::item:selected { background-color: #444; color: white; }
            QTreeView::item:hover { background-color: #333; }
            QHeaderView::section { background-color: #2d2d2d; color: #aaa;
                                   border: none; border-bottom: 1px solid #444;
                                   padding: 4px 6px; }
        """)

    def setModel(self, model):
        super().setModel(model)
        # The arrow keys move the current row: keep the tab's selected sound
        # (what Give to Speaker uses) on it. A model reset leaves no current
        # row, and selects nothing.
        self.selectionModel().currentChanged.connect(self._current_changed)
        header = self.header()
        header.setStretchLastSection(False)
        header.setSectionResizeMode(NAME, QHeaderView.Stretch)
        header.setSectionResizeMode(LENGTH, QHeaderView.ResizeToContents)
        header.setSectionResizeMode(PREVIEW, QHeaderView.Fixed)
        header.resizeSection(PREVIEW, self.PREVIEW_WIDTH)
        header.setMinimumSectionSize(self.PREVIEW_WIDTH)

    # The grid's interface, where the tab calls it: a list has no tiles.
    def relayout(self):
        pass

    def apply_size(self, _thumb_size):
        pass

    def item_at(self, pos):
        index = self.indexAt(pos)
        if not index.isValid():
            return None, None
        return index.data(Qt.UserRole), self.visualRect(index)

    def _current_changed(self, current, _previous):
        if current.isValid():
            item = current.data(Qt.UserRole)
            if item is not self.tab.selected_item:
                self.tab.select_item(item)

    def mousePressEvent(self, event):
        super().mousePressEvent(event)
        if event.button() != Qt.LeftButton:
            return
        index = self.indexAt(event.pos())
        if not index.isValid():
            return
        item = index.data(Qt.UserRole)
        self.tab.select_item(item)
        if index.column() == PREVIEW and button_rect(self.visualRect(index)).contains(event.pos()):
            self.tab.toggle_sound(item)

    def contextMenuEvent(self, event):
        """Right-click a sound: its path goes on the clipboard, ready to paste
        into a Speaker's sound file. Blank space keeps the browser's menu."""
        index = self.indexAt(event.pos())
        if not index.isValid():
            return
        path = self.model().index(index.row(), NAME).data()
        QApplication.clipboard().setText(path)
        toast = getattr(self.tab.editor, 'show_toast', None)
        if toast is not None:
            toast(f"Copied {path}", level='info')

    def mouseDoubleClickEvent(self, event):
        if event.button() != Qt.LeftButton:
            return super().mouseDoubleClickEvent(event)
        index = self.indexAt(event.pos())
        if not index.isValid() or index.column() == PREVIEW:
            return                                    # a quick replay, not an assign
        self.tab.activate_item(index.data(Qt.UserRole))


# -- playing a preview -------------------------------------------------------

class SoundPreview(QObject):
    """One sound at a time through ``pygame.mixer.music``. ``finished``
    fires with the path when it ends by itself or is stopped."""

    finished = pyqtSignal(str)

    #: How often to look whether the sound has ended, in ms.
    POLL_MS = 100

    def __init__(self, parent=None):
        super().__init__(parent)
        self.path = None
        self._timer = QTimer(self)
        self._timer.setInterval(self.POLL_MS)
        self._timer.timeout.connect(self._poll)

    @staticmethod
    def _mixer():
        try:
            import pygame
        except ImportError:
            return None
        try:
            if not pygame.mixer.get_init():
                pygame.mixer.init(frequency=44100, size=-16, channels=2, buffer=512)
        except pygame.error as exc:
            print(f"[AssetBrowser] No audio device for the preview: {exc}")
            return None
        return pygame

    def play(self, path):
        """Start *path*; True if it is playing."""
        self.stop()
        pygame = self._mixer()
        if pygame is None:
            return False
        # A loose file streams from disk; an archived one plays from memory.
        try:
            source = asset_source(path)
        except OSError as exc:
            print(f"[AssetBrowser] Cannot read {os.path.basename(path)}: {exc}")
            return False
        if source is None:
            return False
        try:
            pygame.mixer.music.load(source, os.path.splitext(path)[1][1:].lower())
            pygame.mixer.music.play()
        except pygame.error as exc:
            print(f"[AssetBrowser] Cannot play {os.path.basename(path)}: {exc}")
            return False
        self.path = path
        self._timer.start()
        return True

    def stop(self):
        path, self.path = self.path, None
        self._timer.stop()
        if path is None:
            return
        try:
            import pygame
            if pygame.mixer.get_init():
                pygame.mixer.music.stop()
                pygame.mixer.music.unload()
        except Exception:
            pass
        self.finished.emit(path)

    def _poll(self):
        try:
            import pygame
            busy = pygame.mixer.get_init() and pygame.mixer.music.get_busy()
        except Exception:
            busy = False
        if not busy:
            self.stop()
