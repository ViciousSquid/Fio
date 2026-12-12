"""Emit player-movement and collision-grid fixtures for fio-physics.

Run from the Python Fio repository root:

    pytest fio-rs/diff/python/test_emit_physics_fixtures.py -q

Writes ``fio-rs/diff/fixtures/physics/<map>.json`` for a few shipped maps
(no terrain, no models, so nothing the Rust crate defers is exercised).
Each fixture holds:

* ``brushes`` -- the map's brushes in their canonical saved form
  (``EditorState.load_from_data`` then ``get_level_data``). The simulation
  below runs on deep copies of exactly these, and the Rust side builds its
  ``World`` from the same records, so neither side re-derives an input;
* ``start`` -- the PlayerStart as Play spawns it (``qt_game_view``: angle
  ``np.radians(90 - authored) + np.pi``, centre at the start's position);
* ``runs`` -- with the spatial grid and without it (the no-grid fallback),
  600 ticks at 60 Hz of scripted input (held forward, a turn, strafes,
  jumps, a crouch), each tick's input as the player received it and its
  state after: ``pos``, ``velocity`` (the float32 components as Python reads
  them), ``angle``, ``on_ground``, ``ducked``, ``ground`` (brush index, -1
  none);
* ``queries`` -- the grid's answers on a lattice of points:
  ``raycast_down``, ``overlaps_wall``, ``has_line_of_sight``,
  ``get_potential_colliders`` (brush indices, in order).

``crates/fio-physics/tests/fixtures.rs`` replays the ticks and the queries
and compares them **exactly** (see the crate docs, "Precision": the Rust
player keeps every value in the precision the Python keeps it).

Floats are written by ``json`` (``repr``: shortest round-trip), so a
float32 component read as a Python float survives exactly.
"""

import copy
import json
import math
import os

import pytest

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.normpath(os.path.join(HERE, '..', 'fixtures', 'physics'))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))

MAPS = (
    'maps/Simple_Map_Test.json',
    'maps/Simple_Map_Test_Extended.json',
    'maps/Angled_Brush_Test.json',
    'maps/DevTest.json',
    'maps/Key_Test.json',
)
TICKS = 600
DT = 1.0 / 60.0


def _load(rel):
    try:
        from editor.editor_state import EditorState
    except Exception as exc:              # pragma: no cover - environment
        pytest.skip("EditorState is not importable headless: %s" % exc)
    with open(os.path.join(REPO, rel), encoding='utf-8') as handle:
        data = json.load(handle)
    state = EditorState()
    state.load_from_data(data, save_undo=False)
    saved = state.get_level_data()
    brushes = saved['brushes']
    start = None
    for thing in state.things:
        if type(thing).__name__ == 'PlayerStart':
            start = thing
            break
    if start is None:
        pytest.skip("%s has no PlayerStart" % rel)
    authored = float((getattr(start, 'properties', None) or {}).get('angle', 0.0) or 0.0)
    pos = [float(v) for v in start.pos]
    return brushes, pos, authored


def _script(tick):
    """``(move_x, move_z, jump, crouch, sprint, turn)`` for one tick: the
    trace_play.py pattern (forward after tick 4, a mouse turn after 12,
    strafe right every 90 ticks) plus jumps and a crouch."""
    move_z = 1.0 if tick > 4 else 0.0
    move_x = -1.0 if tick % 90 > 60 else 0.0
    jump = tick % 120 in (100, 101)
    crouch = 300 <= tick < 340
    sprint = 400 <= tick < 460
    turn = 3.0 * 0.002 if tick > 12 else 0.0
    return move_x, move_z, jump, crouch, sprint, turn


def _vec(v):
    return [float(v.x), float(v.y), float(v.z)]


