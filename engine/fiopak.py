"""The ``.fiopak`` package reader, shared by the desktop editor and the player.

A ``.fiopak`` is an ordinary ZIP archive produced by the editor's
``editor/package_exporter.py``. Its layout is::

    metadata.json          # package manifest (title, start map, author, ...)
    maps/<name>.json       # one or more map files
    cutscenes/<name>.json  # cutscenes the maps play
    assets/textures/...    # referenced textures
    assets/models/...      # referenced .obj/.glb models
    assets/sounds/...      # referenced .wav/.ogg sounds

Every entry is read **directly out of the ZIP**; nothing is extracted. The
desktop checks a package with this reader before playing it in place
(``editor/package_session.py``); the player plays through it. It is
pure-stdlib so it can be unit-tested without a GPU or any third-party package,
and it lives in the engine so a desktop build needs nothing from ``player``
(``player.fiopak`` and ``player.runtime.fiopak`` are aliases of this module).

The path-resolution fallbacks mirror ``editor/package_exporter.py`` so that
any package the editor can export, the player can open — including older
packages that used the ``manifest.json`` name or stored assets without the
``assets/`` prefix.
"""

from __future__ import annotations

import io
import json
import posixpath
import zipfile
import zlib
from typing import BinaryIO, Dict, List, Optional


# Manifest file names tried in order (newer exporter writes ``metadata.json``,
# an older assembly path wrote ``manifest.json``).
_MANIFEST_NAMES = ("metadata.json", "manifest.json")

# Manifest keys that may hold the entry-point map, in order of preference.
_START_MAP_KEYS = ("map_path", "start_map", "main_map")

# Sub-directories an asset might live under when only a bare filename is known.
_ASSET_SUBDIRS = ("", "textures", "models", "sounds", "sprites", "materials")

# Resource limits for untrusted .fiopak asset entries. These are checked
# against ZIP metadata before decompression so a hostile archive cannot make
# one asset (or a sequence of assets) consume unbounded process memory.
MAX_ASSET_ENTRY_BYTES = 128 * 1024 * 1024
MAX_TOTAL_ASSET_BYTES = 512 * 1024 * 1024

# The manifest and map documents are parsed whole, so they get their own cap.
# The largest shipped map (a streamed Big World) is under 3 MiB.
MAX_DOCUMENT_BYTES = 64 * 1024 * 1024



class PackageError(Exception):
    """Raised when a ``.fiopak`` is missing, corrupt, or has no usable map."""


