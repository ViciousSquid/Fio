"""Settings > Clear Cache empties the memory and disk caches."""

import os

import numpy as np
import pytest

from editor import cache_housekeeping
from engine import logic_collision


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
