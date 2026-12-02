"""What dynamic bodies (physics Props) cost a tick.

    python tools/bench_physics.py [TREE] [--mode basic|advanced] [--json OUT.json]

A floor with 1500 pillars scattered over it and N physics bodies sliding
among them, never allowed to sleep, so every one pays the whole step: the
wall test on each axis, the floor query, the integration and the hand-back
to its entity. Three more rows bound the range: every body asleep (what a
world at rest costs), the same with the player in it (what a session pays
every tick: the player is tested against the bodies), and one body awake
among 4096 asleep (what touching one costs in a full world).

Two more measure what Soma's Advanced mode adds: a pile (bodies dropped
together into one small square, stacking and pressing on one another) and
overlap recovery (bodies registered in fours at one origin, parted by the
contact solver).

Reports the median step in microseconds, microseconds a body, and the cost
of a second of play: Soma Basic steps every 60 Hz tick, Soma Advanced every
other one (30 Hz), so a step of Advanced costs half as often. ``--mode``
picks Soma's mode (a tree without modes runs as it is). Run the trees to
compare interleaved (``taskset -c 3``): the numbers move with the machine,
the ratio between two trees much less.
"""
import argparse
import gc
import json
import os
import statistics
import sys
import time

DT = 1.0 / 60.0
COUNTS = (1, 4, 10, 16, 64, 100, 256, 1024, 4096)
#: The mode Soma runs in (--mode); set by main().
MODE = 'basic'


def _mode(world):
    """Put *world* in MODE where it has modes (a tree before them has none)."""
    if MODE in getattr(world, 'modes', ()):
        world.mode = MODE
    return world


def _step_dt(world):
    """One simulation step's delta: Advanced accumulates ticks into 1/30 s
    steps, so it is handed a whole step at a time."""
    return getattr(world, 'FIXED_DT', DT) if getattr(world, 'mode', 'basic') == 'advanced' else DT


def steps_per_second(world):
    return 1.0 / _step_dt(world)


def _box(pos, size, **extra):
    brush = {'pos': [float(v) for v in pos], 'size': [float(v) for v in size],
             'is_trigger': False}
    brush.update(extra)
    return brush


def level(rng):
    brushes = [_box((0, -50, 0), (20000, 100, 20000))]
    for _ in range(1500):
        brushes.append(_box((rng.uniform(-6000, 6000), 60, rng.uniform(-6000, 6000)),
                            (rng.uniform(40, 300), 120, rng.uniform(40, 300))))
    return brushes


def build(count, rng, statics):
    from engine.physics.soma import Soma
    from engine.spatial_grid import SpatialGrid
    from engine.prop_entity import Prop

    grid = SpatialGrid(cell_size=512.0)
    grid.populate(statics)
    world = _mode(Soma(grid))
    bodies = []
    for _ in range(count):
        prop = Prop(pos=[rng.uniform(-5000, 5000), 0.0, rng.uniform(-5000, 5000)],
                    properties={
                        'physics_enabled': True, 'no_collision': False,
                        'mass': 1.0, 'gravity': True, 'friction': 0.0,
                        'linear_damping': 0.0, 'rotation': [0.0, 0.0, 0.0],
                        'drop_angular_velocity': [0.0, 0.0, 0.0]})
        x, y, z = prop.pos
        bodies.append({'pos': [x, y + 20.0, z], 'size': [40.0, 40.0, 40.0],
                       '_physics_body': True, '_physics_entity': prop})
    world.rebuild(bodies)
    return world, [b['_physics_entity'] for b in bodies]


def _player():
    import glm
    from engine.player import Player

    player = Player(9000.0, 9000.0)
    player.pos = glm.vec3(9000.0, 50.0, 9000.0)
    player.velocity = glm.vec3(0.0, 0.0, 0.0)
    return player


def _median_step(world, steps, warm, player=None):
    dt = _step_dt(world)
    for _ in range(warm):
        world.step(dt, player)
    samples = []
    gc.collect()
    gc.disable()
    try:
        for _ in range(steps):
            start = time.perf_counter()
            world.step(dt, player)
            samples.append(time.perf_counter() - start)
    finally:
        gc.enable()
    return statistics.median(samples) * 1e6


