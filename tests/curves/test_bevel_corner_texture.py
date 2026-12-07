"""Shift+6: a Bevel takes the texture of the corner it sits in, lined up
with the walls (engine/patch_corner_tex): continuous into both walls when
their textures wrap round the corner, into the upright one when they do
not (a box's X faces lie theirs on its side). A corner of two textures, or
no corner: no change. Nothing is matched until Shift+6 is pressed."""
import math

import numpy as np
import pytest

from engine import brush_faces
from engine import patch_corner_tex as ct
from engine import patch_geometry as pg
from engine import patch_tools as pt
from tests.helpers.worlds import box_brush

pytestmark = pytest.mark.qt

TEX = 'foxhex.jpg'
SIZE = (512.0, 512.0)
CORNER = np.array([256.0, 0.0, 256.0])


def _walls(wrap=False, east_texture=TEX):
    north = box_brush('north', (0, 128, 272), (576, 256, 32), texture_tiling=True)
    east = box_brush('east', (272, 128, 0), (32, 256, 576), texture_tiling=True)
    north['textures'] = {k: TEX for k in north['textures']}
    east['textures'] = {k: east_texture for k in east['textures']}
    if wrap:
        # Turned upright and mirrored so the texture runs on round the
        # corner at the north wall's density, in step with it there.
        brush_faces.set_face_material(east, 'west', uv_angle=90.0, uv_scale=(-1.125, 0.5),
                                      uv_shift=(0.0, 0.0), uv_natural=False)
        d = _face(north, 'south').at(CORNER) - _face(east, 'west').at(CORNER)
        brush_faces.set_face_material(east, 'west', uv_shift=(float(d[0]), float(d[1])))
    return north, east


def _face(brush, key):
    return next(f for f in ct.face_maps(brush, SIZE) if f.key == key)


def _bevel():
    return pt.shape_curve('bevel', (128.0, 0.0, 128.0), (256.0, 256.0, 256.0),
                          texture='Dev/512.jpg')


def _drawn(curve):
    """The curve's texture coordinates as the shader computes them, and
    where: ``(points (rows, cols, 3), T (rows, cols, 2))``."""
    mesh = pg.tessellate(curve[pg.KEY])
    m = brush_faces.face_material(curve, pg.FACE_KEY)
    a = math.radians(m.uv_angle)
    R = np.array([[math.cos(a), -math.sin(a)], [math.sin(a), math.cos(a)]])
    T = ((mesh.uvs - 0.5) @ R.T + 0.5) * np.asarray(m.uv_scale) + np.asarray(m.uv_shift)
    pts = mesh.positions + np.asarray(curve['pos'])
    return pts.reshape(mesh.rows, mesh.cols, 3), T.reshape(mesh.rows, mesh.cols, 2)


def _gap(face, pts, T):
    """How far (in repeats, give or take whole ones) the curve's edge is
    from the wall's texture where they meet."""
    d = np.array([T[i] - face.at(pts[i]) for i in range(len(pts))])
    return float(np.abs(d - np.round(d)).max())


def test_walls_that_wrap_meet_the_bevel_at_both_ends():
    north, east = _walls(wrap=True)
    bevel = _bevel()
    assert ct.match_corner(bevel, [north, east], SIZE)
    pts, T = _drawn(bevel)
    assert brush_faces.face_material(bevel, pg.FACE_KEY).texture == TEX
    assert _gap(_face(north, 'south'), pts[:, 0], T[:, 0]) < 1e-6
    assert _gap(_face(east, 'west'), pts[:, -1], T[:, -1]) < 1e-6
    # Stretched along the curve only, by a little: its height maps as the walls'.
    scale = brush_faces.face_material(bevel, pg.FACE_KEY).uv_scale
    assert scale[1] == pytest.approx(0.5)


def test_default_box_walls_meet_the_upright_one():
    north, east = _walls()
    bevel = _bevel()
    assert ct.match_corner(bevel, [north, east], SIZE)
    pts, T = _drawn(bevel)
    assert _gap(_face(north, 'south'), pts[:, 0], T[:, 0]) < 1e-6


def test_a_corner_of_two_textures_is_left_alone():
    north, east = _walls(east_texture='Dev/128.jpg')
    bevel = _bevel()
    assert not ct.match_corner(bevel, [north, east], SIZE)
    assert pg.material_texture(bevel) == 'Dev/512.jpg'


def test_a_bevel_in_no_corner_is_left_alone():
    north, _east = _walls()
    bevel = _bevel()
    assert not ct.match_corner(bevel, [north], SIZE)


def _corner_world(host):
    north, east = _walls(wrap=True)
    box = box_brush('corner box', (192, 128, 192), (128, 256, 128))
    for b in (north, east, box):
        host.state.brushes.append(b)
    host.state.mark_world_changed((north, east, box))
    host.set_selected_objects([box])
    return host.create_curve('bevel')


def _key(host, key, text):
    from PyQt5.QtCore import QEvent, Qt
    from PyQt5.QtGui import QKeyEvent
    event = QKeyEvent(QEvent.KeyPress, key, Qt.ShiftModifier, text)
    return host.eventFilter(host.view_3d, event)


@pytest.mark.qt
def test_a_new_bevel_keeps_its_brushs_texture(main_window):
    bevel = _corner_world(main_window)
    assert pg.material_texture(bevel) == 'Dev/512.jpg'


@pytest.mark.qt
@pytest.mark.parametrize('key, text', [('Key_AsciiCircum', '^'), ('Key_6', '6')])
def test_shift_6_matches_the_corner(main_window, key, text):
    from PyQt5.QtCore import Qt
    host = main_window
    bevel = _corner_world(host)
    assert _key(host, getattr(Qt, key), text)
    assert pg.material_texture(bevel) == TEX
    host.undo()
    bevel = next(b for b in host.state.brushes if pg.is_curve(b))
    assert pg.material_texture(bevel) == 'Dev/512.jpg'


@pytest.mark.qt
def test_shift_6_out_of_a_corner_changes_nothing(main_window):
    host = main_window
    host.placement_position = lambda: [0.0, 64.0, 0.0]
    bevel = host.create_curve('bevel')
    before = pg.material_texture(bevel)
    assert not host.match_selected_curves_to_corner()
    assert pg.material_texture(bevel) == before
