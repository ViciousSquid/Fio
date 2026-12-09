"""Stuck monsters sidestep, and flyers find their way in 3D.

A monster whose step gets it nowhere along the way it wants -- a pillar met
head on, a beam across a flyer's line, a corner -- is stuck. After
MONSTER_SIDESTEP_AFTER such ticks it steps to one side for
MONSTER_SIDESTEP_TICKS ticks (a walker left or right, a flyer up, down, left
or right), turning to the next side when the sidestep is blocked too, then
tries its own way again; a patrol still looks for a detour PathNode at
MONSTER_STUCK_THRESHOLD. The same rule runs in the patrol, in the
per-monster chase and in the dense chase (to the bit: the crossover suite's
three-way comparison). A monster that is getting somewhere pays nothing: no
record, no extra wall test.
"""

import pytest

from editor.things import Monster
from engine.monster_constants import (MONSTER_SIDESTEP_AFTER, MONSTER_STUCK_THRESHOLD,
                                      MONSTER_SIDESTEP_TICKS, MONSTER_WALL_MARGIN)
from tests.helpers.worlds import box_brush, make_thing
from tests.monster_ai.test_chase_crossover import BATCH, _run, _world

pytestmark = pytest.mark.qt

TICK = 1.0 / 30.0
FAR_PLAYER = (100000.0, 0.0, 0.0)      # out of sight, so patrol runs


def _box_of(brush):
    (x, y, z), (sx, sy, sz) = brush["pos"], brush["size"]
    return (x - sx / 2, y - sy / 2, z - sz / 2, x + sx / 2, y + sy / 2, z + sz / 2)


def _inside(pos, brush):
    """Whether the monster's wall-test box at *pos* meets *brush*."""
    x0, y0, z0, x1, y1, z1 = _box_of(brush)
    m = MONSTER_WALL_MARGIN
    x, y, z = map(float, pos)
    return (x + m > x0 and x - m < x1 and y + 128.0 > y0 and y < y1
            and z + m > z0 and z - m < z1)


def _patrol(ai, monster, node, ticks, brush=None):
    """Tick until *monster* is within *node*'s radius; its positions."""
    radius = node.get_radius()
    path = []
    for _ in range(ticks):
        ai.update(TICK)
        pos = tuple(map(float, monster.pos))
        path.append(pos)
        if brush is not None:
            assert not _inside(pos, brush), ("walked into the obstacle", pos)
        if ai.monster_states[id(monster)].get("patrol_at_target"):
            return path
    raise AssertionError("never reached %s: at %s" % (
        node.properties["name"], tuple(map(float, monster.pos))))


def test_a_walker_meeting_a_pillar_head_on_sidesteps_and_reaches_the_far_side(
        monster_factory, path_node_factory, ai_world, flat_ground):
    # Straight along +z into the pillar: the full step and the x slide are
    # blocked, the z "slide" is no move at all. It used to stand there.
    pillar = box_brush("pillar", (0, 160, 0), (64, 320, 64))
    goal = path_node_factory("goal", (0, 96, 600), radius=64)
    walker = monster_factory("walker", (0, 96, -400), patrol=True, patrol_target="goal")
    ai, logic = ai_world(brushes=flat_ground + [pillar], things=[walker, goal],
                         player_pos=FAR_PLAYER)
    path = _patrol(ai, walker, goal, 900, brush=pillar)
    xs = [p[0] for p in path]
    assert max(abs(x) for x in xs) > 32 + MONSTER_WALL_MARGIN     # it went round
    assert path[-1][2] > 32 + MONSTER_WALL_MARGIN                 # to the far side


