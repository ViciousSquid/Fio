"""What the logic thread publishes is worked out when it changes.

The render publication (``LogicRender.prepare_render_state``) hands the
renderer tables and arrays. A frame in which nothing changed must not read an
entity, gather a column or build an array to say so: each thing below is kept
by a version, and handed out as the same object until that version moves --
which is also how whoever consumes it knows it has not changed.
"""

import numpy as np
import pytest

pytest.importorskip("PyQt5", reason="the logic thread pulls in editor.things")

from editor.editor_state import EditorState             # noqa: E402
from editor.things import Light, Monster, Prop          # noqa: E402
from engine import render_table as rt                   # noqa: E402
from engine.decal_table import DecalTable               # noqa: E402
from engine.entity_table import EntityTable             # noqa: E402
from engine.logic_thread import LogicThread             # noqa: E402
from engine.row_list import RowList                     # noqa: E402
from engine.spatial import set_live_flag                # noqa: E402
from engine.threaded_game_state import ThreadedGameState  # noqa: E402
from tests.helpers.worlds import box_brush, make_thing  # noqa: E402

pytestmark = pytest.mark.qt


@pytest.fixture
def logic():
    made = []

    def _build(brushes=(), things=()):
        state = EditorState()
        state.brushes = list(brushes)
        state.things = list(things)
        thread = LogicThread(ThreadedGameState(), state)
        made.append(thread)
        return thread

    yield _build

    for thread in made:
        thread.stop()


def _publish(thread):
    """One frame; the state it published (the two buffers take turns)."""
    thread.render_runtime.prepare_render_state()
    state = thread.game_state.get_write_state()
    assert thread.game_state.request_swap() is True
    return state


# -- the entity table's versions -------------------------------------------------

def _synced(things):
    table = EntityTable()
    rows = RowList(things)
    table.begin_frame(rows, 1)
    return table, rows


def test_the_entity_versions_stand_while_nothing_changes():
    table, rows = _synced([make_thing(Monster, "a", (0, 0, 0)),
                           make_thing(Light, "lamp", (0, 100, 0))])
    versions = (table.generation, table.draw_version, table.class_version)
    for _ in range(3):
        table.begin_frame(rows, 1)
    assert (table.generation, table.draw_version, table.class_version) == versions


def test_a_move_moves_the_draw_version_and_not_the_class_version():
    monster = make_thing(Monster, "a", (0, 0, 0))
    table, rows = _synced([monster])
    draw, classes = table.draw_version, table.class_version
    monster.pos = [10.0, 0.0, 0.0]
    table.begin_frame(rows, 1)
    assert table.draw_version > draw
    assert table.class_version == classes
    assert table.pos[0].tolist() == [10.0, 0.0, 0.0]


def test_hiding_moves_both_versions():
    monster = make_thing(Monster, "a", (0, 0, 0))
    table, rows = _synced([monster])
    draw, classes = table.draw_version, table.class_version
    set_live_flag(monster, 'hidden', True)
    table.begin_frame(rows, 1)
    assert table.draw_version > draw and table.class_version > classes
    assert bool(table.hidden[0])


def test_rows_that_cannot_journal_move_the_versions_only_when_they_move():
    """A stand-in for a Thing is read every frame; the versions say whether
    what was read differs."""
    class Plain:
        def __init__(self):
            self.pos = [0.0, 0.0, 0.0]
            self.properties = {'id': 'plain'}

    plain = Plain()
    table, rows = _synced([plain])
    assert len(table._poll_slots) == 1
    draw, classes = table.draw_version, table.class_version
    table.begin_frame(rows, 1)
    assert (table.draw_version, table.class_version) == (draw, classes)
    plain.pos[0] = 5.0
    table.begin_frame(rows, 1)
    assert table.draw_version > draw and table.class_version == classes
    plain.properties['hidden'] = True
    table.begin_frame(rows, 1)
    assert table.class_version > classes


