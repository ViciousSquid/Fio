"""The actors a trigger detects and a clip brush blocks.

Three kinds, stored by these tokens in a brush's ``trigger_filters``
(engine.logic_triggers) and ``clip_filters`` (engine.brush_kinds):

* ``'player'``   -- the player;
* ``'props'``    -- physics props (``prop_physics``: the things physics
  simulates). A plain Prop is scenery: it never moves, so it neither
  activates a trigger nor meets a clip brush. The token is the one maps
  have always saved, from before Props and prop_physics were told apart;
  ``'prop_physics'`` and ``'physics'`` are read as it too;
* ``'monsters'`` -- monsters.

GL-free and Qt-free.
"""

PLAYER = 'player'
PHYSICS = 'props'
MONSTERS = 'monsters'

#: In the order the property editor shows them.
ACTORS = (PLAYER, PHYSICS, MONSTERS)

LABELS = {
    PLAYER: 'Player',
    PHYSICS: 'Physics Props',
    MONSTERS: 'Monsters',
}

#: Bits of a solid brush's runtime ``_passes`` (engine.brush_kinds.
#: passes_mask, set when the spatial grid is built): what goes through it.
PASS_PLAYER = 1
PASS_PROPS = 2          # physics props (prop_physics) and physics brushes
PASS_MONSTERS = 4
PASS_SHOTS = 8          # bullets, projectiles and line of sight
#: The pass bit of each actor.
ACTOR_PASS = {PLAYER: PASS_PLAYER, PHYSICS: PASS_PROPS, MONSTERS: PASS_MONSTERS}
PASSES_KEY = '_passes'

#: One bit per actor, for vectorised filtering.
BITS = {PLAYER: 1, PHYSICS: 2, MONSTERS: 4}
ALL_BITS = 7

_ALIASES = {
    'player': PLAYER, 'players': PLAYER,
    'props': PHYSICS, 'prop': PHYSICS, 'prop_physics': PHYSICS,
    'physics': PHYSICS, 'physics_props': PHYSICS, 'physics props': PHYSICS,
    'monsters': MONSTERS, 'monster': MONSTERS,
}


def parse(value, default=(PLAYER,)):
    """The actors *value* names, as a frozenset of :data:`ACTORS` tokens.

    *value* is a list (as saved), or a string of names separated by commas
    or spaces (hand-written and older maps). Missing or unreadable:
    *default*. Unknown names are ignored."""
    if value is None:
        return frozenset(default)
    if isinstance(value, str):
        names = value.replace(',', ' ').split()
    elif isinstance(value, (list, tuple, set, frozenset)):
        names = list(value)
    else:
        return frozenset(default)
    found = set()
    for name in names:
        token = _ALIASES.get(str(name).strip().lower())
        if token is not None:
            found.add(token)
    return frozenset(found)


def ordered(actors):
    """*actors* as a list in :data:`ACTORS` order (how it is saved)."""
    return [actor for actor in ACTORS if actor in actors]


def mask(actors):
    """The :data:`BITS` of *actors*."""
    bits = 0
    for actor in actors:
        bits |= BITS.get(actor, 0)
    return bits
