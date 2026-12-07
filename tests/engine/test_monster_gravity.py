"""Monsters in gravity volumes (engine.monster_gravity).

A walker falls along its volume's down and stands on whatever is floor for
it, walks in that floor plane, drifts in zero-g; a flyer keeps its hover
along its up; a change of gravity is followed; with no volume nothing new
runs at all. Built on the production LogicThread, spatial grid, gravity
runtime and MonsterAI, as tests/monster_ai does.
"""

import glm
import numpy as np
import pytest

pytest.importorskip("PyQt5", reason="editor.things (Monster) needs PyQt5")

from editor.editor_state import EditorState  # noqa: E402
from editor.things import Monster  # noqa: E402
from engine import monster_gravity  # noqa: E402
from engine.gravity_frame import frame_for  # noqa: E402
from engine.gravity_volumes import GravityVolumes  # noqa: E402
from engine.logic_thread import LogicThread  # noqa: E402
from engine.monster_ai import MonsterAI  # noqa: E402
from engine.player import Player  # noqa: E402
from engine.spatial_grid import SpatialGrid  # noqa: E402
from engine.threaded_game_state import ThreadedGameState  # noqa: E402
from tests.helpers.worlds import box_brush, make_thing  # noqa: E402

pytestmark = pytest.mark.qt

TICK = 1.0 / 30.0
#: A 1536-wide, 768-high room; the volume fills it.
FLOOR_TOP, CEILING = 0.0, 768.0
EAST = 768.0
HALF = 96.0                 # half a 192-high sprite


def _room(direction='down', strength=1.0, volume=True):
    brushes = [
        box_brush("Floor", (0, -16, 0), (1600, 32, 1600)),
        box_brush("Ceiling", (0, CEILING + 16, 0), (1600, 32, 1600)),
        box_brush("WallE", (EAST + 16, CEILING / 2, 0), (32, CEILING, 1600)),
        box_brush("WallW", (-EAST - 16, CEILING / 2, 0), (32, CEILING, 1600)),
        box_brush("WallN", (0, CEILING / 2, EAST + 16), (1600, CEILING, 32)),
        box_brush("WallS", (0, CEILING / 2, -EAST - 16), (1600, CEILING, 32)),
    ]
    if volume:
        brushes.append(box_brush(
            "Chamber", (0, CEILING / 2, 0), (2 * EAST, CEILING, 2 * EAST),
            is_gravity_volume=True, gravity_direction=direction,
            gravity_strength=strength, gravity_blend_time=0.0))
    return brushes


@pytest.fixture
def world(request):
    made = []

    def build(brushes, monsters, player_pos=(0.0, 50.0, -700.0)):
        state = EditorState()
        state.brushes = list(brushes)
        state.things = list(monsters)
        logic = LogicThread(ThreadedGameState(), state)
        logic.player_runtime.player = Player(0.0, 0.0)
        logic.player_runtime.player.pos = glm.vec3(*player_pos)
        logic.player_runtime.player_health = 100
        logic.world_runtime.build_entity_caches()
        ai = MonsterAI(logic)
        logic.monster_ai = ai
        grid = SpatialGrid()
        grid.populate(state.brushes)
        ai.set_spatial_grid(grid)
        logic.session_runtime.spatial_grid = grid
        logic.gravity_runtime.update(0.0, grid)
        made.append(logic)
        return ai, logic, grid

    request.addfinalizer(lambda: [logic.stop() for logic in made])
    return build


def _monster(name, pos, **props):
    props.setdefault("awake", True)
    props.setdefault("monster_type", "human")
    props.setdefault("sprite_height", 2 * HALF)
    props.setdefault("health", 100)
    props.setdefault("non_hostile", True)
    return make_thing(Monster, name, pos, **props)


def _run(ai, logic, grid, seconds):
    for _ in range(int(round(seconds / TICK))):
        logic.gravity_runtime.update(TICK, grid)
        ai.update(TICK)


def test_a_walker_under_up_gravity_ends_on_the_ceiling(world):
    walker = _monster("Walker", (0, FLOOR_TOP + HALF, 300))
    ai, logic, grid = world(_room('up'), [walker])
    _run(ai, logic, grid, 2.0)
    assert walker.pos[1] == pytest.approx(CEILING - HALF, abs=1.0)
    assert walker.properties.get('_sprite_up') == 1           # -Y: upside down
    row = ai.table.row_of[id(walker)]
    assert ai.table.g_active[row]