def test_the_slot_vectors_are_published_read_only():
    table, _rows = _synced([make_thing(Light, "lamp", (0, 100, 0))])
    for name in ('all_slots', 'light_slots', 'effect_slots', 'portal_slots'):
        assert not getattr(table, name).flags.writeable, name


# -- emissive brushes ---------------------------------------------------------------

def _glow(name, pos=(0, 0, 0), **props):
    return box_brush(name, pos, (16, 128, 16), shader='Glow', emissive=True, **props)


def test_brush_lights_are_the_same_object_until_a_brush_changes():
    neon = _glow('neon', (10, 20, 30))
    brushes = [box_brush('wall', (0, 0, 0), (64, 64, 64)), neon]
    table = rt.RenderTable()
    table.sync(brushes, epoch=1)

    lights = table.brush_lights()
    assert table.brush_lights() is lights

    neon['tint'] = [255, 0, 0]
    table.sync(brushes, epoch=2, dirty_objects={id(neon)})
    changed = table.brush_lights()
    assert changed is not lights
    np.testing.assert_allclose(changed[1][0], (1.0, 0.0, 0.0))
    assert table.brush_lights() is changed


def test_unchanged_brush_lights_are_not_written_into_the_light_list_again():
    neon = _glow('neon', (10, 20, 30))
    table = rt.RenderTable()
    table.sync([neon], epoch=1)
    etable = EntityTable()
    etable.sync([], epoch=1)

    etable.set_aux_lights(table.brush_lights())
    generation, slots = etable.generation, etable.light_slots
    for _ in range(3):
        etable.set_aux_lights(table.brush_lights())
    assert etable.generation == generation
    assert etable.light_slots is slots, "the light list was rebuilt for nothing"


def test_a_moved_neon_reaches_the_light_list(logic):
    neon = _glow('neon', (10, 20, 30))
    thread = logic(brushes=[neon])
    state = _publish(thread)
    etable = state.entity_table
    row = int(etable.light_slots[-1])
    np.testing.assert_allclose(etable.pos[row], (10, 20, 30))


# -- collected Props ---------------------------------------------------------------

def test_collected_props_are_left_out_by_lookup_and_kept(logic):
    lamp = make_thing(Light, "lamp", (0, 100, 0))
    taken = make_thing(Prop, "medkit", (200, 0, 0),
                       collect_enabled=True, collect_collected=True)
    thread = logic(things=[lamp, taken])
    thread.session_runtime.apply_play_mode(True)
    try:
        thread.prop_runtime.collected_ids.add(id(taken))
        first = _publish(thread)
        _publish(thread)                    # the other buffer's table
        third = _publish(thread)
        assert third.entity_table is first.entity_table
        assert first.visible_thing_slots.tolist() == [0]
        assert third.visible_thing_slots is first.visible_thing_slots
        assert not first.visible_thing_slots.flags.writeable

        thread.prop_runtime.collected_ids.discard(id(taken))
        back = _publish(thread)
        assert back.visible_thing_slots.tolist() == [0, 1]
    finally:
        thread.session_runtime.apply_play_mode(False)


def test_a_plain_set_of_collected_ids_is_still_honoured(logic):
    lamp = make_thing(Light, "lamp", (0, 100, 0))
    taken = make_thing(Prop, "medkit", (200, 0, 0), collect_enabled=True)
    thread = logic(things=[lamp, taken])
    thread.session_runtime.apply_play_mode(True)
    try:
        thread.prop_runtime.collected_ids = {id(taken)}
        assert _publish(thread).visible_thing_slots.tolist() == [0]
        thread.prop_runtime.collected_ids = set()
        assert _publish(thread).visible_thing_slots.tolist() == [0, 1]
    finally:
        thread.session_runtime.apply_play_mode(False)


