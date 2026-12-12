"""The tool textures live in editor_tools.fiopak under textures/tools/, and
every map is renamed to them as it loads, whatever its version (the map
version is not changed); a gravity volume shows the gravity texture."""

import configparser
import copy
import json
import os
import zipfile

import pytest

from engine import brush_faces as bf
from engine import tool_textures as tt
from engine.brush_placement import MAP_VERSION

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), '..', '..'))
FACES = ('north', 'south', 'east', 'west', 'top', 'down')


def test_the_map_version_is_still_5():
    assert MAP_VERSION == 5


@pytest.mark.parametrize('old, new', [
    ('nodraw.jpg', tt.NODRAW),
    ('clip.jpg', tt.CLIP),
    ('trigger.jpg', tt.TRIGGER),
    ('gravity.jpg', tt.GRAVITY),
    ('/assets/textures/nodraw.jpg', tt.NODRAW),
    ('assets/textures/clip.jpg', tt.CLIP),
    ('textures/trigger.jpg', tt.TRIGGER),
    ('Assets\\Textures\\NODRAW.JPG', tt.NODRAW),
    ('nodraw.png', tt.NODRAW),
    ('assets/textures/tools/clip.jpg', tt.CLIP),
    (tt.CLIP, tt.CLIP),
])
def test_old_names_become_the_tools_ones(old, new):
    assert tt.migrate_name(old) == new


@pytest.mark.parametrize('name', ['cobblestone.jpg', 'walls/clip.jpg', 'clipper.jpg',
                                  'nodraw', 'Dev/128.jpg', None, 3])
def test_other_names_are_left_alone(name):
    assert tt.migrate_name(name) == name


def _box(**extra):
    return dict({'id': 'b', 'pos': [0, 0, 0], 'size': [64, 64, 64],
                 'textures': {f: 'nodraw.jpg' for f in FACES}}, **extra)


def test_a_record_is_renamed_without_touching_the_source():
    source = _box()
    source['textures']['top'] = 'cobblestone.jpg'
    record = dict(source)
    assert tt.migrate_brush(record)
    assert record['textures']['north'] == tt.NODRAW
    assert record['textures']['top'] == 'cobblestone.jpg'
    assert source['textures']['north'] == 'nodraw.jpg'
    assert not tt.migrate_brush(record), 'a second pass changes nothing'


def test_an_angled_brush_s_planes_are_renamed():
    planes = [{'normal': [0, 0, 1], 'dist': 8, 'texture': 'clip.jpg'},
              {'normal': [0, 0, -1], 'dist': 8, 'texture': 'Stone.png'}]
    source = {'id': 'g', 'pos': [0, 0, 0], 'geometry': {'planes': planes}}
    record = dict(source)
    tt.migrate_brush(record)
    assert [p['texture'] for p in record['geometry']['planes']] == [tt.CLIP, 'Stone.png']
    assert planes[0]['texture'] == 'clip.jpg'


def test_a_shape_solved_before_the_rename_is_not_drawn_with_the_old_names():
    """The solved-shape cache's signature ignores texture names: a renamed
    brush must not keep drawing (or loading) the old tool texture."""
    from engine import brush_geometry
    from tests.helpers.worlds import box_brush
    brush = brush_geometry.box_to_geometry(box_brush("n", (0, 0, 0), (64, 64, 64)))
    for plane in brush['geometry']['planes']:
        plane['texture'] = 'nodraw.jpg'
    assert brush_geometry.local_convex(brush) is not None    # solved, cached
    tt.migrate_brush(brush)
    after = brush_geometry.local_convex(brush)
    assert {bf.plane_material(brush, plane).texture for plane in after.planes} == {tt.NODRAW}


def test_a_gravity_volume_takes_the_gravity_texture():
    record = _box(is_gravity_volume=True,
                  textures={f: 'trigger.jpg' for f in FACES})
    assert tt.migrate_brush(record)
    assert {bf.face_material(record, f).texture for f in FACES} == {tt.GRAVITY}


@pytest.mark.parametrize('version', [None, 3, 4, 5])
def test_every_map_version_is_scanned(version):
    level = {'brushes': [_box()]}
    if version is not None:
        level['version'] = version
    assert tt.migrate_level(level) == 1
    assert level['brushes'][0]['textures']['top'] == tt.NODRAW


def test_the_editor_renames_as_it_loads(main_window):
    state = main_window.state
    level = {'version': 5, 'brushes': [_box(id='a')], 'things': []}
    original = copy.deepcopy(level)
    state.load_from_data(level)
    brush = next(b for b in state.brushes if b['id'] == 'a')
    assert set(brush['textures'].values()) == {tt.NODRAW}
    assert level == original, 'the loaded document is not changed'
    saved = state.get_level_data()
    assert saved['version'] == 5
    assert set(next(b for b in saved['brushes'] if b['id'] == 'a')['textures'].values()) \
        == {tt.NODRAW}


def test_the_pack_holds_the_four_tool_textures():
    with zipfile.ZipFile(os.path.join(ROOT, 'assets', tt.PACK)) as pack:
        names = set(pack.namelist())
    assert names == {'assets/textures/' + n for n in tt.ALL}
    for old in ('clip.jpg', 'nodraw.jpg', 'trigger.jpg'):
        assert not os.path.exists(os.path.join(ROOT, 'assets', 'textures', old))


def test_no_shipped_map_names_an_old_tool_texture_that_load_misses():
    for name in os.listdir(os.path.join(ROOT, 'maps')):
        if not name.endswith('.json'):
            continue
        with open(os.path.join(ROOT, 'maps', name), encoding='utf-8') as handle:
            level = json.load(handle)
        tt.migrate_level(level)
        for brush in level.get('brushes', []):
            for holder, key in tt._faces(brush):
                assert tt.migrate_name(holder[key]) == holder[key], (name, holder[key])


@pytest.mark.parametrize('text, expected', [
    (None, 0.30), ('30', 0.30), ('50', 0.50), ('0', 0.0), ('100', 1.0),
    ('150', 1.0), ('-5', 0.0), ('abc', 0.30), ('nan', 0.30), ('42.5', 0.425)])
def test_tool_opacity_from_settings(text, expected):
    config = configparser.ConfigParser()
    config.optionxform = str
    config.add_section('Display')
    if text is not None:
        config.set('Display', 'ToolOpacity', text)
    assert tt.opacity(config) == pytest.approx(expected)


def test_tool_opacity_without_a_display_section():
    config = configparser.ConfigParser()
    assert tt.opacity(config) == pytest.approx(tt.DEFAULT_OPACITY_PERCENT / 100.0)


def test_the_asset_browser_never_lists_trigger_or_gravity():
    pytest.importorskip('PyQt5')
    from editor.asset_browser import never_listed
    base = os.path.join(ROOT, 'assets', 'textures')
    assert never_listed(os.path.join(base, 'tools', 'gravity.jpg'))
    assert never_listed(os.path.join(base, 'tools', 'trigger.jpg'))
    assert not never_listed(os.path.join(base, 'tools', 'clip.jpg'))
    assert not never_listed(os.path.join(base, 'tools', 'nodraw.jpg'))
    assert not never_listed(os.path.join(base, 'cobblestone.jpg'))
