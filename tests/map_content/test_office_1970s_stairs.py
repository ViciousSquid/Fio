"""Every staircase in the 1970s office building can be climbed: a player
walked at its foot with the engine's own physics reaches its top step."""

import collections
import json
import os
import re

import pytest

pytest.importorskip("PyQt5", reason="loads the map into the real editor state")

import glm                                                  # noqa: E402

from editor.editor_state import EditorState                # noqa: E402
from engine.player import Player                           # noqa: E402
from engine.spatial_grid import SpatialGrid                # noqa: E402

pytestmark = pytest.mark.qt

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
MAP = os.path.join(ROOT, 'maps', 'Office_1970s.json')
#: A flight's treads: ``<flight>_Step``, ``<flight>_Step_1`` ...
STEP = re.compile(r'(.+?)_Step(?:_\d+)?$')
TICK = 1.0 / 60.0


@pytest.fixture(scope='module')
def world():
    with open(MAP) as handle:
        data = json.load(handle)
    state = EditorState()
    state.load_from_data(data, save_undo=False)
    grid = SpatialGrid()
    grid.populate(state.brushes)
    flights = collections.defaultdict(list)
    for brush in data['brushes']:
        match = STEP.match(brush.get('name', ''))
        if match and 'Stair' in match.group(1):
            flights[match.group(1)].append(brush)
    return state.brushes, grid, dict(flights)


def _top(brush):
    return brush['pos'][1] + brush['size'][1] / 2.0


def test_the_building_has_its_stairs(world):
    assert len(world[2]) >= 3


def test_every_flight_can_be_climbed(world):
    brushes, grid, flights = world
    stuck = []
    for name, steps in sorted(flights.items()):
        steps = sorted(steps, key=_top)
        low, high = steps[0], steps[-1]
        up = glm.normalize(glm.vec3(high['pos'][0] - low['pos'][0], 0.0, high['pos'][2] - low['pos'][2]))
        floor = _top(low) - 16.0
        start = glm.vec3(low['pos'][0], floor, low['pos'][2]) - up * 45.0

        def walk(move, ticks):
            player = Player(start.x, start.z)
            player.pos = glm.vec3(start.x, floor + 1.0, start.z)
            player.velocity = glm.vec3(0.0)
            best = player.pos.y
            for _ in range(ticks):
                player.update(TICK, move, False, False, brushes, spatial_grid=grid, gravity=-800.0)
                best = max(best, player.pos.y)
            return player, best

        # The move input is the player's own (it faces yaw 0): take the
        # one of the eight that heads up the flight.
        moves = [glm.vec3(a, 0.0, b) for a, b in (
            (up.x, up.z), (-up.x, -up.z), (up.x, -up.z), (-up.x, up.z),
            (up.z, up.x), (-up.z, -up.x), (up.z, -up.x), (-up.z, up.x))]
        move = max(moves, key=lambda m: glm.dot(walk(m, 15)[0].pos - start, up))
        player, best = walk(move, 60 * 8)
        # The player's position is its middle, half its height above its feet.
        if best - player.stand_height / 2.0 < _top(high) - 0.5:
            stuck.append('%s: feet reached %.1f of %.1f' % (
                name, best - player.stand_height / 2.0, _top(high)))
    assert not stuck, stuck
