"""Emit the Asset Browser fixtures: what Python's browser lists, in what
order and shape, and what it draws for a model, for fio-app's
``asset_browser`` tests.

* ``pack_tiles``: the grid packing (``editor.asset_browser.pack_tiles``) of
  generated span lists at several widths;
* ``spans`` / ``browser_order`` / ``texture_name`` / ``format_length`` /
  ``speaker_sound_path`` / ``never_listed``: the small pure functions;
* ``tabs``: each tab's folder panel (folders, then pack entries with their
  folders) and the assets each view lists -- the home view under the
  settings that filter it, every folder row, every pack entry and pack
  folder -- with each texture's slots (from its header), tooltip text and
  thumbnail size (``asset_thumbnails.decode_image``);
* ``audio``: the Audio tab's Sounds and Music lists with each file's
  length (``audio_list.audio_length``) as the list shows it;
* ``maps``: the Maps tab's list;
* ``models``: shaded model thumbnails (``model_thumbnails.render``), each
  written as a PNG under ``fixtures/asset_browser/models/``.

Run from the repository root:

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen /opt/fio-venv/bin/python \
        fio-rs/diff/python/emit_asset_browser_fixtures.py
"""
import json
import os
import random
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))))
sys.path.insert(0, ROOT)
os.chdir(ROOT)
# Rendered thumbnails go to a throwaway cache, never the user's.
os.environ['FIO_THUMBNAIL_CACHE'] = tempfile.mkdtemp(prefix='fio-thumbs-')

OUT = os.path.join(ROOT, 'fio-rs', 'diff', 'fixtures', 'asset_browser')


def rel(path):
    return os.path.relpath(path, ROOT).replace('\\', '/')


class Config:
    """settings.ini's [AssetBrowser] as the browser reads it."""

    def __init__(self, values=None):
        self.values = dict(values or {})

    def getboolean(self, section, key, fallback=None):
        return self.values.get((section, key), fallback)

    def get(self, section, key, fallback=None):
        return self.values.get((section, key), fallback)


class Editor:
    def __init__(self, config=None):
        self.root_dir = ROOT
        self.config = config

    def show_toast(self, *args, **kwargs):
        pass


def tree(model):
    from editor.asset_browser import AssetFolderModel

    def walk(item):
        out = []
        for row in range(item.rowCount()):
            child = item.child(row)
            out.append({
                'name': child.text(),
                'path': rel(child.data(0x0100)),
                'pack': child.data(AssetFolderModel.PACK_ROLE),
                'children': walk(child),
            })
        return out
    return walk(model.invisibleRootItem())


def listed(tab):
    from editor.asset_thumbnails import read_size, spans, decode_image
    from editor.asset_browser import texture_info
    from engine.animated_texture import is_animated_gif
    out = []
    for item in tab.items:
        entry = {'name': item.name_text, 'path': rel(item.file_path)}
        if item.is_image:
            size = read_size(item.file_path)
            entry['size'] = list(size)
            entry['span'] = list(spans(*size))
            animated = bool(is_animated_gif(item.file_path))
            entry['animated'] = animated
            entry['info'] = texture_info(item.file_path, animated)
            image = decode_image(item.file_path)
            entry['thumb'] = [image.width(), image.height()]
        out.append(entry)
    return out


def views(tab, folder_rows=True):
    """Every view the folder panel offers: the home view, each folder row
    (loose), each pack entry and pack folder."""
    from PyQt5.QtCore import QModelIndex
    found = {'home': listed(tab)}
    model = tab.dir_model

    def walk(parent):
        for row in range(model.rowCount(parent)):
            index = model.index(row, 0, parent)
            pack = model.packOf(index)
            path = model.filePath(index)
            if pack is None and not folder_rows:
                continue
            tab.on_tree_clicked(index)
            key = f"{pack or ''}|{rel(path)}"
            found[key] = listed(tab)
            walk(index)
    walk(QModelIndex())
    tab.go_to_root()
    return found


def pack_tile_cases():
    from editor.asset_browser import pack_tiles
    rng = random.Random(7)
    cases = []
    shapes = [(1, 1)] * 6 + [(2, 1), (2, 1), (1, 2)]
    for n in (0, 1, 5, 17, 60, 200):
        for columns in (1, 2, 3, 5, 8):
            spans = [rng.choice(shapes) for _ in range(n)]
            places, rows = pack_tiles(spans, columns)
            cases.append({'spans': [list(s) for s in spans], 'columns': columns,
                          'places': [list(p) for p in places], 'rows': rows})
    # A folder of wide textures only, and tall only.
    for shape in ((2, 1), (1, 2)):
        spans = [shape] * 13
        places, rows = pack_tiles(spans, 3)
        cases.append({'spans': [list(s) for s in spans], 'columns': 3,
                      'places': [list(p) for p in places], 'rows': rows})
    return cases


def model_thumbnails(models):
    from editor import model_thumbnails as mt
    from PIL import Image
    os.makedirs(os.path.join(OUT, 'models'), exist_ok=True)
    out = []
    for k, path in enumerate(models):
        rgba = mt.render(path)
        entry = {'path': rel(path)}
        if rgba is None:
            entry['png'] = None
        else:
            name = f"{k:02d}.png"
            Image.fromarray(rgba, 'RGBA').save(os.path.join(OUT, 'models', name))
            entry['png'] = name
        out.append(entry)
    return out


