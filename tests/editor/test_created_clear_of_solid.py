"""Anything made from a 2D view's right-click menu is never created inside
solid geometry: it is pushed the shortest way out (editor/placement.py)."""

import pytest

from editor.placement import POINT_HALF, clear_of_solid, thing_half_extents

# The menu test imports PyQt5, so the headless tier leaves this module out:
# the Qt tier runs all of it (tests/test_suite_integrity.py).
pytestmark = pytest.mark.qt


def box(pos, size, **extra):
    brush = {'pos': list(pos), 'size': list(size)}
    brush.update(extra)
    return brush


FLOOR = box((0, -32, 0), (4096, 64, 4096))             # top at y = 0
HALF = (POINT_HALF, POINT_HALF, POINT_HALF)


def test_a_thing_in_open_space_stays_put():
    assert clear_of_solid((10, 40, 20), HALF, [FLOOR]) == [10.0, 40.0, 20.0]


def test_a_thing_in_the_floor_is_lifted_onto_it():
    assert clear_of_solid((0, -20, 0), HALF, [FLOOR]) == pytest.approx([0, POINT_HALF, 0])


def test_a_thing_in_a_wall_takes_the_shortest_way_out():
    wall = box((100, 128, 0), (16, 256, 512))          # x 92..108
    pos = clear_of_solid((96, 64, 0), HALF, [FLOOR, wall])
    assert pos == pytest.approx([92 - POINT_HALF, 64, 0])
    pos = clear_of_solid((106, 64, 0), HALF, [FLOOR, wall])
    assert pos == pytest.approx([108 + POINT_HALF, 64, 0])


def test_the_unseen_axis_wins_a_tie_so_it_stays_under_the_cursor():
    pillar = box((0, 64, 0), (64, 128, 64))            # x, z -32..32
    # In the front view (x, y shown) the way out is along z ...
    assert clear_of_solid((0, 64, 0), HALF, [pillar], depth_axis=2)[2] == pytest.approx(
        32 + POINT_HALF)
    # ... in the side view (z, y shown) along x.
    assert clear_of_solid((0, 64, 0), HALF, [pillar], depth_axis=0)[0] == pytest.approx(
        32 + POINT_HALF)


def test_never_pushed_down_under_the_floor():
    slab = box((0, 4, 0), (4096, 8, 4096))             # y 0..8
    assert clear_of_solid((0, 1, 0), HALF, [slab])[1] == pytest.approx(8 + POINT_HALF)


def test_a_stack_is_climbed_past_every_box():
    lower = box((0, 32, 0), (4096, 64, 4096))          # y 0..64
    upper = box((0, 80, 0), (4096, 32, 4096))          # y 64..96
    assert clear_of_solid((0, 40, 0), HALF, [lower, upper])[1] == pytest.approx(
        96 + POINT_HALF)


def test_touching_a_surface_is_not_inside_it():
    assert clear_of_solid((0, POINT_HALF, 0), HALF, [FLOOR]) == pytest.approx(
        [0, POINT_HALF, 0])


def test_non_solid_brushes_do_not_count():
    trigger = box((0, 64, 0), (256, 256, 256), is_trigger=True)
    assert clear_of_solid((0, 64, 0), HALF, [trigger]) == [0.0, 64.0, 0.0]


class _Terrain:
    def get_height_at_safe(self, x, z):
        return 50.0


def test_under_the_terrain_is_lifted_above_it():
    assert clear_of_solid((0, 10, 0), HALF, [], terrain=_Terrain())[1] == pytest.approx(
        50 + POINT_HALF)


def test_sizes_used():
    from editor.things import Light, Monster, PlayerStart, Portal
    from engine.constants import PLAYER_HULL_SIZE
    assert thing_half_extents(Light(pos=[0, 0, 0])) == HALF
    assert thing_half_extents(PlayerStart(pos=[0, 0, 0])) == tuple(
        s / 2 for s in PLAYER_HULL_SIZE)
    monster = Monster(pos=[0, 0, 0])
    w, h = monster.properties['sprite_width'], monster.properties['sprite_height']
    assert thing_half_extents(monster) == (w / 2, h / 2, w / 2)
    assert thing_half_extents(Portal(pos=[0, 0, 0])) == (64.0, 128.0, 64.0)


# -- through the menu ----------------------------------------------------------

@pytest.mark.qt
@pytest.mark.parametrize('label', ['Light', 'Monster', 'Speaker', 'PlayerStart',
                                   'Prop Physics'])
@pytest.mark.parametrize('view_name', ['view_top', 'view_front', 'view_side'])
def test_right_click_never_creates_inside_a_brush(main_window, monkeypatch,
                                                 view_name, label):
    pytest.importorskip('PyQt5')
    from PyQt5.QtCore import QPoint
    from PyQt5.QtGui import QContextMenuEvent
    from PyQt5.QtWidgets import QMenu

    from editor.placement import _overlaps, _solid_boxes

    def choose(menu, *args):
        return next(a for a in menu.actions() if a.text() == label)

    monkeypatch.setattr(QMenu, 'exec_', choose)
    main_window.state.clear_scene()
    view = getattr(main_window, view_name)
    click = QPoint(80, 80)
    where = view.snap_to_grid(view.screen_to_world(click))
    ax_map = {'x': 0, 'y': 1, 'z': 2}
    a1, a2 = (ax_map[a] for a in view.get_axes())
    centre = [0.0, 40.0, 0.0]
    centre[a1], centre[a2] = where.x(), where.y()
    # A big solid block round wherever the thing would go, and a floor.
    block = box(centre, (192, 320, 192))
    main_window.state.brushes.extend([box((0, -32, 0), (8192, 64, 8192)), block])

    view.contextMenuEvent(QContextMenuEvent(QContextMenuEvent.Mouse, click))

    thing, = main_window.state.things
    half = thing_half_extents(thing)
    for solid in _solid_boxes(main_window.state.brushes):
        assert not _overlaps(thing.pos, half, solid), (label, view_name, thing.pos)
    # Pushed out, not off somewhere: the nearest way out of the block.
    assert max(abs(p - c) for p, c in zip(thing.pos, centre)) <= 320
