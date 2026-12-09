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


def test_a_monster_transits_once_a_pass_though_its_exit_is_behind_another_entrance(
        ai_world, monster_factory):
    """A takes the monster out of B just behind C, which saw it in front
    last tick: once carried, its other entrances wait for the next pass,
    and the side C saw before the transit is replaced by where it stands
    now (behind C)."""
    monster = monster_factory("Walker", (0.0, 0.0, 20.0), non_hostile=True,
                              awake=False, wake_on_sight=True)
    ai, _logic = ai_world(things=[monster], player_pos=(5000.0, 0.0, 5000.0))
    a = make_thing(Portal, "A", (0.0, 128.0, 0.0), portal_target="B")
    b = make_thing(Portal, "B", (150.0, 128.0, 0.0), portal_target="A",
                   rotation=[180.0, 0.0, 0.0])
    # C faces back toward the monster's start, 20 in front of B's exit spot.
    c = make_thing(Portal, "C", (135.3, 128.0, -104.5), portal_target="D",
                   rotation=[-47.4, 0.0, 0.0])
    d = make_thing(Portal, "D", (5000.0, 128.0, 0.0), portal_target="C")
    ai._portal_sight = _sight([(a, b), (c, d)])
    ai._portal_transit([monster])                   # in front of A and of C
    monster.pos = [0.0, 0.0, -10.0]                 # through A
    ai._portal_transit([monster])
    assert float(monster.pos[0]) == pytest.approx(150.0, abs=1.0)    # out of B
    assert float(monster.pos[2]) == pytest.approx(-118.0, abs=1.0)
    # Seen afresh from the exit -- behind C, and behind A (118 past its
    # plane) -- nothing of where it stood before A.
    sides = ai._portal_sides
    assert set(sides) == {(id(monster), id(a)), (id(monster), id(c))}
    assert sides[(id(monster), id(a))] == pytest.approx(-118.0, abs=1.0)
    assert sides[(id(monster), id(c))] < 0.0
    ai._portal_transit([monster])                   # standing still: no C
    assert float(monster.pos[0]) == pytest.approx(150.0, abs=1.0)


def test_a_monster_carried_out_in_front_of_another_entrance_crosses_it_next_pass(
        ai_world, monster_factory):
    """A takes the monster out of B in front of E: the side E sees is from
    where it came out, so stepping through E on the very next pass takes it
    on through E."""
    monster = monster_factory("Walker", (0.0, 0.0, 20.0), non_hostile=True,
                              awake=False, wake_on_sight=True)
    ai, _logic = ai_world(things=[monster], player_pos=(5000.0, 0.0, 5000.0))
    a = make_thing(Portal, "A", (0.0, 128.0, 0.0), portal_target="B")
    b = make_thing(Portal, "B", (1000.0, 128.0, 0.0), portal_target="A",
                   rotation=[180.0, 0.0, 0.0])
    # E faces +z toward B, 40 past where the monster comes out of B.
    e = make_thing(Portal, "E", (1000.0, 128.0, -158.0), portal_target="F")
    f = make_thing(Portal, "F", (-3000.0, 128.0, 3000.0), portal_target="E")
    ai._portal_sight = _sight([(a, b), (e, f)])
    ai._portal_transit([monster])                   # in front of A
    monster.pos = [0.0, 0.0, -10.0]                 # through A
    ai._portal_transit([monster])
    assert float(monster.pos[0]) == pytest.approx(1000.0, abs=1.0)    # out of B
    assert float(monster.pos[2]) > -158.0           # in front of E
    assert ai._portal_sides[(id(monster), id(e))] > 0.0
    monster.pos = [1000.0, 0.0, -170.0]             # through E
    ai._portal_transit([monster])
    assert float(monster.pos[0]) == pytest.approx(-3000.0, abs=50.0)  # out of F
    assert float(monster.pos[2]) > 2900.0


