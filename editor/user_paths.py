"""Where Fio keeps what the user makes: settings, autosaves, saves and logs.

A built Fio (a frozen executable or Fio.app) keeps them in the per-user data
folder, never in its own install folder:

* macOS: ``~/Library/Application Support/Fio``
* Windows: ``%APPDATA%/Fio``
* elsewhere: ``$XDG_DATA_HOME/Fio`` (``~/.local/share/Fio``)

They used to live beside the executable whenever that folder could be
written. Replacing the bundle or unzipping a new build over the old one then
threw them away, and writing inside a signed Fio.app broke its signature. The
first time a build uses the user folder, what an earlier build kept in its
install folder is copied across (:func:`writable_dir`, :func:`settings_path`).
Maps the user saves go to :func:`user_maps_dir`, in their Documents.

A source checkout keeps its own folder, as before -- unless that cannot be
written (a read-only copy), when the user folder is used likewise.
"""

import os
import shutil
import sys

APP_NAME = 'Fio'


def is_frozen():
    """Whether this is a built Fio (PyInstaller sets ``sys.frozen``; Nuitka
    puts ``__compiled__`` in every compiled module), not a source checkout."""
    return bool(getattr(sys, 'frozen', False)) or '__compiled__' in globals()


def user_data_dir():
    """The per-user folder Fio writes to when its own folder is read-only."""
    home = os.path.expanduser('~')
    if sys.platform == 'darwin':
        base = os.path.join(home, 'Library', 'Application Support')
    elif sys.platform == 'win32':
        base = os.environ.get('APPDATA') or home
    else:
        base = os.environ.get('XDG_DATA_HOME') or os.path.join(home, '.local', 'share')
    return os.path.join(base, APP_NAME)


def _can_write(path):
    """Whether *path*, or the nearest folder that exists above it, is writable."""
    while path and not os.path.exists(path):
        parent = os.path.dirname(path)
        if parent == path:
            break
        path = parent
    if not path or not os.access(path, os.W_OK):
        return False
    if sys.platform != 'win32' or not os.path.isdir(path):
        return True
    # On Windows os.access only reads the read-only attribute, which Windows
    # ignores on folders: Program Files, or a folder under Controlled Folder
    # Access, still answered "writable" and every settings save, autosave and
    # crash-log write then failed.  Only creating a file there tells.
    return _probe_write(path)


def _probe_write(folder):
    """Whether a file can actually be created (and removed) in *folder*."""
    import tempfile
    try:
        fd, probe = tempfile.mkstemp(prefix='.fio-write-test-', dir=folder)
    except OSError:
        return False
    try:
        os.close(fd)
        os.remove(probe)
    except OSError:
        pass
    return True


#: What an earlier build kept in its install folder and a build using the
#: user folder copies across once: per folder, the file names to copy (the
#: install's maps/ also holds the maps it ships, which stay where they are).
_MIGRATED = {
    ('saves',): lambda name: name.lower().endswith('.fiosave'),
    ('maps',): lambda name: name.endswith('_autosave.json'),
}


def writable_dir(root_dir, *parts):
    """Where Fio writes ``parts`` (saves, maps for autosaves, logs).

    In a built Fio, always under user_data_dir(), filled the first time from
    the install's own folder (see _MIGRATED). From source, ``root_dir/parts``
    while that can be written, else the user folder.
    """
    local = os.path.join(root_dir, *parts)
    if not is_frozen() and _can_write(local):
        return local
    user = os.path.join(user_data_dir(), *parts)
    if is_frozen() and not os.path.exists(user):
        _migrate(local, user, _MIGRATED.get(tuple(parts)))
    return user


def _migrate(old, new, wanted):
    """Copy the files *wanted* (a name filter) from *old* into *new*, made
    now. Best effort: a file that cannot be copied stays where it was."""
    try:
        os.makedirs(new, exist_ok=True)
    except OSError:
        return
    if wanted is None or not os.path.isdir(old):
        return
    try:
        names = os.listdir(old)
    except OSError:
        return
    for name in names:
        source = os.path.join(old, name)
        if wanted(name) and os.path.isfile(source):
            try:
                shutil.copy2(source, os.path.join(new, name))
            except OSError:
                pass


def user_maps_dir():
    """The folder a built Fio offers for saving maps: ``Documents/Fio/maps``
    (the home folder's, when there is no Documents folder)."""
    documents = None
    try:
        from PyQt5.QtCore import QStandardPaths
        documents = QStandardPaths.writableLocation(QStandardPaths.DocumentsLocation)
    except Exception:
        pass
    if not documents:
        home = os.path.expanduser('~')
        documents = os.path.join(home, 'Documents')
        if not os.path.isdir(documents):
            documents = home
    return os.path.join(documents, APP_NAME, 'maps')


def inside(path, folder):
    """Whether *path* is *folder* or lies within it."""
    try:
        path = os.path.normcase(os.path.realpath(path))
        folder = os.path.normcase(os.path.realpath(folder))
        return os.path.commonpath([path, folder]) == folder
    except ValueError:              # different drives
        return False


def settings_path(root_dir):
    """The settings.ini to read and save.

    A source checkout's own file while its folder is writable.  A built Fio
    (or a read-only checkout) uses a copy in user_data_dir(), seeded the first
    time from the install's file: the shipped defaults, or the settings an
    earlier build saved there.
    """
    bundled = os.path.join(root_dir, 'settings.ini')
    if not is_frozen() and _can_write(root_dir):
        return bundled
    user = os.path.join(user_data_dir(), 'settings.ini')
    if not os.path.exists(user):
        try:
            os.makedirs(os.path.dirname(user), exist_ok=True)
            if os.path.exists(bundled):
                shutil.copyfile(bundled, user)
        except OSError:
            return bundled
    return user
