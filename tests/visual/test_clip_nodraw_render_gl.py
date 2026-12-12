"""Visual tier: clip and nodraw brushes in the scene render.

* A clip brush is never drawn by a brush pass, editing or in Play (the
  editor draws it see-through on top, engine.renderer.core.clip_pass), and
  casts no shadow.
* A nodraw brush is drawn while editing and not at all in Play -- but it
  still casts its shadow (it blocks light).
"""

import numpy as np
import pytest

from engine import render_table
from tests.helpers import gl as glh
from tests.visual.test_geo_run_parity import (  # noqa: F401 (fixtures)
    _camera, _clear, context, renderer)

pytestmark = [pytest.mark.gl, pytest.mark.qt]

FACES = ('north', 'south', 'east', 'west', 'top', 'down')


def _box(name, texture, pos=(0.0, 40.0, 0.0), size=(400.0, 300.0, 400.0)):
    return {'id': name, 'name': name, 'pos': list(pos), 'size': list(size),
            'textures': {face: texture for face in FACES}}


def _frame(renderer, context, brushes, play_mode):
    config = glh.render_config(all_brushes=brushes, all_things=[],
                               play_mode=play_mode, shadows_enabled=False)
    projection, view, eye = _camera()
    _clear(context)
    renderer.render_scene(projection, view, eye, None, config,
                          brush_slots=config['all_brush_slots'])
    return context.read_pixels().astype(int), config


@pytest.mark.parametrize('play_mode', [False, True])
def test_a_clip_brush_is_drawn_by_no_brush_pass(renderer, context, play_mode):
    empty, _ = _frame(renderer, context, [], play_mode)
    clip, config = _frame(renderer, context, [_box('clip', 'clip.jpg')], play_mode)
    np.testing.assert_array_equal(clip, empty)
    table = config['render_table']
    bits = int(table.class_bits[0])
    assert bits & render_table.CLASS_CLIP
    assert not bits & render_table.CLASS_SHADOW_CASTER


def test_a_nodraw_brush_is_drawn_editing_and_not_in_play(renderer, context):
    empty, _ = _frame(renderer, context, [], False)
    editing, config = _frame(renderer, context, [_box('nd', 'nodraw.jpg')], False)
    # Drawn while editing (dim: the scene has no lights).
    assert (np.abs(editing - empty).max(axis=2) > 4).sum() > 1000
    playing, _ = _frame(renderer, context, [_box('nd', 'nodraw.jpg')], True)
    empty_play, _ = _frame(renderer, context, [], True)
    np.testing.assert_array_equal(playing, empty_play)  # unseen in Play
    bits = int(config['render_table'].class_bits[0])
    assert bits & render_table.CLASS_SHADOW_CASTER      # blocks light
    assert not bits & render_table.CLASS_CLIP