def _shooter_and_victim(ai_world, monster_factory, victim_at, dense):
    monster = monster_factory("Shooter", MONSTER_AT)
    victim = monster_factory("Victim", victim_at, non_hostile=True,
                             awake=False, wake_on_sight=False)
    ai, logic = ai_world(things=[monster, victim], player_pos=PLAYER_AT)
    ai.DENSE_UPDATE = dense
    a, b = _pair()
    ai._portal_sight = _sight([(a, b)])
    ai.monster_states[id(monster)] = {
        'shoot_timer': 0.001, 'anim_timer': 0.0, 'in_sight': False,
        'vel_y': 0.0, 'investigating_sound': None}
    ai.update(TICK)
    return logic, victim


@pytest.mark.parametrize("dense", [True, False], ids=["dense", "per-monster"])
def test_a_monster_behind_the_entrance_is_not_in_a_shot_through_it(
        ai_world, monster_factory, dense):
    """Behind A, on the line to the player's image, but not where the shot
    flies: the shot goes into A and out of B to the player."""
    logic, victim = _shooter_and_victim(
        ai_world, monster_factory, (0.0, 0.0, -150.0), dense)
    assert logic.damage_applied == [20]
    assert int(victim.properties['health']) == 100


@pytest.mark.parametrize("dense", [True, False], ids=["dense", "per-monster"])
def test_a_monster_on_the_exit_leg_takes_a_shot_through_the_pair(
        ai_world, monster_factory, dense):
    logic, victim = _shooter_and_victim(
        ai_world, monster_factory, (B_X, 0.0, 150.0), dense)
    assert logic.damage_applied == []
    assert int(victim.properties['health']) == 80


#: A lintel just in front of A, above where the eye line through a
#: wall-to-floor pair really passes and across where the eye's offset,
#: left unturned, would put it.
LINTEL = box_brush("lintel", (0.0, 175.0, 12.0), (200.0, 50.0, 8.0))


@pytest.mark.parametrize("dense", [True, False], ids=["dense", "per-monster"])
def test_the_target_eye_turns_through_a_wall_to_floor_pair(
        ai_world, monster_factory, dense):
    """B lies in the floor facing up: the player's eye, above B, is seen
    deeper behind A, not higher -- the shot passes under the lintel."""
    monster = monster_factory("Shooter", (0.0, 0.0, 600.0))
    ai, logic = ai_world(brushes=[STRAIGHT_WALL, LINTEL], things=[monster],
                         player_pos=(B_X, 10.0, 0.0))
    ai.DENSE_UPDATE = dense
    a = make_thing(Portal, "A", (0.0, 128.0, 0.0), portal_target="B")
    b = make_thing(Portal, "B", (B_X, 0.0, 0.0), portal_target="A",
                   rotation=[0.0, -90.0, 0.0])
    ai._portal_sight = _sight([(a, b)])
    ai.monster_states[id(monster)] = {
        'shoot_timer': 0.001, 'anim_timer': 0.0, 'in_sight': False,
        'vel_y': 0.0, 'investigating_sound': None}
    ai.update(TICK)
    assert logic.damage_applied == [20]


@pytest.mark.parametrize("dense", [True, False], ids=["dense", "per-monster"])
def test_no_shot_through_a_pair_when_the_eye_line_misses_its_aperture(
        ai_world, monster_factory, dense):
    """A low pair (y -5 to 35): the line between feet passes through it,
    the line between eyes passes over it; the straight line is walled."""
    monster = monster_factory("Shooter", MONSTER_AT)
    ai, logic = ai_world(brushes=[STRAIGHT_WALL], things=[monster],
                         player_pos=PLAYER_AT)
    ai.DENSE_UPDATE = dense
    a = make_thing(Portal, "A", (0.0, 15.0, 0.0), portal_target="B", height=40.0)
    b = make_thing(Portal, "B", (B_X, 15.0, 0.0), portal_target="A", height=40.0)
    sight = _sight([(a, b)])
    ai._portal_sight = sight
    _aim, via = sight.aim([MONSTER_AT], [PLAYER_AT])
    assert via[0] == 0                              # the feet line goes through
    ai.monster_states[id(monster)] = {
        'shoot_timer': 0.001, 'anim_timer': 0.0, 'in_sight': False,
        'vel_y': 0.0, 'investigating_sound': None}
    ai.update(TICK)
    assert logic.damage_applied == []