def test_a_flyer_under_a_low_beam_goes_over_it(
        monster_factory, path_node_factory, ai_world, flat_ground):
    # A long beam across the flyer's level line: left and right lead
    # nowhere soon, up does.
    beam = box_brush("beam", (0, 200, 0), (6000, 100, 64))        # y 150..250
    goal = path_node_factory("goal", (0, 180, 700), radius=64)
    flyer = monster_factory("flyer", (0, 180, -400), monster_type="flying",
                            patrol=True, patrol_target="goal")
    ai, logic = ai_world(brushes=flat_ground + [beam], things=[flyer, goal],
                         player_pos=FAR_PLAYER)
    path = _patrol(ai, flyer, goal, 900, brush=beam)
    assert max(p[1] for p in path) >= 250.0                       # over the top
    assert max(abs(p[0]) for p in path) < 1.0                     # not round the end


def test_a_flyer_under_a_beam_with_no_room_above_goes_under_it(
        monster_factory, path_node_factory, ai_world, flat_ground):
    # A ceiling just over the flyer: up is blocked at once, so it turns to
    # the next side, down, and passes beneath.
    beam = box_brush("beam", (0, 300, 0), (6000, 100, 64))        # y 250..350
    ceiling = box_brush("ceiling", (0, 465, 0), (6000, 70, 6000))  # y 430..500
    goal = path_node_factory("goal", (0, 100, 700), radius=64)
    flyer = monster_factory("flyer", (0, 300, -400), monster_type="flying",
                            patrol=True, patrol_target="goal")
    ai, logic = ai_world(brushes=flat_ground + [beam, ceiling], things=[flyer, goal],
                         player_pos=FAR_PLAYER)
    path = _patrol(ai, flyer, goal, 900, brush=beam)
    assert max(p[1] for p in path) <= 300.0 + 1e-3                # never rose
    passing = [p for p in path if abs(p[2]) < 32.0 + MONSTER_WALL_MARGIN]
    assert passing and all(p[1] + 128.0 <= 250.0 for p in passing)  # beneath it


def test_a_flyer_routes_via_a_path_node_around_a_wall_like_a_walker(
        monster_factory, path_node_factory, ai_world, flat_ground):
    """The walker's detour (test_stuck_and_knockback), flown: a corner of
    walls too tall to go over in time, and a detour node up in the air."""
    walls = [box_brush("wall_x", (300, 2000, 0), (64, 4000, 2000)),
             box_brush("wall_z", (0, 2000, 300), (2000, 4000, 64))]
    goal = path_node_factory("goal", (1200, 300, 1200))
    side = path_node_factory("side", (-400, 600, -400), radius=64)
    flyer = monster_factory("flyer", (150, 300, 150), monster_type="flying",
                            patrol=True, patrol_target="goal")
    ai, logic = ai_world(brushes=flat_ground + walls, things=[flyer, goal, side],
                         player_pos=FAR_PLAYER)
    took = None
    for tick in range(120):
        ai.update(TICK)
        if ai.monster_states[id(flyer)].get("detour_node"):
            took = tick
            break
    assert took is not None and ai.monster_states[id(flyer)]["detour_node"] == "side"
    assert took + 1 >= MONSTER_STUCK_THRESHOLD      # after sidestepping first
    # And it flies there, up and away from the corner.
    for _ in range(600):
        ai.update(TICK)
        if not ai.monster_states[id(flyer)].get("detour_node"):
            break
    assert not ai.monster_states[id(flyer)].get("detour_node"), "never reached the detour"
    assert float(flyer.pos[1]) > 400.0


def test_a_walker_that_progresses_has_no_stuck_record_and_no_extra_wall_tests(
        monster_factory, path_node_factory, ai_world, flat_ground):
    goal = path_node_factory("goal", (0, 96, 3000), radius=64)
    walker = monster_factory("walker", (0, 96, -400), patrol=True, patrol_target="goal")
    ai, logic = ai_world(brushes=flat_ground, things=[walker, goal], player_pos=FAR_PLAYER)
    tests = []
    real = ai._monster_overlaps_wall

    def counted(*args):
        tests.append(args)
        return real(*args)

    ai._monster_overlaps_wall = counted
    for _ in range(60):
        ai.update(TICK)
        assert "sidestep" not in ai.monster_states[id(walker)]
    assert len(tests) == 60                         # one wall test a step, as before
    assert float(walker.pos[2]) > -400.0 + 100.0


