"""Asset Browser model thumbnails: rendered shaded and textured by default,
wireframes behind settings.ini [AssetBrowser] WireframePreviews.

(editor/model_thumbnails.py, editor/asset_browser.py ThumbnailLoader.)
A rendered thumbnail is at most 90 pixels square, made once per version of
the model (kept on disk), off the UI thread one model at a time; the tile
shows the model's wireframe while it is made, and for good if it cannot be.
"""

import json
import os
import struct
import threading

import numpy as np
import pytest

pytest.importorskip("PyQt5", reason="the Asset Browser is a Qt widget")

from PyQt5.QtGui import QColor, QImage  # noqa: E402
from PyQt5.QtWidgets import QApplication  # noqa: E402

from editor import asset_thumbnails, model_thumbnails  # noqa: E402
from editor.asset_browser import (  # noqa: E402
    MODEL_BORDER_COLOURS, RENDERED, THUMBNAIL_SIZES, AssetBrowser, AssetBrowserTab,
    model_border_width)

pytestmark = pytest.mark.qt

EDGE = THUMBNAIL_SIZES['medium']


@pytest.fixture(autouse=True)
def own_cache(tmp_path, monkeypatch):
    """Each test its own disk cache and an empty memory cache."""
    monkeypatch.setenv('FIO_THUMBNAIL_CACHE', str(tmp_path / 'thumbcache'))
    asset_thumbnails.clear()
    model_thumbnails.stats.update(rendered=0, disk_hits=0)
    yield
    asset_thumbnails.clear()


# -- fixtures: a red-textured OBJ cube and a green GLB cube ------------------

_CUBE = np.array([(x, y, z) for x in (0, 1) for y in (0, 1) for z in (0, 1)], np.float32)
_QUADS = [(0, 1, 3, 2), (4, 6, 7, 5), (0, 4, 5, 1), (2, 3, 7, 6), (0, 2, 6, 4), (1, 5, 7, 3)]


def write_obj(folder, name='crate', colour='#e01010'):
    """A cube OBJ whose MTL maps a solid *colour* texture."""
    texture = QImage(8, 8, QImage.Format_RGBA8888)
    texture.fill(QColor(colour))
    assert texture.save(str(folder / f'{name}_tex.png'))
    (folder / f'{name}.mtl').write_text(
        f'newmtl box\nKd 1 1 1\nmap_Kd {name}_tex.png\n')
    lines = [f'mtllib {name}.mtl'] + [f'v {x} {y} {z}' for x, y, z in _CUBE]
    lines += ['vt 0 0', 'vt 1 0', 'vt 1 1', 'vt 0 1', 'usemtl box']
    lines += [f'f {a + 1}/1 {b + 1}/2 {c + 1}/3 {d + 1}/4' for a, b, c, d in _QUADS]
    path = folder / f'{name}.obj'
    path.write_text('\n'.join(lines) + '\n')
    return path


def write_glb(folder, name='reel', colour=(0.1, 0.8, 0.2)):
    """A cube GLB (glTF 2.0 binary) whose material's base colour is *colour*."""
    tris = np.array([(a, b, c) for a, b, c, d in _QUADS] +
                    [(a, c, d) for a, b, c, d in _QUADS], np.uint16).reshape(-1)
    positions = _CUBE.tobytes()
    indices = tris.tobytes() + b'\0' * (-len(tris.tobytes()) % 4)
    blob = positions + indices
    gltf = {
        'asset': {'version': '2.0'},
        'buffers': [{'byteLength': len(blob)}],
        'bufferViews': [{'buffer': 0, 'byteOffset': 0, 'byteLength': len(positions)},
                        {'buffer': 0, 'byteOffset': len(positions),
                         'byteLength': len(tris) * 2}],
        'accessors': [{'bufferView': 0, 'componentType': 5126, 'count': 8, 'type': 'VEC3',
                       'min': [0, 0, 0], 'max': [1, 1, 1]},
                      {'bufferView': 1, 'componentType': 5123, 'count': len(tris),
                       'type': 'SCALAR'}],
        'materials': [{'name': 'paint', 'pbrMetallicRoughness': {
            'baseColorFactor': [*colour, 1.0]}}],
        'meshes': [{'primitives': [{'attributes': {'POSITION': 0}, 'indices': 1,
                                    'material': 0}]}],
    }
    js = json.dumps(gltf).encode()
    js += b' ' * (-len(js) % 4)
    chunks = (struct.pack('<II', len(js), 0x4E4F534A) + js
              + struct.pack('<II', len(blob), 0x004E4942) + blob)
    path = folder / f'{name}.glb'
    path.write_bytes(struct.pack('<III', 0x46546C67, 2, 12 + len(chunks)) + chunks)
    return path