class FioPackage:
    """Read-only, streaming view over a ``.fiopak`` archive.

    Use as a context manager so the underlying ZIP handle is always closed::

        with FioPackage.open("game.fiopak") as pak:
            level = pak.load_start_map()
            png_bytes = pak.read_asset("floor.png")

    Instances are **not** thread-safe: a single :class:`zipfile.ZipFile` handle
    backs every read. The player touches the package only from the loader thread
    (assets are decoded into GPU/audio objects once at load), so a lock is not
    required; wrap calls in a lock if you stream lazily from multiple threads.
    """

    def __init__(self, zf: zipfile.ZipFile, source: str = "<memory>"):
        self._zf = zf
        self._source = source
        self._names = set(zf.namelist())
        if any(_is_plugin_payload(n) for n in self._names):
            raise PackageError(
                "Bundled plugins are not permitted in .fiopak archives; "
                "install required plugins separately."
            )
        # Index entries by basename so a map that references an asset by bare
        # filename ("floor.png") resolves to wherever the exporter filed it
        # ("assets/textures/floor.png"). First match wins deterministically.
        self._by_basename: Dict[str, str] = {}
        for name in sorted(self._names):
            self._by_basename.setdefault(_basename(name), name)
        # Small byte cache so repeated reads of the same asset (e.g. a texture
        # shared by many faces) hit memory instead of re-inflating the entry.
        self._cache: Dict[str, bytes] = {}
        self._asset_bytes_loaded = 0
        self._manifest: Dict = self._load_manifest()

    # ------------------------------------------------------------------
    # Construction
    # ------------------------------------------------------------------
    @classmethod
    def open(cls, path: str) -> "FioPackage":
        """Open a ``.fiopak`` from a filesystem path."""
        try:
            zf = zipfile.ZipFile(path, "r")
        except OSError as exc:
            raise PackageError(f"Package not found: {path}") from exc
        except zipfile.BadZipFile as exc:
            raise PackageError(f"Not a valid .fiopak (bad zip): {path}") from exc
        try:
            return cls(zf, source=path)
        except Exception:
            zf.close()
            raise

    @classmethod
    def from_bytes(cls, data: bytes, source: str = "<bytes>") -> "FioPackage":
        """Open a ``.fiopak`` already resident in memory.

        Android content-provider URIs (e.g. a package shared into the app) are
        most easily read as a byte blob, so accept that directly.
        """
        try:
            zf = zipfile.ZipFile(io.BytesIO(data), "r")
        except zipfile.BadZipFile as exc:
            raise PackageError("Not a valid .fiopak (bad zip)") from exc
        try:
            return cls(zf, source=source)
        except Exception:
            zf.close()
            raise

    # ------------------------------------------------------------------
    # Context manager / lifecycle
    # ------------------------------------------------------------------
    def close(self) -> None:
        self._cache.clear()
        try:
            self._zf.close()
        except Exception:
            pass

    def __enter__(self) -> "FioPackage":
        return self

    def __exit__(self, *_exc) -> None:
        self.close()

    # ------------------------------------------------------------------
    # Manifest
    # ------------------------------------------------------------------
    def _load_manifest(self) -> Dict:
        for name in _MANIFEST_NAMES:
            if name in self._names:
                raw = self._read_raw(name)
                if raw is None:
                    continue
                try:
                    data = json.loads(_decode(raw))
                except json.JSONDecodeError as exc:
                    raise PackageError(f"Corrupt manifest '{name}': {exc}") from exc
                if isinstance(data, dict):
                    return data
        # A package may legitimately ship without a manifest; fall back to an
        # empty one and let start-map auto-detection carry it.
        return {}

    @property
    def metadata(self) -> Dict:
        """The parsed package manifest (may be an empty dict)."""
        return self._manifest

    @property
    def title(self) -> str:
        return str(self._manifest.get("title") or "Untitled")

    @property
    def source(self) -> str:
        return self._source

    @property
    def required_plugins(self) -> List[str]:
        """Names of separately-installed plugins this package depends on."""
        plugins = self._manifest.get("plugins")
        if not isinstance(plugins, list):
            return []
        return [str(name) for name in plugins if isinstance(name, str)]

    # ------------------------------------------------------------------
    # Map discovery
    # ------------------------------------------------------------------
    def list_maps(self) -> List[str]:
        """All map JSON entries in the archive, sorted, manifest excluded."""
        maps = [
            n
            for n in self._names
            if n.lower().endswith(".json")
            and _basename(n) not in _MANIFEST_NAMES
            and not n.startswith(("assets/", "cutscenes/"))
        ]
        return sorted(maps)

    def start_map_path(self) -> str:
        """Resolve the entry-point map's archive path.

        Prefers the manifest's ``map_path``/``start_map``/``main_map`` key,
        verifying the entry actually exists; otherwise auto-detects the first
        map file.
        """
        for key in _START_MAP_KEYS:
            raw = self._manifest.get(key)
            if raw:
                candidate = _normalize(raw)
                if candidate in self._names:
                    return candidate
                # Manifest points somewhere stale — try matching by basename.
                base = _basename(candidate)
                for n in self.list_maps():
                    if _basename(n) == base:
                        return n
        maps = self.list_maps()
        if not maps:
            raise PackageError(f"No map (.json) found in package: {self._source}")
        return maps[0]

    def load_map(self, archive_path: str) -> Dict:
        """Parse a specific map entry into a Python dict."""
        raw = self._read_raw(_normalize(archive_path))
        if raw is None:
            from .missing_files import report_missing
            report_missing(_normalize(archive_path), 'map', f"package {self._source}")
            raise PackageError(f"Map not found in package: {archive_path}")
        try:
            data = json.loads(_decode(raw))
            if not isinstance(data, dict):
                raise PackageError(f"Map must be a JSON object: {archive_path}")
        except json.JSONDecodeError as exc:
            raise PackageError(f"Corrupt map '{archive_path}': {exc}") from exc
        return self._with_terrain_stamps(data, _normalize(archive_path))

    def _with_terrain_stamps(self, level: Dict, map_member: str) -> Dict:
        """The map's terrain paint and placed stamps are packaged beside it
        (``<map name>.paint``) and laid over it here, as a delta. A missing
        or unreadable paint file leaves the map as packaged: unpainted."""
        from . import terrain_stamp
        member = terrain_stamp.stamp_member(map_member)
        if member not in self._names:
            terrain = level.get(terrain_stamp.TERRAIN_KEY)
            if isinstance(terrain, dict) and terrain.get(terrain_stamp.MARKER_KEY):
                from .missing_files import report_missing
                report_missing(member, 'terrain paint', f"map {map_member}")
            return level
        try:
            raw = self._read_raw(member)
            stamps = json.loads(_decode(raw)) if raw is not None else None
        except (PackageError, ValueError) as exc:
            print(f"[Package] {member} was not used: {exc}")
            return level
        return terrain_stamp.apply_stamp_delta(level, stamps)

    def load_start_map(self) -> Dict:
        """Parse the entry-point map into a Python dict (ready for the engine)."""
        return self.load_map(self.start_map_path())

    def resolve_map(self, reference: str, current="") -> str:
        """Resolve a level transition within this archive, never the host disk."""
        name = _normalize(reference)
        if not name.lower().endswith('.json'):
            name += '.json'
        candidates = [name, 'maps/' + name, posixpath.join(posixpath.dirname(current), name)]
        for candidate in candidates:
            candidate = posixpath.normpath(candidate)
            if candidate in self.list_maps():
                return candidate
        matches = [p for p in self.list_maps() if _basename(p) == _basename(name)]
        if len(matches) == 1:
            return matches[0]
        if not matches:
            from .missing_files import report_missing
            report_missing(name, 'map', f"package {self._source}")
        raise PackageError(f"Missing or ambiguous package map: {reference}")

    # ------------------------------------------------------------------
    # Asset access (streamed straight from the ZIP)
    # ------------------------------------------------------------------
    def read_asset(self, relative_path: str) -> Optional[bytes]:
        """Return raw bytes for an asset, or ``None`` if it cannot be found.

        Resolution order (first hit wins):
          1. the path exactly as given
          2. with an ``assets/`` prefix stripped (packages sometimes store
             files relative to ``assets/``) or added
          3. by basename across the conventional asset sub-directories

        The multi-step search matches how the editor writes packages and how
        maps reference assets by bare filename.
        """
        norm = _normalize(relative_path)
        if norm in self._cache:
            return self._cache[norm]

        resolved = self._resolve(norm)
        if resolved is None:
            from .missing_files import report_missing
            report_missing(norm, None, f"package {self._source} (entry)")
            return None

        # Cache by the resolved archive entry, not the caller's spelling, so
        # aliases ("floor.png" vs "assets/textures/floor.png") cannot bypass
        # the cumulative memory budget by inflating the same entry repeatedly.
        cached = self._cache.get(resolved)
        if cached is not None:
            return cached

        try:
            info = self._zf.getinfo(resolved)
        except KeyError:
            return None

        declared_size = int(info.file_size)
        if declared_size > MAX_ASSET_ENTRY_BYTES:
            return None
        if self._asset_bytes_loaded + declared_size > MAX_TOTAL_ASSET_BYTES:
            return None

        try:
            data = self._zf.read(resolved)
        except _MEMBER_READ_ERRORS:
            return None

        self._asset_bytes_loaded += declared_size
        self._cache[resolved] = data
        return data

    def _resolve(self, norm: str) -> Optional[str]:
        """Return the archive entry name that satisfies ``norm``, or ``None``.

        Tries the explicit candidate paths first (exact, assets/ prefix toggled,
        conventional sub-dirs), then falls back to a whole-archive basename
        match so bare filenames always resolve.
        """
        for candidate in self._resolution_candidates(norm):
            if candidate in self._names:
                return candidate
        return self._by_basename.get(_basename(norm))

    def open_asset(self, relative_path: str) -> Optional[BinaryIO]:
        """Return a seekable in-memory stream for an asset (or ``None``).

        Handy for consumers that expect a file object, e.g.
        ``pygame.mixer.Sound(pak.open_asset("shoot.wav"))`` or
        ``PIL.Image.open(pak.open_asset("floor.png"))``.
        """
        data = self.read_asset(relative_path)
        return io.BytesIO(data) if data is not None else None

    def read_text(self, relative_path: str) -> Optional[str]:
        data = self.read_asset(relative_path)
        return _decode(data) if data is not None else None

    # The two calls the shared engine makes on a played package
    # (``logic.package``): the desktop's editor.package_session.PackageSession
    # answers the same ones, so engine code needs no Android adapter for them.

    def member(self, relative_path: str) -> Optional[str]:
        """The entry *relative_path* names exactly (``cutscenes/intro.json``),
        or None: absent, absolute, or climbing out of the package."""
        raw = str(relative_path or '').replace('\\', '/').strip()
        parts = raw.split('/')
        if not raw or raw.startswith('/') or ':' in parts[0] or '..' in parts:
            return None
        name = posixpath.normpath(raw)
        return name if name in self._names else None

    def load_json(self, member: str):
        """*member* (a name from :meth:`member`) parsed as JSON."""
        try:
            raw = self._read_raw(member)
        except PackageError as exc:
            raise ValueError(str(exc)) from exc
        if raw is None:
            raise KeyError(member)
        return json.loads(_decode(raw))

    def has_asset(self, relative_path: str) -> bool:
        return self._resolve(_normalize(relative_path)) is not None

    def _resolution_candidates(self, norm: str) -> List[str]:
        candidates: List[str] = [norm]
        if norm.startswith("assets/"):
            candidates.append(norm[len("assets/") :])
        else:
            candidates.append("assets/" + norm)
        base = _basename(norm)
        if base != norm:
            for sub in _ASSET_SUBDIRS:
                prefix = f"assets/{sub}/" if sub else "assets/"
                candidates.append(prefix + base)
        # De-duplicate while preserving order.
        seen = set()
        ordered = []
        for c in candidates:
            if c not in seen:
                seen.add(c)
                ordered.append(c)
        return ordered

    # ------------------------------------------------------------------
    # Internals
    # ------------------------------------------------------------------
    def _read_raw(self, name: str) -> Optional[bytes]:
        """Bytes of a manifest or map entry, refusing one too large to parse."""
        if name not in self._names:
            return None
        try:
            size = self._zf.getinfo(name).file_size
        except KeyError:
            return None
        if size > MAX_DOCUMENT_BYTES:
            raise PackageError(
                f"'{name}' is {size} bytes, over the {MAX_DOCUMENT_BYTES} "
                f"byte limit for package documents")
        try:
            return self._zf.read(name)
        except _MEMBER_READ_ERRORS:
            return None

    def namelist(self) -> List[str]:
        """All entry names in the archive (debugging / diagnostics)."""
        return sorted(self._names)


