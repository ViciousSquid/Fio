"""The entity half of a frame is derived by change, as the brush half is.

``tests/visual/test_change_detection_invariant.py`` holds the brush passes to
M4's invariant: a still frame looks at no row. This holds the entity passes
to the same: which pass draws each entity row, which rows the camera draws,
the model plan and instance rows, the sprite batch and the shadow-casting
models are worked out when the EntityTable's versions (``class_version``,
``draw_version``) or the camera move, and otherwise handed back as they were
(``engine/renderer/core/entity_rows.py``) -- with the two double-buffered
tables taking turns, as the game draws them.
"""

import numpy as np
import pytest

from tests.helpers import gl as glh

pytestmark = [pytest.mark.gl]

SIZE = 128
EYE = (0.0, 160.0, 420.0)
REEL = 'assets/models/tape_reel_blue.glb'
DRUM = 'assets/models/Oil_Drum.obj'


@pytest.fixture
def context():
    glh.reset_texture_cache()
    with glh.GLTestContext(SIZE, SIZE) as made:
        yield made
    glh.reset_texture_cache()


def _things():
    from editor.things import Monster
    from engine.prop_entity import Prop
    from engine.row_list import RowList
    from tests.helpers.worlds import make_thing
    _brushes, things = glh.lit_cube_scene(shadows=False)
    things = list(things)
    things += [make_thing(Monster, "m%d" % i, pos=(-120.0 + 60.0 * i, 30.0, -40.0))
               for i in range(5)]
    things += [Prop.for_model(path, pos=list(pos), properties={'scale': [scale] * 3})
               for path, pos, scale in ((REEL, (-90.0, 30.0, 0.0), 2.5),
                                        (DRUM, (0.0, 0.0, -40.0), 1.0),
                                        (REEL, (90.0, 30.0, 0.0), 2.5))]
    return RowList(things)


class _Frames:
    """Draws frames of one world from the two render buffers' tables in turn,
    publishing the entity rows as the logic thread does."""

    def __init__(self, context, **config):
        from engine.entity_table import EntityTable
        from engine.render_table import RenderTable
        self.context = context
        self.things = _things()
        self.brushes, _ = glh.lit_cube_scene(shadows=False)
        self.table = RenderTable()
        self.table.begin_frame(self.brushes[:1], 1)
        self.brush_slots = np.arange(self.table.count, dtype=np.int32)
        self.brush_slots.flags.writeable = False
        self.tables = [EntityTable(), EntityTable()]
        self.renderer = glh.make_renderer()
        self.renderer.shadows_enabled = False
        self.config = config
        self.frame = 0
        self.eye = EYE

    def draw(self):
        etable = self.tables[self.frame % 2]
        self.frame += 1
        hidden = etable.begin_frame(self.things, 1)
        config = glh.render_config(
            all_brushes=self.brushes[:1], render_table=self.table,
            all_brush_slots=self.brush_slots, entity_table=etable,
            visible_thing_slots=etable.all_slots, thing_hidden=hidden,
            shadows_enabled=False, **self.config)
        self.context.bind()
        projection, view, eye = glh.camera_matrices(eye=self.eye, target=(0, 30, 0))
        with glh.no_gl_errors("entity frame"):
            self.renderer.render_scene(projection, view, eye, None, config,
                                       brush_slots=self.brush_slots)
        return self.context.read_pixels()

    def settle(self, frames=4):
        for _ in range(frames):
            image = self.draw()
        return image


@pytest.fixture
def frames(context):
    made = _Frames(context)
    yield made
    made.renderer.cleanup()


def _count(monkeypatch, target, name):
    calls = []
    real = getattr(target, name)

    def counted(*args, **kwargs):
        calls.append(args)
        return real(*args, **kwargs)
    monkeypatch.setattr(target, name, counted)
    return calls


def _uploads(renderer):
    return sum(stream.uploads for stream in renderer._model_instance_streams.values())