def test_image_is_carry_backwards():
    a = make_thing(Portal, "A", (0.0, 128.0, 0.0), portal_target="B")
    b = make_thing(Portal, "B", (B_X, 0.0, 0.0), portal_target="A",
                   rotation=[0.0, -90.0, 0.0])
    sight = _sight([(a, b)])
    point = (B_X + 20.0, 50.0, -30.0)
    assert sight.carry(0, sight.image(0, point)) == pytest.approx(point)


@pytest.mark.parametrize("dense", [True, False], ids=["dense", "per-monster"])
def test_a_flyers_projectile_flies_the_checked_entry_leg(
        ai_world, monster_factory, dense):
    """A flyer shooting through the pair: its projectile leaves from its eye
    along a leg it checked itself -- eye to where the line to the player's
    hit sphere (its centre, seen through the pair) crosses A -- not at the
    image's position, which is behind A, not on the way through it."""
    import glm
    monster = monster_factory("Flyer", MONSTER_AT, monster_type="flying")
    ai, logic = ai_world(brushes=[STRAIGHT_WALL], things=[monster],
                         player_pos=PLAYER_AT)
    ai.DENSE_UPDATE = dense
    a, b = _pair()
    sight = _sight([(a, b)])
    ai._portal_sight = sight
    ai.monster_states[id(monster)] = {
        'shoot_timer': 0.001, 'anim_timer': 0.0, 'in_sight': False,
        'vel_y': 0.0, 'investigating_sound': None}
    projectiles = logic.combat_runtime._monster_projectiles
    assert len(projectiles) == 0
    ai.update(TICK)
    assert len(projectiles) == 1
    start = glm.vec3(*map(float, projectiles.pos[0]))
    vel = glm.vec3(*map(float, projectiles.vel[0]))
    # The checked leg, from where the projectile left.
    crossing = sight.through(0, tuple(start), sight.image(0, PLAYER_AT))
    assert crossing is not None
    at_a = glm.vec3(*crossing[0])
    assert glm.dot(glm.normalize(vel), glm.normalize(at_a - start)) > 0.9999


#: The player standing level with the portals' middle: centre y 128, eye 168.
LEVEL_PLAYER_AT = (B_X, 128.0, 300.0)
#: A flyer (its eye is its centre) level with that eye.
LEVEL_FLYER_AT = (0.0, 168.0, 150.0)
#: In front of B, below the eye line (y 168) but over the line from the
#: flyer to the player's centre (y ~141 here).
LOW_EXIT_WALL = box_brush("low exit", (B_X, 75.0, 150.0), (100.0, 150.0, 16.0))


def _flyer_shot(ai_world, monster_factory, walls, dense):
    import glm
    monster = monster_factory("Flyer", LEVEL_FLYER_AT, monster_type="flying")
    ai, logic = ai_world(brushes=walls, things=[monster], player_pos=LEVEL_PLAYER_AT)
    ai.DENSE_UPDATE = dense
    a, b = _pair()
    sight = _sight([(a, b)])
    ai._portal_sight = sight
    ai.monster_states[id(monster)] = {
        'shoot_timer': 0.001, 'anim_timer': 0.0, 'in_sight': False,
        'vel_y': 0.0, 'investigating_sound': None}
    projectiles = logic.combat_runtime._monster_projectiles
    ai.update(TICK)
    assert len(projectiles) == 1
    start = glm.vec3(*map(float, projectiles.pos[0]))
    vel = glm.normalize(glm.vec3(*map(float, projectiles.vel[0])))
    return logic, sight, start, vel


@pytest.mark.parametrize("dense", [True, False], ids=["dense", "per-monster"])
def test_a_flyer_level_with_the_eye_shoots_into_the_hit_sphere_through_a_pair(
        ai_world, monster_factory, dense):
    """The eye line is level, 40 over the player's centre: a projectile
    flying it would pass over the radius-32 hit sphere. Carried through the
    pair, the projectile's path passes inside that sphere."""
    import glm
    logic, sight, start, vel = _flyer_shot(
        ai_world, monster_factory, [STRAIGHT_WALL], dense)
    assert vel.z < 0.0
    at_a = start + vel * (start.z / -vel.z)           # A's plane is z = 0
    out = glm.vec3(*sight.carry(0, tuple(at_a)))
    d = glm.normalize(glm.vec3(*sight.carry_dir(0, tuple(vel))))
    centre = glm.vec3(*LEVEL_PLAYER_AT)
    along = glm.dot(centre - out, d)
    miss = glm.length(out + d * along - centre)
    assert miss < logic.combat_runtime.PROJECTILE_PLAYER_RADIUS * 0.5


