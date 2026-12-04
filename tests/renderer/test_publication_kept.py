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
        # The arrays themselves, taken now: *first* is a render buffer, and
        # the third publication writes into that same buffer again, so
        # reading them back through it later would compare a field with
        # itself.
        first_table, first_slots = first.entity_table, first.visible_thing_slots
        _publish(thread)                    # the other buffer's table
        third = _publish(thread)
        assert third.entity_table is first_table
        assert first_slots.tolist() == [0]
        assert third.visible_thing_slots is first_slots
        assert not first_slots.flags.writeable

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
    # Taken now: the third publication reuses *first*'s buffer.
    first_brushes, first_things = first.all_brush_slots, first.visible_thing_slots
    _publish(thread)
    made = len(calls)
    assert made >= 1
    third = _publish(thread)
    # Taken now as well: the next swap recycles (resets) *third*'s buffer.
    third_brushes, third_things = third.all_brush_slots, third.visible_thing_slots
    _publish(thread)
    assert len(calls) == made, "a still frame applied the filters again"
    assert third_brushes is first_brushes
    assert third_things is first_things
    assert len(first_brushes) < 2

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


# -- the change journal -----------------------------------------------------------------

def test_a_batch_is_recorded_as_each_of_its_objects_would_be():
    """``record_many`` merges a batch natively where none of it is pending;
    what a subscriber drains is what one ``record`` per object gives."""
    from engine.change_journal import MOVED, STATE, ChangeJournal

    class Subscriber:
        pass

    things = [object() for _ in range(6)]
    places = [(float(i), 0.0, 1.0) for i in range(6)]
    for already in ((), things[2:4]):
        one, many = ChangeJournal(), ChangeJournal()
        a, b = Subscriber(), Subscriber()
        one.subscribe(a)
        many.subscribe(b)
        for thing in already:
            one.record(thing, STATE)
            many.record(thing, STATE)
        for thing, place in zip(things, places):
            one.record(thing, MOVED, place)
        many.record_many(things, MOVED, places)
        drained_one, drained_many = one.drain(a), many.drain(b)
        assert drained_one == drained_many
        assert list(drained_one) == list(drained_many), "the same order"
        assert one.drain_positions(a) == many.drain_positions(b)


def test_entities_moving_ask_nothing_of_the_brush_tables(monkeypatch):
    """The journal names every object that changed. A table none of whose
    rows is named looks at none of them."""
    brushes = RowList([box_brush('wall', (0, 0, 0), (64, 64, 64))])
    table = rt.RenderTable()
    table.begin_frame(brushes, 1)
    monsters = [make_thing(Monster, "m%d" % i, (i, 0, 0)) for i in range(50)]
    refreshed = []
    monkeypatch.setattr(rt.RenderTable, 'refresh_transforms',
                        lambda self, rows, slots: refreshed.append(list(slots)))
    for monster in monsters:
        monster.pos = [1.0, 2.0, 3.0]
    table.begin_frame(brushes, 1)
    assert refreshed == []

    from engine.change_journal import moved
    monsters[0].pos = [4.0, 2.0, 3.0]
    moved(brushes[0])
    table.begin_frame(brushes, 1)
    assert refreshed == [[0]], "a brush named among entities is still heard"


# -- a monster turning ------------------------------------------------------------------

def test_a_turn_re_reads_the_heading_and_re_resolves_nothing(monkeypatch):
    from engine.monster_facing import face_direction
    monster = make_thing(Monster, "grunt", (0, 0, 0))
    table, rows = _synced([monster, make_thing(Light, "lamp", (0, 100, 0))])
    draw, classes = table.draw_version, table.class_version
    resolved = []
    real = EntityTable._resolve_row
    monkeypatch.setattr(EntityTable, '_resolve_row',
                        lambda self, slot, thing, **kw: (resolved.append(slot),
                                                         real(self, slot, thing, **kw))[1])
    face_direction(monster, (1.0, 0.0, 0.0))
    table.begin_frame(rows, 1)
    assert table.monster_angle[0] == pytest.approx(90.0)
    assert resolved == [], "the row was re-resolved for a turn"
    assert table.draw_version > draw and table.class_version == classes


def test_a_turn_with_another_change_re_resolves_the_row():
    from engine.change_journal import touch
    from engine.monster_facing import face_direction
    monster = make_thing(Monster, "grunt", (0, 0, 0))
    table, rows = _synced([monster])
    classes = table.class_version
    face_direction(monster, (1.0, 0.0, 0.0))
    monster.properties['dead'] = True
    touch(monster)
    table.begin_frame(rows, 1)
    assert table.monster_angle[0] == pytest.approx(90.0)
    assert table.class_version > classes


def test_a_heading_that_a_row_resolves_more_from_re_resolves_it():
    """A Portal's basis comes from its angle: its row is resolved whole."""
    from editor.things import Portal
    from engine.change_journal import FACING, touch
    portal = make_thing(Portal, "gate", (0, 0, 0))
    portal.properties.pop('rotation', None)     # its basis then comes from 'angle'
    table, rows = _synced([portal])
    before = table.portal_basis[0].copy()
    portal.properties['angle'] = 90.0
    touch(portal, FACING)
    table.begin_frame(rows, 1)
    assert not np.array_equal(table.portal_basis[0], before)


def test_many_changes_are_sorted_as_a_handful_are():
    """The table path and the loop give the same slots in the same order,
    with every kind of change and with moves that carry no position."""
    from engine.change_journal import FACING, MOVED, STATE, TURNED, VISIBILITY
    things = [make_thing(Monster, "m%d" % i, (i, 0, 0)) for i in range(40)]
    table, _rows = _synced(things)
    kinds = (MOVED, STATE, VISIBILITY, FACING, MOVED | VISIBILITY, MOVED | FACING,
             MOVED | STATE, FACING | VISIBILITY, TURNED, MOVED | TURNED, STATE | TURNED)
    changes = {id(thing): kinds[i % len(kinds)] for i, thing in enumerate(things)}
    changes[id(object())] = MOVED                       # no row
    for carried in (things, things[::3], ()):
        positions = {id(thing): (1.0, 2.0, float(i)) for i, thing in enumerate(carried)}
        loop = table._sort_changes_loop(changes, positions)
        dense = table._sort_changes_table(changes, positions)
        assert [list(part) for part in loop] == [list(part) for part in dense]


# -- emissive brushes and movers --------------------------------------------------------

def test_a_mover_that_is_not_neon_leaves_the_brush_lights_alone():
    neon = _glow('neon', (10, 20, 30))
    lift = box_brush('lift', (200, 0, 0), (64, 64, 64))
    table = rt.RenderTable()
    table.sync([neon, lift], epoch=1)
    lights = table.brush_lights()

    table.write_transforms(np.array([1]), centre=np.array([[200.0, 50.0, 0.0]]))
    assert table.brush_lights() is lights, "a brush that is no light moved"

    table.write_transforms(np.array([0]), centre=np.array([[10.0, 90.0, 30.0]]))
    moved = table.brush_lights()
    assert moved is not lights
    np.testing.assert_allclose(moved[0][0], (10.0, 90.0, 30.0))