def test_a_still_frame_derives_nothing_from_the_entity_rows(frames, monkeypatch):
    from engine import change_detection, entity_table
    from engine.renderer.core import visibility
    still = frames.settle()
    assert not glh.is_blank(still)
    renderer = frames.renderer
    classified = _count(monkeypatch, entity_table, 'classify_slots')
    culled = _count(monkeypatch, visibility.VisibilityMixin, '_cull_entity_rows')
    packed = _count(monkeypatch, type(renderer), '_pack_sprite_rows')
    sent = _count(monkeypatch, type(renderer), '_upload_sprite_instances')
    misses, model_uploads = renderer.entity_keep_misses, _uploads(renderer)
    change_detection.DETECT.reset()
    for _ in range(4):
        image = frames.draw()
        assert np.array_equal(image, still)
    assert renderer.entity_keep_misses == misses
    assert not classified and not culled
    assert not packed and not sent, "the sprite batch is kept, in the buffer"
    assert _uploads(renderer) == model_uploads
    assert change_detection.DETECT.rows == 0, change_detection.DETECT.sites


def test_a_moved_entity_is_derived_again_and_drawn_where_it_is(frames):
    still = frames.settle()
    renderer = frames.renderer
    misses, model_uploads = renderer.entity_keep_misses, _uploads(renderer)
    monster = next(t for t in frames.things if type(t).__name__ == 'Monster')
    monster.pos = [monster.pos[0], monster.pos[1] + 60.0, monster.pos[2]]
    moved = frames.draw()
    assert not np.array_equal(moved, still)
    assert renderer.entity_keep_misses > misses
    assert np.array_equal(frames.draw(), moved), "the other buffer's table"
    # A sprite moved: the models' rows are still what their buffer holds.
    assert _uploads(renderer) == model_uploads
    settled = renderer.entity_keep_misses
    assert np.array_equal(frames.settle(), moved)
    assert renderer.entity_keep_misses == settled


def test_a_moved_model_is_uploaded_once_per_change(frames):
    frames.settle()
    renderer = frames.renderer
    prop = next(t for t in frames.things if type(t).__name__ == 'Prop')
    before = _uploads(renderer)
    prop.pos = [prop.pos[0], prop.pos[1] + 25.0, prop.pos[2]]
    moved = frames.draw()
    assert _uploads(renderer) == before + 1
    assert np.array_equal(frames.settle(), moved)
    assert _uploads(renderer) == before + 1


def test_a_hidden_model_leaves_its_pass(frames):
    from engine.spatial import set_live_flag
    still = frames.settle()
    prop = next(t for t in frames.things if type(t).__name__ == 'Prop')
    set_live_flag(prop, 'hidden', True)
    hidden = frames.settle()
    assert not np.array_equal(hidden, still)
    set_live_flag(prop, 'hidden', False)
    assert np.array_equal(frames.settle(), still)


def test_a_moved_camera_culls_again_and_classifies_nothing(frames, monkeypatch):
    from engine import entity_table
    frames.settle()
    classified = _count(monkeypatch, entity_table, 'classify_slots')
    misses = frames.renderer.entity_keep_misses
    frames.eye = (40.0, 170.0, 430.0)
    frames.settle(2)
    assert frames.renderer.entity_keep_misses > misses
    assert not classified, "which pass draws a row does not depend on the camera"


def test_the_kept_rows_are_what_a_fresh_derivation_gives(context, monkeypatch):
    """The oracle: every kept value checked against the derivation it
    replaced, through still frames, a move, a hide and a camera move."""
    from engine import change_detection
    from engine.spatial import set_live_flag
    monkeypatch.setattr(change_detection, 'ORACLE', True)
    monkeypatch.setattr(change_detection, 'RAISE', True)
    made = _Frames(context)
    try:
        made.settle()
        monster = next(t for t in made.things if type(t).__name__ == 'Monster')
        prop = next(t for t in made.things if type(t).__name__ == 'Prop')
        monster.pos = [monster.pos[0] + 30.0, monster.pos[1], monster.pos[2]]
        made.settle()
        prop.pos = [prop.pos[0], prop.pos[1] + 10.0, prop.pos[2]]
        made.settle()
        set_live_flag(prop, 'hidden', True)
        made.settle()
        made.eye = (40.0, 170.0, 430.0)
        made.settle()
    finally:
        made.renderer.cleanup()


def test_play_with_the_distance_cull_keeps_its_rows_too(context):
    made = _Frames(context, play_mode=True, camera_distance_cull=True,
                   show_sprites_in_play_mode=True)
    try:
        still = made.settle()
        misses = made.renderer.entity_keep_misses
        for _ in range(4):
            assert np.array_equal(made.draw(), still)
        assert made.renderer.entity_keep_misses == misses
    finally:
        made.renderer.cleanup()
