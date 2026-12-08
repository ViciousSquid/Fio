"""Clip and nodraw brushes (engine.brush_kinds, engine.brush_faces).

A **clip** brush -- clip on every face -- is a plain solid brush unseen in
Play: solid to the actors its Blocks filter names (all three unless set),
never to bullets, projectiles or sight, and it casts no shadow. A **nodraw**
brush -- nodraw on every face -- is the same plain solid brush, solid to
everything, and it blocks sight and light. Neither can be tinted, have a
shader or be any behaviour; Hide and Show are their only inputs.

Nodraw is also a face's own texture: one nodraw face on any brush is that
face unseen in Play and nothing more.
"""

import numpy as np
import pytest

from engine import actor_filters, brush_faces, brush_geometry as bg, brush_kinds, render_table
from engine.actor_filters import PASS_MONSTERS, PASS_PLAYER, PASS_PROPS, PASS_SHOTS
from engine.spatial_grid import SpatialGrid

FACES = ('north', 'south', 'east', 'west', 'top', 'down')


def _brush(texture, pos=(0.0, 32.0, 0.0), size=(64.0, 64.0, 64.0), **extra):
    brush = {'id': f'b-{texture}-{pos}', 'pos': list(pos), 'size': list(size),
             'textures': {face: texture for face in FACES}}
    brush.update(extra)
    return brush


def _faces(brush):
    return {key: brush_faces.face_record(brush, key).get('texture')
            for key in brush_faces.face_keys(brush)}


# -- what a brush is -------------------------------------------------------------

def test_every_face_makes_the_kind_and_any_folder_or_case_counts():
    assert brush_faces.solid_tool_kind(_brush('clip.jpg')) == 'clip'
    assert brush_faces.solid_tool_kind(_brush('Dev/CLIP.png')) == 'clip'
    assert brush_faces.solid_tool_kind(_brush('nodraw.jpg')) == 'nodraw'
    assert brush_faces.solid_tool_kind(_brush('brick.jpg')) is None
    mixed = _brush('clip.jpg')
    mixed['textures']['top'] = 'nodraw.jpg'
    # Neither every face clip nor every face nodraw: an ordinary brush.
    assert brush_faces.solid_tool_kind(mixed) is None


@pytest.mark.parametrize('angled', [False, True])
def test_one_nodraw_face_changes_that_face_alone(angled):
    """Nodraw put on one face (the FACE tool's write) leaves the other
    faces their own, all different, and the brush stays an ordinary one:
    no rules of a nodraw brush apply to it."""
    brush = {'id': 'w', 'pos': [0.0, 0.0, 0.0], 'size': [64.0, 64.0, 64.0],
             'textures': {face: f'{face}_tex.jpg' for face in FACES},
             'colour': [0.5, 0.2, 0.1], 'shader': 'Glow'}
    if angled:
        assert bg.clip_brush(brush, [1.0, 1.0, 0.0], 20.0, texture='cut_tex.jpg')
    before = _faces(brush)
    tagged = {k: v for k, v in before.items() if not k.startswith('#')}
    assert len(set(tagged.values())) == len(tagged)          # all different

    target = 'top' if not angled else next(k for k in before if k.startswith('#'))
    assert brush_faces.set_face_material(brush, target, texture='nodraw.jpg')

    after = _faces(brush)
    assert after[target] == 'nodraw.jpg'
    assert {k: v for k, v in after.items() if k != target} == \
           {k: v for k, v in before.items() if k != target}
    assert brush_faces.solid_tool_kind(brush) is None
    assert brush_kinds.conflicts(brush) == []          # nothing to mend
    assert brush_kinds.refusal(brush, 'colour') is None
    assert brush['shader'] == 'Glow' and brush['colour'] == [0.5, 0.2, 0.1]
    # Not drawn as a clip brush, and it still casts its shadow.
    bits = render_table._brush_class_bits(brush)
    assert not bits & render_table.CLASS_CLIP


def test_every_face_nodraw_one_at_a_time_makes_a_nodraw_brush():
    brush = _brush('brick.jpg')
    for face in FACES[:-1]:
        brush_faces.set_face_material(brush, face, texture='nodraw.jpg')
        assert brush_faces.solid_tool_kind(brush) is None
    brush_faces.set_face_material(brush, FACES[-1], texture='nodraw.jpg')
    assert brush_faces.solid_tool_kind(brush) == 'nodraw'


# -- the rules -------------------------------------------------------------------------

@pytest.mark.parametrize('texture', ['clip.jpg', 'nodraw.jpg'])
def test_a_clip_or_nodraw_brush_is_refused_every_kind_shader_and_colour(texture):
    brush = _brush(texture)
    for kind in ('trigger', 'mover', 'physics', 'gravity', 'light_volume', 'colour'):
        assert brush_kinds.refusal(brush, kind) == brush_kinds.NOT_CLIP, kind
    assert brush_kinds.refusal(brush, 'shader', 'Glow') == brush_kinds.NOT_CLIP
    assert brush_kinds.refusal(brush, 'shader', '<None>') is None


@pytest.mark.parametrize('texture', ['clip.jpg', 'nodraw.jpg'])
def test_a_loaded_clip_or_nodraw_brush_is_mended_to_a_plain_solid_one(texture):
    brush = _brush(texture, is_trigger=True, trigger_filters=['player'], is_mover=True,
                   speed=5, shader='Glass', glass_opacity=0.3, colour=[1, 0, 0],
                   tint=[0, 1, 0], operation='subtract')
    dropped = brush_kinds.sanitise(brush)
    assert set(dropped) >= {'trigger', 'mover', 'shader Glass', 'colour', 'subtract'}
    for key in ('is_trigger', 'trigger_filters', 'is_mover', 'speed', 'shader',
                'glass_opacity', 'colour', 'tint'):
        assert key not in brush, key
    assert brush['operation'] == 'add'
    assert brush_kinds.sanitise(brush) == []