def _drawn(image):
    """The (N, 4) RGBA of the pixels the model covers."""
    image = image.convertToFormat(QImage.Format_RGBA8888)
    ptr = image.constBits()
    ptr.setsize(image.byteCount())
    rgba = np.frombuffer(ptr, np.uint8).reshape(image.height(), image.bytesPerLine())
    rgba = rgba[:, :image.width() * 4].reshape(image.height(), image.width(), 4)
    return rgba[rgba[..., 3] > 200]


def _bump(path):
    stat = os.stat(path)
    os.utime(path, ns=(stat.st_atime_ns, stat.st_mtime_ns + 5_000_000_000))


def _model_tab(qt_app, folder, size=(600, 300)):
    tab = AssetBrowserTab(str(folder), ['.obj', '.glb'], editor=None, is_model_tab=True)
    tab.set_thumbnail_size(EDGE)
    tab.resize(*size)
    tab.show()
    qt_app.processEvents()
    return tab


def _item(tab, name):
    return next(item for item in tab.items if item.name_text == name)


# -- the setting ----------------------------------------------------------

def test_rendered_thumbnails_are_the_default(main_window, tmp_path):
    browser = AssetBrowser(str(tmp_path / 'textures'), editor=main_window)
    try:
        assert browser.wireframe_previews is False
        assert browser.tab_models.loader.wireframes is False
    finally:
        browser.deleteLater()


def test_wireframe_previews_setting_gives_the_old_wireframes(main_window, tmp_path):
    main_window.config['AssetBrowser'] = {'WireframePreviews': 'True'}
    browser = AssetBrowser(str(tmp_path / 'textures'), editor=main_window)
    try:
        assert browser.wireframe_previews is True
        assert browser.tab_models.loader.wireframes is True
        browser.set_wireframe_previews(False)
        assert browser.tab_models.loader.wireframes is False
        assert main_window.config.getboolean('AssetBrowser', 'WireframePreviews') is False
    finally:
        browser.deleteLater()


def test_the_shipped_settings_default_to_rendered_thumbnails():
    from tests.helpers.settings_isolation import tracked_settings_path
    import configparser
    config = configparser.ConfigParser()
    config.optionxform = str
    config.read(tracked_settings_path(), encoding='utf-8')
    assert config.getboolean('AssetBrowser', 'WireframePreviews') is False


# -- the picture ----------------------------------------------------------

def test_an_obj_renders_shaded_in_its_texture_colour_within_90px(qt_app, tmp_path):
    image = model_thumbnails.thumbnail(str(write_obj(tmp_path)))
    assert 0 < image.width() <= EDGE and 0 < image.height() <= EDGE
    drawn = _drawn(image)
    assert len(drawn) > 0.2 * EDGE * EDGE                     # not blank
    red, green, blue = drawn[:, 0].astype(int), drawn[:, 1], drawn[:, 2]
    assert (red > 2 * green + 20).mean() > 0.9 and (red > 2 * blue + 20).mean() > 0.9
    # Lit: its faces are not one flat colour.
    assert len(np.unique(red)) >= 3
    # Transparent around it.
    assert image.pixelColor(0, 0).alpha() == 0


