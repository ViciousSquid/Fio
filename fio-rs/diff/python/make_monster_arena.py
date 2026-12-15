"""Write the monster arena maps the crowd tests and fixtures use.

    python fio-rs/diff/python/make_monster_arena.py

Each map is a sealed room with several teams of awake monsters, one block
per team on a ring, every team in sight of the others: they fight (each
monster targets the nearest living enemy, team before player) until one
team is left. The player starts in a closed box beside the arena, out of
sight and out of reach, so the fight is the monsters' alone. Nothing here
is random: ids, names and positions follow from the arguments, so the maps
are byte-identical every time they are written.

Writes ``fio-rs/diff/maps/Monster_Arena_<teams>x<per_team>.json``.
"""
import json
import math
import os

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.normpath(os.path.join(HERE, '..', 'maps'))

TEAMS = ('red', 'blue', 'green', 'yellow', 'orange', 'purple', 'cyan', 'white')

#: (teams, monsters per team): the trace fixture's map (Python runs it too),
#: and the larger arenas the Rust crowd tests run.
ARENAS = ((4, 12), (4, 64), (8, 64), (8, 128))

FACES = ('north', 'south', 'east', 'west', 'top', 'down')


def brush(n, pos, size):
    """An axis-aligned box brush (``pos`` is its centre)."""
    return {
        'pos': list(pos), 'size': list(size),
        'textures': {f: 'Dev/512.jpg' for f in FACES},
        'is_trigger': False, 'lock': True,
        'id': 'a0000000-0000-4000-8000-%012d' % n,
    }


def room(first_id, centre, inner, height, wall=64):
    """Floor (top at y = 0), ceiling and four walls around an inner
    ``inner`` x ``inner`` space."""
    cx, cz = centre
    span = inner + 2 * wall
    half = inner / 2 + wall / 2
    parts = [
        ((cx, -wall / 2, cz), (span, wall, span)),            # floor
        ((cx, height + wall / 2, cz), (span, wall, span)),    # ceiling
        ((cx + half, height / 2, cz), (wall, height, span)),  # east
        ((cx - half, height / 2, cz), (wall, height, span)),  # west
        ((cx, height / 2, cz + half), (span, height, wall)),  # south
        ((cx, height / 2, cz - half), (span, height, wall)),  # north
    ]
    return [brush(first_id + i, p, s) for i, (p, s) in enumerate(parts)]


def monster(i, team, pos, angle):
    return {
        'type': 'monster', 'pos': list(pos),
        'properties': {
            'type': 'monster', 'name': 'Arena_%s_%d' % (team, i),
            'id': 'b0000000-0000-4000-8000-%012d' % i,
            'monster_type': 'human', 'health': 40, 'damage': 10,
            'triggered': False, 'wake_on_sight': False, 'awake': True,
            'sprite_width': 128, 'sprite_height': 192, 'sight': 1024,
            'non_hostile': False, 'monster_id': i, 'patrol': False,
            'variant': 'variant1', 'io_enabled': True, 'angle': angle,
            'team': team,
        },
        'io_connections': [],
    }


def arena(teams, per_team, height=512):
    cols = max(1, math.ceil(math.sqrt(per_team)))
    spacing = 72.0
    block = (cols - 1) * spacing
    # Blocks on a ring with room between neighbours; the room around it.
    radius = max(400.0, teams * (block + 160.0) / (2 * math.pi))
    inner = max(1280.0, math.ceil((2 * radius + block + 320.0) / 64.0) * 64.0)
    brushes = room(0, (0, 0), inner, height)
    # The player's box, beside the arena and sealed from it.
    box_x = inner / 2 + 1200
    brushes += room(10, (box_x, 0), 384, 256)
    things = [{
        'type': 'playerstart', 'pos': [box_x, 64, 0],
        'properties': {'type': 'playerstart', 'name': 'PlayerStart_1', 'angle': 0,
                       'id': 'c0000000-0000-4000-8000-000000000001',
                       'io_enabled': True, 'primary': True, 'creation_index': 0},
        'io_connections': [],
    }]
    n = 0
    for t in range(teams):
        a = 2 * math.pi * t / teams
        # Block centre on the ring, facing the middle.
        bx, bz = radius * math.cos(a), radius * math.sin(a)
        facing = round(math.degrees(math.atan2(-bz, -bx)) % 360.0, 3)
        for k in range(per_team):
            r, c = divmod(k, cols)
            x = bx + (c - (cols - 1) / 2) * spacing
            z = bz + (r - (cols - 1) / 2) * spacing
            things.append(monster(n, TEAMS[t], (round(x, 3), 96, round(z, 3)), facing))
            n += 1
    return {'version': 5, 'brushes': brushes, 'things': things,
            'created': '2026-12-15T00:00:00'}


def main():
    os.makedirs(OUT, exist_ok=True)
    for teams, per_team in ARENAS:
        path = os.path.join(OUT, 'Monster_Arena_%dx%d.json' % (teams, per_team))
        with open(path, 'w', encoding='utf-8', newline='\n') as f:
            json.dump(arena(teams, per_team), f, indent=1)
            f.write('\n')
        print(path)


if __name__ == '__main__':
    main()