def test_clip_casts_no_shadow_and_nodraw_does():
    clip = render_table._brush_class_bits(_brush('clip.jpg'))
    nodraw = render_table._brush_class_bits(_brush('nodraw.jpg'))
    assert clip & render_table.CLASS_CLIP
    assert not clip & render_table.CLASS_SHADOW_CASTER
    assert not nodraw & render_table.CLASS_CLIP
    assert nodraw & render_table.CLASS_SHADOW_CASTER


# -- the Blocks filter and what passes through -------------------------------------------

def test_passes_mask_follows_the_blocks_filter():
    clip = _brush('clip.jpg')
    assert brush_kinds.passes_mask(clip) == PASS_SHOTS          # blocks all three
    clip[brush_kinds.CLIP_FILTERS_KEY] = ['player']
    assert brush_kinds.passes_mask(clip) == PASS_SHOTS | PASS_PROPS | PASS_MONSTERS
    clip[brush_kinds.CLIP_FILTERS_KEY] = []
    assert brush_kinds.passes_mask(clip) == PASS_SHOTS | PASS_PLAYER | PASS_PROPS | PASS_MONSTERS
    assert brush_kinds.passes_mask(_brush('nodraw.jpg')) == 0
    stray = _brush('brick.jpg', clip_filters=['player'])
    assert brush_kinds.passes_mask(stray) == 0                  # not clip: ignored


def _grid(*brushes):
    grid = SpatialGrid(cell_size=512.0)
    grid.populate(list(brushes))
    return grid


@pytest.mark.parametrize('blocks, passes, solid', [
    (None, PASS_MONSTERS, True),
    (['player', 'props'], PASS_MONSTERS, False),
    (['player', 'props'], PASS_PLAYER, True),
    (['monsters'], PASS_PROPS, False),
    (['monsters'], 0, True),           # a query for no actor: solid to all
])
def test_grid_queries_leave_out_a_clip_brush_the_actor_passes(blocks, passes, solid):
    clip = _brush('clip.jpg', pos=(100.0, 32.0, 100.0))
    if blocks is not None:
        clip[brush_kinds.CLIP_FILTERS_KEY] = blocks
    grid = _grid(clip)
    assert grid.overlaps_wall(100.0, 0.0, 100.0, 16.0, passes=passes) is solid
    assert bool(grid.overlaps_wall_batch(np.array([100.0]), np.array([0.0]),
                                         np.array([100.0]), 16.0, passes=passes)[0]) is solid
    assert (grid.raycast_down(100.0, 100.0, 500.0, passes=passes) is not None) is solid
    assert np.isfinite(grid.raycast_down_batch(np.array([100.0]), np.array([100.0]),
                                               500.0, passes=passes)[0]) == solid
    lo = np.array([[90.0, 10.0, 90.0]])
    hi = np.array([[110.0, 20.0, 110.0]])
    _q, row, _rows = grid.box_pairs(lo, hi, passes=passes)
    assert bool(len(row)) is solid


def test_sight_goes_through_clip_but_not_nodraw():
    start = np.array([0.0, 32.0, 100.0])
    end = np.array([200.0, 32.0, 100.0])
    import glm
    a, b = glm.vec3(*start), glm.vec3(*end)
    assert _grid(_brush('clip.jpg', pos=(100.0, 32.0, 100.0))).has_line_of_sight(a, b)
    assert not _grid(_brush('nodraw.jpg', pos=(100.0, 32.0, 100.0))).has_line_of_sight(a, b)


def test_shots_go_through_clip_but_not_nodraw():
    from engine.logic_combat import LogicCombat, _stops_shots
    clip = _brush('clip.jpg')
    nodraw = _brush('nodraw.jpg')
    _grid(clip, nodraw)                                         # marks _passes
    assert not _stops_shots(clip)
    assert not LogicCombat._blocks_hitscan(clip)
    assert _stops_shots(nodraw)
    assert LogicCombat._blocks_hitscan(nodraw)


def test_the_player_predicate_follows_the_filter():
    from engine.player import _blocks_player
    clip = _brush('clip.jpg', clip_filters=['monsters'])
    nodraw = _brush('nodraw.jpg')
    _grid(clip, nodraw)
    assert not _blocks_player(clip)
    assert _blocks_player(nodraw)
    clip['clip_filters'] = ['player']
    _grid(clip)
    assert _blocks_player(clip)


def test_a_hidden_clip_brush_is_not_solid_to_anyone():
    clip = _brush('clip.jpg', pos=(100.0, 32.0, 100.0), hidden=True)
    grid = _grid(clip)
    for passes in (0, PASS_PLAYER, PASS_PROPS, PASS_MONSTERS):
        assert not grid.overlaps_wall(100.0, 0.0, 100.0, 16.0, passes=passes)


def test_passes_is_a_runtime_key_never_saved():
    assert brush_kinds.PASSES_KEY in bg.GEO_RUNTIME_KEYS


def test_actor_filter_spellings():
    assert actor_filters.parse(None, default=actor_filters.ACTORS) == set(actor_filters.ACTORS)
    assert actor_filters.parse('Player, prop_physics') == {'player', 'props'}
    assert actor_filters.parse(['physics', 'Monster']) == {'props', 'monsters'}
    assert actor_filters.parse([]) == set()
    assert actor_filters.ordered({'monsters', 'player'}) == ['player', 'monsters']