def test_an_east_walker_stands_on_the_east_wall_and_walks_it_toward_the_player(world):
    walker = _monster("Walker", (0, 300, 0), non_hostile=False)
    player_at = (EAST - 50.0, 100.0, -500.0)
    ai, logic, grid = world(_room('east'), [walker], player_pos=player_at)
    # The player stands on the same wall, under the same gravity.
    logic.player_runtime.player.gravity_frame = frame_for((1.0, 0.0, 0.0))
    _run(ai, logic, grid, 2.5)
    assert walker.pos[0] == pytest.approx(EAST - HALF, abs=1.0)
    start = (float(walker.pos[1]), float(walker.pos[2]))
    _run(ai, logic, grid, 1.0)
    # Still on the wall; closer to the player across it (y and z), never
    # off it along x.
    assert walker.pos[0] == pytest.approx(EAST - HALF, abs=1.0)
    before = (start[0] - player_at[1]) ** 2 + (start[1] - player_at[2]) ** 2
    after = ((float(walker.pos[1]) - player_at[1]) ** 2
             + (float(walker.pos[2]) - player_at[2]) ** 2)
    assert after < before - 100.0 ** 2


def test_a_walker_holds_off_a_player_under_other_gravity(world):
    walker = _monster("Walker", (0, 300, 0), non_hostile=False)
    ai, logic, grid = world(_room('east'), [walker], player_pos=(0.0, 50.0, -400.0))
    _run(ai, logic, grid, 2.5)
    held = tuple(float(v) for v in walker.pos)
    _run(ai, logic, grid, 1.0)
    assert tuple(float(v) for v in walker.pos) == pytest.approx(held, abs=1e-3)


def test_a_flyer_keeps_its_hover_along_its_up(world):
    flyer = _monster("Flyer", (0, 400, 0), monster_type="flying", non_hostile=False)
    ai, logic, grid = world(_room('up'), [flyer], player_pos=(0.0, CEILING - 50.0, 200.0))
    _run(ai, logic, grid, 3.0)
    # It did not fall to the ceiling: it closed on a hover "above" the
    # player along its up (-y here), i.e. below the player in the world.
    assert float(flyer.pos[1]) < CEILING - 50.0 - 40.0
    assert flyer.properties.get('_sprite_up') == 1


def test_zero_g_drifts_and_slows(world):
    walker = _monster("Walker", (0, 300, 0))
    ai, logic, grid = world(_room('down', strength=0.0), [walker])
    _run(ai, logic, grid, TICK)
    row = ai.table.row_of[id(walker)]
    ai.table.g_vel[row] = (100.0, 0.0, 0.0)
    _run(ai, logic, grid, 1.0)
    assert float(walker.pos[1]) == pytest.approx(300.0, abs=1e-3)   # no fall
    assert 50.0 < float(walker.pos[0]) < 100.0                      # drifted
    assert 0.0 < float(ai.table.g_vel[row, 0]) < 100.0              # slowing


def test_set_gravity_makes_walkers_fall_the_other_way(world):
    walker = _monster("Walker", (0, FLOOR_TOP + HALF, 300))
    brushes = _room('down', strength=1.5)
    ai, logic, grid = world(brushes, [walker])
    _run(ai, logic, grid, 1.0)
    assert walker.pos[1] == pytest.approx(FLOOR_TOP + HALF, abs=1.0)
    chamber = next(b for b in brushes if b.get('is_gravity_volume'))
    assert logic.gravity_runtime.handle_input(chamber, 'SetGravity', 'up')
    _run(ai, logic, grid, 2.0)
    assert walker.pos[1] == pytest.approx(CEILING - HALF, abs=1.0)
    assert logic.gravity_runtime.handle_input(chamber, 'Disable')
    _run(ai, logic, grid, 3.0)
    # The world's gravity again: back to the floor, the AI's own path, the
    # sprite upright.
    assert walker.pos[1] == pytest.approx(FLOOR_TOP + HALF, abs=1.0)
    assert '_sprite_up' not in walker.properties
    assert not ai.table.g_active[ai.table.row_of[id(walker)]]


