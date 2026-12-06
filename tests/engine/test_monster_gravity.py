"""Monsters in gravity volumes (engine.monster_gravity).

A walker falls along its volume's down and stands on whatever is floor for
it, walks in that floor plane, drifts in zero-g; a flyer keeps its hover
along its up; a change of gravity is followed; with no volume nothing new
runs at all. Built on the production LogicThread, spatial grid, gravity
runtime and MonsterAI, as tests/monster_ai does.
"""

import glm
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
