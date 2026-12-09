"""The sounds the engine plays by itself in normal gameplay.

Water, pain, death and hit sounds are named here, and the engine plays them
from these constants (engine/logic_player.py, engine/logic_triggers.py,
engine/logic_combat.py). The weapons' shots, the monsters' shots and the
explosion are named where they are defined (engine/items.py,
engine/monster_constants.py, engine/explosions.py) and read from there.
:func:`gameplay_sounds` gathers all of them, so the list cannot drift from
what the engine plays.

The editor's Asset Browser hides these from its Audio tab: a mapper puts
ambience, drones and music on speakers, and does not place the gunshot.
A sound the engine plays but mappers also place stays out of this set:
``fireloop.mp3`` (burning props play it; a mapper places it as a fire).
"""

#: Splashes and wading (engine/logic_player.py).
ENTER_WATER_SOUND = 'enterwater.wav'
EXIT_WATER_SOUND = 'exitwater.wav'
WATER_WALK_SOUND = 'waterwalk.wav'
#: The player's cries when hurt and when killed (engine/logic_triggers.py).
PAIN_SOUNDS = (
    'assets/sounds/pain01.mp3',
    'assets/sounds/pain02.mp3',
    'assets/sounds/pain03.mp3',
)
DEATH_SOUND = 'assets/sounds/death.mp3'
#: A monster struck by the player (engine/logic_combat.py).
HIT_SOUND = 'hit.mp3'
#: The player switching weapons, once as each switch starts
#: (engine/logic_combat.py). A file the game does not have is skipped
#: silently: the audio looks for a sound once and remembers a miss.
WEAPON_SWITCH_SOUND = 'weaponswitch.mp3'
#: A gentle beep as the cursor comes onto a usable GUI button
#: (engine/logic_gui.py), quiet: GUI_BEEP_VOLUME.
GUI_BEEP_SOUND = 'gui_beep.wav'
GUI_BEEP_VOLUME = 0.5
#: Doors starting to move (engine/logic_movers.py): a swinging door's latch
#: and creak as it starts to open; a sliding door's hiss each time it starts
#: to open or to close. Heard from the door, out to DOOR_SOUND_RADIUS.
DOOR_SWING_SOUND = 'door_swing_open.wav'
DOOR_SLIDE_SOUND = 'door_slide.wav'
DOOR_SOUND_VOLUME = 1.0
DOOR_SOUND_RADIUS = 900.0

_cache = []


def sound_key(name):
    """*name* as the set holds it: its ``assets/sounds/...`` path, case
    folded (a bare ``shoot.wav`` and ``assets/sounds/shoot.wav`` match)."""
    from engine.speaker_audio import speaker_sound_path
    path = speaker_sound_path(name)
    return path.casefold() if path else None


def gameplay_sounds():
    """The frozenset of :func:`sound_key` of every gameplay sound."""
    if not _cache:
        from engine.explosions import EXPLOSION_SOUND
        from engine.items import DEFAULT_DEFINITIONS
        from engine.monster_constants import (MONSTER_SHOOT_SOUNDS,
                                              MONSTER_SHOOT_SOUND_DEFAULT)
        names = [ENTER_WATER_SOUND, EXIT_WATER_SOUND, WATER_WALK_SOUND,
                 *PAIN_SOUNDS, DEATH_SOUND, HIT_SOUND, WEAPON_SWITCH_SOUND, GUI_BEEP_SOUND,
                 DOOR_SWING_SOUND, DOOR_SLIDE_SOUND,
                 EXPLOSION_SOUND,
                 MONSTER_SHOOT_SOUND_DEFAULT, *MONSTER_SHOOT_SOUNDS.values()]
        names += [definition.get('weapon', {}).get('sound')
                  for definition in DEFAULT_DEFINITIONS.values()]
        _cache.append(frozenset(key for key in map(sound_key, filter(None, names)) if key))
    return _cache[0]


#: Sounds that mean the player went into or out of water: never a portal's
#: ``transit_sound`` (engine.logic_portals refuses them).
WATER_TRANSITION_SOUNDS = (ENTER_WATER_SOUND, EXIT_WATER_SOUND)


def is_water_transition_sound(name):
    """Whether *name* is :data:`ENTER_WATER_SOUND` or :data:`EXIT_WATER_SOUND`."""
    key = sound_key(name)
    return key is not None and key in {sound_key(n) for n in WATER_TRANSITION_SOUNDS}


def is_gameplay_sound(name):
    """Whether the engine plays *name* by itself in normal gameplay."""
    return sound_key(name) in gameplay_sounds()