def test_a_standing_walker_does_not_look_again(world, monkeypatch):
    walker = _monster("Walker", (0, FLOOR_TOP + HALF, 300))
    ai, logic, grid = world(_room('up'), [walker])
    _run(ai, logic, grid, 2.0)
    calls = {'ground': 0, 'smallest': 0, 'many': 0}
    real_ground = ai.gravity._ground
    real_smallest = ai.gravity._smallest

    def ground(*a, **k):
        calls['ground'] += 1
        return real_ground(*a, **k)

    def smallest(*a, **k):
        calls['smallest'] += 1
        return real_smallest(*a, **k)

    monkeypatch.setattr(ai.gravity, '_ground', ground)
    monkeypatch.setattr(ai.gravity, '_smallest', smallest)
    monkeypatch.setattr(GravityVolumes, 'gravity_many',
                        lambda *a, **k: calls.__setitem__('many', calls['many'] + 1))
    _run(ai, logic, grid, 0.5)
    assert calls == {'ground': 0, 'smallest': 0, 'many': 0}


def test_no_volume_costs_nothing(world, monkeypatch):
    walker = _monster("Walker", (0, FLOOR_TOP + HALF, 300))
    ai, logic, grid = world(_room(volume=False), [walker])
    assert not logic.gravity_runtime.active
    touched = []
    for name in ('select', 'update_row', 'fall'):
        monkeypatch.setattr(monster_gravity.MonsterGravity, name,
                            lambda *a, _n=name, **k: touched.append(_n))
    _run(ai, logic, grid, 1.0)
    assert touched == []
    assert walker.pos[1] == pytest.approx(FLOOR_TOP + HALF, abs=1.0)
    assert '_sprite_up' not in walker.properties


def test_a_falling_walkers_velocity_survives_a_save(world):
    walker = _monster("Walker", (0, FLOOR_TOP + HALF, 300))
    ai, logic, grid = world(_room('up'), [walker])
    _run(ai, logic, grid, 0.3)                      # on its way up
    saved = ai.gravity.saved_velocity(walker)
    assert saved is not None and saved[1] > 0.0
    ai.monster_states.setdefault(id(walker), {})['gravity_vel'] = saved
    ai.gravity.reset()                              # as a restore does
    row = ai.table.row_of[id(walker)]
    assert not ai.table.g_active[row] and ai.table.g_vel[row, 1] == 0.0
    _run(ai, logic, grid, TICK)
    assert ai.table.g_active[row]
    assert float(ai.table.g_vel[row, 1]) >= saved[1]   # took it up, still falling


def test_a_walker_closes_on_a_named_target_on_its_own_wall(world):
    """A ``settarget`` target on the walker's wall is reachable, whatever
    gravity the player (not its target) stands under."""
    from editor.things import PathNode
    goal_at = (EAST - 50.0, 100.0, -500.0)
    goal = make_thing(PathNode, "Goal", goal_at)
    walker = _monster("Walker", (0, 300, 0), non_hostile=False, target_name="Goal")
    # The player stands upright elsewhere (no gravity frame).
    ai, logic, grid = world(_room('east'), [walker, goal])
    _run(ai, logic, grid, 2.5)
    assert walker.pos[0] == pytest.approx(EAST - HALF, abs=1.0)
    start = (float(walker.pos[1]), float(walker.pos[2]))
    _run(ai, logic, grid, 1.0)
    before = (start[0] - goal_at[1]) ** 2 + (start[1] - goal_at[2]) ** 2
    after = ((float(walker.pos[1]) - goal_at[1]) ** 2
             + (float(walker.pos[2]) - goal_at[2]) ** 2)
    assert after < before - 100.0 ** 2


def test_stop_stands_a_turned_sprite_upright(world):
    walker = _monster("Walker", (0, FLOOR_TOP + HALF, 300))
    ai, logic, grid = world(_room('up'), [walker])
    _run(ai, logic, grid, 2.0)
    assert walker.properties.get('_sprite_up') == 1
    ai.forget_monsters()
    assert '_sprite_up' not in walker.properties


def test_a_restore_out_of_the_volume_stands_the_sprite_upright(world):
    walker = _monster("Walker", (0, FLOOR_TOP + HALF, 300))
    ai, logic, grid = world(_room('up'), [walker])
    _run(ai, logic, grid, 2.0)
    assert walker.properties.get('_sprite_up') == 1
    # As a quickload does: the saved position (outside every volume) is put
    # back, the live runtime key kept, then the rows reset.
    walker.pos = [3000.0, FLOOR_TOP + HALF, 3000.0]
    ai.gravity.reset()
    _run(ai, logic, grid, TICK)
    assert '_sprite_up' not in walker.properties


