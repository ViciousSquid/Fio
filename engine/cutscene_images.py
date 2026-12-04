"""Images shown during a cutscene, and the one rule for where they may come from.

A cutscene's ``events`` may hold image events::

    {"time": 2.0, "type": "image", "image": "assets/textures/title.png",
     "duration": 4.0, "fade_in": 0.5, "fade_out": 0.5,
     "placement": "center", "size": 0.5}

``image`` is a project-relative path (the repository's asset convention,
``assets/...``) to a file inside the project's ``assets/`` folder -- a loose
file, a member of a category archive (``assets/<category>.fiopak``), or a
member of the played game package. Nothing else is shown: not an absolute
path, a ``..`` climb, another drive, a URL, a path outside ``assets/``, a
symbolic link that leads out of it, or a file of another type.

:func:`validate_cutscene_image` is that rule, and every layer asks it: the
Cutscene Wizard's file picker, the wizard's load and save
(:func:`filter_image_events`), the runtime's load of a cutscene file, and
playback, which asks again before it opens the file
(:func:`cutscene_image_bytes`).
"""

from __future__ import annotations

import os
import posixpath
import re

#: The image types the engine loads elsewhere (light cookies, the item editor).
IMAGE_SUFFIXES = ('.png', '.jpg', '.jpeg', '.bmp', '.tga')
#: Where an image sits on the screen. ``fullscreen`` fits the whole view
#: (keeping its proportions, black behind it); the rest are ``size`` high.
PLACEMENTS = ('fullscreen', 'center', 'top', 'bottom', 'left', 'right',
              'top_left', 'top_right', 'bottom_left', 'bottom_right')
DEFAULT_PLACEMENT = 'center'
DEFAULT_DURATION = 3.0
DEFAULT_SIZE = 0.5
MIN_SIZE, MAX_SIZE = 0.05, 1.0
MIN_DURATION = 0.05
ASSETS_DIR = 'assets'

_SCHEME = re.compile(r'^[A-Za-z][A-Za-z0-9+.\-]*:')
_REPO_ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


class CutsceneImageError(ValueError):
    """Why a path is not an image a cutscene may show."""


def _structural(path) -> str:
    """The normalised ``assets/...`` form of *path*, checked as text only."""
    if not isinstance(path, str):
        raise CutsceneImageError('the image path must be text')
    raw = path.strip()
    if not raw:
        raise CutsceneImageError('no image chosen')
    if '\x00' in raw or any(ord(c) < 32 for c in raw):
        raise CutsceneImageError('the image path holds control characters')
    if raw.startswith(('//', '\\\\')):
        raise CutsceneImageError('a network path is not an asset')
    match = _SCHEME.match(raw)
    if match:
        if len(match.group(0)) == 2:            # C: -- a drive, not a scheme
            raise CutsceneImageError('an absolute path (another drive) is not an asset')
        raise CutsceneImageError('a URL is not an asset')
    text = raw.replace('\\', '/')
    if text.startswith('/') or os.path.isabs(raw):
        raise CutsceneImageError('an absolute path is not an asset; use assets/...')
    parts = text.split('/')
    if '..' in parts:
        raise CutsceneImageError("'..' may not climb out of assets/")
    norm = posixpath.normpath(text)
    parts = norm.split('/')
    if len(parts) < 2 or parts[0] != ASSETS_DIR:
        raise CutsceneImageError('the image must be inside the assets/ folder')
    if not norm.lower().endswith(IMAGE_SUFFIXES):
        raise CutsceneImageError(
            'not a supported image (%s)' % ', '.join(IMAGE_SUFFIXES))
    return norm


def _inside(root, candidate) -> bool:
    try:
        return os.path.commonpath((root, candidate)) == root
    except ValueError:                              # another drive
        return False


def _project_file(norm, root):
    """``(real path or None, archived?)`` of *norm* in the project at *root*.

    Raises when it resolves (through a symbolic link) out of ``assets/``."""
    project = os.path.realpath(root)
    assets = os.path.realpath(os.path.join(project, ASSETS_DIR))
    candidate = os.path.realpath(os.path.join(project, *norm.split('/')))
    if not _inside(assets, candidate) or candidate == assets:
        raise CutsceneImageError('the image resolves outside the assets/ folder')
    if os.path.isfile(candidate):
        return candidate, False
    from .asset_archives import asset_exists
    full = os.path.join(project, *norm.split('/'))
    if asset_exists(full):
        return None, True
    return None, False


def _package_member(norm, package):
    if package is None:
        return None
    try:
        member = package.member(norm)
    except (AttributeError, TypeError, ValueError):
        return None
    if member is None or member.split('/')[0] != ASSETS_DIR:
        return None
    return member


def validate_cutscene_image(path, root=None, package=None) -> str:
    """The ``assets/...`` path a cutscene may show for *path*, or raise
    :class:`CutsceneImageError` saying why not.

    *root* is the project folder (the repository by default); *package* a
    played game package (``FioPackage``), whose ``assets/`` members count
    too. The path must name an existing image inside ``assets/``.
    """
    norm = _structural(path)
    if _package_member(norm, package) is not None:
        return norm
    _real, _archived = _project_file(norm, root or _REPO_ROOT)
    if _real is None and not _archived:
        raise CutsceneImageError(f"'{norm}' is not in the assets/ folder")
    return norm


def image_error(path, root=None, package=None):
    """The reason *path* is refused, or None when it may be shown."""
    try:
        validate_cutscene_image(path, root, package)
    except CutsceneImageError as exc:
        return str(exc)
    return None


