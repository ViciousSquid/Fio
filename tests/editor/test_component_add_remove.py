"""Adding and removing a brush's corners, and moving components with the
gizmo -- the same codepaths every brush is edited with, a model's collision
pieces (clip brushes) included.

* Delete in a component mode takes the selected corners out: the brush is
  the hull of the corners left, one undo step; one that would be left flat
  is kept and nothing is recorded.
* Ctrl+press in Vertex mode on an edge, away from its corners, pulls a new
  corner out of it: dragged outward it becomes a corner of the hull; let go
  where it was pressed, it adds nothing.
* In a component mode the 3D gizmo sits on the selected components and its
  Move handles move them as a mouse drag on them does, one undo step.
"""

import numpy as np
import pytest

pytest.importorskip("PyQt5", reason="Qt is not available in this environment")

from PyQt5.QtCore import QPointF, Qt  # noqa: E402

from editor import component_edit as ce  # noqa: E402
from editor import transform_gizmo as tg  # noqa: E402
from engine import brush_faces as bf  # noqa: E402
from tests.editor.test_view2d_component_interaction import (  # noqa: E402
    make_box, move, press, release, undo_depth)
from tests.editor.test_view_gizmo import _aim, _arrow_point, _drag, _screen_dir  # noqa: E402

pytestmark = pytest.mark.qt


@pytest.fixture
def editor(main_window):
    host = main_window
    host.set_tool_mode('select')
    view = host.view_top
    view.resize(800, 600)
    view.zoom_factor = 1.0
    view.pan_offset = QPointF(0.0, 0.0)
    view.grid_size = 16
    view.snap_to_grid_enabled = True
    return host, view


def _box(host, **extra):
    brush = make_box(**extra)
    host.state.brushes[:] = [brush]
    host.set_selected_objects([brush])
    return brush


def _corner(brush, x, y, z):
    points = ce.brush_points(brush)
    index = int(np.argmin(np.linalg.norm(points - np.array([x, y, z]), axis=1)))
    return ce.ComponentRef(brush, ce.MODE_VERTEX, (index,), position=points[index])


def _has(brush, point):
    return any(np.allclose(p, point, atol=1e-4) for p in ce.brush_points(brush))


# -- remove ----------------------------------------------------------------------

def test_delete_takes_the_selected_corner_out_in_one_undo_step(editor):
    host, _view = editor
    brush = _box(host)
    host.set_component_mode(ce.MODE_VERTEX)
    host.components.set_selection([_corner(brush, 32, 32, 32)])
    depth = undo_depth(host)
    assert host.delete_selected_corners()
    live = host.state.brushes[0]
    assert len(ce.brush_points(live)) == 7
    assert not _has(live, (32, 32, 32))
    assert undo_depth(host) == depth + 1
    assert host.components.selection == []
    host.undo()
    assert len(ce.brush_points(host.state.brushes[0])) == 8


def test_a_brush_that_would_be_left_flat_is_kept(editor):
    host, _view = editor
    brush = _box(host)
    host.set_component_mode(ce.MODE_VERTEX)
    # The whole top: what is left is the bottom, a plane.
    host.components.set_selection([_corner(brush, x, 32, z)
                                   for x in (-32, 32) for z in (-32, 32)])
    depth = undo_depth(host)
    assert host.delete_selected_corners()           # handled, and refused
    assert len(ce.brush_points(brush)) == 8
    assert undo_depth(host) == depth


def test_delete_without_corners_selected_is_left_to_object_delete(editor):
    host, _view = editor
    _box(host)
    assert not host.delete_selected_corners()       # Object mode
    host.set_component_mode(ce.MODE_VERTEX)
    assert not host.delete_selected_corners()       # nothing selected


def test_a_collision_piece_loses_a_corner_and_stays_a_clip_brush(editor):
    host, _view = editor
    brush = _box(host, textures={tag: 'clip.jpg' for tag in bf.FACE_TAGS},
                 collision_of='desk-1')
    host.set_component_mode(ce.MODE_VERTEX)
    host.components.set_selection([_corner(brush, -32, -32, -32)])
    assert host.delete_selected_corners()
    live = host.state.brushes[0]
    assert len(ce.brush_points(live)) == 7
    assert bf.is_clip(live) and live['collision_of'] == 'desk-1'


# -- add -------------------------------------------------------------------------