def test_an_overlap_goes_to_the_volume_a_fresh_lookup_picks(world):
    """Two volumes of one size overlap; the earlier wins a tie. A monster
    that came in through the later one and walks into the overlap is under
    the earlier one, as a monster placed there afresh would be."""
    brushes = _room(volume=False) + [
        box_brush("First", (-200.0, CEILING / 2, 0), (800.0, CEILING, 1536.0),
                  is_gravity_volume=True, gravity_direction='up',
                  gravity_strength=1.0, gravity_blend_time=0.0),
        box_brush("Second", (200.0, CEILING / 2, 0), (800.0, CEILING, 1536.0),
                  is_gravity_volume=True, gravity_direction='east',
                  gravity_strength=1.0, gravity_blend_time=0.0),
    ]
    flyer = _monster("Flyer", (400.0, 300.0, 0.0), monster_type="flying",
                     awake=False, triggered=True)
    ai, logic, grid = world(brushes, [flyer], player_pos=(5000.0, 50.0, 5000.0))
    _run(ai, logic, grid, TICK)
    row = ai.table.row_of[id(flyer)]
    assert ai.table.g_axis[row] == 5                # east: up is -x
    flyer.pos = [0.0, 300.0, 0.0]                   # into the overlap
    _run(ai, logic, grid, TICK)
    fresh = ai.gravity._smallest(np.array([[0.0, 300.0, 0.0]]))[0]
    assert ai.table.g_volume[row] == fresh
    assert ai.table.g_axis[row] == 1                # up: up is -y


def test_a_landing_that_drifts_off_its_ledge_falls_on(world):
    """A walker landing with drift still on it, carried past the ledge's
    edge that tick, is not taken to stand where nothing was looked for."""
    ledge = box_brush("Ledge", (0.0, 100.0, 0.0), (200.0, 200.0, 200.0))
    walker = _monster("Walker", (0.0, 200.0 + HALF, 0.0))
    ai, logic, grid = world(_room('down', strength=1.5) + [ledge], [walker],
                            player_pos=(5000.0, 50.0, 5000.0))
    _run(ai, logic, grid, 0.5)
    row = ai.table.row_of[id(walker)]
    assert ai.table.g_active[row]
    walker.pos = [95.0, 200.0 + HALF + 3.0, 0.0]
    ai.table.g_vel[row] = (600.0, -300.0, 0.0)
    ai.table.g_floor[row] = np.nan
    _run(ai, logic, grid, TICK)
    assert float(walker.pos[0]) > 100.0             # past the edge
    _run(ai, logic, grid, 1.5)
    assert float(walker.pos[1]) == pytest.approx(FLOOR_TOP + HALF, abs=1.0)


def test_a_detour_along_an_east_walkers_wall_is_found(world):
    """A node displaced only in world y lies along an east walker's floor
    (its wall): the detour search looks in the plane the patrol follows."""
    from editor.things import PathNode
    walker = _monster("Walker", (0, 300, 0))
    node = make_thing(PathNode, "Aside", (EAST - HALF, 600.0, 0.0))
    ai, logic, grid = world(_room('east'), [walker, node],
                            player_pos=(5000.0, 50.0, 5000.0))
    _run(ai, logic, grid, 2.5)
    assert walker.pos[0] == pytest.approx(EAST - HALF, abs=1.0)
    row = ai.table.row_of[id(walker)]
    ai.gravity.current = row
    try:
        found = ai._find_nearby_detour_node(glm.vec3(*walker.pos), "Elsewhere", "human")
    finally:
        ai.gravity.current = None
    assert found == "Aside"


def _portal_room(strength, crate=False, floor_top=0.0):
    """A floor, a wall at z = -8 with portal A (x 0) and B (x 600) in it,
    both facing +z; the floor half held by a down volume of *strength*."""
    brushes = [
        box_brush("Floor", (0, floor_top - 16.0, 0), (4000, 32, 4000)),
        box_brush("host", (0.0, 300.0, -8.0), (4000.0, 600.0, 16.0)),
        box_brush("Chamber", (0, 300, 500), (4000, 600, 1000),
                  is_gravity_volume=True, gravity_direction='down',
                  gravity_strength=strength, gravity_blend_time=0.0),
    ]
    if crate:
        # In front of A, inside its aperture's bounds.
        brushes.append(box_brush("crate", (0.0, 64.0, 45.0), (64.0, 128.0, 30.0)))
    return brushes