def _run(brushes, start, angle, with_grid):
    import glm
    from engine.player import Player
    from engine.spatial_grid import SpatialGrid

    world = copy.deepcopy(brushes)
    index = {id(b): i for i, b in enumerate(world)}
    grid = None
    if with_grid:
        grid = SpatialGrid()
        grid.populate(world)
    movers = [b for b in world if b.get('is_mover')]
    doors = [b for b in world if b.get('is_door')]
    player = Player(start[0], start[2], angle, physics_enabled=True)
    player.pos.y = start[1]
    ticks = []
    for tick in range(1, TICKS + 1):
        move_x, move_z, jump, crouch, sprint, turn = _script(tick)
        player.angle -= turn
        move = glm.vec3(0)
        move.z += move_z
        move.x += move_x
        player.update(DT, move, jump, crouch, world, movers, doors, None,
                      spatial_grid=grid, sprint=sprint)
        ground = player.ground_object
        ticks.append({
            'in': [move_x, move_z, bool(jump), bool(crouch), bool(sprint), turn],
            'pos': _vec(player.pos),
            'vel': _vec(player.velocity),
            'angle': float(player.angle),
            'on_ground': bool(player.on_ground),
            'ducked': bool(player.ducked),
            'ground': index.get(id(ground), -1) if isinstance(ground, dict) else -1,
        })
    return {'grid': with_grid, 'ticks': ticks}


def _queries(brushes):
    import glm
    from engine.spatial_grid import SpatialGrid

    world = copy.deepcopy(brushes)
    index = {id(b): i for i, b in enumerate(world)}
    grid = SpatialGrid()
    grid.populate(world)
    lo_x = min(b['pos'][0] - b['size'][0] * 0.5 for b in world) - 64.0
    hi_x = max(b['pos'][0] + b['size'][0] * 0.5 for b in world) + 64.0
    lo_z = min(b['pos'][2] - b['size'][2] * 0.5 for b in world) - 64.0
    hi_z = max(b['pos'][2] + b['size'][2] * 0.5 for b in world) + 64.0
    lo_y = min(b['pos'][1] - b['size'][1] * 0.5 for b in world)
    hi_y = max(b['pos'][1] + b['size'][1] * 0.5 for b in world)
    n = 17
    xs = [lo_x + (hi_x - lo_x) * i / (n - 1) for i in range(n)]
    zs = [lo_z + (hi_z - lo_z) * i / (n - 1) for i in range(n)]
    ys = [lo_y + (hi_y - lo_y) * i / 4.0 for i in range(5)]
    down, walls, sight, colliders = [], [], [], []
    for x in xs:
        for z in zs:
            for start_y in (10000.0, ys[2]):
                down.append([x, z, start_y, grid.raycast_down(x, z, start_y)])
            for y in ys:
                walls.append([x, y, z, 16.0, bool(grid.overlaps_wall(x, y, z, 16.0))])
            lo = glm.vec3(x - 40.0, ys[1], z - 40.0)
            hi = glm.vec3(x + 40.0, ys[3], z + 40.0)
            found = grid.get_potential_colliders(lo, hi)
            colliders.append([_vec(lo), _vec(hi), [index[id(b)] for b in found]])
    for i, x in enumerate(xs):
        for j, z in enumerate(zs[::3]):
            for y in ys[1:4]:
                start = glm.vec3(x, y, z)
                end = glm.vec3(xs[-1 - i], ys[(i + j) % 5], zs[(j * 5 + i) % n])
                sight.append([_vec(start), _vec(end), bool(grid.has_line_of_sight(start, end))])
    return {'raycast_down': down, 'overlaps_wall': walls, 'line_of_sight': sight,
            'colliders': colliders}


@pytest.mark.parametrize('rel', MAPS)
def test_emit_physics_fixture(rel):
    pytest.importorskip('glm')
    if not os.path.exists(os.path.join(REPO, rel)):
        pytest.skip('%s is not shipped' % rel)
    brushes, start, authored = _load(rel)
    import numpy as np
    angle = float(np.radians(90.0 - authored) + np.pi)
    fixture = {
        'map': rel,
        'brushes': brushes,
        'start': {'pos': start, 'angle': angle},
        'dt': DT,
        'runs': [_run(brushes, start, angle, True), _run(brushes, start, angle, False)],
        'queries': _queries(brushes),
    }
    os.makedirs(OUT, exist_ok=True)
    name = os.path.splitext(os.path.basename(rel))[0] + '.json'
    with open(os.path.join(OUT, name), 'w', encoding='utf-8') as handle:
        json.dump(fixture, handle)
    # The run itself is the reference; a sanity check that it ran.
    assert all(math.isfinite(v) for t in fixture['runs'][0]['ticks'] for v in t['pos'])
