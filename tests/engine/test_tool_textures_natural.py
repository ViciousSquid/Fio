"""Tool textures -- clip, nodraw, trigger, gravity -- are never stretched or
scaled: whatever a face's record says, they are drawn at their natural size
(one texel a world unit, tiling), and the Surface Inspector's Fit and scale
leave them alone.
"""

import pytest

from engine import brush_faces as bf
from engine import brush_geometry as bg
from tests.helpers.worlds import angled_brush, box_brush

TOOLS = ['tools/clip.jpg', 'tools/nodraw.jpg', 'tools/trigger.jpg', 'tools/gravity.jpg',
         'clip.jpg', 'NODRAW.JPG']


@pytest.mark.parametrize('name', TOOLS)
def test_a_tool_texture_is_one(name):
    assert bf.is_tool_texture(name)


@pytest.mark.parametrize('name', ['brick.jpg', 'Dev/512.jpg', 'clipboard.jpg', None, ''])
def test_other_textures_are_not(name):
    assert not bf.is_tool_texture(name)


@pytest.mark.parametrize('name', TOOLS)
def test_a_tool_face_resolves_natural_whatever_its_scale(name):
    material = bf.resolve({'texture': name, 'uv_scale': [3.0, 0.25], 'uv_natural': False})
    assert material.natural and material.uv_scale is None


def test_an_ordinary_face_keeps_its_scale():
    material = bf.resolve({'texture': 'brick.jpg', 'uv_scale': [3.0, 0.25]})
    assert not material.natural and tuple(material.uv_scale) == (3.0, 0.25)


@pytest.mark.parametrize('name', TOOLS)
def test_a_box_face_with_a_tool_texture_is_drawn_natural(name):
    brush = box_brush('b', (0, 0, 0), (256, 64, 32),
                      textures={tag: 'brick.jpg' for tag in bf.FACE_TAGS})
    brush['textures']['north'] = name
    brush['uv_scale'] = {'north': [4.0, 4.0], 'south': [4.0, 4.0]}
    assert bg.face_uses_natural_scale(brush, 'north')
    assert not bg.face_uses_natural_scale(brush, 'south')


def test_a_cut_face_with_a_tool_texture_is_drawn_natural():
    brush = angled_brush('w', (0, 0, 0), (128, 128, 128),
                         textures={tag: 'tools/nodraw.jpg' for tag in bf.FACE_TAGS})
    planes = brush['geometry']['planes']
    assert planes
    for plane in planes:
        assert bg.face_uses_natural_scale(brush, plane=plane)


# -- the Surface Inspector's writes ----------------------------------------------

def test_fit_and_scale_do_nothing_to_a_tool_face():
    pytest.importorskip('PyQt5')
    from editor import face_texture as ft
    brush = box_brush('c', (0, 0, 0), (256, 128, 64),
                      textures={tag: 'tools/clip.jpg' for tag in bf.FACE_TAGS})
    before = bf.face_record(brush, 'north')
    ft.apply_fit(brush, 'north', (1.0, 1.0))
    ft.set_transform(brush, 'north', scale=(5.0, 5.0))
    after = bf.face_record(brush, 'north')
    assert after.get('uv_scale') == before.get('uv_scale')
    assert not after.get('uv_natural')          # the renderer's rule, not a flag


def test_texturing_a_scaled_face_with_a_tool_texture_draws_it_natural():
    pytest.importorskip('PyQt5')
    from editor import face_texture as ft
    brush = box_brush('c', (0, 0, 0), (256, 128, 64),
                      textures={tag: 'brick.jpg' for tag in bf.FACE_TAGS})
    ft.set_transform(brush, 'north', scale=(5.0, 5.0))
    ft.set_transform(brush, 'north', texture='tools/trigger.jpg')
    assert bg.face_uses_natural_scale(brush, 'north')
    ft.apply_fit(brush, 'north', (1.0, 1.0))      # nothing
    assert bf.face_record(brush, 'north')['texture'] == 'tools/trigger.jpg'