@pytest.mark.parametrize("dense", [True, False], ids=["dense", "per-monster"])
def test_a_walled_leg_to_the_centre_falls_back_to_the_eye_line(
        ai_world, monster_factory, dense):
    """Where the line to the player's centre is walled past B but the eye
    line clears it, the projectile flies the checked eye line's entry leg."""
    import glm
    _logic, sight, start, vel = _flyer_shot(
        ai_world, monster_factory, [STRAIGHT_WALL, LOW_EXIT_WALL], dense)
    eye = (LEVEL_PLAYER_AT[0], LEVEL_PLAYER_AT[1] + 40.0, LEVEL_PLAYER_AT[2])
    crossing = sight.through(0, tuple(start), sight.image(0, eye))
    assert crossing is not None
    at_a = glm.vec3(*crossing[0])
    assert glm.dot(vel, glm.normalize(at_a - start)) > 0.9999


# -- Portal awareness: a patrol's PathNode seen through a pair ---------------
#
# A and B stand in HOST_WALL (z = 0), both facing +z; DIVIDER, from the wall
# out, hides B's side from A's. The patrol's node is 300 in front of B: out
# of the monster's plain sight, in sight through A.

#: Splits the room in front of the host wall at x = 300.
DIVIDER = box_brush("divider", (300.0, 300.0, 750.0), (16.0, 600.0, 1500.0))
PATROL_START = (0.0, 0.0, 400.0)
NODE_AT = (B_X, 0.0, 300.0)
FAR_PLAYER = (100000.0, 0.0, 0.0)       # out of sight: the monster patrols


def _patrol_world(ai_world, monster_factory, path_node_factory, dense,
                  aware=True, brushes=(HOST_WALL, DIVIDER), open_pair=True):
    monster = monster_factory("Patroller", PATROL_START, patrol=True,
                              patrol_target="far", portal_aware=aware)
    node = path_node_factory("far", NODE_AT, radius=64.0)
    ai, logic = ai_world(brushes=list(brushes), things=[monster, node],
                         player_pos=FAR_PLAYER)
    logic.world_runtime.build_entity_caches()
    ai.DENSE_UPDATE = dense
    a, b = _pair()
    if open_pair:
        ai._portal_sight = _sight([(a, b)])
    return ai, monster, (a, b)


def _run(ai, ticks):
    for _ in range(ticks):
        ai.update(TICK)


@pytest.mark.parametrize("dense", [True, False], ids=["dense", "per-monster"])
def test_a_portal_aware_monster_walks_through_a_pair_to_a_node_it_sees_through_it(
        ai_world, monster_factory, path_node_factory, dense):
    ai, monster, _pair_ = _patrol_world(ai_world, monster_factory, path_node_factory, dense)
    ai.update(TICK)
    assert ai.monster_states[id(monster)].get('_portal_goal') is not None
    _run(ai, 300)
    state = ai.monster_states[id(monster)]
    assert float(monster.pos[0]) == pytest.approx(B_X, abs=8.0)       # out of B
    assert float(monster.pos[2]) == pytest.approx(NODE_AT[2], abs=64.0)
    assert state.get('patrol_at_target')
    assert '_portal_goal' not in state                  # dropped at transit
    assert not ai._portal_goals


@pytest.mark.parametrize("dense", [True, False], ids=["dense", "per-monster"])
def test_a_monster_that_is_not_portal_aware_does_not_go_through(
        ai_world, monster_factory, path_node_factory, dense):
    ai, monster, _pair_ = _patrol_world(ai_world, monster_factory, path_node_factory,
                                        dense, aware=False)
    _run(ai, 300)
    assert float(monster.pos[0]) < 300.0                # still on A's side
    assert float(monster.pos[2]) > 0.0
    assert '_portal_goal' not in ai.monster_states[id(monster)]
    assert ai.portal_route_checks == 0
    # Exactly the way it walks with no portal at all.
    ref_ai, ref_monster, _p = _patrol_world(ai_world, monster_factory, path_node_factory,
                                            dense, aware=False, open_pair=False)
    _run(ref_ai, 300)
    assert list(map(float, monster.pos)) == pytest.approx(list(map(float, ref_monster.pos)))


