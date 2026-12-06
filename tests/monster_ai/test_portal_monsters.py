"""Monsters seeing, shooting and walking through open portal pairs
(engine.portal_sight, MonsterAI): the dense pass and the per-monster path
make the same shot, through the pair's two legs or -- the way through
blocked -- straight at a target in plain sight; crossing history follows
the entrance, not its index in the sight table; an entrance's mouth opens
the wall the portal stands in, never a solid standing in front of it.

A free-standing pair: A at the origin and B 600 to the east, both facing
+z. The monster stands 150 in front of A, the player 300 in front of B, so
the player's image (300 behind A) is nearer than the player: the monster
aims through the pair.
"""

import pytest

from editor.things import Portal
from engine.portal_sight import PortalSight
from tests.helpers.worlds import box_brush, make_thing

pytestmark = pytest.mark.qt

TICK = 1.0 / 30.0
B_X = 600.0
MONSTER_AT = (0.0, 0.0, 150.0)
PLAYER_AT = (B_X, 0.0, 300.0)


def _pair():
    a = make_thing(Portal, "A", (0.0, 128.0, 0.0), portal_target="B")
    b = make_thing(Portal, "B", (B_X, 128.0, 0.0), portal_target="A")
    return a, b


def _sight(pairs):
    sight = PortalSight()
    sight.rebuild(pairs)
    return sight


#: Blocks only the straight line monster -> player (x = 300).
STRAIGHT_WALL = box_brush("straight", (300.0, 150.0, 225.0), (16.0, 300.0, 350.0))
#: Blocks only the exit leg B -> player (z = 150 in front of B).
EXIT_WALL = box_brush("exit", (B_X, 150.0, 150.0), (100.0, 300.0, 16.0))


def _shoot_once(ai_world, monster_factory, walls, dense):
    monster = monster_factory("Shooter", MONSTER_AT)
    ai, logic = ai_world(brushes=walls, things=[monster], player_pos=PLAYER_AT)
    ai.DENSE_UPDATE = dense
    a, b = _pair()
    ai._portal_sight = _sight([(a, b)])
    # The shot is due on the first tick.
    ai.monster_states[id(monster)] = {
        'shoot_timer': 0.001, 'anim_timer': 0.0, 'in_sight': False,
        'vel_y': 0.0, 'investigating_sound': None}
    ai.update(TICK)
    return ai, logic, monster


@pytest.mark.parametrize("dense", [True, False], ids=["dense", "per-monster"])
def test_a_shot_through_a_clear_pair_lands_though_the_straight_line_is_walled(
        ai_world, monster_factory, dense):
    ai, logic, _monster = _shoot_once(ai_world, monster_factory, [STRAIGHT_WALL], dense)
    assert logic.damage_applied == [20]
    if dense:
        assert ai.table.portal_via[0] == 0      # it went through the pair


@pytest.mark.parametrize("dense", [True, False], ids=["dense", "per-monster"])
def test_a_blocked_exit_leg_does_not_hide_a_target_in_plain_sight(
        ai_world, monster_factory, dense):
    ai, logic, _monster = _shoot_once(ai_world, monster_factory, [EXIT_WALL], dense)
    assert logic.damage_applied == [20]
    if dense:
        # The shot went straight, and the row says so.
        assert ai.table.portal_via[0] == -1


@pytest.mark.parametrize("dense", [True, False], ids=["dense", "per-monster"])
def test_no_shot_when_both_the_pair_and_the_straight_line_are_blocked(
        ai_world, monster_factory, dense):
    _ai, logic, _monster = _shoot_once(
        ai_world, monster_factory, [STRAIGHT_WALL, EXIT_WALL], dense)
    assert logic.damage_applied == []


def test_crossing_history_follows_the_entrance_not_its_index(ai_world, monster_factory):
    """Two pairs open; the first closes and the second entrance takes its
    index. A monster that was in front of the first entrance and now stands
    just behind the second, inside its aperture, has crossed nothing."""
    monster = monster_factory("Walker", (0.0, 0.0, 20.0), non_hostile=True,
                              awake=False, wake_on_sight=True)
    ai, _logic = ai_world(things=[monster], player_pos=(5000.0, 0.0, 5000.0))
    first = make_thing(Portal, "P1", (0.0, 128.0, 0.0), portal_target="Q1")
    first_exit = make_thing(Portal, "Q1", (3000.0, 128.0, 0.0), portal_target="P1")
    # The second entrance faces -z, far from the monster's first spot and
    # just in front of its second.
    second = make_thing(Portal, "P2", (1000.0, 128.0, 60.0), portal_target="Q2",
                        rotation=[180.0, 0.0, 0.0])
    second_exit = make_thing(Portal, "Q2", (-3000.0, 128.0, 0.0), portal_target="P2")
    ai._portal_sight = _sight([(first, first_exit), (second, second_exit)])
    ai._portal_transit([monster])
    # Seen in front of P1 only (P2 is far). P1 closes: P2 is pair 0 now.
    ai._portal_sight = _sight([(second, second_exit)])
    monster.pos = [1000.0, 0.0, 70.0]               # 10 behind P2: crossed nothing
    ai._portal_transit([monster])
    assert list(monster.pos) == pytest.approx([1000.0, 0.0, 70.0])


