"""
Monster AI constants
All distances are in world units. All times are in seconds.
"""

# How far away (units) a monster can detect the player
MONSTER_SIGHT_RANGE = 1024

# Default team assignment for monsters (empty = no team / neutral)
MONSTER_DEFAULT_TEAM = ""

# Seconds between each attack (per-monster cooldown)
MONSTER_SHOOT_INTERVAL = 1.5

# How long the shoot sprite is displayed after firing before reverting to idle
MONSTER_SHOOT_ANIM_TIME = 0.35


# World-units per second that a monster moves toward the player
MONSTER_MOVE_SPEED = 90.0

# Monster stops moving when it gets this close (to avoid clipping into player)
MONSTER_STOP_DISTANCE = 85.0

# ---------------------------------------------------------------------------
# Monster types
# ---------------------------------------------------------------------------
# This is the complete authored type vocabulary.  Variants are selected
# independently within each type.
MONSTER_TYPES = ('human', 'flying')

# What each type weighs, in kilograms (engine.physics.rules): a human type
# monster the player's 85, a flyer 45. Mass comes from the type alone -- it
# is no property, and the editor neither shows nor edits it.
from .physics.rules import FLYER_MASS, MONSTER_MASS     # noqa: E402

MONSTER_MASSES = {'human': MONSTER_MASS, 'flying': FLYER_MASS}


def monster_mass(props):
    """A monster's mass in kilograms, from its type (*props*'
    ``monster_type``): resolved once as the monster is set up
    (:class:`engine.monster_table.MonsterTable` keeps it per row)."""
    return float(MONSTER_MASSES.get(props.get('monster_type', 'human'), MONSTER_MASS))


# Which types are "human type": walkers with hands, which know doors and
# open them (engine.monster_doors). A flyer (or any type added later and not
# listed here) bumps into a closed door as into a wall. Like mass, this comes
# from the type alone; it is no property.
MONSTER_OPENS_DOORS = {'human': True, 'flying': False}


def monster_opens_doors(props):
    """Whether *props*' monster is of a human type: one that opens doors."""
    return bool(MONSTER_OPENS_DOORS.get(props.get('monster_type', 'human'), False))

# ---------------------------------------------------------------------------
# Sprite frame filenames (relative to assets/sprites/monsters/<type>/)
# ---------------------------------------------------------------------------

MONSTER_SPRITE_IDLE  = "idle.png"
MONSTER_SPRITE_SHOOT = "shoot.png"
MONSTER_SPRITE_DEAD  = "dead.png"

MONSTER_PROJECTILE_SPRITE = "projectile.png"

# ---------------------------------------------------------------------------
# Billboard size (world units) — used by the 3D renderer for each subtype.
# These are the defaults; individual monsters can override them via the
# Customise Sprites dialog (stored as sprite_width / sprite_height in their
# properties dict).
# ---------------------------------------------------------------------------

MONSTER_SPRITE_SIZES = {
    'human':  (128, 192),   # width, height — upright humanoid enemy
    'flying': (160, 160),    # wider, shorter — airborne creature
}

# Fallback used when monster_type is not listed above
MONSTER_SPRITE_SIZE_DEFAULT = (128, 128)

# ---------------------------------------------------------------------------
# Where a monster sees and shoots from, and where its body is
# ---------------------------------------------------------------------------
# A monster's pos is the centre of its billboard (the AI grounds it at
# floor + sprite_height / 2). Heights are offsets from that centre, as a
# share of the sprite's height, so they follow a resized sprite.

#: Eyes (line of sight) and muzzle (shots, projectiles): a human's are near
#: the top of the figure; a flying monster sees and spits from its middle.
MONSTER_EYE_RISE = {'human': 0.35, 'flying': 0.0}
MONSTER_EYE_RISE_DEFAULT = 0.35
#: The middle of the body, which shots aim at and crossfire tests against:
#: feet + 0.45 H, as the player's hit sphere (LogicCombat).
MONSTER_BODY_RISE = -0.05


def monster_sprite_height(props):
    try:
        return float(props.get('sprite_height', 128.0))
    except (TypeError, ValueError):
        return 128.0


def monster_eye_rise(props):
    """How far above a monster's pos its eyes and muzzle are."""
    share = MONSTER_EYE_RISE.get(props.get('monster_type', 'human'),
                                 MONSTER_EYE_RISE_DEFAULT)
    return share * monster_sprite_height(props)


def monster_body_rise(props):
    """How far above a monster's pos the middle of its body is (negative)."""
    return MONSTER_BODY_RISE * monster_sprite_height(props)

# ---------------------------------------------------------------------------
# Monster variants — per-type list of alternate sprite folder names.
#
# When a monster's 'variant' property is set to one of these values, the
# sprite path changes from:
#   assets/sprites/monsters/<monster_type>/<frame>.png
# to:
#   assets/sprites/monsters/<monster_type>/<variant>/<frame>.png
#
# The special value '<None>' (the default) means no variant — use the
# base folder.  Add more entries per type as new variant art is created.
# ---------------------------------------------------------------------------

