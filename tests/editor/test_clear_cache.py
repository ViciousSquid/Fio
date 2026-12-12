"""Settings > Clear Cache empties the memory and disk caches."""

import os

import numpy as np
import pytest

from editor import cache_housekeeping
from engine import logic_collision

pytestmark = pytest.mark.gl


@pytest.fixture
def caches(tmp_path, monkeypatch):
    thumbs, materials = tmp_path / 'thumbs', tmp_path / 'materials'
    monkeypatch.setenv('FIO_THUMBNAIL_CACHE', str(thumbs))
    monkeypatch.setenv('FIO_MATERIAL_CACHE', str(materials))
    thumbs.mkdir()
    materials.mkdir()
    (thumbs / 'a.png').write_bytes(b'x' * 1000)
    (materials / 'b_n.png').write_bytes(b'y' * 2000)
    (materials / 'b_n.png.12.tmp').write_bytes(b'z' * 50)
    return thumbs, materials


def test_the_disk_caches_size_leaves_out_writes_in_progress(caches):
    assert cache_housekeeping.disk_cache_bytes() == 3000


def test_clearing_deletes_the_disk_caches_files(caches):
    thumbs, materials = caches
    assert cache_housekeeping.clear_caches() == 3000
    assert cache_housekeeping.disk_cache_bytes() == 0
    assert os.listdir(thumbs) == []
    assert os.listdir(materials) == ['b_n.png.12.tmp']


def test_clearing_forgets_the_model_collision_kept_in_memory(caches, monkeypatch):
    mesh = (np.zeros((3, 3)), np.zeros((1, 3), dtype=np.int32))
    monkeypatch.setattr(logic_collision, '_MODEL_MESHES', {('m.obj', 1): mesh})
    monkeypatch.setattr(logic_collision, '_model_mesh_bytes', 84)
    monkeypatch.setattr(logic_collision, '_SIMPLE_MESHES', {('m.obj', 1, None): mesh})
    monkeypatch.setattr(logic_collision, '_MODEL_BOUNDS', {('m.obj', 1): ([0] * 3, [1] * 3)})
    cache_housekeeping.clear_caches()
    assert logic_collision._MODEL_MESHES == {}
    assert logic_collision._model_mesh_bytes == 0
    assert logic_collision._SIMPLE_MESHES == {}
    assert logic_collision._MODEL_BOUNDS == {}
    assert logic_collision.warming_progress() == (0, 0)


def test_a_missing_cache_folder_is_empty(tmp_path, monkeypatch):
    monkeypatch.setenv('FIO_THUMBNAIL_CACHE', str(tmp_path / 'none'))
    monkeypatch.setenv('FIO_MATERIAL_CACHE', str(tmp_path / 'nor'))
    assert cache_housekeeping.disk_cache_bytes() == 0
    assert cache_housekeeping.clear_caches() == 0


@pytest.mark.parametrize('count, text', [
    (0, '0 B'), (900, '900 B'), (2048, '2.0 KB'), (15 << 20, '15 MB'), (3 << 30, '3.0 GB')])
def test_sizes_read_shortly(count, text):
    assert cache_housekeeping.size_text(count) == text


@pytest.mark.qt
def test_the_settings_button_clears_and_says_how_much(caches):
    import configparser
    pytest.importorskip("PyQt5")
    if not os.environ.get("DISPLAY") and not os.environ.get("WAYLAND_DISPLAY"):
        os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
    from PyQt5.QtWidgets import QApplication
    from editor.SettingsWindow import SettingsWindow
    app = QApplication.instance() or QApplication([])  # noqa: F841
    window = SettingsWindow(configparser.ConfigParser())
    assert window.cache_size_label.text() == 'On disk: 2.9 KB'
    window.clear_cache_button.click()
    assert window.cache_size_label.text() == 'Cleared 2.9 KB'
    assert cache_housekeeping.disk_cache_bytes() == 0


def _aged(path, size, mtime):
    path.write_bytes(b'x' * size)
    os.utime(path, (mtime, mtime))
    return path


