"""The 2D views' cull index is patched from the editor's journal.

Every edit moves the world epoch, and each 2D view then rebuilt its index
of every brush's bounds, group and "test always" flag -- a walk of the whole
map for a change to one brush. The index is now brought up to date from the
journal of touched objects: their rows, and their groups' rows. After every
kind of edit it must be the index a full build makes.
"""

import numpy as np
import pytest

from editor import brush_groups
from tests.editor.test_view2d_component_interaction import (   # noqa: F401
    editor, make_box, move, press, release)

pytestmark = pytest.mark.qt


def _scene(host, count=40):
    brushes = [make_box(pos=(i % 8 * 100, 0, i // 8 * 100)) for i in range(count)]
    for brush in brushes[10:14]:
        brush[brush_groups.GROUP_KEY] = 'cluster'
    brushes[20]['is_mover'] = True
    host.state.brushes.extend(brushes)
    host.state.ensure_entity_ids()
    host.state.mark_world_changed()
    return host.state.brushes


def _same(view, brushes):
    index = view._brush_cull_index(brushes)
    fresh = view._build_brush_cull(index[0], brushes)
    assert np.array_equal(index[1], fresh[1], equal_nan=True)
    assert index[2] == fresh[2]
    assert index[3] == fresh[3]
    assert index[4] == fresh[4]
    return index


def _counted(view, monkeypatch):
    builds = []
    real = view._build_brush_cull
    monkeypatch.setattr(view, '_build_brush_cull',
                        lambda key, brushes: (builds.append(1), real(key, brushes))[1])
    return builds


def test_an_edit_of_one_brush_patches_its_row(editor, monkeypatch):   # noqa: F811
    host, view = editor
    brushes = _scene(host)
    view._brush_cull_index(brushes)
    builds = _counted(view, monkeypatch)
    rows_walked = []
    real = view._cull_row
    monkeypatch.setattr(view, '_cull_row',
                        lambda brush: (rows_walked.append(1), real(brush))[1])
    brush = brushes[5]
    brush['pos'] = [brush['pos'][0] + 250.0, 0.0, brush['pos'][2] - 40.0]
    host.state.mark_world_changed((brush,))
    index = view._brush_cull_index(brushes)
    from engine import change_detection
    if not change_detection.ORACLE:         # the oracle builds one to compare
        assert builds == [] and len(rows_walked) == 1
    monkeypatch.undo()
    _same(view, brushes)
    assert index[1][5][0] == pytest.approx(brush['pos'][0] - 32.0)


@pytest.mark.parametrize("edit", [
    lambda b: b[3].__setitem__('size', [200, 64, 10]),
    lambda b: b[3].__setitem__('hidden', True),
    lambda b: b[3].__setitem__('is_mover', True),            # becomes "always"
    lambda b: b[20].__setitem__('is_mover', False),          # stops being
    lambda b: b[3].__setitem__(brush_groups.GROUP_KEY, 'cluster'),      # joins
    lambda b: b[11].__setitem__(brush_groups.GROUP_KEY, ''),            # leaves
    lambda b: b[12].__setitem__(brush_groups.GROUP_KEY, 'another'),     # moves group
    lambda b: b[3].__setitem__('pos', ['not', 'a', 'position']),        # no bounds
])
def test_each_kind_of_edit_leaves_the_index_a_full_build_makes(editor, edit):   # noqa: F811
    host, view = editor
    brushes = _scene(host)
    view._brush_cull_index(brushes)
    touched = [b for b in brushes]
    before = [dict(b) for b in brushes]
    edit(brushes)
    changed = [b for b, was in zip(brushes, before) if b != was]
    assert changed
    host.state.mark_world_changed(tuple(changed))
    _same(view, brushes)


def test_a_group_moved_by_one_named_member_is_all_brought_up_to_date(editor):   # noqa: F811
    host, view = editor
    brushes = _scene(host)
    view._brush_cull_index(brushes)
    for brush in brushes[10:14]:                # the whole group moves...
        brush['pos'] = [brush['pos'][0] + 500.0, 0.0, brush['pos'][2]]
    host.state.mark_world_changed((brushes[10],))       # ...and one is named
    _same(view, brushes)


def test_a_real_drag_and_its_undo_leave_the_right_index(editor):   # noqa: F811
    host, view = editor
    brushes = _scene(host)
    host.set_selected_objects([])
    view._brush_cull_index(host.state.brushes)
    press(view, (0, 0)); move(view, (32, 0)); move(view, (64, 16)); release(view, (64, 16))
    _same(view, host.state.brushes)
    host.undo()
    _same(view, host.state.brushes)
    host.redo()
    _same(view, host.state.brushes)


def test_a_change_with_nothing_named_builds_it_whole(editor, monkeypatch):   # noqa: F811
    host, view = editor
    brushes = _scene(host)
    view._brush_cull_index(brushes)
    builds = _counted(view, monkeypatch)
    brushes[7]['pos'] = [999.0, 0.0, 999.0]
    host.state.mark_world_changed()             # "everything may have changed"
    view._brush_cull_index(brushes)
    assert builds == [1]
    monkeypatch.undo()
    _same(view, brushes)


def test_added_and_removed_brushes_build_it_whole(editor, monkeypatch):   # noqa: F811
    host, view = editor
    brushes = _scene(host)
    view._brush_cull_index(brushes)
    builds = _counted(view, monkeypatch)
    brushes.append(make_box(pos=(1234, 0, 0)))
    host.state.mark_world_changed((brushes[-1],))
    view._brush_cull_index(brushes)
    del brushes[2]
    host.state.mark_world_changed()
    view._brush_cull_index(brushes)
    assert builds == [1, 1]
    monkeypatch.undo()
    _same(view, brushes)


def test_many_edits_in_a_row_stay_right(editor):   # noqa: F811
    host, view = editor
    brushes = _scene(host)
    rng = np.random.default_rng(5)
    view._brush_cull_index(brushes)
    for step in range(60):
        picked = [brushes[int(i)] for i in rng.integers(0, len(brushes), int(rng.integers(1, 4)))]
        for brush in picked:
            brush['pos'] = [float(rng.integers(-800, 800)), 0.0, float(rng.integers(-800, 800))]
            if rng.random() < 0.2:
                brush[brush_groups.GROUP_KEY] = str(rng.choice(['', 'cluster', 'b']))
        host.state.mark_world_changed(tuple(picked))
        if step % 7 == 0:                       # some views repaint less often
            continue
        _same(view, brushes)
    _same(view, brushes)


def test_a_brush_swapped_into_the_list_builds_it_whole(editor, monkeypatch):   # noqa: F811
    """A streamed cell arriving replaces brushes without changing how many
    there are, and the journal may name none of them."""
    host, view = editor
    brushes = _scene(host)
    view._brush_cull_index(brushes)
    builds = _counted(view, monkeypatch)
    brushes[4] = make_box(pos=(-900, 0, -900))
    host.state.mark_world_changed((brushes[9],))        # something else is named
    view._brush_cull_index(brushes)
    assert builds and builds[0] == 1
    monkeypatch.undo()
    _same(view, brushes)


def test_a_new_brush_named_by_the_journal_builds_it_whole(editor, monkeypatch):   # noqa: F811
    host, view = editor
    brushes = _scene(host)
    view._brush_cull_index(brushes)
    builds = _counted(view, monkeypatch)
    brushes[4] = make_box(pos=(-900, 0, -900))
    host.state.mark_world_changed((brushes[4],))
    view._brush_cull_index(brushes)
    assert builds and builds[0] == 1
    monkeypatch.undo()
    _same(view, brushes)
