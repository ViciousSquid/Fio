"""GUI brushes are found from the render table, not by looking at brushes.

The GUI pass (``QtGameView._gui_brushes``) used to scan every published brush
for ``gui_surface.LAYOUTS_KEY``. The double-buffered render tables each hold
their own ``refs`` array, so its cache missed on every frame: every painted
frame walked every brush in Python, in every map, GUI or not (1.3 ms a frame
on a 40 000-brush map). The table now classifies a brush with layouts
(``CLASS_GUI``) when it reads the row, and keeps ``gui_slots`` with
``dynamic_slots``. These check that the slots always say what a scan would.
"""

import numpy as np

from engine import change_journal
from engine import gui_surface as gs
from engine import render_table as rt
from engine.render_table import RenderTable


def _brushes(n=12):
    return [{'id': 'b%d' % i, 'name': 'b%d' % i, 'pos': [float(i * 80), 0.0, 0.0],
             'size': [64.0, 64.0, 64.0], 'textures': {}} for i in range(n)]


def _scanned(brushes):
    return [i for i, b in enumerate(brushes) if gs.LAYOUTS_KEY in b]


def test_a_map_with_no_gui_has_no_gui_slots():
    brushes = _brushes()
    table = RenderTable()
    table.sync(brushes, 1)
    assert table.gui_slots.dtype == np.int32 and len(table.gui_slots) == 0
    assert not (table.class_bits[:table.count] & rt.CLASS_GUI).any()


def test_layouts_present_when_the_rows_are_read_are_classified():
    brushes = _brushes()
    gs.set_layout(brushes[3], 'south', gs.new_layout())
    gs.set_layout(brushes[9], 'top', gs.new_layout())
    table = RenderTable()
    table.sync(brushes, 1)
    assert table.gui_slots.tolist() == _scanned(brushes) == [3, 9]


def test_set_layout_journals_the_brush_so_its_row_is_reread():
    """The same epoch, no dirty set: only the journal says the row changed."""
    brushes = _brushes()
    table = RenderTable()
    table.sync(brushes, 1)
    gs.set_layout(brushes[5], 'south', gs.new_layout())
    table.begin_frame(brushes, 1)
    assert table.gui_slots.tolist() == _scanned(brushes) == [5]
    # A second face on the same brush changes nothing the row holds.
    gs.set_layout(brushes[5], 'north', gs.new_layout())
    table.begin_frame(brushes, 1)
    assert table.gui_slots.tolist() == [5]
    gs.set_layout(brushes[5], 'south', None)
    gs.set_layout(brushes[5], 'north', None)
    table.begin_frame(brushes, 1)
    assert table.gui_slots.tolist() == _scanned(brushes) == []


def test_an_adopting_buffer_copies_the_slots():
    brushes = _brushes()
    gs.set_layout(brushes[2], 'south', gs.new_layout())
    first = RenderTable()
    first.sync(brushes, 1)
    second = RenderTable()
    second.adopt(first)
    assert second.gui_slots.tolist() == [2]
    assert second.gui_slots is not first.gui_slots


def test_the_gui_pass_reads_the_slots_in_row_order():
    pytest = __import__('pytest')
    pytest.importorskip('PyQt5')
    from engine.qt_game_view import QtGameView
    from engine.threaded_game_state import RenderState

    def published(table):
        render_state = RenderState()
        render_state.render_table, render_state.render_refs = table, table.refs
        return render_state

    brushes = _brushes()
    for i in (7, 1, 4):
        gs.set_layout(brushes[i], 'south', gs.new_layout())
    table = RenderTable()
    table.sync(brushes, 1)
    found = QtGameView._gui_brushes(None, published(table))
    assert [id(b) for b in found] == [id(brushes[i]) for i in (1, 4, 7)]
    empty = RenderTable()
    empty.sync(_brushes(), 1)
    assert QtGameView._gui_brushes(None, published(empty)) == ()


def test_no_layout_change_records_nothing():
    """Setting a layout on a brush that already has one does not journal it."""
    brushes = _brushes(2)
    gs.set_layout(brushes[0], 'south', gs.new_layout())
    table = RenderTable()
    table.sync(brushes, 1)
    change_journal.JOURNAL.drain(table)
    gs.set_layout(brushes[0], 'north', gs.new_layout())
    pending = change_journal.JOURNAL.drain(table)
    assert not pending or id(brushes[0]) not in pending