# -- The chase: the same rule in the batch and the per-monster path ---------

def _hunter(kind, pos):
    return lambda: [make_thing(Monster, "hunter", pos, monster_type=kind,
                               awake=True, health=100, damage=0)]


def test_a_chasing_walker_sidesteps_a_pillar_the_same_way_in_every_path():
    # The player straight behind a pillar: the walker meets it head on.
    pillar = box_brush("pillar", (0.0, 160.0, 300.0), (64.0, 320.0, 64.0))
    worlds, history = _run(_hunter("human", (0.0, 96.0, 760.0)), (pillar,), 360,
                           player_path=lambda t: (0.0, 0.0))
    path = [shot[0][0][0] for shot in history]
    for pos in path:
        assert not _inside(pos, pillar)
    assert max(abs(p[0]) for p in path) > 32 + MONSTER_WALL_MARGIN    # went round
    assert min(p[2] for p in path) < 300.0 - 32.0                     # got past it


def test_a_chasing_flyer_goes_over_a_beam_the_same_way_in_every_path():
    beam = box_brush("beam", (0.0, 300.0, 300.0), (6000.0, 200.0, 64.0))   # y 200..400
    worlds, history = _run(_hunter("flying", (0.0, 300.0, 760.0)), (beam,), 360,
                           player_path=lambda t: (0.0, 0.0))
    path = [shot[0][0][0] for shot in history]
    for pos in path:
        assert not _inside(pos, beam)
    assert max(p[1] for p in path) >= 400.0                           # over it
    assert min(p[2] for p in path) < 300.0 - 32.0                     # and past


def test_unblocked_chasers_cost_no_extra_wall_tests_and_keep_no_records():
    def monsters():
        # All in sight of the player at the origin, and well beyond the stop
        # distance for the whole run.
        return [make_thing(Monster, "m%d" % i, (-450.0 + 100.0 * i, 96.0, 500.0),
                           monster_type="human" if i % 2 else "flying",
                           awake=True, health=100, damage=0) for i in range(10)]
    ai, logic = _world(BATCH, monsters())
    boxes = []
    real = ai._grid.overlaps_wall_batch

    def counted(x, y, z, margin, passes=0):
        boxes.append(len(x))
        return real(x, y, z, margin, passes=passes)

    ai._grid.overlaps_wall_batch = counted
    for _ in range(20):
        ai.update(TICK)
        assert ai._chase_stuck == {}
    # One batched test a tick: the step and its two slides, per mover.
    assert boxes == [3 * 10] * 20


def test_a_sidestep_starts_after_the_named_ticks_and_lasts_the_named_ticks(
        monster_factory, path_node_factory, ai_world, flat_ground):
    pillar = box_brush("pillar", (0, 160, 0), (64, 320, 64))
    goal = path_node_factory("goal", (0, 96, 600), radius=64)
    walker = monster_factory("walker", (0, 96, -140), patrol=True, patrol_target="goal")
    ai, logic = ai_world(brushes=flat_ground + [pillar], things=[walker, goal],
                         player_pos=FAR_PLAYER)
    xs = []
    for _ in range(MONSTER_SIDESTEP_AFTER + MONSTER_SIDESTEP_TICKS + 2):
        ai.update(TICK)
        xs.append(float(walker.pos[0]))
    # Pressed against the pillar, then held, then MONSTER_SIDESTEP_TICKS
    # steps to its left (-x), then its own way again.
    first = next(i for i, x in enumerate(xs) if x != 0.0)
    assert first >= MONSTER_SIDESTEP_AFTER
    side = [xs[i] - xs[i - 1] for i in range(first, first + MONSTER_SIDESTEP_TICKS)]
    assert all(d < 0.0 for d in side)