def test_ctrl_dragging_an_edge_pulls_out_a_new_corner(editor):
    host, view = editor
    brush = _box(host)
    host.set_component_mode(ce.MODE_VERTEX)
    depth = undo_depth(host)
    press(view, (32, 0), modifiers=Qt.ControlModifier)     # the east edge, between corners
    assert host.components.drag is not None
    assert host.components.drag.label == 'add vertex'
    move(view, (64, 0), modifiers=Qt.ControlModifier)
    release(view, (64, 0), modifiers=Qt.ControlModifier)
    points = ce.brush_points(brush)
    assert len(points) == 9                 # 8 corners and the new one
    assert any(abs(p[0] - 64) < 1e-6 and abs(p[2]) < 1e-6 for p in points)
    assert undo_depth(host) == depth + 1
    # The new corner is what is selected now.
    [ref] = host.components.selection
    assert ref.kind == ce.MODE_VERTEX and abs(ref.position[0] - 64) < 1e-6


def test_a_ctrl_click_on_an_edge_that_does_not_move_adds_nothing(editor):
    host, view = editor
    brush = _box(host)
    host.set_component_mode(ce.MODE_VERTEX)
    depth = undo_depth(host)
    press(view, (32, 0), modifiers=Qt.ControlModifier)
    release(view, (32, 0), modifiers=Qt.ControlModifier)
    assert len(ce.brush_points(brush)) == 8
    assert undo_depth(host) == depth


def test_closest_on_edge_in_a_view_and_along_a_ray():
    brush = make_box()
    points = ce.brush_points(brush)
    i = next(k for k, p in enumerate(points) if np.allclose(p, (32, 32, -32)))
    j = next(k for k, p in enumerate(points) if np.allclose(p, (32, 32, 32)))
    edge = ce.ComponentRef(brush, ce.MODE_EDGE, (i, j), position=(points[i] + points[j]) / 2)
    assert np.allclose(ce.closest_on_edge(edge, (40, 8), axes=(0, 2)), (32, 32, 8))
    assert np.allclose(ce.closest_on_edge(edge, (40, 99), axes=(0, 2)), (32, 32, 32))
    # A ray straight down through (32, _, 10) meets the edge at z = 10.
    assert np.allclose(ce.closest_on_edge_to_ray(edge, (32, 500, 10), (0, -1, 0)),
                       (32, 32, 10))


# -- the gizmo on components -----------------------------------------------------

def _gizmo_on_corner(host):
    brush = make_box(size=(128, 128, 128))
    host.state.brushes[:] = [brush]
    host.set_selected_objects([brush])
    host.grid_size_spinbox.setValue(16)
    view = host.view_3d
    _aim(view)
    view.gizmo.set_mode(tg.ROTATE)              # components move whatever it says
    host.set_component_mode(ce.MODE_VERTEX)
    corner = _corner(brush, 64, 64, 64)
    host.components.set_selection([corner])
    return brush, view.gizmo


def test_the_gizmo_sits_on_the_selected_corner_and_moves_it(main_window):
    host = main_window
    brush, gizmo = _gizmo_on_corner(host)
    assert gizmo.active()
    assert np.allclose(gizmo.centre(), (64, 64, 64))
    assert gizmo.layout().mode == tg.MOVE
    depth = undo_depth(host)
    _drag(gizmo, _arrow_point(gizmo, 1), _screen_dir(gizmo, 1) * 60)
    assert not gizmo.dragging and host.components.drag is None
    tops = [p for p in ce.brush_points(brush) if np.allclose(p[[0, 2]], (64, 64))]
    top = max(p[1] for p in tops)
    assert top > 64 and top % 16 == 0
    assert undo_depth(host) == depth + 1
    # The selection followed the corner.
    [ref] = host.components.selection
    assert np.isclose(ref.position[1], top)
    host.undo()
    assert _has(host.state.brushes[0], (64, 64, 64))


def test_esc_puts_a_gizmo_moved_corner_back(main_window):
    host = main_window
    brush, gizmo = _gizmo_on_corner(host)
    depth = undo_depth(host)
    _drag(gizmo, _arrow_point(gizmo, 0), _screen_dir(gizmo, 0) * 60, release=False)
    assert not _has(brush, (64, 64, 64))
    gizmo.cancel()
    assert _has(brush, (64, 64, 64))
    assert host.components.drag is None
    assert undo_depth(host) == depth


def test_no_gizmo_without_selected_components(main_window):
    host = main_window
    _brush, gizmo = _gizmo_on_corner(host)
    host.components.set_selection([])
    assert not gizmo.active()
