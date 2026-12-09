"""Every file Fio was asked for and did not find, in one list.

A loader that cannot find a file calls :func:`report_missing` on the branch
where it already found that out (never as a new probe on a hot path). The
first report of a path posts one warning toast to the Debug Console (its
"Toasts" filter category)::

    Missing sound assets/sounds/weaponswitch.mp3 (wanted by: engine sound WEAPON_SWITCH_SOUND)

Later reports of the same path are a dictionary lookup and a count, and say
nothing. The console's ``missing`` command lists what is recorded
(:func:`missing_files`); ``missing clear`` forgets it (:func:`clear_missing`)
so a file still missing is reported again.

Some files are asked for only later (a weapon-switch sound, at the first
switch): :mod:`engine.missing_scan` looks for everything a map and the engine
name when a map is loaded and when Play starts, through this same list. The
engine's own fixed assets are named to that scan with
:func:`register_engine_asset`, which a module calls at import.

GL- and Qt-free, and thread-safe: the logic, audio and render threads all
load things. Lines reach the console through ``editor.debug_console``'s
``debug_log_toast`` when the editor is importable -- its logger keeps every line
in its history from the first one, so lines posted before the console window
exists appear in it -- and are printed otherwise (tools, the headless tier).
"""
from __future__ import annotations

import os
import posixpath
import threading

#: The Debug Console category of the lines this posts.
CATEGORY = 'Missing'

#: Requesters kept for one path (the first few are what a reader needs).
MAX_REQUESTERS = 8
#: Paths kept at most: a hostile map naming endless files cannot grow it
#: without bound. Past it a new path is still posted, not remembered.
MAX_RECORDS = 4096


class MissingFile:
    """One missing path: its kind, who asked for it, and how often."""

    __slots__ = ('path', 'kind', 'wanted_by', 'count')

    def __init__(self, path, kind, wanted_by):
        self.path = path
        self.kind = kind
        self.wanted_by = [wanted_by] if wanted_by else []
        self.count = 1

    def as_tuple(self):
        return (self.kind, self.path, tuple(self.wanted_by), self.count)

    def __repr__(self):
        return 'MissingFile(%r, %r, %r, %d)' % (self.path, self.kind, self.wanted_by, self.count)


_lock = threading.Lock()
#: normalised path -> MissingFile
_records: dict = {}
#: the path exactly as a caller gave it -> MissingFile: the repeat case is one
#: lookup, with no normalising.
_by_raw: dict = {}
#: normalised path -> (kind, owner) of the engine's own fixed assets.
_engine_assets: dict = {}
_sink = {'fn': None}
#: Names that are markers, not files: asked for like a file, never meant to
#: exist. ``caulk.jpg`` is a face drawn as nothing (render_table.TEX_SKIP);
#: the renderer resolves every name of a table, its marker too.
NOT_FILES = frozenset({'assets/textures/caulk.jpg'})
_ignored_raw: set = set()


# -- paths and kinds ------------------------------------------------------------

def normalise(path) -> str:
    """*path* as the list keys it: ``/`` separators, no ``./`` or ``a/..``,
    and relative to the working directory when it lies inside it (the
    renderer asks for ``/abs/project/assets/x.png``, the scan for
    ``assets/x.png``: one file, one line)."""
    text = os.fspath(path) if isinstance(path, os.PathLike) else str(path)
    text = text.strip()
    if os.path.isabs(text):
        try:
            rel = os.path.relpath(text, os.getcwd())
        except ValueError:                      # another drive (Windows)
            rel = None
        if rel is not None and not rel.startswith('..'):
            text = rel
    text = text.replace('\\', '/')
    if not text:
        return text
    normal = posixpath.normpath(text)
    return normal[2:] if normal.startswith('./') else normal


_SUFFIX_KINDS = (
    (('.wav', '.ogg', '.mp3'), 'sound'),
    (('.obj', '.glb', '.gltf'), 'model'),
    (('.mtl',), 'material library'),
    (('.ttf', '.otf'), 'font'),
    (('.json',), 'data'),
)


def kind_for_path(path) -> str:
    """A kind for *path* when its loader does not say: from its folder
    (``assets/music`` is music, ``assets/sprites`` a sprite...) or its
    suffix; ``file`` when neither tells."""
    text = normalise(path).lower()
    parts = text.split('/')
    folders = parts[:-1]
    if 'music' in folders:
        return 'music'
    if 'sprites' in folders:
        return 'sprite'
    if 'decals' in folders:
        return 'decal image'
    if 'cookies' in folders:
        return 'light cookie'
    if 'maps' in folders and text.endswith('.json'):
        return 'map'
    if 'cutscenes' in folders and text.endswith('.json'):
        return 'cutscene'
    for suffixes, kind in _SUFFIX_KINDS:
        if text.endswith(suffixes):
            return kind
    if 'textures' in folders or text.endswith(('.png', '.jpg', '.jpeg', '.gif', '.webp',
                                                '.bmp', '.tga', '.ppm')):
        return 'texture'
    return 'file'


def texture_kind(subfolder) -> str:
    """The kind of a file the renderer loads from ``assets/<subfolder>``."""
    head = str(subfolder or '').replace('\\', '/').split('/')[0].lower()
    return 'sprite' if head == 'sprites' else 'texture'


