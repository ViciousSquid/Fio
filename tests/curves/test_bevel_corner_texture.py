"""A Bevel made in a corner takes the corner's texture, lined up with the
walls (engine/patch_corner_tex): continuous into both walls when their
textures wrap round the corner, into the upright one when they do not
(a box's X faces lie theirs on its side). A corner of two textures, a
curve whose texture was authored, or PatchCornerAutoTex off: no change."""
import math

import numpy as np
import pytest

from engine import brush_faces
from engine import patch_corner_tex as ct
from engine import patch_geometry as pg
from engine import patch_tools as pt
from tests.helpers.worlds import box_brush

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
    assert ct.auto_texture(bevel, [north, east], SIZE)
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
    assert ct.auto_texture(bevel, [north, east], SIZE)
    pts, T = _drawn(bevel)
    assert _gap(_face(north, 'south'), pts[:, 0], T[:, 0]) < 1e-6


def test_a_corner_of_two_textures_is_left_alone():
    north, east = _walls(east_texture='Dev/128.jpg')
    bevel = _bevel()
    assert not ct.auto_texture(bevel, [north, east], SIZE)
    assert pg.material_texture(bevel) == 'Dev/512.jpg'


def test_a_bevel_in_no_corner_is_left_alone():
    north, _east = _walls()
    bevel = _bevel()
    assert not ct.auto_texture(bevel, [north], SIZE)


def test_an_authored_texture_is_never_changed():
    north, east = _walls(wrap=True)
    bevel = _bevel()
    brush_faces.set_face_material(bevel, pg.FACE_KEY, texture='Dev/128.jpg')
    assert bevel[pg.KEY][pg.TEX_AUTHORED] is True
    assert not ct.auto_texture(bevel, [north, east], SIZE)
    assert pg.material_texture(bevel) == 'Dev/128.jpg'


def test_the_corner_texturing_itself_is_not_authoring():
    north, east = _walls(wrap=True)
    bevel = _bevel()
    assert ct.auto_texture(bevel, [north, east], SIZE)
    assert not bevel[pg.KEY].get(pg.TEX_AUTHORED)


def test_authored_survives_sanitising_and_is_only_saved_when_set():
    bevel = _bevel()
    assert pg.TEX_AUTHORED not in bevel[pg.KEY]
    authored = dict(bevel[pg.KEY], tex_authored=True)
    assert pg.sanitise_patch(authored)[pg.TEX_AUTHORED] is True


@pytest.mark.qt
@pytest.mark.parametrize('enabled', [True, False])
def test_the_editors_bevel_takes_the_corner_texture(main_window, enabled):
    host = main_window
    if not host.config.has_section('Editor'):
        host.config.add_section('Editor')
    host.config.set('Editor', 'PatchCornerAutoTex', str(enabled))
    north, east = _walls(wrap=True)
    box = box_brush('corner box', (192, 128, 192), (128, 256, 128))
    for b in (north, east, box):
        host.state.brushes.append(b)
    host.state.mark_world_changed((north, east, box))
    host.set_selected_objects([box])
    bevel = host.create_curve('bevel')
    texture = pg.material_texture(bevel)
    assert texture == (TEX if enabled else 'Dev/512.jpg')
