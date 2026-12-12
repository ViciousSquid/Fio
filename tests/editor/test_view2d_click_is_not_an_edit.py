"""A click in a 2D view selects; it does not edit.

A press and release on an object with no movement used to count as an edit:
the map was marked modified and the world epoch moved (which re-derives the
2D cull index, the hierarchy's key and a logic-thread row refresh) for what
was only a selection. A drag or a resize that changes something still does
all of that, once.
"""

import pytest

from tests.editor.test_view2d_component_interaction import (
    editor, make_box, move, press, release)      # noqa: F401  (fixture)

pytestmark = pytest.mark.qt


def _scene(host):
    first = make_box(pos=(0, 0, 0))
    second = make_box(pos=(300, 0, 0))
    host.state.brushes.extend([first, second])
    host.state.ensure_entity_ids()
    host.state.mark_world_changed()
    host.unsaved_changes = False
    return first, second


def test_clicking_an_object_changes_nothing_but_the_selection(editor):   # noqa: F811
    host, view = editor
    first, second = _scene(host)
    epoch = host.state.world_epoch
    undo = len(host.state.undo_stack)
    for brush, point in ((first, (0, 0)), (second, (300, 0)), (first, (0, 0))):
        press(view, point)
        release(view, point)
        assert host.state.selected_objects == [brush]
    assert host.state.world_epoch == epoch
    assert not host.unsaved_changes
    assert len(host.state.undo_stack) == undo


def test_dragging_an_object_is_still_one_edit(editor):   # noqa: F811
    host, view = editor
    first, _second = _scene(host)
    epoch = host.state.world_epoch
    undo = len(host.state.undo_stack)
    press(view, (0, 0))
    move(view, (32, 0))
    move(view, (64, 0))
    release(view, (64, 0))
    assert first['pos'][0] == pytest.approx(64.0)
    assert host.state.world_epoch != epoch
    assert host.unsaved_changes
    assert len(host.state.undo_stack) == undo + 1


def test_a_drag_that_returns_to_where_it_began_is_not_an_edit(editor):   # noqa: F811
    host, view = editor
    first, _second = _scene(host)
    epoch = host.state.world_epoch
    press(view, (0, 0))
    move(view, (4, 0))             # under a grid step: nothing moves
    release(view, (4, 0))
    assert first['pos'][0] == pytest.approx(0.0)
    assert host.state.world_epoch == epoch
    assert not host.unsaved_changes