def test_the_collected_set_says_when_it_changed():
    from engine.prop_runtime import CollectedIds
    ids = CollectedIds()
    ids.add(1)
    version = ids.version
    ids.add(1)
    ids.discard(2)
    assert ids.version == version, "nothing changed"
    ids.discard(1)
    assert ids.version > version and not ids


# -- the editor's filters -------------------------------------------------------------

def test_filtered_rows_are_worked_out_when_the_filters_or_rows_change(logic, monkeypatch):
    brushes = [box_brush('wall', (0, 0, -300), (64, 64, 64)),
               box_brush('pool', (200, 0, -300), (64, 64, 64), is_water=True)]
    lamp = make_thing(Light, "lamp", (0, 100, -300))
    thread = logic(brushes=brushes, things=[lamp])
    filters = thread.editor_state.view_filters
    assert filters.set_shown('world', False)

    calls = []
    real = type(filters).hidden_brush_rows

    def counted(self, *args, **kwargs):
        calls.append(1)
        return real(self, *args, **kwargs)
    monkeypatch.setattr(type(filters), 'hidden_brush_rows', counted)

    first = _publish(thread)
    _publish(thread)
    made = len(calls)
    assert made >= 1
    third = _publish(thread)
    _publish(thread)
    assert len(calls) == made, "a still frame applied the filters again"
    assert third.all_brush_slots is first.all_brush_slots
    assert third.visible_thing_slots is first.visible_thing_slots
    assert len(first.all_brush_slots) < 2

    assert filters.set_shown('world', True)
    shown = _publish(thread)
    assert len(shown.all_brush_slots) == 2


# -- decals ---------------------------------------------------------------------------

def test_the_decal_frame_is_the_same_object_until_a_decal_fades_or_is_added():
    table = DecalTable()
    assert table.frame(10.0, 30.0, 5.0) is None
    table.add((0, 0, 0), (0, 0, 1), 32.0, 8.0, 0, now=10.0)

    frame = table.frame(11.0, 30.0, 5.0)
    assert frame is not None and len(frame[0]) == 1
    assert table.frame(20.0, 30.0, 5.0) is frame, "nothing changed"
    assert not frame[0].flags.writeable

    table.add((50, 0, 0), (0, 0, 1), 32.0, 8.0, 1, now=21.0)
    two = table.frame(21.5, 30.0, 5.0)
    assert two is not frame and len(two[0]) == 2

    # The first decal fades over its last 5 seconds: every frame differs.
    fading = table.frame(36.0, 30.0, 5.0)
    assert fading is not two
    assert 0.0 < float(fading[1][0, 1]) < 1.0
    assert table.frame(37.0, 30.0, 5.0) is not fading
    # It is gone; the second stands until its own fade.
    one = table.frame(41.0, 30.0, 5.0)
    assert len(one[0]) == 1
    assert table.frame(45.0, 30.0, 5.0) is one


def test_a_cleared_table_publishes_nothing():
    table = DecalTable()
    table.add((0, 0, 0), (0, 0, 1), 32.0, 8.0, 0, now=1.0)
    assert table.frame(2.0, 30.0, 5.0) is not None
    table.clear()
    assert table.frame(3.0, 30.0, 5.0) is None


# -- the light stream -------------------------------------------------------------------

def test_two_tables_taking_turns_do_not_gather_the_lights_every_frame():
    """The two render buffers' tables alternate: each keeps its candidates."""
    from engine.renderer.core.light_stream import LightStream
    lamps = [make_thing(Light, "l%d" % i, pos=(i * 100.0, 0.0, 0.0)) for i in range(6)]
    tables = []
    for _ in range(2):
        table = EntityTable()
        table.sync(lamps, epoch=1)
        tables.append(table)
    stream = LightStream(clock=lambda: 0.0)
    lit = []
    for frame in range(8):
        table = tables[frame % 2]
        lit.append(stream.select(table, table.light_slots, (0.0, 0.0, 0.0)).tolist())
    assert stream.gathers == 2, "once per table"
    assert all(rows == lit[0] for rows in lit)