def run():
    import random

    rows = []
    for count in COUNTS:
        rng = random.Random(7)
        world, props = build(count, rng, level(rng))
        world.sleep_enabled = False
        for prop in props:
            world.wake(prop, [rng.uniform(-200, 200), 0.0, rng.uniform(-200, 200)])
        steps = 400 if count <= 256 else 60
        micros = _median_step(world, steps, 10)
        rows.append({'scenario': 'awake', 'bodies': count, 'awake': count,
                     'step_us': micros, 'body_us': micros / count})

    rng = random.Random(7)
    world, props = build(4096, rng, level(rng))
    world.step(DT)
    micros = _median_step(world, 400, 10)
    rows.append({'scenario': 'asleep', 'bodies': 4096, 'awake': 0,
                 'step_us': micros, 'body_us': micros / 4096})
    micros = _median_step(world, 400, 10, _player())
    rows.append({'scenario': 'asleep+player', 'bodies': 4096, 'awake': 0,
                 'step_us': micros, 'body_us': micros / 4096})
    world.sleep_enabled = False
    world.wake(props[0], [150.0, 0.0, 90.0])
    micros = _median_step(world, 400, 10)
    rows.append({'scenario': 'one-awake', 'bodies': 4096, 'awake': 1,
                 'step_us': micros, 'body_us': micros})
    rows.append(_pile(100))
    rows.append(_recovery(100))
    for row in rows:
        row['second_us'] = row['step_us'] * steps_per_second(world)
    return rows


def _boxes(world, places, size=40.0):
    from engine.prop_entity import Prop
    bodies = []
    for x, y, z in places:
        prop = Prop(pos=[x, y, z], properties={
            'physics_enabled': True, 'no_collision': False, 'mass': 1.0,
            'friction': 0.55, 'linear_damping': 0.08,
            'rotation': [0.0, 0.0, 0.0], 'drop_angular_velocity': [0.0, 0.0, 0.0]})
        bodies.append({'pos': [x, y + size * 0.5, z], 'size': [size] * 3,
                       '_physics_body': True, '_physics_entity': prop})
    world.rebuild(bodies)
    return [b['_physics_entity'] for b in bodies]


def _flat_world():
    from engine.physics.soma import Soma
    from engine.spatial_grid import SpatialGrid
    grid = SpatialGrid(cell_size=512.0)
    grid.populate([_box((0, -50, 0), (4000, 100, 4000))])
    return _mode(Soma(grid))


def _pile(count):
    """*count* boxes dropped together into a 200-unit square: the median
    step over the second and a half they take to come down and settle."""
    import random
    rng = random.Random(3)
    world = _flat_world()
    _boxes(world, [(rng.uniform(-100, 100), 60.0 + 45.0 * k, rng.uniform(-100, 100))
                   for k in range(count)])
    steps = int(round(1.5 * steps_per_second(world)))
    micros = _median_step(world, steps, 0)
    return {'scenario': 'pile', 'bodies': count, 'awake': count,
            'step_us': micros, 'body_us': micros / count}


def _recovery(count):
    """*count* boxes registered in fours at one origin each: the median step
    of the first half second, while they are parted (Basic leaves them)."""
    world = _flat_world()
    places = []
    for k in range(count // 4):
        x, z = (k % 10) * 200.0 - 900.0, (k // 10) * 200.0 - 900.0
        places += [(x, 0.0, z)] * 4
    _boxes(world, places)
    steps = int(round(0.5 * steps_per_second(world)))
    micros = _median_step(world, steps, 0)
    return {'scenario': 'recovery', 'bodies': count, 'awake': count,
            'step_us': micros, 'body_us': micros / count}


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument('tree', nargs='?', default=os.path.join(
        os.path.dirname(os.path.abspath(__file__)), os.pardir))
    parser.add_argument('--mode', choices=('basic', 'advanced'), default='basic')
    parser.add_argument('--json')
    args = parser.parse_args()
    sys.path.insert(0, os.path.abspath(args.tree))
    global MODE
    MODE = args.mode

    rows = run()
    print('%-14s %7s %7s %12s %10s %14s' % ('scenario', 'bodies', 'awake',
                                            'step (us)', 'us/body', 'per second (us)'))
    for row in rows:
        print('%-14s %7d %7d %12.1f %10.2f %14.0f' % (
            row['scenario'], row['bodies'], row['awake'], row['step_us'],
            row['body_us'], row['second_us']))
    if args.json:
        with open(args.json, 'w') as handle:
            json.dump(rows, handle, indent=2)


if __name__ == '__main__':
    main()