MONSTER_VARIANTS = {
    'human':  ['variant1'],
    'flying': ['variant1'],
}

# ---------------------------------------------------------------------------
# Projectile constants  (flying monster ranged attack)
# ---------------------------------------------------------------------------
MONSTER_PROJECTILE_SPEED    = 512.0   # world-units / second
MONSTER_PROJECTILE_MAX_DIST = 2048  # despawn after travelling this far
MONSTER_PROJECTILE_SPRITE_SIZE = (40.0, 40.0)   # billboard size in world units

# ---------------------------------------------------------------------------
# Monster physics & collision
# ---------------------------------------------------------------------------
# Monsters fall by the live physics' gravity (engine.physics.world_gravity).
MONSTER_TERMINAL_VEL   = -500.0
MONSTER_MIN_WIDTH      = 200.0    # monsters are always at least 200px wide
MONSTER_WALL_MARGIN    = 100.0    # half of MONSTER_MIN_WIDTH — keep this far from wall surfaces
MONSTER_DEAD_FALL_SPEED = 300.0   # world-units/sec the dead sprite falls

# ---------------------------------------------------------------------------
# Patrol obstacle avoidance
# ---------------------------------------------------------------------------
# When a monster is blocked by walls for this many consecutive ticks,
# it will search for a nearby PathNode to detour around the obstacle.
MONSTER_STUCK_THRESHOLD  = 30    # ticks (~0.5s at 60fps) before detour kicks in
# Maximum distance (world units) to search for a detour node
MONSTER_DETOUR_RANGE     = 1024.0
# Sidestepping (MonsterAI._stuck_step; the same rule in the dense chase).
# A step "progresses" when it carries the monster at least this fraction of
# the step along the way it wanted to go -- a slide along a wall that runs
# nearly across that way, or no move at all, does not.
MONSTER_STUCK_PROGRESS   = 0.25
# This many ticks in a row without progress and the monster sidesteps:
# perpendicular to the way it wanted (left/right; a flyer first up, then
# down, then left, then right), for MONSTER_SIDESTEP_TICKS ticks, then tries
# its own way again. A sidestep that is itself blocked turns to the next
# side. AFTER + TICKS stays under MONSTER_STUCK_THRESHOLD, so a patrol
# sidesteps once before it looks for a detour PathNode.
MONSTER_SIDESTEP_AFTER   = 5
MONSTER_SIDESTEP_TICKS   = 20
# A spell of being stuck ends when the monster has got this much nearer its
# goal than it was when the spell began (world units): sliding back into the
# corner it sidestepped out of does not end it.
MONSTER_STUCK_CLEAR      = 32.0



# ---------------------------------------------------------------------------
# Per-monster-type shoot sounds (used by MonsterAI)
# ---------------------------------------------------------------------------
MONSTER_SHOOT_SOUNDS = {
    'human':  'shoot.wav',
    'flying': 'shoot_flying.wav',
}
MONSTER_SHOOT_SOUND_DEFAULT = 'shoot.wav'


# ---------------------------------------------------------------------------
# Team-based combat
# ---------------------------------------------------------------------------
# Monsters on different teams are enemies and will always attack one another
# first before targeting the player.  Same-team monsters never damage each
# other via crossfire.  The 'team' property is a string (e.g. "1", "2",
# "player") — leave empty for neutral / no-team behaviour.

# ---------------------------------------------------------------------------
# Flying monster bite attack (melee when very close)
# ---------------------------------------------------------------------------
# When a flying monster gets within this distance of its target, it switches
# from projectile shooting to a bite attack that deals double damage.
MONSTER_BITE_DISTANCE = 80.0    # world units — must be < MONSTER_STOP_DISTANCE
MONSTER_BITE_DAMAGE_MULT = 2.0  # bite deals 2× normal damage


# ---------------------------------------------------------------------------
# Alerts and investigation (engine.monster_alert)
# ---------------------------------------------------------------------------
# The icon over a monster's head reads out what its AI is doing right now
# (engine.monster_alert.icon_of): a yellow "!" while it has stopped to face
# something it noticed (investigation phase 'alert'), a yellow "?" while it
# goes to look and looks around, a red "!" for SEEN_ICON_SECONDS when it
# spots its target (then none while it chases), a red "?" while it searches where it
# last saw the player. The icon is the monster's ``alert_icon`` property.
ALERT_ICON_NONE = 0
ALERT_ICON_HEARD = 1          # yellow "!"
ALERT_ICON_SEEN = 2           # red "!"
ALERT_ICON_INVESTIGATING = 3  # yellow "?"
ALERT_ICON_LOST = 4           # red "?"

#: The 'alert' phase: a monster that noticed something stands and faces it
#: this long before it walks over to look (ALERTED_ALERT_SECONDS while more
#: alert). The one timer of that phase, behaviour and icon alike.
ALERT_SECONDS = 2.0
#: The red "!" shows when a monster spots its target (sight range entered,
#: or a glance caught the player), for at most this long; it goes on
#: chasing without it. Spotted again after losing sight: shown again.
SEEN_ICON_SECONDS = 1.0
#: How old a player noise may be and still be heard.
NOISE_HEARD_SECONDS = 2.0