def test_past_the_cap_the_least_recently_used_go_first(tmp_path):
    a, b = tmp_path / 'a', tmp_path / 'b'
    a.mkdir()
    b.mkdir()
    old = _aged(a / 'old.png', 400, 1000)
    middle = _aged(b / 'middle.png', 400, 2000)
    new = _aged(a / 'new.png', 400, 3000)
    # 1200 bytes against a cap of 1000: down to no more than 750.
    assert cache_housekeeping.prune([a, b], 1000, now=4000) == 800
    assert not old.exists() and not middle.exists() and new.exists()


def test_under_the_cap_nothing_goes(tmp_path):
    kept = _aged(tmp_path / 'k.png', 400, 1000)
    assert cache_housekeeping.prune([tmp_path], 1000, now=4000) == 0
    assert kept.exists()


def test_a_crashed_runs_temp_files_go_after_a_day(tmp_path):
    day = cache_housekeeping.STALE_TEMP_SECONDS
    stale = _aged(tmp_path / 'x.png.9.tmp', 10, 0)
    fresh = _aged(tmp_path / 'y.png.9.tmp', 10, day)
    assert cache_housekeeping.prune([tmp_path], 1 << 20, now=day + 1) == 10
    assert not stale.exists() and fresh.exists()


def test_using_a_cached_material_map_marks_it_recent(tmp_path):
    from engine import material_maps
    import io
    from PIL import Image
    buffer = io.BytesIO()
    Image.new('RGBA', (8, 8), (120, 80, 40, 255)).save(buffer, format='PNG')
    paths = material_maps.ensure_cached(buffer.getvalue(), cache=str(tmp_path))
    for path in paths:
        os.utime(path, (1000, 1000))
    material_maps.ensure_cached(buffer.getvalue(), cache=str(tmp_path))
    assert all(os.path.getmtime(path) > 1000 for path in paths)


class _Config:
    def __init__(self, value):
        self.value = value

    def getint(self, section, key, fallback=None):
        if self.value is None:
            return fallback
        return int(self.value)


@pytest.mark.parametrize('value, mb', [(None, 1024), ('2048', 2048), ('1', 32),
                                       ('999999', 65536), ('lots', 1024)])
def test_the_cap_comes_from_settings_within_its_range(value, mb):
    assert cache_housekeeping.limit_mb(_Config(value)) == mb


@pytest.mark.qt
def test_the_cap_is_saved_with_the_settings(caches):
    import configparser
    pytest.importorskip("PyQt5")
    if not os.environ.get("DISPLAY") and not os.environ.get("WAYLAND_DISPLAY"):
        os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
    from PyQt5.QtWidgets import QApplication
    from editor.SettingsWindow import SettingsWindow
    app = QApplication.instance() or QApplication([])  # noqa: F841
    config = configparser.ConfigParser()
    config.optionxform = str
    config['Editor'] = {'cache_limit_mb': '512'}
    window = SettingsWindow(config)
    assert window.cache_limit_spin.value() == 512
    window.cache_limit_spin.setValue(2048)
    window._save_settings()
    assert config.get('Editor', 'cache_limit_mb') == '2048'


def test_the_toast_comes_before_any_file_is_deleted(tmp_path):
    a = _aged(tmp_path / 'a.png', 400, 1000)
    _aged(tmp_path / 'b.png', 400, 2000)
    _aged(tmp_path / 'c.png', 400, 3000)
    seen = []

    def on_full(total, limit):
        seen.append((total, limit, a.exists()))

    cache_housekeeping.prune([tmp_path], 1000, now=4000, on_full=on_full)
    assert seen == [(1200, 1000, True)]
    assert not a.exists()


def test_no_toast_under_the_cap(tmp_path):
    _aged(tmp_path / 'a.png', 400, 1000)
    seen = []
    cache_housekeeping.prune([tmp_path], 1000, now=4000,
                             on_full=lambda *args: seen.append(args))
    assert seen == []


def test_the_toast_is_gentle_and_says_what_happens(tmp_path, monkeypatch):
    from editor import debug_console
    toasts = []
    monkeypatch.setattr(debug_console, 'debug_log_toast',
                        lambda message, level='info', category=None: toasts.append((message, level)))
    cache_housekeeping._toast_full(1100 << 20, 1 << 30)
    assert toasts == [("Cache full (1.1 GB of 1.0 GB): deleting the oldest files.", 'info')]