@pytest.mark.parametrize("dense", [True, False], ids=["dense", "per-monster"])
def test_a_chaser_at_an_open_portals_wall_never_sidesteps_round_the_opening(
        ai_world, monster_factory, dense):
    """The wall an open portal stands in: the opening is the one way through
    it, taken only if the monster fits (_mouth_clear). Pressed against that
    wall, a monster does not sidestep along it round the opening
    (the mouth refuses it: PortalSight.mouths(...).refused); either it goes through or it holds."""
    from editor.things import Portal
    from engine.portal_sight import PortalSight
    wall = box_brush("host", (0.0, 400.0, 0.0), (4000.0, 800.0, 16.0))
    walker = monster_factory("Walker", (0.0, 0.0, 300.0), sprite_height=400)
    ai, _logic = ai_world(brushes=[wall], things=[walker], player_pos=(0.0, 0.0, -600.0))
    ai.DENSE_UPDATE = dense
    a = make_thing(Portal, "A", (0.0, 128.0, 0.0), portal_target="B")
    b = make_thing(Portal, "B", (3000.0, 128.0, 3000.0), portal_target="A")
    sight = PortalSight()
    sight.rebuild([(a, b)])
    ai._portal_sight = sight
    for _ in range(150):
        ai.update(TICK)
        assert ai._chase_stuck == {}
        assert abs(float(walker.pos[0])) < 1.0 or float(walker.pos[0]) > 2000.0


# -- At a portal mouth that refuses the monster: it holds, in every path ----

class _CountingSight:
    """Mixin for a real PortalSight that counts its mouth tests."""

    def _count(self, name):
        self.asked[name] = self.asked.get(name, 0) + 1

    def mouths(self, point, depth):
        self._count("mouths")
        return super().mouths(point, depth)

    def in_mouth(self, point, depth):
        self._count("in_mouth")
        return super().in_mouth(point, depth)

    def in_mouth_many(self, points, depth):
        self._count("in_mouth_many")
        return super().in_mouth_many(points, depth)

    def mouths_refused_many(self, points, depth):
        self._count("mouths_refused_many")
        return super().mouths_refused_many(points, depth)


def _sight(portal_x=0.0, height=64.0, counting=False):
    """One open pair: A in the wall at z = 0 (facing +z), its aperture
    *height* high around y 200 -- above the reach of a walker's portal
    point (its feet + PORTAL_MOUTH_RISE) on the ground, which its 128-high
    body still reaches -- and B far off."""
    from editor.things import Portal
    from engine.portal_sight import PortalSight
    a = make_thing(Portal, "A", (portal_x, 200.0, 0.0), portal_target="B",
                   height=height)
    b = make_thing(Portal, "B", (3000.0, 128.0, 3000.0), portal_target="A")
    cls = PortalSight
    if counting:
        cls = type("CountingSight", (_CountingSight, PortalSight), {})
    sight = cls()
    if counting:
        sight.asked = {}
    sight.rebuild([(a, b)])
    return sight


_PORTAL_WALL = box_brush("host", (0.0, 300.0, -8.0), (4000.0, 600.0, 16.0))


def _three_ways(sight_of, ticks, pos=(0.0, 96.0, 400.0)):
    """A walker chasing the player straight behind the portal wall, in the
    batch, the crossover and the per-monster path (each with its own sight,
    from *sight_of()*, or none), compared tick by tick; the batch path's
    positions and stuck records."""
    from tests.monster_ai.test_chase_crossover import (CROSSOVER, PER_MONSTER,
                                                       _world)
    from tests.monster_ai.test_dense_update import _snapshot
    worlds = {}
    for mode in (BATCH, CROSSOVER, PER_MONSTER):
        ai, logic = _world(mode, _hunter("human", pos)(), (_PORTAL_WALL,))
        ai._portal_sight = sight_of()
        logic.player_runtime.player.pos.z = -600.0
        worlds[mode] = (ai, logic)
    path, records = [], []
    for tick in range(ticks):
        shots = {}
        for mode, (ai, logic) in worlds.items():
            ai.update(TICK)
            shots[mode] = _snapshot(ai, logic)
        assert shots[CROSSOVER] == shots[BATCH], (tick, "crossover vs batch")
        assert shots[PER_MONSTER] == shots[BATCH], (tick, "per-monster vs batch")
        path.append(shots[BATCH][0][0][0])
        records.append([len(ai._chase_stuck) for ai, _logic in worlds.values()])
    return path, records


