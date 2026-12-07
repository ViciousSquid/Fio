"""The game's physics rules: the numbers Soma and the rest of the engine
share (the player, monsters, props and explosions read them too).

Stdlib only, so the player and the monsters can read gravity without
importing Soma's NumPy rows.
"""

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


def push_speed(speed: float, mass: float) -> float:
    """The speed the player walking at *speed* gives a body of *mass* (kg) it
    walks into: momentum shared, ``speed * PLAYER_MASS / (PLAYER_MASS +
    mass)`` -- a 20 kg crate goes at 85/105 of the player's speed."""
    return float(speed) * PLAYER_MASS / (PLAYER_MASS + float(mass))


#: Damage the engine applies when Soma raises ``player_crushed``: enough to
#: kill through any armour. God mode still stops it.
CRUSH_DAMAGE = 100000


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
