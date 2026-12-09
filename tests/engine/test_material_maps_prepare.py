"""Material maps made ahead of time: at startup for the stock textures and
while a map loads for its own, each named on the loading screen, instead of
by the HD renderer while it draws (each surface flat until its maps are in).
"""

import io
import os

import numpy as np
import pytest
from PIL import Image

from engine import material_maps as mm


@pytest.fixture(autouse=True)
def _restore_asset_index():
    """The tests index a project of their own: put the real one back."""
    here = os.getcwd()
    yield
    from engine import asset_archives
    asset_archives.prepare_asset_archives(here)


def _png(seed):
    rng = np.random.default_rng(seed)
    image = Image.fromarray(rng.integers(0, 255, (16, 16, 3), dtype=np.uint8))
    buffer = io.BytesIO()
    image.save(buffer, format='PNG')
    return buffer.getvalue()


def _textures(tmp_path, monkeypatch, names):
    root = tmp_path / 'project'
    for name in names:
        path = root / 'assets' / 'textures' / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(_png(len(name)))
    monkeypatch.chdir(root)
    from engine import asset_archives
    asset_archives.prepare_asset_archives(str(root))
    return root


def test_only_textures_without_maps_are_made(tmp_path, monkeypatch):
    root = _textures(tmp_path, monkeypatch,
                     ['plain.png', 'painted.png', 'painted_n.png', 'painted_m.png',
                      'tools/gui.png', 'effects/fire.png'])
    cache = str(tmp_path / 'cache')
    calls = []
    made = mm.prepare(['plain.png', 'painted.png', 'tools/gui.png', 'effects/fire.png',
                       'nowhere.png'], lambda *a: calls.append(a), cache=cache)
    assert made == 1
    assert calls[0] == (0, 1, 'plain.png') and calls[-1] == (1, 1, 'plain.png')
    key = mm.cache_key((root / 'assets' / 'textures' / 'plain.png').read_bytes())
    assert os.path.isfile(os.path.join(cache, key + '_n.png'))
    # The renderer's own lookup finds the same cached pair.
    assert mm.ensure_cached((root / 'assets' / 'textures' / 'plain.png').read_bytes(),
                            cache=cache) == (os.path.join(cache, key + '_n.png'),
                                             os.path.join(cache, key + '_m.png'))
    # Made once: the next load has nothing to do and says nothing.
    calls.clear()
    assert mm.prepare(['plain.png'], lambda *a: calls.append(a), cache=cache) == 0
    assert calls == []


def test_stock_textures_lists_surfaces_only(tmp_path, monkeypatch):
    _textures(tmp_path, monkeypatch, ['a.png', 'sub/b.jpg', 'a_n.png', 'tools/gui.png',
                                      'cookies/c.png'])
    assert sorted(mm.stock_textures()) == ['a.png', 'sub/b.jpg']


def test_level_textures_reads_faces_and_cut_faces():
    level = {'brushes': [
        {'textures': {'north': 'wall.png', 'south': 'textures/floor.jpg',
                      'top': {'texture': 'wall.png'}}},
        {'texture': 'Metal\\plate.png',
         'geometry': {'planes': [{'texture': 'cut.png'}, {}]}},
        'junk',
    ]}
    assert mm.level_textures(level) == ['wall.png', 'floor.jpg', 'Metal/plate.png', 'cut.png']


def test_the_loading_text_names_the_texture_and_the_count(monkeypatch):
    monkeypatch.setattr(mm, '_label', mm.LOADING_LABEL)
    assert mm.progress_text(0, 3, 'metal/ship-panel.png') == \
        'Generating materials 1/3: ship-panel'
    assert mm.progress_text(3, 3, 'a.png') == 'Generating materials 3/3: a'


def test_one_load_in_twelve_reticulates_splines(monkeypatch):
    import random
    monkeypatch.setattr(mm, '_label', mm.LOADING_LABEL)
    rng = random.Random(1)
    labels = [mm._choose_label(rng) for _ in range(12000)]
    assert set(labels) == {mm.LOADING_LABEL, mm.SPLINE_LABEL}
    assert 800 < labels.count(mm.SPLINE_LABEL) < 1200          # about 1 in 12

    class Roll:
        def __init__(self, value):
            self.value = value

        def randrange(self, _n):
            return self.value

    mm._choose_label(Roll(0))
    assert mm.progress_text(0, 2, 'a.png') == 'Reticulating splines 1/2: a'
    mm._choose_label(Roll(5))
    assert mm.progress_text(0, 2, 'a.png') == 'Generating materials 1/2: a'


def test_a_whole_load_keeps_one_label(tmp_path, monkeypatch):
    _textures(tmp_path, monkeypatch, ['a.png', 'b.png', 'c.png'])
    texts = []
    mm.prepare(['a.png', 'b.png', 'c.png'],
               lambda *a: texts.append(mm.progress_text(*a)),
               cache=str(tmp_path / 'cache'))
    assert len({text.split(' 1/')[0].split(' 2/')[0].split(' 3/')[0] for text in texts}) == 1


def test_an_animated_gif_gets_maps_only_with_a_sidecar():
    """A GIF with a .mat.json beside it (the LED wall's smoke) is a surface
    texture -- its emission map lets HD light it; other GIFs are not."""
    from engine import material_maps
    assert material_maps.is_surface_texture('led_smoke.gif')
    assert not material_maps.is_surface_texture('no_such_animation.gif')