def asset_path_from_file(filename, root=None) -> str:
    """The ``assets/...`` path of a file picked on disk (the wizard's picker),
    or raise: a file outside the project's ``assets/`` folder is refused."""
    project = os.path.realpath(root or _REPO_ROOT)
    assets = os.path.realpath(os.path.join(project, ASSETS_DIR))
    real = os.path.realpath(os.fspath(filename))
    if not _inside(assets, real) or real == assets:
        raise CutsceneImageError(
            'only images inside the project\'s assets/ folder can be shown')
    rel = os.path.relpath(real, project).replace(os.sep, '/')
    return validate_cutscene_image(rel, project)


def cutscene_image_bytes(path, root=None, package=None):
    """The bytes of the image at *path*, asked of the rule again first
    (playback): None when it is refused or cannot be read."""
    try:
        norm = validate_cutscene_image(path, root, package)
    except CutsceneImageError:
        return None
    member = _package_member(norm, package)
    if member is not None:
        # The player's FioPackage reads with read_asset (the exact member is
        # its first candidate); the editor's PackageSession with read.
        reader = getattr(package, 'read_asset', None) or getattr(package, 'read', None)
        try:
            return reader(member) if reader is not None else None
        except Exception:                               # noqa: BLE001
            return None
    try:
        real, archived = _project_file(norm, root or _REPO_ROOT)
    except CutsceneImageError:
        return None
    try:
        if real is not None:
            with open(real, 'rb') as handle:
                return handle.read()
        if archived:
            from .asset_archives import asset_bytes
            project = os.path.realpath(root or _REPO_ROOT)
            return asset_bytes(os.path.join(project, *norm.split('/')))
    except OSError:
        return None
    return None


def _number(value, default):
    try:
        number = float(value)
    except (TypeError, ValueError):
        return default
    return number if number == number and abs(number) != float('inf') else default


def normalise_image_event(event, root=None, package=None) -> dict:
    """*event* as the canonical image event, or raise
    :class:`CutsceneImageError`."""
    if not isinstance(event, dict):
        raise CutsceneImageError('an image event must be an object')
    image = validate_cutscene_image(event.get('image'), root, package)
    duration = max(MIN_DURATION, _number(event.get('duration'), DEFAULT_DURATION))
    fade_in = max(0.0, _number(event.get('fade_in'), 0.0))
    fade_out = max(0.0, _number(event.get('fade_out'), 0.0))
    if fade_in + fade_out > duration:
        scale = duration / (fade_in + fade_out)
        fade_in, fade_out = fade_in * scale, fade_out * scale
    placement = str(event.get('placement') or DEFAULT_PLACEMENT).strip().lower()
    if placement not in PLACEMENTS:
        placement = DEFAULT_PLACEMENT
    size = min(MAX_SIZE, max(MIN_SIZE, _number(event.get('size'), DEFAULT_SIZE)))
    return {
        'time': max(0.0, _number(event.get('time'), 0.0)),
        'type': 'image',
        'image': image,
        'duration': round(duration, 4),
        'fade_in': round(fade_in, 4),
        'fade_out': round(fade_out, 4),
        'placement': placement,
        'size': round(size, 4),
    }


def filter_image_events(events, root=None, package=None, warn=None, source=''):
    """*events* with every image event normalised, and those that break the
    rule dropped -- each with a warning through *warn* ``(message)``."""
    kept = []
    for event in events or ():
        if not (isinstance(event, dict) and event.get('type') == 'image'):
            kept.append(event)
            continue
        try:
            kept.append(normalise_image_event(event, root, package))
        except CutsceneImageError as exc:
            if warn is not None:
                where = f" in '{source}'" if source else ''
                image = event.get('image') if isinstance(event, dict) else None
                warn(f"dropped image event{where} ({image!r}): {exc}")
    return kept


def image_opacity(event, elapsed) -> float:
    """0..1: how much of *event* shows *elapsed* seconds into the cutscene."""
    start = float(event.get('time', 0.0))
    duration = float(event.get('duration', DEFAULT_DURATION))
    local = elapsed - start
    if local < 0.0 or local >= duration:
        return 0.0
    fade_in = float(event.get('fade_in', 0.0))
    fade_out = float(event.get('fade_out', 0.0))
    alpha = 1.0
    if fade_in > 0.0 and local < fade_in:
        alpha = min(alpha, local / fade_in)
    if fade_out > 0.0 and local > duration - fade_out:
        alpha = min(alpha, (duration - local) / fade_out)
    return max(0.0, min(1.0, alpha))


def image_rect(placement, size, image_w, image_h, view_w, view_h):
    """``(x, y, w, h)`` of an image *image_w* x *image_h* in a view, its
    proportions kept: fullscreen fits the view, the others are *size* of the
    view's height (and never wider than the view)."""
    image_w, image_h = max(1, int(image_w)), max(1, int(image_h))
    view_w, view_h = max(1, int(view_w)), max(1, int(view_h))
    if placement == 'fullscreen':
        scale = min(view_w / image_w, view_h / image_h)
    else:
        scale = min(size * view_h / image_h, view_w / image_w)
    w, h = max(1, round(image_w * scale)), max(1, round(image_h * scale))
    margin = 0 if placement == 'fullscreen' else round(view_h * 0.04)
    x = (view_w - w) // 2
    y = (view_h - h) // 2
    if 'left' in placement:
        x = margin
    elif 'right' in placement:
        x = view_w - w - margin
    if placement.startswith('top'):
        y = margin
    elif placement.startswith('bottom'):
        y = view_h - h - margin
    return max(0, min(x, view_w - w)), max(0, min(y, view_h - h)), w, h