def test_a_glb_renders_in_its_material_colour(qt_app, tmp_path):
    image = model_thumbnails.thumbnail(str(write_glb(tmp_path)))
    assert image.width() <= EDGE and image.height() <= EDGE
    drawn = _drawn(image).astype(int)
    assert len(drawn) > 0.2 * EDGE * EDGE
    assert (drawn[:, 1] > drawn[:, 0] + 30).mean() > 0.9      # green


def test_a_real_textured_asset_renders(qt_app):
    from engine.asset_archives import prepare_asset_archives
    root = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
    prepare_asset_archives(root)
    image = model_thumbnails.thumbnail(os.path.join(root, 'assets', 'models', 'Oil_Drum.obj'))
    assert image.width() == EDGE and image.height() == EDGE
    drawn = _drawn(image)
    assert len(drawn) > 0.2 * EDGE * EDGE
    # The drum's body is painted blue in its texture.
    assert (drawn[:, 2].astype(int) > drawn[:, 0] + 15).mean() > 0.4


# -- once per version -----------------------------------------------------

def test_a_second_request_reads_the_disk_cache_and_an_edit_renders_again(
        qt_app, tmp_path, monkeypatch):
    calls = []
    original = model_thumbnails.render
    monkeypatch.setattr(model_thumbnails, 'render',
                        lambda path, edge=EDGE: calls.append(path) or original(path, edge))
    path = str(write_obj(tmp_path))
    first = model_thumbnails.thumbnail(path)
    second = model_thumbnails.thumbnail(path)
    assert len(calls) == 1 and model_thumbnails.stats['disk_hits'] == 1
    assert second.size() == first.size() and len(_drawn(second)) == len(_drawn(first))
    _bump(path)                                               # edited
    model_thumbnails.thumbnail(path)
    assert len(calls) == 2


def test_the_browser_renders_once_and_smaller_sizes_reuse_the_90px_image(
        qt_app, tmp_path, monkeypatch):
    calls = []
    original = model_thumbnails.render
    monkeypatch.setattr(model_thumbnails, 'render',
                        lambda path, edge=EDGE: calls.append(path) or original(path, edge))
    write_obj(tmp_path)
    tab = _model_tab(qt_app, tmp_path)
    try:
        tab.finish_thumbnails()
        item = _item(tab, 'crate.obj')
        image = asset_thumbnails.lookup(item.file_path, variant=RENDERED)
        assert image is not None and not image.isNull()
        assert image.width() <= EDGE and image.height() <= EDGE
        assert len(calls) == 1
        for name in ('small', 'smallest'):
            tab.set_thumbnail_size(THUMBNAIL_SIZES[name])
            pixmap = tab.thumbnail_pixmap(item)
            assert max(pixmap.width(), pixmap.height()) <= THUMBNAIL_SIZES[name]
        tab.load_directory(str(tmp_path))                     # revisit
        tab.finish_thumbnails()
        assert len(calls) == 1
        # A new session (empty memory cache) reads the file, renders nothing.
        asset_thumbnails.clear()
        tab.load_directory(str(tmp_path))
        tab.finish_thumbnails()
        assert len(calls) == 1 and model_thumbnails.stats['disk_hits'] >= 1
    finally:
        tab.close()


# -- lazily, one at a time, wireframe meanwhile -----------------------------

