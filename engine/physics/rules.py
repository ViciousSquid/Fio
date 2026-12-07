"""The game's physics rules: the numbers Soma and the rest of the engine
share (the player, monsters, props and explosions read them too).

Stdlib only, so the player and the monsters can read gravity without
importing Soma's NumPy rows.
"""

import math

#: Quake 2's sv_gravity, in units per second squared, pulling down: the
#: world's gravity until something changes it.
SV_GRAVITY = 800.0

#: Mass is kilograms everywhere: maps, saves, the editor and Soma hold the
#: same number. The world is about 81.5 units to the metre (SV_GRAVITY
#: against 9.81 m/s^2), so the standard body -- a 64-unit cube, about 0.8 m
#: across, of density 1 -- is a 20 kg crate.
#:
#: The standard body's mass, in kilograms: a prop_physics' default, and the
#: mass at which the engine's speeds are given -- an explosion's force, a
#: shot's jolt and a throw are the speed they give a body of this mass.
STANDARD_MASS = 20.0

#: What the player weighs, in kilograms. Walking into a light body pushes it
#: as momentum says (:func:`push_speed`).
PLAYER_MASS = 85.0

#: What a walking (human type) monster weighs, in kilograms: the player's
#: weight. A monster's mass comes from its type alone -- it is not a property
#: and the editor neither shows nor edits it (:func:`engine.monster_constants.
#: monster_mass`, resolved once as the monster is set up).
MONSTER_MASS = PLAYER_MASS

#: What a flying monster weighs, in kilograms. A living flyer holds itself up
#: -- gravity never pulls it -- but its mass still says how far a blast
#: shoves it and how a body it meets pushes it; dead, it falls as a 45 kg
#: body would.
FLYER_MASS = 45.0

#: Mass (kilograms) at and above which a body is heavy: the player cannot
#: push or carry it -- it pushes the player instead, and crushes a player it
#: drives into a wall -- and it does not bounce.
HEAVY_MASS = 200.0

#: Mass (kilograms) at or under which a body bounces by its whole
#: bounciness (:func:`restitution`); it fades to nothing at HEAVY_MASS.
BOUNCE_MASS = STANDARD_MASS

#: The lightest a body is, in kilograms.
MIN_MASS = 0.2

#: Maps and saves written before mass was kilograms held it in a unit of
#: their own, the standard body weighing 1: loading one multiplies each
#: stored mass by this, once (:mod:`engine.prop_entity`'s mass migration).
LEGACY_MASS_TO_KG = 20.0


def push_speed(speed: float, mass: float, pusher: float = PLAYER_MASS) -> float:
    """The speed the player (or a monster of mass *pusher*, kg) walking at
    *speed* gives a body of *mass* (kg) it walks into: momentum shared,
    ``speed * pusher / (pusher + mass)`` -- a 20 kg crate goes at 85/105 of
    the player's speed."""
    pusher = float(pusher)
    return float(speed) * pusher / (pusher + float(mass))


#: Damage the engine applies when Soma raises ``player_crushed``: enough to
#: kill through any armour. God mode still stops it.
CRUSH_DAMAGE = 100000


#: A body that runs into a monster hurts it by its momentum -- its mass (kg)
#: times how fast it closes on the monster (units a second). Up to this much
#: it does nothing: a 20 kg crate at 300 units a second (about 3.7 m/s, a
#: drop of some 0.7 m), so a crate nudged onto a monster's foot is harmless.
IMPACT_SAFE_MOMENTUM = 6000.0

#: Damage for each kg unit/s of momentum past :data:`IMPACT_SAFE_MOMENTUM`.
#: A 20 kg crate dropped 1 m (about 361 units/s) does 7; a 200 kg body
#: dropped 3 m (about 626 units/s) does about 595 -- dead, whatever the
#: monster (a monster has 100 health by default).
IMPACT_DAMAGE_PER_MOMENTUM = 1.0 / 200.0


def impact_damage(mass: float, speed: float) -> int:
    """The damage a body of *mass* (kg) closing at *speed* (units a second)
    does to a monster it runs into (:data:`IMPACT_SAFE_MOMENTUM`,
    :data:`IMPACT_DAMAGE_PER_MOMENTUM`): none at or under the safe momentum."""
    momentum = float(mass) * max(0.0, float(speed))
    over = momentum - IMPACT_SAFE_MOMENTUM
    if not over > 0.0:
        return 0
    return int(math.ceil(over * IMPACT_DAMAGE_PER_MOMENTUM))


def restitution(bounciness: float, mass: float) -> float:
    """The share of impact speed a body keeps when it bounces: *bounciness*
    (0..1) faded linearly by *mass* (kg), whole at :data:`BOUNCE_MASS` (20 kg)
    or less, nothing at :data:`HEAVY_MASS` (200 kg)."""
    bounciness = min(1.0, max(0.0, float(bounciness)))
    weight = min(1.0, max(0.0, (HEAVY_MASS - float(mass)) / (HEAVY_MASS - BOUNCE_MASS)))
    return bounciness * weight


#: What Soma reports through ``drain_events``, as the engine publishes it on
#: the plugin event bus: the event name -> its payload. Soma records events
#: only while something wants them (``events_wanted``), so they cost nothing
#: unused.
PHYSICS_EVENTS = {
    'physics.rest': 'entity: a body came to rest',
    'physics.landed': 'entity, speed: a body came down onto the ground',
    'physics.contact': 'entity, other (the entity it met, or None for the '
                       'world), axis (0, 1 or 2), speed: a body ran into '
                       'something',
    'physics.toppled': 'entity, axis, sign: a body that topples went over',
}


#: The bodies that crossed a cell boundary on a play tick, emitted once per
#: tick that has any (``entities``: a list). It is not one of
#: :data:`PHYSICS_EVENTS`: Soma records nothing extra for it -- the engine
#: reads the crossings after every step to keep the prop index filed -- so
#: listening to it costs nothing. A cell-streaming layer listens to re-file the
#: bodies that travel on their own (Big World parks one that leaves the live
#: region, and gives one that stays its new cell's simulation tier).
CROSSED_CELL_EVENT = 'physics.crossed_cell'


def world_gravity(world=None) -> float:
    """Signed vertical gravity (negative is down) from the session's Soma.

    *world* is the session's Soma, or None outside a play session (or with
    physics off), which gives the default, Quake 2's 800.
    """
    if world:
        return float(world.gravity)
    return -SV_GRAVITY
