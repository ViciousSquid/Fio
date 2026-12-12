"""Cases a review of the editor changes turned up."""

import pytest

from tests.helpers.worlds import box_brush

pytestmark = pytest.mark.qt


def test_the_glowing_box_reaches_glow_brushes_that_never_stored_the_key(main_window):
    """``glow_off`` is absent from a Glow brush until it is switched: a
    multi-selection of such brushes must still all be edited."""
    state = main_window.state
    first = box_brush('neon a', shader='Glow')
    second = box_brush('neon b', shader='Glow')
    plain = box_brush('wall')
    panel = main_window.property_editor
    saved = (panel.current_object, list(state.selected_objects))
    try:
        state.selected_objects = [first, second, plain]
        panel.current_object = first
        targets = panel._shared_edit_targets('glow_off')
        assert targets == [second]              # not the brush with no Glow shader
        # Any other absent key still stays with the brushes that have it.
        assert panel._shared_edit_targets('glow_intensity') == []
    finally:
        panel.current_object, state.selected_objects = saved[0], saved[1]


def test_every_nudge_of_a_burst_is_journalled():
    """Only the first nudge takes the undo checkpoint; the cull index of
    each 2D view follows the journal, so the later ones must be in it."""
    import inspect
    from editor import view_2d
    source = inspect.getsource(view_2d.View2D.keyPressEvent)
    moved = source.index('self._translate_object_2d(obj, d1, d2, a1_idx, a2_idx)')
    assert 'self.editor.state.mark_world_changed(group)' in source[moved:moved + 900]


def test_a_cull_patch_that_grows_to_a_whole_group_is_built_whole(main_window):
    """One dirty brush of a group that is most of the map: the patch would
    touch nearly every row, so the index is built whole instead."""
    from editor.view_2d import View2D
    view = next(v for v in main_window.findChildren(View2D))
    from editor import brush_groups
    brushes = [box_brush('g%d' % i, (i * 64.0, 0.0, 0.0), **{brush_groups.GROUP_KEY: 'big'})
               for i in range(40)] + [box_brush('lone', (0.0, 0.0, 900.0))]
    state = view.editor.state
    key = (state.world_epoch, id(brushes), None, len(brushes))
    cull = view._build_brush_cull(key, brushes)
    assert len(cull[3]['big']) == 40

    class Journal:
        world_epoch = (state.world_epoch or 0) + 1

        @staticmethod
        def render_dirty_since(epoch):
            return Journal.world_epoch, {id(brushes[0])}

    real = view.editor.state
    view.editor.state = Journal
    try:
        patched = view._patch_brush_cull(
            cull, (Journal.world_epoch,) + key[1:], brushes)
    finally:
        view.editor.state = real
    assert patched is None