def test_one_render_at_a_time_off_the_ui_thread_wireframe_meanwhile(
        qt_app, tmp_path, monkeypatch):
    for k in range(4):
        write_obj(tmp_path, f'crate{k}')
    entered, release = threading.Semaphore(0), threading.Event()
    running, peak, threads = [0], [0], set()
    original = model_thumbnails.render

    def slow(path, edge=EDGE):
        running[0] += 1
        peak[0] = max(peak[0], running[0])
        threads.add(threading.get_ident())
        entered.release()
        assert release.wait(10)
        running[0] -= 1
        return original(path, edge)

    monkeypatch.setattr(model_thumbnails, 'render', slow)
    tab = _model_tab(qt_app, tmp_path)
    try:
        assert entered.acquire(timeout=5)                      # one started
        for _ in range(20):                                     # the UI turns
            qt_app.processEvents()
        assert running[0] == 1 and not entered.acquire(timeout=0.2)
        # Meanwhile every tile shows its wireframe (the old picture).
        for item in tab.items:
            assert asset_thumbnails.lookup(item.file_path, variant=RENDERED) is None
            wire = asset_thumbnails.lookup(item.file_path)
            assert wire is not None and not wire.isNull()
            assert tab.tile_pixmap(item) is not None
        release.set()
        tab.finish_thumbnails()
        assert peak[0] == 1 and threading.get_ident() not in threads
        for item in tab.items:
            rendered = asset_thumbnails.lookup(item.file_path, variant=RENDERED)
            assert rendered is not None and not rendered.isNull()
            # The tile now shows the rendered picture: red, not cyan.
            tile = tab.tile_pixmap(item).toImage()
            drawn = _drawn(tile).astype(int)
            assert (drawn[:, 0] > drawn[:, 2] + 30).mean() > 0.5
    finally:
        release.set()
        tab.close()


def test_a_failed_render_keeps_the_wireframe_and_is_not_retried(
        qt_app, tmp_path, monkeypatch):
    calls = []

    def broken(path, edge=EDGE):
        calls.append(path)
        raise RuntimeError('no luck')

    monkeypatch.setattr(model_thumbnails, 'render', broken)
    write_obj(tmp_path)
    tab = _model_tab(qt_app, tmp_path)
    try:
        tab.finish_thumbnails()
        item = _item(tab, 'crate.obj')
        assert len(calls) == 1
        wire = asset_thumbnails.lookup(item.file_path)
        assert wire is not None and not wire.isNull()
        assert tab.loader._image(item).cacheKey() == wire.cacheKey()
        for _ in range(5):                                       # repaints
            tab.view.viewport().repaint()
            qt_app.processEvents()
            assert tab.tile_pixmap(item) is not None
        tab.finish_thumbnails()
        assert len(calls) == 1
    finally:
        tab.close()


def test_wireframe_previews_never_start_the_renderer(qt_app, tmp_path, monkeypatch):
    calls = []
    monkeypatch.setattr(model_thumbnails, 'thumbnail', lambda *a, **k: calls.append(a))
    monkeypatch.setattr(model_thumbnails, 'render', lambda *a, **k: calls.append(a))
    write_obj(tmp_path)
    write_glb(tmp_path)
    tab = AssetBrowserTab(str(tmp_path), ['.obj', '.glb'], editor=None, is_model_tab=True)
    tab.loader.set_wireframes(True)
    tab.set_thumbnail_size(EDGE)
    tab.resize(600, 300)
    tab.show()
    try:
        qt_app.processEvents()
        tab.finish_thumbnails()
        for item in tab.items:
            assert tab.thumbnail_pixmap(item) is not None
            wire = asset_thumbnails.lookup(item.file_path)
            assert wire is not None and not wire.isNull()
        assert calls == []
        assert not os.path.exists(model_thumbnails.cache_dir())
    finally:
        tab.close()


