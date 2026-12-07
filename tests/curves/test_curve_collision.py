"""A solid curve collides as a rough triangle mesh of its surface, filed
like a Prop's Mesh collision: never as its bounds or its hull. An arch's
opening stays open; a curve with Collision off collides with nothing."""
import glm
import numpy as np
import pytest

from editor.editor_state import EditorState
from engine import patch_geometry as pg
from engine import patch_tools as pt
from engine.constants import is_solid_world_brush
from engine.logic_thread import LogicThread
from engine.player import Player, _gather
from engine.spatial_grid import SpatialGrid
from engine.threaded_game_state import ThreadedGameState

pytestmark = pytest.mark.qt


def _arch(solid=True):
    # 256 wide (x), 64 deep (z), 256 tall: the arch's legs at x = +-128.
    curve = pt.shape_curve('arch', np.array([-128.0, 0.0, -32.0]),
                           np.array([128.0, 256.0, 32.0]), 'x.png', [8, 8], 3, 3)
    pg.set_solid(curve, solid)
    return curve


def _floor_patch():
    curve = pt.shape_curve('mesh', np.array([-200.0, -16.0, -200.0]),
                           np.array([200.0, 0.0, 200.0]), 'x.png', [8, 8], 3, 3)
    pg.set_solid(curve, True)
    return curve


def _runtime(*curves):
    state = EditorState()
    state.brushes = list(curves)
    state.things = []
    return LogicThread(ThreadedGameState(), state).collision_runtime


def _player(x, y, z=0.0):
    player = Player(x, z)
    player.pos = glm.vec3(x, y, z)
    player.velocity = glm.vec3(0.0, -10.0, 0.0)
    player.on_ground = False
    player.ground_object = None
    return player


def test_a_solid_curve_gets_a_rough_mesh_proxy_and_its_brush_is_not_solid():
    arch = _arch()
    proxies = _runtime(arch).build_curve_collision_brushes()
    assert len(proxies) == 1
    proxy = proxies[0]
    assert proxy['_collision_mode'] == 'mesh' and proxy['_model_collision']
    assert proxy['_curve_collision'] is arch and 'geometry' not in proxy
    verts = proxy['_mesh_arrays'][1]
    # Rough: at most 4 subdivisions a section, whatever the curve is drawn at.
    sections = ((arch['patch']['width'] - 1) // 2) * ((arch['patch']['height'] - 1) // 2)
    assert len(verts) <= sections * 4 * 4 * 2
    # On the surface: every collision vertex lies on the drawn mesh's patch.
    assert not is_solid_world_brush(arch)


def test_a_curve_with_collision_off_has_no_proxy():
    assert _runtime(_arch(solid=False)).build_curve_collision_brushes() == []


def test_the_curve_brush_is_not_filed_in_the_grid_but_its_proxy_is():
    arch = _arch()
    runtime = _runtime(arch)
    runtime._curve_collision_brushes = runtime.build_curve_collision_brushes()
    grid = SpatialGrid(cell_size=512.0)
    grid.populate(runtime.world_collision_brushes())
    solid = grid._all_solid
    assert arch not in solid
    assert runtime._curve_collision_brushes[0] in solid


def test_the_player_stands_on_a_patch_mesh_floor():
    floor = _floor_patch()
    proxy = _runtime(floor).build_curve_collision_brushes()[0]
    player = _player(0.0, 40.0)
    aabb, meshes, shapes = _gather([proxy], [])
    assert meshes == [proxy] and not aabb
    player._resolve_mesh_capsule(meshes, shapes)
    assert player.on_ground
    assert player.pos.y == pytest.approx(50.0, abs=1.0)


def test_the_arch_opening_is_open():
    """Under the arch's crown, between its legs, nothing is in reach: the
    old hull filled the opening."""
    arch = _arch()
    proxy = _runtime(arch).build_curve_collision_brushes()[0]
    player = _player(0.0, 60.0)
    player.velocity = glm.vec3(0.0, 0.0, 0.0)
    before = glm.vec3(player.pos)
    _aabb, meshes, shapes = _gather([proxy], [])
    player._resolve_mesh_capsule(meshes, shapes)
    assert player.pos == before
    assert not player.on_ground


def test_hitscan_passes_through_the_opening_and_hits_the_surface():
    from engine.logic_combat import LogicCombat
    arch = _arch()
    proxy = _runtime(arch).build_curve_collision_brushes()[0]
    origin, down = glm.vec3(0.0, 400.0, 0.0), glm.vec3(0.0, -1.0, 0.0)
    # Straight down through the crown: stops on the arch's top, not its box.
    top = LogicCombat._ray_mesh(proxy, origin, down, 1000.0)
    assert 400.0 - top == pytest.approx(256.0, abs=4.0)
    # Along the opening at head height: nothing in the way.
    through = LogicCombat._ray_mesh(proxy, glm.vec3(0.0, 60.0, -500.0),
                                    glm.vec3(0.0, 0.0, 1.0), 1000.0)
    assert through == float('inf')
    # A shot into a leg hits it.
    leg = LogicCombat._ray_mesh(proxy, glm.vec3(-500.0, 60.0, 0.0),
                                glm.vec3(1.0, 0.0, 0.0), 1000.0)
    assert 500.0 - leg == pytest.approx(128.0, abs=4.0)


def test_showcollision_draws_curve_meshes():
    from engine.overlay_geometry import MESH_COLOUR, collision_wireframes
    proxy = _runtime(_arch()).build_curve_collision_brushes()[0]
    lines, runs = collision_wireframes([proxy])
    assert len(runs) == 1 and runs[0][2] == MESH_COLOUR
    assert runs[0][1] == len(proxy['_mesh_triangles']) * 6


def test_a_straight_direction_collides_as_one_panel():
    # A cylinder runs straight along its height: one panel tall, however
    # finely it is cut around.
    cyl = pt.shape_curve('cylinder', np.array([0.0, 0.0, 0.0]), np.array([64.0, 128.0, 64.0]))
    verts, _n = pg.collision_triangles(cyl)
    heights = np.unique(np.round(verts[..., 1], 6))
    assert len(heights) == 2
    # A sphere curves both ways: more than one panel each way.
    ball = pt.shape_curve('sphere', np.array([0.0, 0.0, 0.0]), np.array([64.0, 64.0, 64.0]))
    verts, _n = pg.collision_triangles(ball)
    assert len(np.unique(np.round(verts[..., 1], 6))) > 2


def test_a_bevel_collides_as_four_panels_one_tall():
    bevel = pt.shape_curve('bevel', np.array([192.0, 0.0, 192.0]), np.array([256.0, 128.0, 256.0]))
    verts, _n = pg.collision_triangles(bevel)
    assert len(verts) == 2 * pg.COLLISION_SUBDIVISIONS     # 4 panels, 8 triangles
    # Every collision corner lies on the surface's own ends or curve.
    np.testing.assert_allclose(verts[..., 1].min(), 0.0, atol=1e-6)
    np.testing.assert_allclose(verts[..., 1].max(), 128.0, atol=1e-6)
