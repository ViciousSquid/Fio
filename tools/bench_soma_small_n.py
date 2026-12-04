"""Where Soma's small-N loops and its NumPy paths cross.

    python tools/bench_soma_small_n.py

Boxes resting on a floor, kept awake, so each step has their contacts to
solve. For each count it times :func:`engine.physics.rigid._solve` inside
real steps, once with the Python loop and once with NumPy, and prints the
median microseconds of each and the contacts solved. The crossover
(``rigid.SOLVE_VECTOR_FROM``) belongs where the two columns cross on the
machine that matters.
"""
import os
import statistics
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))


def _world(count):
    from engine.physics.soma import Soma
    from engine.prop_entity import Prop
    from engine.spatial_grid import SpatialGrid

    grid = SpatialGrid(cell_size=512.0)
    grid.populate([{'pos': [0.0, -50.0, 0.0], 'size': [20000.0, 100.0, 20000.0],
                    'is_trigger': False}])
    world = Soma(grid)
    brushes = []
    for k in range(count):
        prop = Prop(pos=[(k % 16) * 100.0, 0.0, (k // 16) * 100.0],
                    properties={'physics_enabled': True, 'no_collision': False,
                                'rotation': [0.0, 0.0, 0.0]})
        brushes.append({'pos': [prop.pos[0], 20.0, prop.pos[2]], 'size': [40.0, 40.0, 40.0],
                        '_physics_body': True, '_physics_entity': prop})
    world.rebuild(brushes)
    world.sleep_enabled = False
    for brush in brushes:
        world.wake(brush['_physics_entity'])
    for _ in range(10):                 # down onto the floor
        world.step(world.FIXED_DT)
    return world


def measure(count, vector_from, steps=60):
    from engine.physics import rigid

    world = _world(count)
    solve, samples, contacts = rigid._solve, [], []

    def timed(bodies, rotation, body, *rest):
        start = time.perf_counter()
        out = solve(bodies, rotation, body, *rest)
        samples.append(time.perf_counter() - start)
        contacts.append(len(body))
        return out

    saved = rigid.SOLVE_VECTOR_FROM
    rigid._solve, rigid.SOLVE_VECTOR_FROM = timed, vector_from
    try:
        for _ in range(steps):
            world.step(world.FIXED_DT)
    finally:
        rigid._solve, rigid.SOLVE_VECTOR_FROM = solve, saved
    return statistics.median(samples) * 1e6, statistics.median(contacts)


def main():
    print('%8s %9s %10s %10s' % ('bodies', 'contacts', 'loop us', 'numpy us'))
    for count in (1, 2, 4, 6, 8, 12, 16, 24, 32):
        loop, contacts = measure(count, 1 << 30)
        vector, _ = measure(count, 0)
        print('%8d %9d %10.0f %10.0f' % (count, contacts, loop, vector))


if __name__ == '__main__':
    main()