@pytest.mark.parametrize("dense", [True, False], ids=["dense", "per-monster"])
def test_a_node_in_plain_sight_is_walked_to_the_ordinary_way(
        ai_world, monster_factory, path_node_factory, dense):
    """No divider: the node is in plain sight, so the pair is not used
    although the node is seen through it too."""
    ai, monster, _pair_ = _patrol_world(ai_world, monster_factory, path_node_factory,
                                        dense, brushes=(HOST_WALL,))
    ai.update(TICK)
    assert '_portal_goal' not in ai.monster_states[id(monster)]
    _run(ai, 300)
    assert float(monster.pos[2]) > 0.0                  # never went into A
    assert ai.monster_states[id(monster)].get('patrol_at_target')


@pytest.mark.parametrize("dense", [True, False], ids=["dense", "per-monster"])
def test_with_the_pair_closed_a_portal_aware_monster_behaves_as_before(
        ai_world, monster_factory, path_node_factory, dense):
    ai, monster, _pair_ = _patrol_world(ai_world, monster_factory, path_node_factory,
                                        dense, open_pair=False)
    ref_ai, ref_monster, _p = _patrol_world(ai_world, monster_factory, path_node_factory,
                                            dense, aware=False, open_pair=False)
    _run(ai, 200)
    _run(ref_ai, 200)
    assert list(map(float, monster.pos)) == pytest.approx(list(map(float, ref_monster.pos)))
    assert ai.portal_route_checks == 0
    assert '_portal_goal' not in ai.monster_states[id(monster)]


@pytest.mark.parametrize("dense", [True, False], ids=["dense", "per-monster"])
@pytest.mark.parametrize("how", ["all closed", "this pair closed"])
def test_the_pair_closing_mid_route_drops_the_goal(
        ai_world, monster_factory, path_node_factory, dense, how):
    ai, monster, (a, b) = _patrol_world(ai_world, monster_factory, path_node_factory, dense)
    _run(ai, 30)
    state = ai.monster_states[id(monster)]
    assert state.get('_portal_goal') is not None
    assert float(monster.pos[2]) > 100.0                # not there yet
    if how == "all closed":
        ai._portal_sight = None
    else:
        # Another pair open elsewhere: the table is made again without A -> B.
        c = make_thing(Portal, "C", (-1500.0, 128.0, 0.0), portal_target="D")
        d = make_thing(Portal, "D", (-1800.0, 128.0, 0.0), portal_target="C")
        ai._portal_sight = _sight([(c, d)])
    ai.update(TICK)
    assert '_portal_goal' not in state
    assert not ai._portal_goals
    _run(ai, 200)
    assert float(monster.pos[2]) > 0.0                  # never went through


@pytest.mark.parametrize("dense", [True, False], ids=["dense", "per-monster"])
def test_the_route_is_searched_once_until_the_node_or_the_sight_changes(
        ai_world, monster_factory, path_node_factory, dense):
    ai, monster, (a, b) = _patrol_world(ai_world, monster_factory, path_node_factory, dense)
    _run(ai, 60)                                        # walking to A
    assert ai.portal_route_checks == 1
    # The same pairs, a new table (a carried portal moved): looked up again
    # by portal, not searched again.
    ai._portal_sight = _sight([(a, b)])
    _run(ai, 10)
    assert ai.portal_route_checks == 1
    assert ai.monster_states[id(monster)].get('_portal_goal') is not None


def test_no_portal_work_without_a_portal_aware_monster_or_an_open_pair(
        ai_world, monster_factory, path_node_factory):
    for aware, open_pair in ((False, True), (True, False)):
        ai, _monster, _p = _patrol_world(ai_world, monster_factory, path_node_factory,
                                         True, aware=aware, open_pair=open_pair)
        _run(ai, 60)
        assert ai.portal_route_checks == 0
        assert not ai._portal_goals