def main():
    from engine.asset_archives import prepare_asset_archives
    prepare_asset_archives(ROOT)
    from PyQt5.QtWidgets import QApplication
    app = QApplication(sys.argv)  # noqa: F841
    from editor.asset_browser import (AssetBrowser, browser_order, never_listed,
                                      pack_tiles)  # noqa: F401
    from editor.asset_thumbnails import spans
    from editor.audio_list import audio_length, format_length
    from editor.face_texture import texture_name
    from engine.speaker_audio import speaker_sound_path
    from engine.gameplay_sounds import gameplay_sounds

    data = {'pack_tiles': pack_tile_cases()}
    data['spans'] = [[w, h, list(spans(w, h))] for w, h in
                     ((0, 0), (64, 64), (128, 64), (127, 85), (128, 85), (300, 200), (299, 200),
                      (64, 128), (85, 128), (85, 127), (1, 1000), (4, 3), (3, 4), (-5, 4))]
    names = ['b.png', 'A.png', 'blood_1.png', 'Blood_2.png', 'a.PNG', 'c', 'B.png', 'blood.png',
             '_x.png', 'Zeta.jpg', 'ä.png', '10.png', '9.png']
    data['browser_order'] = {'input': names, 'sorted': sorted(names, key=browser_order)}
    data['texture_name'] = [[p, texture_name(p)] for p in (
        '/x/assets/textures/a.png', 'assets/textures/decals/b.png', '/x/ASSETS/Textures/Dev/c.jpg',
        '/y/other/d.png', 'e.png')]
    data['format_length'] = [[s, format_length(s)] for s in
                             (None, 0.0, 0.04, 0.05, 0.44, 0.95, 0.96, 1.0, 1.49, 1.5, 59.5, 60.0, 61.4, 3599.6)]
    data['speaker_sound_path'] = [[v, speaker_sound_path(v)] for v in (
        'x.wav', 'music/a.ogg', 'assets/sounds/sub/b.mp3', 'assets/textures/a.wav', '../x.wav',
        '/abs.wav', 'C:/x.wav', 'sounds\\c.WAV', 'a.txt', '')]
    data['gameplay_sounds'] = sorted(gameplay_sounds())
    data['never_listed'] = [[p, bool(never_listed(os.path.join(ROOT, *p.split('/'))))] for p in (
        'assets/textures/effects/fire.png', 'assets/textures/Effects/orb/x.png',
        'assets/textures/tools/gravity.jpg', 'assets/textures/tools/clip.jpg',
        'assets/textures/a.png', 'assets/models/x.obj', 'maps/x.json')]

    tabs = {}
    for label, config in (('default', None),
                          ('show_packs', Config({('AssetBrowser', 'HideFiopakTextures'): False,
                                                 ('AssetBrowser', 'HideFiopakModels'): False}))):
        browser = AssetBrowser(os.path.join(ROOT, 'assets', 'textures'), editor=Editor(config))
        entry = {}
        for name, tab in (('textures', browser.tab_textures), ('models', browser.tab_models)):
            entry[name] = {'tree': tree(tab.dir_model), 'packs': tab.dir_model.packs(),
                           'views': views(tab) if label == 'default' else {'home': listed(tab)}}
        if label == 'default':
            tab = browser.tab_textures
            tab.show_decal_folder(True)
            entry['textures']['decals'] = listed(tab)
            # Audio: Sounds and Music, with each file's length.
            audio = {}
            for mode in ('sounds', 'music'):
                browser.tab_audio.set_audio_folder(mode)
                tab = browser.tab_audio
                items = []
                for item in tab.items:
                    seconds = audio_length(item.file_path)
                    items.append({'name': item.name_text, 'path': rel(item.file_path),
                                  'shown': tab.model._paths.get(item.file_path),
                                  'length': seconds, 'text': format_length(seconds)})
                audio[mode] = {'items': items, 'tree': tree(tab.dir_model),
                               'packs': tab.dir_model.packs(),
                               'tree_enabled': tab.tree_toggle_btn.isEnabled()}
            data['audio'] = audio
            maps = browser.tab_maps
            data['maps'] = [maps.list_widget.item(i).text() for i in range(maps.list_widget.count())]
            maps.on_header_link_clicked('switch')
            data['packages'] = [maps.list_widget.item(i).text() for i in range(maps.list_widget.count())]
            # Models drawn: the loose ones, and the first two of each pack.
            models = [item.file_path for item in browser.tab_models.items]
            for key, items in entry['models']['views'].items():
                if key.endswith('|assets/models') and key != '|assets/models':
                    models += [os.path.join(ROOT, *i['path'].split('/')) for i in items[:2]]
            seen = set()
            models = [m for m in models if not (m in seen or seen.add(m))]
            data['models'] = model_thumbnails(models)
        tabs[label] = entry
    data['tabs'] = tabs

    os.makedirs(OUT, exist_ok=True)
    with open(os.path.join(OUT, 'asset_browser.json'), 'w', encoding='utf-8') as handle:
        json.dump(data, handle, indent=1, sort_keys=True)
        handle.write('\n')
    print(f"wrote {rel(os.path.join(OUT, 'asset_browser.json'))}: "
          f"{len(data['pack_tiles'])} packings, {len(data['models'])} models")
    os._exit(0)


if __name__ == '__main__':
    main()