#: Near enough the noise to stop and look around (flat distance for walkers).
INVESTIGATE_ARRIVE_DISTANCE = 64.0
#: Making no progress toward the noise this long: look around where it is.
INVESTIGATE_STUCK_SECONDS = 1.5
#: Progress smaller than this (units) does not count as getting closer.
INVESTIGATE_PROGRESS = 1.0
#: An investigation (from the "!" on) never lasts longer than this.
INVESTIGATE_MAX_SECONDS = 20.0
#: Looking around: this many quarter turns, each a turn then a pause, so the
#: monster's facing sweeps a full circle (4 x (0.4 + 0.6) = 4 s).
LOOK_AROUND_TURNS = 4
LOOK_AROUND_TURN_SECONDS = 0.4
LOOK_AROUND_PAUSE_SECONDS = 0.6
#: While investigating, a monster also glances along its facing: the player
#: within this range, inside this half-angle of where it faces and in clear
#: line of sight is spotted even beyond MONSTER_SIGHT_RANGE.
INVESTIGATE_LOOK_RANGE = 2048.0
INVESTIGATE_LOOK_HALF_ANGLE = 50.0
#: Back home (a monster with no patrol route) when this near its home.
HOME_ARRIVE_DISTANCE = 24.0

#: The icon billboard: its size (world units, about a quarter of a human
#: monster's 192-unit sprite), the gap over the sprite's top, and its bob.
ALERT_ICON_SIZE = (36.0, 48.0)
ALERT_ICON_GAP = 10.0
ALERT_ICON_BOB = 4.0
ALERT_ICON_BOB_HZ = 1.2
#: The icons' textures under assets/sprites/, by icon value.
ALERT_ICON_FILES = {
    ALERT_ICON_HEARD: 'alert_heard.png',
    ALERT_ICON_SEEN: 'alert_seen.png',
    ALERT_ICON_INVESTIGATING: 'alert_investigating.png',
    ALERT_ICON_LOST: 'alert_lost.png',
}
#: Walking home and making no progress this long: it stays where it is.
RETURN_STUCK_SECONDS = 6.0

#: How sure a monster is that the player is about (``state['awareness']``).
AWARENESS_CALM = 0
AWARENESS_SUSPICIOUS = 1
AWARENESS_CERTAIN = 2
AWARENESS_NAMES = ('calm', 'suspicious', 'certain')

#: After giving up an investigation or a search a monster stays more alert
#: this long: it hears this much further, and its 'alert' phase is shorter.
ALERTED_SECONDS = 30.0
ALERTED_HEARING_MULT = 1.5
ALERTED_ALERT_SECONDS = 1.0

#: Bodies: an awake monster that sees a dead one (within
#: MONSTER_SIGHT_RANGE, in clear line of sight) while it patrols or
#: investigates reacts once to each body: its 'alert' phase, then an
#: investigation centred on the body that looks around BODY_LOOK_EXTRA_TURNS
#: quarter turns longer and may last BODY_CAP_EXTRA_SECONDS longer. Looked
#: for every BODY_CHECK_SECONDS, and only while there are bodies.
BODY_LOOK_EXTRA_TURNS = 4
BODY_CAP_EXTRA_SECONDS = 10.0
BODY_CHECK_SECONDS = 0.25
#: A monster that sees another die goes to the spot straight away: its
#: 'alert' phase (facing it) is this short.
DEATH_ALERT_SECONDS = 0.5
#: A player's bullet striking, or projectile passing, within this of an awake
#: monster makes it investigate where the shot came from.
SHOT_NOTICE_RADIUS = 192.0
#: A sound's line to a listener (engine.monster_alert.sound_reaches) starts
#: this far above where it was made: a noise made at floor level lies on the
#: floor's top face, which would block every line from it.
SOUND_RISE = 16.0

# ---------------------------------------------------------------------------
# Doors (engine.monster_doors): human type monsters open them
# ---------------------------------------------------------------------------
#: How far ahead along its walk (beyond its own box) a walking monster looks
#: for a door in its way: a door met within this is opened, and waited for.
DOOR_REACH = 64.0
#: Waiting at a door that does not open (it is held, or stuck) this long,
#: the monster stops waiting for it and walks on as if it were a wall.
DOOR_WAIT_SECONDS = 6.0
#: A door a monster is in or about to pass through is kept open at least
#: this much longer (its open timer topped up) so it does not shut on it.
DOOR_HOLD_SECONDS = 1.0
#: How many doors a monster remembers having gone through (its way back).
DOOR_TRAIL_MAX = 8
#: The points remembered either side of a door it went through stand this
#: far beyond its box's reach of the door's plane: clear of the leaf.
DOOR_TRAIL_CLEAR = 32.0
#: Near enough one of those points to go on to the next.
DOOR_TRAIL_ARRIVE = 32.0
