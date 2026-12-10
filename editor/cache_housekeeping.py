"""Fio's caches, for Settings > Clear Cache.

Everything here is disposable: model collision read into memory, rendered
model thumbnails and generated material maps on disk. Each is made again
when next wanted.
"""

import os
import time

#: [Editor] cache_limit_mb: the most the disk caches may hold together
#: (Settings > Editor > Cache). This project's whole set is about 3 MB of
#: thumbnails and 7 MB of maps; the maps for one 4K texture are about
#: 30 MB, and HD_High makes many of them: hence 1 GB.
#: Past it the least recently used files are deleted until no more than
#: KEEP of it is left.
LIMIT_KEY = 'cache_limit_mb'
DEFAULT_LIMIT_MB = 1024
LIMIT_RANGE_MB = (32, 65536)
KEEP = 0.75
#: A write in progress left this long by a crashed run is deleted.
STALE_TEMP_SECONDS = 24 * 3600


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


def limit_mb(config):
    """The cap *config* sets, in MB, within LIMIT_RANGE_MB."""
    try:
        value = config.getint('Editor', LIMIT_KEY, fallback=DEFAULT_LIMIT_MB)
    except (ValueError, AttributeError):
        value = DEFAULT_LIMIT_MB
    low, high = LIMIT_RANGE_MB
    return max(low, min(high, value))


def prune(folders, limit, now=None, on_full=None):
    """Hold *folders* together under *limit* bytes: past it, call
    *on_full(total, limit)* first, then delete the least recently used files
    (cache hits touch them) until no more than KEEP of it is left; delete
    temp files a crash left too. Returns the bytes freed."""
    now = time.time() if now is None else now
    files, total, freed = [], 0, 0
    for folder in folders:
        for root, _dirs, names in os.walk(folder):
            for name in names:
                path = os.path.join(root, name)
                try:
                    info = os.stat(path)
                except OSError:
                    continue
                if name.endswith('.tmp'):
                    if now - info.st_mtime > STALE_TEMP_SECONDS and _remove(path):
                        freed += info.st_size
                    continue
                files.append((info.st_mtime, info.st_size, path))
                total += info.st_size
    if total > limit:
        if on_full is not None:
            on_full(total, limit)
        files.sort()
        for _when, size, path in files:
            if total <= limit * KEEP:
                break
            if _remove(path):
                total -= size
                freed += size
    return freed


def prune_caches(limit_in_mb=DEFAULT_LIMIT_MB, on_full=None):
    """Hold the disk caches under *limit_in_mb*. Returns the bytes freed."""
    return prune(cache_folders(), limit_in_mb << 20, on_full=on_full)


def full_message(total, limit):
    return (f"Cache full ({size_text(total)} of {size_text(limit)}): "
            "deleting the oldest files.")


def _toast_full(total, limit):
    """A gentle toast (info) as the cap is reached; any thread."""
    try:
        from editor.debug_console import debug_log_toast
        debug_log_toast(full_message(total, limit), 'info')
    except Exception:
        print(f"[Cache] {full_message(total, limit)}")


def prune_in_background(limit_in_mb=DEFAULT_LIMIT_MB):
    """prune_caches on a thread of its own: as the editor starts, when a map
    has loaded (its textures and thumbnails are new), and when the cap is
    saved."""
    import threading
    threading.Thread(target=_prune_quietly, args=(limit_in_mb,),
                     name='cache-prune', daemon=True).start()


def _prune_quietly(limit_in_mb):
    try:
        freed = prune_caches(limit_in_mb, on_full=_toast_full)
    except Exception as exc:
        print(f"[Cache] Could not tidy the caches: {exc}")
        return
    if freed:
        print(f"[Cache] Deleted {size_text(freed)} of least recently used cache files")


def _remove(path):
    try:
        os.remove(path)
    except OSError:
        return False
    return True


def size_text(count):
    """*count* bytes as a short size: ``0 B``, ``12 KB``, ``3.4 MB``."""
    for unit, scale in (('GB', 1 << 30), ('MB', 1 << 20), ('KB', 1 << 10)):
        if count >= scale:
            value = count / scale
            return f"{value:.1f} {unit}" if value < 10 else f"{value:.0f} {unit}"
    return f"{count} B"