def test_a_monster_walking_through_an_entrance_still_transits(ai_world, monster_factory):
    """The history kept by entrance carries over a rebuilt sight table (a
    carried portal moving rebuilds it every tick)."""
    monster = monster_factory("Walker", (0.0, 0.0, 20.0), non_hostile=True,
                              awake=False, wake_on_sight=True)
    ai, _logic = ai_world(things=[monster], player_pos=(5000.0, 0.0, 5000.0))
    a = make_thing(Portal, "A", (0.0, 128.0, 0.0), portal_target="B")
    b = make_thing(Portal, "B", (3000.0, 128.0, 0.0), portal_target="A")
    ai._portal_sight = _sight([(a, b)])
    ai._portal_transit([monster])
    ai._portal_sight = _sight([(a, b)])             # rebuilt, same pair
    monster.pos = [0.0, 0.0, -10.0]
    ai._portal_transit([monster])
    assert float(monster.pos[0]) == pytest.approx(3000.0, abs=1.0)
    assert float(monster.pos[2]) > 0.0              # out in front of B


def test_the_straight_shot_is_unchanged_without_portals(ai_world, monster_factory):
    """No pair open: the dense shot is the straight one, as ever."""
    monster = monster_factory("Shooter", MONSTER_AT)
    ai, logic = ai_world(things=[monster], player_pos=(0.0, 0.0, 600.0))
    ai.monster_states[id(monster)] = {
        'shoot_timer': 0.001, 'anim_timer': 0.0, 'in_sight': False,
        'vel_y': 0.0, 'investigating_sound': None}
    ai.update(TICK)
    assert logic.damage_applied == [20]
    assert ai.table.portal_via[0] == -1


#: The wall A and B stand in: its face is their plane (z = 0).
HOST_WALL = box_brush("host", (0.0, 300.0, -8.0), (4000.0, 600.0, 16.0))
#: A crate standing in front of A, inside its aperture's bounds.
CRATE = box_brush("crate", (0.0, 64.0, 45.0), (64.0, 128.0, 30.0))


def test_the_mouth_opens_only_the_wall_the_portal_stands_in(ai_world, monster_factory):
    margin = 100.0
    a, b = _pair()
    for brushes, blocked in (([HOST_WALL], False), ([HOST_WALL, CRATE], True)):
        monster = monster_factory(pos=(0.0, 0.0, 400.0), awake=False, triggered=True)
        ai, _logic = ai_world(brushes=brushes, things=[monster])
        ai._portal_sight = _sight([(a, b)])
        # In the mouth, the box reaching into the wall behind the plane: a
        # way through -- unless it meets the crate in front of the plane.
        for z in (-10.0, 90.0):
            assert ai._grid.overlaps_wall(0.0, 0.0, z, margin)
            assert ai._monster_overlaps_wall(0.0, 0.0, z, margin) is blocked


@pytest.mark.parametrize("dense", [True, False], ids=["dense", "per-monster"])
def test_a_crate_in_front_of_a_portal_still_blocks_a_monster(
        ai_world, monster_factory, dense):
    monster = monster_factory("Walker", (0.0, 0.0, 260.0))
    ai, _logic = ai_world(brushes=[CRATE], things=[monster], player_pos=PLAYER_AT)
    ai.DENSE_UPDATE = dense
    a, b = _pair()
    ai._portal_sight = _sight([(a, b)])
    for _ in range(90):
        ai.update(TICK)
    assert float(monster.pos[0]) == pytest.approx(0.0, abs=1.0)
    assert float(monster.pos[2]) >= 60.0 + 100.0 - 1.0     # held at the crate


@pytest.mark.parametrize("dense", [True, False], ids=["dense", "per-monster"])
def test_a_monster_still_walks_through_a_portal_in_its_wall(
        ai_world, monster_factory, dense):
    monster = monster_factory("Walker", (0.0, 0.0, 260.0))
    ai, _logic = ai_world(brushes=[HOST_WALL], things=[monster], player_pos=PLAYER_AT)
    ai.DENSE_UPDATE = dense
    a, b = _pair()
    ai._portal_sight = _sight([(a, b)])
    for _ in range(150):
        ai.update(TICK)
    assert float(monster.pos[0]) == pytest.approx(B_X, abs=50.0)    # out of B
    assert float(monster.pos[2]) > 0.0