def test_a_png_sidecar_still_wins(qt_app, tmp_path, monkeypatch):
    calls = []
    monkeypatch.setattr(model_thumbnails, 'render', lambda *a, **k: calls.append(a))
    write_obj(tmp_path)
    sidecar = QImage(16, 16, QImage.Format_RGBA8888)
    sidecar.fill(QColor('#0000ff'))
    assert sidecar.save(str(tmp_path / 'crate.png'))
    tab = _model_tab(qt_app, tmp_path)
    try:
        tab.finish_thumbnails()
        pixmap = tab.thumbnail_pixmap(_item(tab, 'crate.obj'))
        assert pixmap.toImage().pixelColor(pixmap.width() // 2, pixmap.height() // 2) \
            == QColor('#0000ff')
        assert calls == []
    finally:
        tab.close()


# -- the type border ------------------------------------------------------

def test_model_tiles_wear_their_file_types_border(qt_app, tmp_path):
    write_obj(tmp_path)
    write_glb(tmp_path)
    tab = _model_tab(qt_app, tmp_path)
    texture_tab = AssetBrowserTab(str(tmp_path), ['.png'], editor=None, is_model_tab=False)
    texture_tab.set_thumbnail_size(EDGE)
    texture_tab.resize(600, 300)
    texture_tab.show()
    try:
        tab.finish_thumbnails()
        texture_tab.finish_thumbnails()
        assert model_border_width(EDGE) == 2
        grab = tab.view.viewport().grab().toImage()
        for name, colour in (('crate.obj', '#2E7D32'), ('reel.glb', '#F08000')):
            row = tab.model.row_of(_item(tab, name))
            cell = tab.view.visualRect(tab.model.index(row))
            assert MODEL_BORDER_COLOURS['.' + name.split('.')[1]] == QColor(colour)
            for x, y in ((cell.left(), cell.center().y()), (cell.right(), cell.center().y()),
                         (cell.center().x(), cell.top()), (cell.left() + 1, cell.top() + 1)):
                assert grab.pixelColor(x, y) == QColor(colour), (name, x, y)
            # Thin: just inside the border is not border-coloured.
            assert grab.pixelColor(cell.left() + 3, cell.center().y()) != QColor(colour)
        texture_grab = texture_tab.view.viewport().grab().toImage()
        cell = texture_tab.view.visualRect(texture_tab.model.index(0))
        edge_colour = texture_grab.pixelColor(cell.left(), cell.center().y())
        assert edge_colour not in (QColor('#2E7D32'), QColor('#F08000'))
    finally:
        tab.close()
        texture_tab.close()


def test_a_selected_glb_is_framed_white_inside_its_orange_border(qt_app, tmp_path):
    write_glb(tmp_path)
    tab = _model_tab(qt_app, tmp_path)
    try:
        tab.finish_thumbnails()
        item = _item(tab, 'reel.glb')
        tab.select_item(item)
        qt_app.processEvents()
        grab = tab.view.viewport().grab().toImage()
        cell = tab.view.visualRect(tab.model.index(tab.model.row_of(item)))
        y = cell.center().y()
        assert grab.pixelColor(cell.left(), y) == QColor('#F08000')
        assert grab.pixelColor(cell.left() + 3, y) == QColor('white')
    finally:
        tab.close()


def test_an_unreadable_saved_thumbnail_is_rendered_again(qt_app, tmp_path, monkeypatch):
    calls = []
    original = model_thumbnails.render
    monkeypatch.setattr(model_thumbnails, 'render',
                        lambda path, edge=EDGE: calls.append(path) or original(path, edge))
    path = str(write_obj(tmp_path))
    model_thumbnails.thumbnail(path)
    assert len(calls) == 1
    from engine.asset_archives import asset_stamp
    saved = model_thumbnails.cache_path(path, asset_stamp(path))
    good = open(saved, 'rb').read()
    with open(saved, 'wb') as handle:
        handle.write(good[:len(good) // 3])                 # truncated
    asset_thumbnails.clear()
    tab = _model_tab(qt_app, tmp_path)
    try:
        tab.finish_thumbnails()
        assert len(calls) == 2                                # rendered again, once
        item = _item(tab, 'crate.obj')
        rendered = asset_thumbnails.lookup(item.file_path, variant=RENDERED)
        assert rendered is not None and not rendered.isNull()
        assert QImage(saved).size() == rendered.size()        # a good file again
        drawn = _drawn(tab.tile_pixmap(item).toImage()).astype(int)
        assert (drawn[:, 0] > drawn[:, 2] + 30).mean() > 0.5
        tab.load_directory(str(tmp_path))
        tab.finish_thumbnails()
        assert len(calls) == 2
    finally:
        tab.close()