# ----------------------------------------------------------------------
# Module-level helpers
# ----------------------------------------------------------------------
#: What reading one archive member can raise for a damaged or unusual
#: package: a bad CRC (BadZipFile), an encrypted member (RuntimeError), an
#: unsupported compression method (NotImplementedError), corrupt deflate data
#: (zlib.error) or a truncated file (EOFError, OSError). Each means that
#: member cannot be read -- not that the editor should stop.
_MEMBER_READ_ERRORS = (KeyError, zipfile.BadZipFile, RuntimeError,
                       NotImplementedError, zlib.error, EOFError, OSError)


def _normalize(path: str) -> str:
    """Forward slashes, no leading slash, no ``./`` — ZIP-internal form."""
    p = str(path).replace("\\", "/").lstrip("/")
    while p.startswith("./"):
        p = p[2:]
    return p


def _is_plugin_payload(name: str) -> bool:
    """True for an entry that would land under a top-level ``plugins/``.

    Compared case-insensitively, both as written and after resolving ``..``:
    either spelling is where the entry can end up once extracted on a
    case-insensitive filesystem.
    """
    written = _normalize(name).lower()
    resolved = posixpath.normpath(written)
    return any(p == "plugins" or p.startswith("plugins/")
               for p in (written, resolved))


def _basename(path: str) -> str:
    return _normalize(path).rsplit("/", 1)[-1]


def _decode(data: bytes) -> str:
    """Decode text with UTF-8, UTF-8-BOM, then latin-1 fallback (never fails)."""
    for encoding in ("utf-8-sig", "latin-1"):
        try:
            return data.decode(encoding)
        except UnicodeDecodeError:
            continue
    return data.decode("utf-8", errors="replace")