def _portal_walk(world, strength, crate=False, floor_top=0.0,
                 player_pos=(600.0, 0.0, 300.0)):
    from editor.things import Portal
    from engine.portal_sight import PortalSight
    a = make_thing(Portal, "A", (0.0, 128.0, 0.0), portal_target="B")
    b = make_thing(Portal, "B", (600.0, 128.0, 0.0), portal_target="A")
    walker = _monster("Walker", (0.0, floor_top + HALF, 260.0), non_hostile=False)
    ai, logic, grid = world(_portal_room(strength, crate, floor_top), [walker],
                            player_pos=player_pos)
    sight = PortalSight()
    sight.rebuild([(a, b)])
    ai._portal_sight = sight
    _run(ai, logic, grid, 5.0)
    row = ai.table.row_of[id(walker)]
    return walker, ai.table.g_active[row]


@pytest.mark.parametrize("strength", [0.5, 1.0])
def test_a_walker_under_gravity_walks_through_a_portal_in_its_wall(world, strength):
    """A walker held by a volume (at full strength and not) takes the way
    through the portal in the wall it stands in, as one outside does."""
    walker, under_gravity = _portal_walk(world, strength)
    assert bool(under_gravity) is (strength != 1.0)
    assert float(walker.pos[0]) == pytest.approx(600.0, abs=50.0)    # out of B
    assert float(walker.pos[2]) > 0.0


def test_a_crate_in_front_of_a_portal_still_blocks_a_walker_under_gravity(world):
    walker, under_gravity = _portal_walk(world, 0.5, crate=True)
    assert under_gravity
    assert float(walker.pos[0]) == pytest.approx(0.0, abs=1.0)
    assert float(walker.pos[2]) >= 60.0 + 100.0 - 1.0     # held at the crate


def test_a_walker_too_high_to_go_through_a_portal_finds_its_wall_solid(world):
    """On a floor at y 124 a 192-high walker's middle reaches past the top
    of the default aperture where a crossing is taken through it (the same
    point the open mouth is tested at), so the wall the portal stands in
    stays solid: chasing a target straight behind it, it does not walk
    through the wall."""
    walker, under_gravity = _portal_walk(world, 0.5, floor_top=124.0,
                                         player_pos=(0.0, 124.0, -400.0))
    assert under_gravity
    assert float(walker.pos[0]) == pytest.approx(0.0, abs=1.0)       # not carried
    assert float(walker.pos[2]) > 0.0                                # wall held


class _DepthSight:
    """A portal sight with one pair that only records the mouth test asked."""
    count = 1

    def __init__(self):
        self.asked = []

    def mouths(self, point, depth):
        self.asked.append((point, depth))
        return []


def _mouth_depth(world, direction, pos):
    walker = _monster("Walker", pos)
    ai, logic, grid = world(_room(direction), [walker],
                            player_pos=(5000.0, 50.0, 5000.0))
    _run(ai, logic, grid, 0.5)
    row = ai.table.row_of[id(walker)]
    sight = _DepthSight()
    ai._portal_sight = sight
    x, y, z = (float(v) for v in walker.pos)
    ai.gravity._blocked(row, x, y, z)
    (point, depth), = sight.asked
    t = ai.table
    half = float(t.sprite_height[row]) * 0.5
    bottom = -half + (0.0 if t.flying[row] else monster_gravity.STEP)
    lo, hi = ai.gravity._box(row, (x, y, z), bottom, half - 0.5)
    return point, depth, lo, hi


def test_a_sideways_walkers_portal_mouth_reaches_its_whole_body(world):
    """An east walker lies along a floor; the portal point is raised along
    world up, off its middle. The mouth test must reach every part of its
    body from that point, or a walker lying across a floor portal finds the
    host floor solid and never goes through."""
    point, depth, lo, hi = _mouth_depth(world, 'east', (0, 300, 0))
    for i in range(3):
        assert point[i] - depth <= lo[i] + 1e-6 and hi[i] <= point[i] + depth + 1e-6
    assert depth > max((hi[i] - lo[i]) * 0.5 for i in range(3))


def test_an_upright_walkers_portal_mouth_depth_is_unchanged(world):
    point, depth, lo, hi = _mouth_depth(world, 'down', (0, 300, 0))
    assert depth == pytest.approx(max((hi[i] - lo[i]) * 0.5 for i in range(3)))
