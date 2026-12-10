"""Fio's caches, for Settings > Clear Cache.

Everything here is disposable: model collision read into memory, rendered
model thumbnails and generated material maps on disk. Each is made again
when next wanted.
"""

import os


def cache_folders():
    """The disk cache folders: thumbnails, then material maps."""
    from editor.model_thumbnails import cache_dir as thumbnails
    from engine.material_maps import cache_dir as materials
    return [thumbnails(), materials()]


def _files(folder):
    """The cache files under *folder*, leaving out writes in progress."""
    for root, _dirs, names in os.walk(folder):
        for name in names:
            if not name.endswith('.tmp'):
                yield os.path.join(root, name)


def disk_cache_bytes():
    """How many bytes the disk caches hold."""
    total = 0
    for folder in cache_folders():
        for path in _files(folder):
            try:
                total += os.path.getsize(path)
            except OSError:
                pass
    return total


def clear_caches():
    """Empty the memory and disk caches. Returns the bytes freed on disk; a
    file another process holds open is left."""
    from engine import logic_collision
    logic_collision.clear_caches()
    freed = 0
    for folder in cache_folders():
        for path in list(_files(folder)):
            try:
                size = os.path.getsize(path)
                os.remove(path)
            except OSError:
                continue
            freed += size
    return freed


def size_text(count):
    """*count* bytes as a short size: ``0 B``, ``12 KB``, ``3.4 MB``."""
    for unit, scale in (('GB', 1 << 30), ('MB', 1 << 20), ('KB', 1 << 10)):
        if count >= scale:
            value = count / scale
            return f"{value:.1f} {unit}" if value < 10 else f"{value:.0f} {unit}"
    return f"{count} B"