def test_a_walker_pressed_against_a_portal_it_cannot_fit_holds_in_every_path():
    """The way runs into A's mouth, which refuses the walker (its portal
    point is not in the aperture its body reaches): it waits there, never
    stuck, and does not slide along the wall round the opening."""
    path, records = _three_ways(_sight, 200)
    assert min(p[2] for p in path) < 8.0 + MONSTER_WALL_MARGIN + 2.0   # reached it
    assert all(p[2] > 8.0 for p in path)                                # wall held
    assert all(abs(p[0]) < 1.0 for p in path)                           # no sidestep
    assert all(r == [0, 0, 0] for r in records)                         # never stuck


@pytest.mark.parametrize("where", ["no portal", "portal elsewhere"])
def test_a_walker_against_a_plain_wall_still_sidesteps(where):
    """Away from any mouth the wall is plain: the walker is stuck there and
    sidesteps along it, as without portals, in every path."""
    sight_of = (lambda: None) if where == "no portal" else (lambda: _sight(-1500.0))
    path, records = _three_ways(sight_of, 120)
    assert all(p[2] > 8.0 for p in path)
    assert max(abs(p[0]) for p in path) > 30.0                          # went sideways
    assert any(r != [0, 0, 0] for r in records)


def test_no_extra_portal_mouth_tests_for_monsters_not_at_a_portal():
    """With a pair open but nobody near it, the batch asks no mouth test at
    all of unblocked chasers; a walker stuck at a plain wall costs the one
    batched mouth test of its blocked boxes it always did; the per-monster
    path asks the one its wall test always made, per box -- nothing for the
    hold rule."""
    def monsters():
        return [make_thing(Monster, "m%d" % i, (-450.0 + 100.0 * i, 96.0, 500.0),
                           monster_type="human" if i % 2 else "flying",
                           awake=True, health=100, damage=0) for i in range(10)]
    ai, _logic = _world(BATCH, monsters())
    ai._portal_sight = sight = _sight(-3000.0, counting=True)
    for _ in range(20):
        ai.update(TICK)
    assert sight.asked == {}

    from tests.monster_ai.test_chase_crossover import PER_MONSTER
    for mode in (BATCH, PER_MONSTER):
        ai, logic = _world(mode, _hunter("human", (0.0, 96.0, 400.0))(), (_PORTAL_WALL,))
        ai._portal_sight = sight = _sight(-1500.0, counting=True)
        logic.player_runtime.player.pos.z = -600.0
        walls = []
        real = ai._monster_overlaps_wall

        def counted(*args, real=real, walls=walls):
            walls.append(args)
            return real(*args)

        ai._monster_overlaps_wall = counted
        blocked_ticks = 0
        for _ in range(120):
            z = float(logic.world_runtime.monster_things[0].pos[2])
            ai.update(TICK)
            if z < 8.0 + MONSTER_WALL_MARGIN + 4.0:
                blocked_ticks += 1
        if mode == BATCH:
            assert set(sight.asked) <= {"mouths_refused_many", "mouths"}
            assert walls == []
            # At most one batched test a tick, and only once it was blocked.
            assert sight.asked.get("mouths_refused_many", 0) <= blocked_ticks + 1
        else:
            assert set(sight.asked) == {"mouths"}
            assert sight.asked["mouths"] == len(walls)      # one per wall test