def sound_report_path(name):
    """The path a missing game sound *name* is reported under: what the
    audio looks for (``engine.view_audio``) -- ``assets/<sounds|music>/...``
    for a path, ``assets/sounds/<name>`` for a bare name. String work only."""
    text = str(name)
    if '/' in text.replace('\\', '/'):
        from engine.speaker_audio import speaker_sound_path
        rel = speaker_sound_path(text)
        return rel if rel is not None else text
    return 'assets/sounds/' + os.path.basename(text)


def model_report_path(name):
    """The path a missing model *name* (map data) is reported under: the
    project path when it is one, else ``assets/models/<name>``, which is
    where a bare name is looked for. String work only (lexical checks)."""
    from engine.asset_paths import confined_path, project_asset_path
    text = str(name)
    found = project_asset_path(text)
    if found is None:
        found = confined_path('assets', 'models', text)
    return found if found is not None else text


# -- the list -------------------------------------------------------------------

def _post(line):
    fn = _sink['fn']
    if fn is None:
        try:
            # A missing file is a warning toast in the Debug Console (the
            # "Toasts" filter category).
            from editor.debug_console import debug_log_toast

            def fn(_category, message):
                debug_log_toast(f"Missing {message}", 'warning')
        except Exception:                       # no editor (headless, a tool)
            def fn(category, message):
                print(f"[{category}] {message}")
        _sink['fn'] = fn
    try:
        fn(CATEGORY, line)
    except Exception as exc:                    # never break a loader
        print(f"[{CATEGORY}] {line} ({exc})")


def set_sink(fn):
    """Send lines to *fn* ``(category, message)`` instead (None: the Debug
    Console again). For tools that collect them."""
    _sink['fn'] = fn


def describe(kind, path, wanted_by=()) -> str:
    """One missing file in words, as the console line says it."""
    text = f"{kind} {path}"
    if wanted_by:
        text += " (wanted by: " + ", ".join(wanted_by) + ")"
    return text


def report_missing(path, kind=None, wanted_by='') -> bool:
    """Record that *path* is missing; True when it was not recorded yet.

    *kind* says what it is (``texture``, ``sound``, ``sprite``, ``model``,
    ``font``, ``map``, ``package entry``...; worked out from the path when
    not given) and *wanted_by* who asked for it (an entity, a brush, an
    item, a model...). The first report of a path posts one console line; a
    repeat only counts, and adds a requester not seen yet.
    """
    if path is None:
        return False
    raw = path if isinstance(path, str) else str(os.fspath(path) if isinstance(path, os.PathLike) else path)
    wanted_by = str(wanted_by) if wanted_by else ''
    record = _by_raw.get(raw)
    if record is not None:
        record.count += 1
        if wanted_by and wanted_by not in record.wanted_by:
            with _lock:
                if wanted_by not in record.wanted_by and len(record.wanted_by) < MAX_REQUESTERS:
                    record.wanted_by.append(wanted_by)
        return False
    if raw in _ignored_raw:
        return False
    key = normalise(raw)
    if not key:
        return False
    if key in NOT_FILES:
        _ignored_raw.add(raw)
        return False
    with _lock:
        record = _records.get(key)
        if record is not None:
            record.count += 1
            if (wanted_by and wanted_by not in record.wanted_by
                    and len(record.wanted_by) < MAX_REQUESTERS):
                record.wanted_by.append(wanted_by)
            if len(_by_raw) < MAX_RECORDS * 4:
                _by_raw[raw] = record
            return False
        record = MissingFile(key, kind or kind_for_path(key), wanted_by)
        if len(_records) < MAX_RECORDS:
            _records[key] = record
            _by_raw[raw] = record
    _post(describe(record.kind, record.path, record.wanted_by))
    return True


def is_reported(path) -> bool:
    """Whether *path* is in the list."""
    return normalise(path) in _records


def missing_files() -> list:
    """Every recorded :class:`MissingFile`, sorted by kind, then path."""
    with _lock:
        records = list(_records.values())
    return sorted(records, key=lambda r: (r.kind, r.path.casefold(), r.path))


def clear_missing() -> int:
    """Forget every recorded path (each is reported again when next missed).
    Returns how many were forgotten."""
    with _lock:
        count = len(_records)
        _records.clear()
        _by_raw.clear()
    return count


# -- the engine's own assets ------------------------------------------------------

def register_engine_asset(path, kind=None, owner=''):
    """Name a file the engine itself loads (a fixed sound, sprite, font...)
    so the load/Play scan (:mod:`engine.missing_scan`) checks it is there
    before the moment it is first played or drawn. Call it at import:
    ``register_engine_asset('assets/sounds/x.wav', 'sound', 'X_SOUND')``. A
    bare sound name (``'x.wav'``) means ``assets/sounds/x.wav``, as for the
    audio."""
    if not path:
        return
    with _lock:
        _engine_assets[str(path)] = (kind or kind_for_path(path), str(owner or ''))


def engine_assets() -> dict:
    """``{path: (kind, owner)}`` of every :func:`register_engine_asset`."""
    with _lock:
        return dict(_engine_assets)
