"""Explosions: setting one off, and what it does when it ends.

An explosion is played by an Effect (engine.effect_entity). Setting one off
(:func:`explode_effect`) plays the EXPLOSION over whatever the Effect is: a
FIRE explodes and, by default (``return_after_explosion``), burns again once
the explosion has played -- the EffectStore hands the row back
(:meth:`~engine.effect_table.EffectStore.finish_explosions`, called every
tick by :func:`finish_explosions`). The authored ``effect_type`` is not
rewritten, so a playtest never leaves a FIRE saved as an EXPLOSION. With
``return_after_explosion`` off it becomes an EXPLOSION for good, as Explode
always used to do.

The editor's Effect panel plays the same explosion as a preview
(:func:`preview_explosion`): the store row alone, back to what was authored
when it ends, with no outputs fired.
"""

from __future__ import annotations

import math
import time

from .actor_filters import PASS_SHOTS
from .effect_entity import EFFECT_EXPLOSION
from .physics.rules import STANDARD_MASS
from .prop_entity import PROP_TYPES

#: The sound every explosion makes, from where it is, at its volume.
EXPLOSION_SOUND = 'assets/sounds/explode.mp3'


def _flag(value, default=True):
    if value is None:
        return bool(default)
    if isinstance(value, str):
        return value.strip().lower() not in ('0', 'false', 'no', 'off', '')
    return bool(value)


def returns_after_explosion(props) -> bool:
    """Whether an Effect that is not an EXPLOSION goes back to its own type
    once it has exploded (the default) rather than staying one."""
    return _flag(props.get('return_after_explosion', True))


def _turn(rotation):
    """The rotation ``[x, y, z]`` degrees a model is drawn with, as three
    rows (Y, then X, then Z, as the renderer applies them), or None for none."""
    try:
        rx, ry, rz = (float(rotation[0]), float(rotation[1]), float(rotation[2]))
    except (TypeError, ValueError, IndexError):
        return None
    if not (rx or ry or rz):
        return None
    cx, sx = math.cos(math.radians(rx)), math.sin(math.radians(rx))
    cy, sy = math.cos(math.radians(ry)), math.sin(math.radians(ry))
    cz, sz = math.cos(math.radians(rz)), math.sin(math.radians(rz))
    y = ((cy, 0.0, sy), (0.0, 1.0, 0.0), (-sy, 0.0, cy))
    x = ((1.0, 0.0, 0.0), (0.0, cx, -sx), (0.0, sx, cx))
    z = ((cz, -sz, 0.0), (sz, cz, 0.0), (0.0, 0.0, 1.0))

    def mul(a, b):
        return tuple(tuple(sum(a[i][k] * b[k][j] for k in range(3)) for j in range(3))
                     for i in range(3))
    return mul(mul(y, x), z)


def _rotate(turn, v):
    return tuple(turn[i][0] * v[0] + turn[i][1] * v[1] + turn[i][2] * v[2]
                 for i in range(3))


def _rotate_back(turn, v):
    return tuple(turn[0][i] * v[0] + turn[1][i] * v[1] + turn[2][i] * v[2]
                 for i in range(3))


def _position(thing):
    pos = thing.pos
    try:
        return [float(pos.x), float(pos.y), float(pos.z)]
    except AttributeError:
        return [float(pos[0]), float(pos[1]), float(pos[2])]


def explosion_volume(props) -> float:
    """How loud an explosion is, 0..1 (``explosion_volume``; default 1).
    A map saved before the volume existed says ``silent``: that is 0."""
    raw = props.get('explosion_volume')
    if raw is None:
        return 0.0 if _flag(props.get('silent', False), False) else 1.0
    try:
        volume = float(raw)
    except (TypeError, ValueError):
        return 1.0
    if volume != volume:                    # NaN
        return 1.0
    return max(0.0, min(1.0, volume))


#: How hard an explosion shakes the screen at its centre, 0..1
#: (``explosion_shake``; :mod:`engine.shake`), unless it says otherwise.
EXPLOSION_SHAKE = 0.6
#: The shake fades to nothing this many blast radii from the explosion...
SHAKE_REACH_RADII = 4.0
#: ...and never closer than this (units): a harmless fireball still rattles
#: the view of someone standing beside it.
SHAKE_MIN_REACH = 768.0
#: Seconds a shake lasts: a faint one the first, a full one the second.
SHAKE_DURATION = (0.35, 0.9)
#: How loud an explosion is to monsters: the noise reaches this many times a
#: monster's hearing range (gunfire is about 1), so they may come to look.
EXPLOSION_LOUDNESS = 2.0


def explosion_shake(props) -> float:
    """How hard an explosion shakes the screen at its centre, 0..1
    (``explosion_shake``; default :data:`EXPLOSION_SHAKE`; 0 never shakes)."""
    raw = props.get('explosion_shake')
    if raw is None:
        return EXPLOSION_SHAKE
    try:
        value = float(raw)
    except (TypeError, ValueError):
        return EXPLOSION_SHAKE
    if value != value:                      # NaN
        return EXPLOSION_SHAKE
    return max(0.0, min(1.0, value))


def shake_for_explosion(logic, centre, radius, strength, now=None):
    """Shake the screen for an explosion at *centre*: *strength* at the
    blast, fading with the player's distance from it to nothing at
    :data:`SHAKE_REACH_RADII` times its *radius* (at least
    :data:`SHAKE_MIN_REACH`), and lasting longer the harder it is. Purely
    visual (engine.shake). Returns the intensity started (0: none)."""
    shaker = getattr(logic, 'shake_runtime', None)
    runtime = getattr(logic, 'player_runtime', None)
    player = getattr(runtime, 'player', None) if runtime is not None else None
    if shaker is None or player is None or strength <= 0.0:
        return 0.0
    try:
        px, py, pz = float(player.pos.x), float(player.pos.y), float(player.pos.z)
        cx, cy, cz = (float(v) for v in centre)
    except (TypeError, ValueError, AttributeError):
        return 0.0
    reach = max(float(radius) * SHAKE_REACH_RADII, SHAKE_MIN_REACH)
    d = ((px - cx) ** 2 + (py - cy) ** 2 + (pz - cz) ** 2) ** 0.5
    if not d < reach:
        return 0.0
    near = 1.0 - d / reach
    intensity = min(1.0, float(strength) * near * near)
    if intensity <= 0.0:
        return 0.0
    lo, hi = SHAKE_DURATION
    shaker.start(intensity, lo + (hi - lo) * intensity, now)
    return intensity


def queue_explosion_sound(game_state, effect):
    """Play the explosion's sound from where it is (positional: panned and
    fading with distance), at its ``explosion_volume``."""
    volume = explosion_volume(effect.properties)
    if game_state is None or volume <= 0.0:
        return
    game_state.queue_sound({
        'action': 'play',
        'file': EXPLOSION_SOUND,
        'volume': volume,
        'position': _position(effect),
    })


#: An Effect's blast: what its explosion does to the world around it.
#:
#: * ``explosion_damage`` -- damage dealt to everything within the radius
#:   that the blast can see (walls stop it): the player, monsters, and
#:   explosive Props, which may go off in turn;
#: * ``explosion_radius`` -- world units, from the explosion's centre;
#: * ``explosion_force`` -- the push at the centre (world units a second for
#:   a body of the standard mass, 20 kg: :data:`engine.physics.rules.STANDARD_MASS`;
#:   a heavier one is moved less), falling to nothing at the radius. Monsters, the
#:   player and Props with physics on are shoved away; a Prop with physics
#:   off is never moved, nor is anything when physics is off for the session.
#:
#: An Effect does no damage and pushes nothing unless it is given some: an
#: explosion is harmless until it is told otherwise.
BLAST_DEFAULTS = {
    'explosion_damage': 0,
    'explosion_radius': 192.0,
    'explosion_force': 0.0,
}

#: The most a blast setting can be, whatever is authored. A value that is not
#: a finite number (NaN, ``"inf"``) is the default instead; one above its
#: maximum is the maximum. 4096 units of radius is eight grid cells -- far past
#: any room -- and keeps the radius queries bounded; 20000 units a second at
#: the centre already throws a 20 kg body clean across a large map, so
#: more only feeds the physics broad phase velocities it cannot use (the cost
#: of a swept box grows with the square of speed); and a million damage kills
#: anything while staying a number ``int()`` can round.
BLAST_MAXIMUMS = {
    'explosion_damage': 1.0e6,
    'explosion_radius': 4096.0,
    'explosion_force': 20000.0,
}


def _finite(value, default):
    """*value* as a float, or *default* when it is not a finite number."""
    try:
        value = float(value)
    except (TypeError, ValueError, OverflowError):
        return float(default)
    return value if math.isfinite(value) else float(default)


def _blast_number(props, key):
    value = _finite(props.get(key, BLAST_DEFAULTS[key]), BLAST_DEFAULTS[key])
    return min(max(value, 0.0), BLAST_MAXIMUMS[key])


def blast_settings(props):
    """``(damage, radius, force)`` of an Effect's blast."""
    return (_blast_number(props, 'explosion_damage'),
            _blast_number(props, 'explosion_radius'),
            _blast_number(props, 'explosion_force'))


def blast_centre(effect):
    """Where an Effect's blast comes from: the middle of its fireball. An
    EXPLOSION stands on its position (its fireball rises from it); any other
    type is centred on it."""
    x, y, z = _position(effect)
    props = effect.properties
    if str(props.get('effect_type', 'FIRE')).strip().upper() == EFFECT_EXPLOSION:
        try:
            y += float(props.get('height', 46.0)) * 0.5
        except (TypeError, ValueError):
            pass
    return (x, y, z)


def explode_effect(effect, logic, now=None, source=None):
    """Set *effect* off in a running game: play its explosion and sound,
    fire ``OnExplode`` (and ``OnChanged`` if it became an EXPLOSION for
    good), and apply its blast (:data:`BLAST_DEFAULTS`) -- the one way
    anything explodes, barrels included. Returns the type it will go back
    to when the explosion ends."""
    now = time.perf_counter() if now is None else now
    props = effect.properties
    current = str(props.get('effect_type', 'FIRE') or 'FIRE').strip().upper()
    became_explosion = False
    if current != EFFECT_EXPLOSION and returns_after_explosion(props):
        return_to = current
    else:
        if current != EFFECT_EXPLOSION:
            props['effect_type'] = EFFECT_EXPLOSION
            became_explosion = True
        props['preview'] = False
        return_to = EFFECT_EXPLOSION          # dormant again once it has played
    logic.session_runtime.effect_store.trigger_explosion(
        effect, now, return_to=return_to)
    queue_explosion_sound(logic.game_state, effect)
    shake_for_explosion(logic, blast_centre(effect), blast_settings(props)[1],
                        explosion_shake(props), now)
    combat = getattr(logic, 'combat_runtime', None)
    if combat is not None:
        combat._emit_noise_event(blast_centre(effect), source='explosion',
                                 loudness=EXPLOSION_LOUDNESS)
    io = logic.io_manager
    if io is not None:
        io.fire_output(effect, 'OnExplode')
        if became_explosion:
            io.fire_output(effect, 'OnChanged', value=EFFECT_EXPLOSION)
    damage, radius, force = blast_settings(props)
    if radius > 0.0 and (damage > 0.0 or force > 0.0):
        runtime = getattr(logic, 'explosion_runtime', None)
        if runtime is not None:
            runtime.blast(blast_centre(effect), radius, damage, force, now, source=source)
    return return_to


def preview_explosion(effect, effect_store, game_state=None, now=None):
    """Play *effect*'s explosion in the editor: the store row only, back to
    the authored type when it has played; nothing authored changes and no
    output fires. The caller holds the logic thread's tick lock."""
    now = time.perf_counter() if now is None else now
    authored = str(effect.properties.get('effect_type', 'FIRE') or 'FIRE')
    effect_store.trigger_explosion(effect, now, return_to=authored)
    queue_explosion_sound(game_state, effect)


def finish_explosions(logic, now=None):
    """Hand every explosion that has played back to its type (once a tick).

    In a game each fires ``OnExplodeFinished``. Nothing to do -- the usual
    case -- costs one dict check."""
    store = logic.session_runtime.effect_store
    now = time.perf_counter() if now is None else now
    finished = store.finish_explosions(now)
    if finished and logic.session_runtime.play_mode and logic.io_manager is not None:
        for effect, _type in finished:
            logic.io_manager.fire_output(effect, 'OnExplodeFinished')
    if finished:
        runtime = getattr(logic, 'explosion_runtime', None)
        if runtime is not None and runtime.transient:
            runtime.spent(finished, now)
    return finished


# ---------------------------------------------------------------------------
# Explosive Props (barrels)
# ---------------------------------------------------------------------------

#: Authored settings of an explosive Prop, and their defaults:
#:
#: * ``explosive`` -- whether damage can set it off at all;
#: * ``explosive_health`` -- damage it takes, in total, before it explodes;
#: * ``explosion_damage``, ``explosion_radius``, ``explosion_force`` and
#:   ``explosion_volume`` -- its explosion's. When the barrel explodes its
#:   model is removed and, at that same moment, an EXPLOSION Effect is
#:   spawned where the model was, carrying these, and set off: the Effect's
#:   explosion (:func:`explode_effect`) is the fireball, light, sound and
#:   sparks, and the blast (:data:`BLAST_DEFAULTS`). The barrel has no
#:   explosion of its own.
EXPLOSIVE_DEFAULTS = {
    'explosive': False,
    'explosive_health': 20,
    'explosion_damage': 60,
    'explosion_radius': 192.0,
    'explosion_force': 400.0,
    'explosion_volume': 1.0,
    'explosion_shake': EXPLOSION_SHAKE,
    'burn_time': 4.0,
    'fuse': 'damage',
    'wreck': 'pieces',
    'husk_launch': 420.0,
    'husk_time': 10.0,
    'debris': 6,
    'scorch': True,
    'impact_damage': True,
    'heat_haze': True,
}

#: The barrel's life after its health is gone:
#:
#: * ``burn_time`` -- seconds it burns first, a fire on top and the fire's
#:   loop playing, before it explodes (``OnBurn`` as it catches); 0
#:   explodes at once.
#: * ``fuse`` -- how the burn goes (needs a ``burn_time``). ``'damage'``
#:   (the default): it catches fire when it is nearly out of health
#:   (:data:`IGNITE_SHARE` of it gone), each further hit shortens the burn
#:   by the share of the health left it takes, and one hit of its whole
#:   health sets it off at once. ``'fixed'``: it catches once its health
#:   is gone and burns the whole ``burn_time``; more damage does not hurry
#:   it. Either way the fire burns straight up from the barrel's highest
#:   point as it is now (its top standing, its side lying down) and goes
#:   with it, and nothing puts it out: a barrel on fire always explodes
#:   when its time is up.
#: * ``wreck`` -- what is left. ``'pieces'`` (the default): the model goes
#:   and only the debris is left. ``'husk'``: the barrel stays, scorched,
#:   knocked over with :data:`HUSK_KNOCK` -- a skid, a small hop at most.
#:   ``'launched'``: it is thrown at ``husk_launch`` units a second. Which
#:   way a husk goes follows where it stands (:meth:`ExplosionRuntime._throw`):
#:   up only from a standing barrel with room above, along its length when
#:   it lies, and away from a wall beside it. A husk lies for
#:   ``husk_time`` seconds before it goes; it needs physics, and without
#:   it the model goes as for pieces. (Older maps' ``leaves_husk``: true
#:   is ``'launched'``, false ``'pieces'``.)
#: * ``debris`` -- pieces of the barrel's wall thrown out, simulated
#:   bodies that tumble, settle and go after :data:`DEBRIS_TIME`. Only a
#:   barrel that breaks (``'pieces'``) throws them: a husk stays whole.
#: * ``scorch`` -- a burn mark on the floor under it, fading as blood does.
#: * ``impact_damage`` -- a hard knock damages it: from
#:   :data:`IMPACT_MIN_SPEED` up to all its health at
#:   :data:`IMPACT_FULL_SPEED` (units a second, along the contact). A
#:   barrel dropped from high enough, or hurled into a wall by a blast,
#:   goes off.
#:
#: The explosion itself -- fireball, sparks, light, sound, shake and the
#: blast -- is the EXPLOSION Effect's, as before.
BURN_FIRE_LOOK = {
    'effect_type': 'FIRE',
    'width': 52.0,
    'height': 80.0,
    'light_enabled': True,
    'light_radius': 192.0,
    'light_intensity': 2.0,
    'emitter': 'SMOKE',
}
#: How far the flame's foot sinks into the barrel it burns on.
BURN_FIRE_SINK = 10.0
#: The flame burns what touches it -- the player or a monster in it (its
#: drawn width less its ragged edges, BURN_REACH of it, its whole height):
#: BURN_DAMAGE every BURN_PULSE seconds, blamed on whoever lit the barrel.
BURN_DAMAGE = 5
BURN_PULSE = 0.5
BURN_REACH = 0.3
FIRE_LOOP_SOUND = 'assets/sounds/fireloop.mp3'
#: The husk: how dark it is drawn, and how it is thrown (units a second up,
#: radians a second of tumble), less for a heavier barrel.
HUSK_TINT = [0.22, 0.2, 0.18]
HUSK_LAUNCH = 420.0
HUSK_TUMBLE = 7.0
#: A husk that stays: knocked over and skidding, at most a small hop.
HUSK_KNOCK = 150.0
HUSK_KNOCK_TUMBLE = 2.5
#: Where a husk looks for walls beside it (this far past its side), and the
#: room above it that lets it fly up (a fraction of the way with less).
HUSK_WALL_REACH = 24.0
HUSK_HEADROOM = 160.0
#: Blame for a barrel the player set off (a monster to blame is the monster
#: itself). Its blast counts as the player's: monsters it hurts turn on the
#: player, and barrels it sets off are the player's too.
BLAME_PLAYER = 'player'
#: The fuse that damage hurries: it catches with this share of its health
#: gone -- nearly out of it.
IGNITE_SHARE = 0.75
WRECKS = ('pieces', 'husk', 'launched')
FUSES = ('fixed', 'damage')
#: The debris: its model, how long each piece lies, and how hard it is thrown.
DEBRIS_MODEL_PATH = 'assets/models/barrel_shard.obj'
DEBRIS_TIME = 6.0
DEBRIS_SPEED = 380.0
DEBRIS_MAX = 8
#: The scorch mark's image, and its size against the blast radius.
SCORCH_IMAGE = 'scorch_01.png'
SCORCH_FRACTION = 0.55
#: Impact damage.
IMPACT_MIN_SPEED = 450.0
IMPACT_FULL_SPEED = 950.0

#: How the Effect a barrel spawns looks: a burst of sparks and a flash of
#: light. Its size follows the blast radius (BARREL_FIREBALL_FRACTION of it;
#: the fireball grows to three times that while it plays).
BARREL_EFFECT_LOOK = {
    'effect_type': EFFECT_EXPLOSION,
    'preview': False,
    'lifetime': 0.9,
    'emitter': 'SPARKS',
    'light_enabled': True,
    'light_intensity': 3.0,
}
BARREL_FIREBALL_FRACTION = 0.3
#: Hiding the model as it goes: the fireball is at least this many times the
#: barrel's own size, and opens BARREL_SKIP of the way into its playback --
#: already a solid core, at about twice its brightness from the flash -- so
#: from its first frame it covers the place where the model was.
BARREL_COVER = 1.5
BARREL_SKIP = 0.12


def barrel_effect(prop, base, model_size=(0.0, 0.0)):
    """The EXPLOSION Effect *prop* spawns when it goes, standing at *base*
    (where its model was), with the barrel's explosion settings; sized to
    cover the model (*model_size*: its width and height)."""
    from .effect_entity import Effect
    props = prop.properties
    radius = _number(props, 'explosion_radius')
    cover_w, cover_h = (BARREL_COVER * float(v) for v in model_size)
    settings = dict(BARREL_EFFECT_LOOK)
    settings.update({
        'name': '%s_explosion' % (props.get('name') or 'barrel'),
        'width': max(radius * BARREL_FIREBALL_FRACTION, cover_w, 16.0),
        'height': max(radius * BARREL_FIREBALL_FRACTION, cover_h, 16.0),
        'explosion_skip': BARREL_SKIP,
        'light_radius': max(radius * 2.0, 128.0),
        'explosion_damage': _number(props, 'explosion_damage'),
        'explosion_radius': radius,
        'explosion_force': _number(props, 'explosion_force'),
        'explosion_volume': explosion_volume(
            {'explosion_volume': props.get('explosion_volume', 1.0)}),
        'explosion_shake': explosion_shake(props),
        'heat_haze': _flag(props.get('heat_haze', True), True),
    })
    return Effect(pos=[float(v) for v in base], properties=settings)


#: A projectile's explosion (a rocket's, :mod:`engine.items` ``gun3``) is
#: the barrel's: the same EXPLOSION Effect look, sized by its blast radius.
#: The Effect is spawned where the projectile stopped and taken away again
#: :data:`TRANSIENT_LINGER` seconds after it has played, so a long fight
#: does not leave one behind per shot.
TRANSIENT_LINGER = 1.5
#: A projectile's fireball is this share of its blast radius across (a
#: barrel's is BARREL_FIREBALL_FRACTION): a rocket's blast is all fireball.
PROJECTILE_FIREBALL_FRACTION = 0.6


def projectile_effect(centre, radius, name):
    """The EXPLOSION Effect a projectile sets off at *centre* (the middle of
    its fireball), sized by its blast *radius*. It carries the radius (the
    screen shake reads it) but no damage or push: those are the blast's
    (:meth:`ExplosionRuntime.explode_at`), which falls off with distance."""
    from .effect_entity import Effect
    size = max(radius * PROJECTILE_FIREBALL_FRACTION, 16.0)
    settings = dict(BARREL_EFFECT_LOOK)
    settings.update({
        'name': name,
        'width': size,
        'height': size,
        'explosion_skip': BARREL_SKIP,
        'light_radius': max(radius * 3.0, 128.0),
        'explosion_damage': 0,
        'explosion_radius': radius,
        'explosion_force': 0.0,
        'explosion_volume': 1.0,
        'explosion_shake': EXPLOSION_SHAKE,
        'heat_haze': True,
    })
    # Stands on its base: the blast centre is half its height above it.
    base = [float(centre[0]), float(centre[1]) - size * 0.5, float(centre[2])]
    return Effect(pos=base, properties=settings)


def _number(props, key):
    value = _finite(props.get(key, EXPLOSIVE_DEFAULTS[key]), EXPLOSIVE_DEFAULTS[key])
    if key in BLAST_MAXIMUMS:
        return min(max(value, 0.0), BLAST_MAXIMUMS[key])
    return value


def _setting(props, key):
    """One of a barrel's numbers (burn and husk time, debris), never
    negative; its default when it is not a finite number."""
    default = EXPLOSIVE_DEFAULTS[key]
    return max(_finite(props.get(key, default), default), 0.0)


def wreck_of(props) -> str:
    """What a barrel leaves (one of :data:`WRECKS`): its ``wreck``; for a
    map from before that setting, its ``leaves_husk``."""
    value = props.get('wreck')
    if value in WRECKS:
        return value
    if 'leaves_husk' in props:
        return 'launched' if _flag(props.get('leaves_husk'), True) else 'pieces'
    return EXPLOSIVE_DEFAULTS['wreck']


def fuse_of(props) -> str:
    """How a barrel's burn goes (one of :data:`FUSES`)."""
    value = props.get('fuse')
    return value if value in FUSES else EXPLOSIVE_DEFAULTS['fuse']


def _set_tint(prop, tint):
    props = prop.properties
    if tint is None:
        props.pop('tint', None)
    else:
        props['tint'] = list(tint)


def is_explosive(thing) -> bool:
    props = getattr(thing, 'properties', None)
    return (isinstance(props, dict) and props.get('type') in PROP_TYPES
            and _flag(props.get('explosive', False), False))


class ExplosionRuntime:
    """Explosive Props in a running game: the damage they have taken, the
    explosions waiting to go off, and what Play must put back when it stops;
    and the blast every exploding Effect applies (:meth:`blast`).

    Damage reaches a barrel from a shot (:meth:`trace` / :meth:`point_hit`,
    asked by the hitscan and the projectiles), the ``Damage`` input, or a
    blast. Once a barrel has taken ``explosive_health`` it explodes -- at
    once when shot, :data:`CHAIN_DELAY` later when caught in a neighbour's
    blast, so a row of barrels goes up one after another. Exploding removes
    the model (hidden, its collision gone) and, at that same moment, spawns
    an EXPLOSION Effect where the model was and sets it off
    (:func:`barrel_effect`, :func:`explode_effect`): the Effect does
    everything else.

    Everything here is per session: :meth:`stop` shows the barrels again,
    and the Effects they spawned are session Things, removed when Play
    stops -- the map is as authored.
    Nothing costs anything on a map without explosive Props: every entry
    point returns at its first check.
    """

    #: Seconds between a barrel caught in a blast and its own explosion.
    CHAIN_DELAY = 0.15
    #: Monsters and the player are pushed by this fraction of the force;
    #: physics bodies take all of it. A monster's share is then scaled by
    #: its mass, as a body's is (STANDARD_MASS / its mass, kilograms).
    ACTOR_PUSH = 0.8
    #: Upward share of the player's push: a blast lifts as it shoves.
    PLAYER_LIFT = 0.35

    def __init__(self, logic):
        self.logic = logic
        self.damage_taken = {}          # id(prop) -> damage so far
        self.pending = []               # [(when, prop)]
        self.exploded = {}              # id(prop) -> (prop, hidden before)
        self.burning = {}               # id(prop) -> [prop, when it goes, fire Effect]
        self.husks = {}                 # id(prop) -> [prop, when it goes, tint before]
        self.tinted = {}                # id(prop) -> (prop, tint before): put back at stop
        self.debris = []                # [[piece, when it goes]]
        self.blame = {}                 # id(prop) -> who set it off (see BLAME_PLAYER)
        self._scald_due = None          # when burning barrels' flames next burn
        self._clock = None              # when update() last ran
        self._heard = None              # what impact damage listens on
        self._serial = 0                # the debris' fixed sequence
        self._bounds = {}               # model path -> local (min, max) or None
        self._explosives = None         # (key, [props]) cache
        self.scans = 0                  # thing-list scans by explosives()
        self.sight_tests = 0            # chain-reaction line-of-sight tests
        #: Effects a projectile's explosion spawned (explode_at), by id:
        #: taken away once played (spent), when they are due.
        self.transient = {}             # id(effect) -> effect
        self.transient_due = []         # [(when, effect)]

    # -- session ----------------------------------------------------------

    def start(self):
        self.damage_taken.clear()
        self.pending.clear()
        self.exploded.clear()
        self.burning.clear()
        self.husks.clear()
        self.tinted.clear()
        self.debris.clear()
        self.blame.clear()
        self._scald_due = None
        self._clock = None
        self._heard = None
        self._serial = 0
        self._explosives = None
        self.transient = {}
        self.transient_due = []

    def stop(self):
        """Put the barrels back as authored (the Effects they spawned are
        session Things: the session removes them). Returns whether any
        changed."""
        from .spatial import set_authored_flag
        changed = bool(self.exploded or self.burning)
        for key in tuple(self.burning):
            self._put_out(key)
        for prop, tint in self.tinted.values():
            _set_tint(prop, tint)
        for prop, was_hidden in self.exploded.values():
            set_authored_flag(prop, 'hidden', was_hidden)
        self.start()
        return changed

    # -- saved games -------------------------------------------------------

    def capture(self, now=None):
        """What a saved game keeps of the barrels, by entity id: damage
        taken, a barrel burning (seconds left), one blown up (and whether
        it was hidden before), a husk (seconds left, its tint before).
        Debris is left out: it is gone in a few seconds anyway."""
        now = time.perf_counter() if now is None else now

        def ident(prop):
            return str(prop.properties.get('id') or '')

        out = {'damage': {}, 'burning': {}, 'exploded': {}, 'husks': {}}
        for key, taken in self.damage_taken.items():
            prop = self._by_key(key)
            if prop is not None and ident(prop):
                out['damage'][ident(prop)] = float(taken)
        for prop, when, _fire in self.burning.values():
            if ident(prop):
                out['burning'][ident(prop)] = max(when - now, 0.0)
        for prop, was_hidden in self.exploded.values():
            if ident(prop):
                out['exploded'][ident(prop)] = bool(was_hidden)
        for prop, when, tint in self.husks.values():
            if ident(prop):
                out['husks'][ident(prop)] = {'left': max(when - now, 0.0),
                                             'tint': list(tint) if tint is not None else None}
        return out

    def restore(self, data, now=None):
        """Put back what :meth:`capture` kept, onto the restored world."""
        if not isinstance(data, dict):
            return
        now = time.perf_counter() if now is None else now
        for key in tuple(self.burning):
            self._put_out(key)
        self.start()
        things = {str(t.properties.get('id')): t
                  for t in self.logic.editor_state.things
                  if isinstance(getattr(t, 'properties', None), dict)
                  and t.properties.get('id')}

        def items(name):
            value = data.get(name)
            return value.items() if isinstance(value, dict) else ()

        for ident, was_hidden in items('exploded'):
            prop = things.get(ident)
            if prop is not None:
                self.exploded[id(prop)] = (prop, bool(was_hidden))
        for ident, saved in items('husks'):
            prop = things.get(ident)
            if prop is not None and isinstance(saved, dict):
                self.husks[id(prop)] = [prop, now + _finite(saved.get('left'), 0.0),
                                        saved.get('tint')]
                self.tinted[id(prop)] = (prop, saved.get('tint'))
        for ident, taken in items('damage'):
            prop = things.get(ident)
            if prop is not None:
                self.damage_taken[id(prop)] = _finite(taken, 0.0)
        for ident, left in items('burning'):
            prop = things.get(ident)
            if prop is not None and id(prop) not in self.exploded:
                self._ignite(prop, now + _finite(left, 0.0), quiet=True)
        self._explosives = None

    def _by_key(self, key):
        for prop in self.explosives():
            if id(prop) == key:
                return prop
        return None

    # -- which Props -------------------------------------------------------

    def explosives(self):
        """The explosive Props still standing (cached per thing list).

        The thing list is scanned only when it is a different list or its
        length changed; a barrel that explodes leaves the cached list itself
        (:meth:`explode_prop`), so a chain of explosions never rescans the
        world."""
        things = self.logic.editor_state.things
        key = (id(things), len(things))
        cached = self._explosives
        if cached is None or cached[0] != key:
            self.scans += 1
            exploded = self.exploded
            standing = [t for t in things
                        if is_explosive(t) and id(t) not in exploded]
            cached = self._explosives = (key, standing)
        return cached[1]

    def _key(self):
        things = self.logic.editor_state.things
        return (id(things), len(things))

    def _after_membership(self, before, changed):
        """The thing list changed by *changed* (none of them explosive: a
        fire, a fireball, debris): the cached standing list is still right,
        so it is carried over to the new length instead of rescanning."""
        cached = self._explosives
        if (cached is not None and cached[0] == before
                and not any(is_explosive(thing) for thing in changed)):
            self._explosives = (self._key(), cached[1])

    def _drop_explosive(self, prop):
        """Take *prop* out of the cached standing list, if it is there."""
        cached = self._explosives
        if cached is None:
            return
        standing = cached[1]
        for i, other in enumerate(standing):
            if other is prop:
                del standing[i]
                return

    def _model_box(self, prop):
        """*prop*'s model as the renderer places it: ``(lo, hi, scale, pos,
        turn)`` -- its bounds in model space, its scale, its position, and its
        rotation as three rows (None when it is not turned). The renderer's
        order: turn by Y, then X, then Z (degrees ``rotation`` [x, y, z]),
        after scaling; a toppled barrel's ``rotation`` is written by physics."""
        props = prop.properties
        path = props.get('model_path', '')
        if path not in self._bounds:
            self._bounds[path] = self.logic.collision_runtime.compute_model_bounds(path)
        bounds = self._bounds[path]
        scale = props.get('scale', 1.0)
        if isinstance(scale, (int, float)):
            scale = (scale, scale, scale)
        scale = tuple(float(v) or 1.0 for v in scale[:3])
        if bounds:
            lo, hi = (tuple(float(v) for v in bounds[0]),
                      tuple(float(v) for v in bounds[1]))
        else:
            lo, hi = (-32.0, 0.0, -32.0), (32.0, 64.0, 32.0)
        return lo, hi, scale, _position(prop), _turn(props.get('rotation'))

    def box(self, prop):
        """*prop*'s world box ``(lo, hi)``: around its model's bounds, scaled
        and turned as it is drawn (a barrel lying on its side is a long low
        box, not an upright one)."""
        lo, hi, scale, (x, y, z), turn = self._model_box(prop)
        if turn is None:
            return ((x + lo[0] * scale[0], y + lo[1] * scale[1], z + lo[2] * scale[2]),
                    (x + hi[0] * scale[0], y + hi[1] * scale[1], z + hi[2] * scale[2]))
        corners = [_rotate(turn, (cx * scale[0], cy * scale[1], cz * scale[2]))
                   for cx in (lo[0], hi[0]) for cy in (lo[1], hi[1]) for cz in (lo[2], hi[2])]
        return (tuple(min(c[i] for c in corners) + (x, y, z)[i] for i in range(3)),
                tuple(max(c[i] for c in corners) + (x, y, z)[i] for i in range(3)))

    def _to_model(self, prop, point, direction=None):
        """*point* (and *direction*) in *prop*'s model space, with its bounds:
        ``(lo, hi, point, direction)``. A distance along a ray is the same in
        both spaces."""
        lo, hi, scale, pos, turn = self._model_box(prop)
        rel = tuple(float(point[i]) - pos[i] for i in range(3))
        if turn is not None:
            rel = _rotate_back(turn, rel)
        local = tuple(rel[i] / scale[i] for i in range(3))
        if direction is None:
            return lo, hi, local, None
        d = tuple(float(direction[i]) for i in range(3))
        if turn is not None:
            d = _rotate_back(turn, d)
        return lo, hi, local, tuple(d[i] / scale[i] for i in range(3))

    def centre(self, prop):
        lo, hi = self.box(prop)
        return tuple((a + b) * 0.5 for a, b in zip(lo, hi))

    # -- shots ------------------------------------------------------------

    def trace(self, origin, direction, reach):
        """The nearest explosive Prop a ray meets within *reach*:
        ``(prop, distance)``, or None. Against each model's own box, turned
        as it is drawn: the whole barrel is hit, standing or lying."""
        standing = self.explosives()
        if not standing:
            return None
        best = None
        for prop in standing:
            lo, hi, o, d = self._to_model(prop, origin, direction)
            t0, t1 = 0.0, float(reach)
            for axis in range(3):
                if abs(d[axis]) < 1e-12:
                    if o[axis] < lo[axis] or o[axis] > hi[axis]:
                        t0 = t1 + 1.0
                        break
                    continue
                n = (lo[axis] - o[axis]) / d[axis]
                f = (hi[axis] - o[axis]) / d[axis]
                if n > f:
                    n, f = f, n
                t0, t1 = max(t0, n), min(t1, f)
                if t0 > t1:
                    break
            if t0 <= t1 and (best is None or t0 < best[1]):
                best = (prop, t0)
        return best

    def point_hit(self, x, y, z):
        """The explosive Prop whose model box (turned as it is drawn) holds
        the point, or None."""
        standing = self.explosives()
        if not standing:
            return None
        for prop in standing:
            lo, hi, p, _d = self._to_model(prop, (x, y, z))
            if all(lo[i] <= p[i] <= hi[i] for i in range(3)):
                return prop
        return None

    # -- damage -----------------------------------------------------------

    def damage_prop(self, prop, amount, delay=0.0, now=None, source=None):
        """Add *amount* of damage to an explosive Prop; once it has taken its
        ``explosive_health`` it explodes, *delay* seconds from now. Cheap
        and lock-free: the explosion itself runs in :meth:`update`.

        *source* is who did it: :data:`BLAME_PLAYER`, a monster, or None.
        The hit that sets it going takes the blame for its blast (a fixed
        fuse, once lit, keeps who lit it; a hurried one, whoever hurries it
        last)."""
        key = id(prop)
        if key in self.exploded or not is_explosive(prop):
            return False
        props = prop.properties
        hurried = fuse_of(props) == 'damage'
        if key in self.burning and not hurried:
            return True                 # already going: it goes when it goes
        if source is not None:
            self.blame[key] = source
        amount = max(_finite(amount, 0.0), 0.0)
        taken = self.damage_taken.get(key, 0.0) + amount
        self.damage_taken[key] = taken
        health = max(_number(props, 'explosive_health'), 1e-6)
        burn = _setting(props, 'burn_time')
        now = time.perf_counter() if now is None else now
        due = now + max(_finite(delay, 0.0), 0.0)
        if key in self.burning:
            # A hurried fuse: each hit takes its share of the health left
            # off the burn; one of its whole health sets it off.
            entry = self.burning[key]
            if amount >= health:
                entry[1] = min(entry[1], due)
            elif amount > 0.0:
                entry[1] -= burn * amount / (health * (1.0 - IGNITE_SHARE))
            return True
        if any(p is prop for _when, p in self.pending):
            return True
        if hurried and burn > 0.0 and amount < health:
            if taken < health * IGNITE_SHARE:
                return False
            left = (health - taken) / (health * (1.0 - IGNITE_SHARE))
            if left > 0.0:
                self._ignite(prop, due + burn * min(left, 1.0))
                return True
        elif taken < health:
            return False
        elif burn > 0.0 and not hurried:
            self._ignite(prop, due + burn)
            return True
        self.pending.append((due, prop))
        return True

    # -- burning ----------------------------------------------------------

    def _ignite(self, prop, when, quiet=False):
        """*prop* catches fire, to explode at *when*: a FIRE Effect on its
        top, following it, and the fire's loop from there."""
        from .effect_entity import Effect
        logic = self.logic
        lo, hi = self.box(prop)
        props = dict(BURN_FIRE_LOOK)
        props['name'] = '%s_fire' % (prop.properties.get('name') or 'barrel')
        top = self._fire_spot(prop)
        fire = Effect(pos=list(top), properties=props)
        before = self._key()
        logic.session_runtime.add_session_thing(fire)
        self._after_membership(before, (fire,))
        self.burning[id(prop)] = [prop, when, fire]
        game_state = getattr(logic, 'game_state', None)
        if game_state is not None:
            game_state.queue_sound({'action': 'play', 'file': FIRE_LOOP_SOUND,
                                    'looping': True, 'volume': 0.8,
                                    'entity_id': ('barrel_fire', id(prop)),
                                    'position': list(top), 'radius': 512.0})
        if logic.io_manager is not None and not quiet:
            logic.io_manager.fire_output(prop, 'OnBurn')

    def _fire_spot(self, prop):
        """Where its fire stands: its foot on the barrel's highest point as
        it is now, over its middle -- the top of a standing barrel, the side
        of one lying down. A FIRE Effect is centred on its position and
        always burns straight up."""
        lo, hi = self.box(prop)
        rise = float(BURN_FIRE_LOOK['height']) * 0.5 - BURN_FIRE_SINK
        return ((lo[0] + hi[0]) * 0.5, hi[1] + rise, (lo[2] + hi[2]) * 0.5)

    def _put_out(self, key):
        """Stop *key*'s fire: its Effect and its sound."""
        entry = self.burning.pop(key, None)
        if entry is None:
            return
        logic = self.logic
        self._remove_session_thing(entry[2])
        game_state = getattr(logic, 'game_state', None)
        if game_state is not None:
            game_state.queue_sound({'action': 'stop', 'entity_id': ('barrel_fire', key)})

    def _remove_session_thing(self, thing, sync=False):
        self._remove_session_things((thing,), sync)

    def _remove_session_things(self, gone, sync=False):
        """Take *gone* out of the world: only they are unindexed, and with
        *sync* only their collision is taken away -- nothing else in the
        world is visited."""
        if not gone:
            return
        before = self._key()
        self.logic.session_runtime.drop_session_things(gone)
        self._after_membership(before, gone)
        if sync:
            self._sync_bodies(gone=gone)

    def _sync_bodies(self, present=(), gone=()):
        """Rebuild the collision of *present* (a barrel blown up, a husk gone,
        debris thrown) and take away that of *gone* -- those entities alone."""
        sync = getattr(self.logic.collision_runtime, 'sync_things', None)
        if sync is not None:
            sync(present=present, gone=gone)

    # -- impacts ------------------------------------------------------------

    def _physics(self):
        session = self.logic.session_runtime
        return session.physics_world if getattr(session, 'physics_enabled', False) else None

    def _listen_for_impacts(self, physics):
        """Hear every standing explosive's hard knocks (impact damage); again
        whenever the bodies or the barrels change."""
        standing = self.explosives()
        key = (id(physics), id(getattr(physics, 'bodies', None)),
               len(getattr(physics, 'bodies', ())), len(standing))
        if key == self._heard:
            return
        self._heard = key
        for prop in standing:
            if _flag(prop.properties.get('impact_damage', True), True):
                physics.on_impact(prop, self._impact)

    def _impact(self, prop, speed, other):
        if speed <= IMPACT_MIN_SPEED or id(prop) in self.exploded:
            return
        share = min((speed - IMPACT_MIN_SPEED) / (IMPACT_FULL_SPEED - IMPACT_MIN_SPEED), 1.0)
        self.damage_prop(prop, share * _number(prop.properties, 'explosive_health'))

    def update(self, now=None):
        """Set off every explosion that is due, and keep burning barrels,
        husks and debris going (once a tick). Nothing to do -- the usual
        case -- costs a few checks."""
        now = time.perf_counter() if now is None else now
        last, self._clock = self._clock, now
        physics = self._physics()
        if physics is not None and self.explosives():
            self._listen_for_impacts(physics)
        if self.burning:
            self._burn(now, 0.0 if last is None else max(now - last, 0.0))
        if self.burning:
            self._scald(now)
        else:
            self._scald_due = None
        if self.husks or self.debris:
            self._clear_wrecks(now)
        if self.transient_due:
            self._clear_transient(now)
        if not self.pending:
            return
        due = [entry for entry in self.pending if entry[0] <= now]
        if not due:
            return
        self.pending = [entry for entry in self.pending if entry[0] > now]
        for _when, prop in due:
            if id(prop) not in self.exploded:
                self.explode_prop(prop, now)

    def _burn(self, now, elapsed):
        """Each burning barrel: its fire follows its highest point; one Big World
        holds (DISTANT or further) holds its time too; one whose time is up
        explodes. Nothing puts a fire out: a burning barrel always goes."""
        from .spatial import TIER_DISTANT, tier_of
        for key, entry in tuple(self.burning.items()):
            prop, when, fire = entry
            if tier_of(prop) >= TIER_DISTANT:
                entry[1] = when + elapsed
                continue
            if when <= now:
                self.explode_prop(prop, now)
                continue
            spot = self._fire_spot(prop)
            if any(abs(a - b) > 0.5 for a, b in zip(spot, fire.pos)):
                fire.pos = list(spot)

    def _scald(self, now):
        """Every :data:`BURN_PULSE` seconds each flame burns the player and
        the monsters touching it: :data:`BURN_DAMAGE`, blamed on whoever
        lit its barrel. The first pulse comes one pulse after it catches."""
        if self._scald_due is None:
            self._scald_due = now + BURN_PULSE
            return
        if now < self._scald_due:
            return
        self._scald_due = now + BURN_PULSE
        from .spatial import TIER_DISTANT, tier_of
        logic = self.logic
        runtime = logic.player_runtime
        player = runtime.player
        for key, (prop, _when, fire) in tuple(self.burning.items()):
            if tier_of(prop) >= TIER_DISTANT:
                continue
            fx, fy, fz = (float(v) for v in fire.pos)
            height = float(fire.properties.get('height', BURN_FIRE_LOOK['height']))
            reach = float(fire.properties.get('width', BURN_FIRE_LOOK['width'])) * BURN_REACH
            foot, crown = fy - height * 0.5, fy + height * 0.5
            source = self.blame.get(key)
            if player is not None and not runtime.player_dead:
                px, py, pz = float(player.pos.x), float(player.pos.y), float(player.pos.z)
                half = float(getattr(player, 'height', 0.0)) * 0.5
                side = float(getattr(player, 'width', 32.0)) * 0.5
                if (abs(px - fx) <= reach + side and abs(pz - fz) <= reach + side
                        and py - half <= crown and py + half >= foot):
                    runtime.damage_source = (fx, fy, fz)
                    logic.trigger_runtime._apply_player_damage(BURN_DAMAGE)
            hit_sphere = logic.combat_runtime.hit_sphere
            with logic.session_runtime.monster_lock:
                for monster in list(logic.world_runtime.monster_things):
                    mp = monster.properties
                    if mp.get('dead') or mp.get('hidden') or mp.get('disabled'):
                        continue
                    (mx, my, mz), r = hit_sphere(monster.pos, mp)
                    if (math.hypot(mx - fx, mz - fz) <= reach + r
                            and my - r <= crown and my + r >= foot):
                        self._hurt_monster(monster, BURN_DAMAGE, source)

    def _clear_wrecks(self, now):
        """Husks and debris whose time is up go."""
        from .change_journal import touch
        from .spatial import set_authored_flag
        hidden, expired = [], []
        for key, (prop, when, _tint) in tuple(self.husks.items()):
            if when <= now:
                del self.husks[key]
                set_authored_flag(prop, 'hidden', True)
                touch(prop)
                hidden.append(prop)
        if self.debris and any(when <= now for _piece, when in self.debris):
            kept = []
            for piece, when in self.debris:
                if when <= now:
                    expired.append(piece)
                else:
                    kept.append((piece, when))
            self.debris = kept
            self._remove_session_things(expired)
        if hidden or expired:
            self._sync_bodies(present=hidden, gone=expired)

    def _husk(self, prop, physics, now):
        """Leave the barrel as a scorched husk, a burnt barrel
        knocked over or launched by its ``wreck`` (:meth:`_throw`). True
        when it is a husk now (it has a body to throw)."""
        from .change_journal import touch
        body = physics.get_body(prop) if physics is not None else None
        if body is None:
            return False
        props = prop.properties
        self.husks[id(prop)] = [prop, now + max(_setting(props, 'husk_time'), 0.0),
                                props.get('tint')]
        self.tinted[id(prop)] = (prop, props.get('tint'))
        _set_tint(prop, HUSK_TINT)
        touch(prop)
        if wreck_of(props) == 'launched':
            self._throw(prop, body, physics, _setting(props, 'husk_launch'), HUSK_TUMBLE)
        else:
            self._throw(prop, body, physics, HUSK_KNOCK, HUSK_KNOCK_TUMBLE)
        return True

    def _throw(self, prop, body, physics, strength, tumble):
        """Throw a husk at *strength* units a second, the way where it
        stands lets it go: up only from a barrel standing with room above
        it (less with less room), along its length when it lies, and away
        from any wall beside it. Barrels heavier than the standard 20 kg
        go slower."""
        mass = max(float(getattr(body, 'mass', STANDARD_MASS) or STANDARD_MASS)
                   / STANDARD_MASS, 1.0)
        self._serial += 1
        a, b = (math.fmod(self._serial * k, 1.0) for k in (0.61803398875, 0.75487766625))
        turn = 2.0 * math.pi * a
        try:
            w, x, y, z = (float(v) for v in body.orientation)
            cx, cy, cz = (float(v) for v in body.centre)
            radius = max(float(body.half_extents[0]), 1.0)
        except (AttributeError, TypeError, ValueError, IndexError):
            w, x, y, z = 1.0, 0.0, 0.0, 0.0
            cx, cy, cz = self.centre(prop)
            radius = 16.0
        # Its own up, in the world: how upright it stands.
        up = (2.0 * (x * y - w * z), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z + w * x))
        standing = min(abs(up[1]), 1.0)
        side = (math.cos(turn), math.sin(turn))
        flat = math.hypot(up[0], up[2])
        if standing < 0.7 and flat > 1e-6:
            # Lying: an end bursts, and it shoots along its length.
            sign = 1.0 if b < 0.5 else -1.0
            side = (sign * up[0] / flat, sign * up[2] / flat)
        rise = standing * self._headroom(cx, cy, cz)
        away = self._away_from_walls(cx, cy, cz, radius + HUSK_WALL_REACH)
        if away is not None:
            side = away
            rise *= 0.5             # off the wall, more along than up
        lean = 0.35 + 0.65 * (1.0 - rise)
        lift = 0.2 + 0.8 * rise
        physics.wake(prop, [side[0] * strength * lean / mass,
                            strength * lift / mass ** 0.5,
                            side[1] * strength * lean / mass])
        try:
            body.angular_velocity = [side[1] * tumble, b * 2.0, -side[0] * tumble]
        except (AttributeError, TypeError, ValueError):
            pass

    def _sight(self, start, end):
        grid = self.logic.session_runtime.spatial_grid
        if grid is None:
            return True
        import glm
        return grid.has_line_of_sight(glm.vec3(*start), glm.vec3(*end))

    def _headroom(self, cx, cy, cz):
        """1 with :data:`HUSK_HEADROOM` clear above, 0.4 with a third of it,
        else 0.1."""
        if self._sight((cx, cy, cz), (cx, cy + HUSK_HEADROOM, cz)):
            return 1.0
        if self._sight((cx, cy, cz), (cx, cy + HUSK_HEADROOM / 3.0, cz)):
            return 0.4
        return 0.1

    def _away_from_walls(self, cx, cy, cz, reach):
        """The way away from the walls within *reach* around it (eight
        looks), or None with none there or walls all round."""
        ax = az = 0.0
        hit = False
        for k in range(8):
            t = k * math.pi / 4.0
            dx, dz = math.cos(t), math.sin(t)
            if not self._sight((cx, cy, cz), (cx + dx * reach, cy, cz + dz * reach)):
                ax -= dx
                az -= dz
                hit = True
        length = math.hypot(ax, az)
        if not hit or length < 1e-6:
            return None
        return (ax / length, az / length)

    def _throw_debris(self, prop, centre, count, physics, now):
        """Pieces of the barrel's wall, thrown out from *centre*."""
        from .prop_entity import prop_physics
        if physics is None or count <= 0:
            return []
        session = self.logic.session_runtime
        pieces = []
        for k in range(min(int(count), DEBRIS_MAX)):
            self._serial += 1
            a, b, c = (math.fmod(self._serial * q, 1.0)
                       for q in (0.61803398875, 0.75487766625, 0.56984029099))
            turn = 2.0 * math.pi * (k + a) / max(count, 1)
            props = {
                'name': '%s_debris%d' % (prop.properties.get('name') or 'barrel', k),
                'model_path': DEBRIS_MODEL_PATH,
                'physics_enabled': True,
                'no_collision': False,
                'collision_shape': 'aabb',
                'carry_enabled': False,
                'mass': STANDARD_MASS,
                'bounciness': 0.25,
                'rotation': [0.0, math.degrees(turn), 0.0],
                # Thin and fast, but only scenery: Soma takes it a whole step
                # at once away from any body (rigid._need_near).
                'is_debris': True,
            }
            offset = 14.0
            piece = prop_physics(pos=[centre[0] + math.cos(turn) * offset,
                                      centre[1] + (b - 0.5) * 20.0,
                                      centre[2] + math.sin(turn) * offset],
                                 properties=props)
            pieces.append((piece, turn, b, c))
        # Indexed together, and only their own bodies made.
        before = self._key()
        session.add_session_things(piece for piece, *_ in pieces)
        self._after_membership(before, [piece for piece, *_ in pieces])
        self._sync_bodies(present=[piece for piece, *_ in pieces])
        for piece, turn, b, c in pieces:
            speed = DEBRIS_SPEED * (0.6 + 0.6 * c)
            physics.wake(piece, [math.cos(turn) * speed, DEBRIS_SPEED * (0.5 + 0.7 * b),
                                 math.sin(turn) * speed])
            body = physics.get_body(piece)
            if body is not None:
                try:
                    body.angular_velocity = [(b - 0.5) * 24.0, (c - 0.5) * 12.0,
                                             (0.5 - c) * 24.0]
                except (AttributeError, TypeError, ValueError):
                    pass
            self.debris.append((piece, now + DEBRIS_TIME * (0.8 + 0.4 * c)))
        return [p for p, *_rest in pieces]

    def _scorch(self, prop, base, radius, now):
        """A burn mark on the floor under where it stood."""
        from .decal_table import IMAGE
        from .decal_textures import layer_of
        logic = self.logic
        combat = getattr(logic, 'combat_runtime', None)
        blood = getattr(combat, 'blood', None)
        grid = logic.session_runtime.spatial_grid
        if blood is None:
            return None
        try:
            layer = layer_of(SCORCH_IMAGE)
        except Exception:
            return None
        if layer is None or layer < 0:
            return None
        floor = base[1]
        if grid is not None:
            found = grid.raycast_down(base[0], base[2], base[1] + 16.0,
                                      passes=PASS_SHOTS)   # never on a clip brush
            if found is None or base[1] - found > 96.0:
                return None             # nothing under it near enough to mark
            floor = found
        self._serial += 1
        turn = math.fmod(self._serial * 0.61803398875, 1.0) * 2.0 * math.pi
        width = max(radius * SCORCH_FRACTION, 48.0)
        return blood.add((base[0], floor, base[2]), (0.0, -1.0, 0.0), width, 48.0,
                         layer, now, turn, kind=IMAGE)

    def explode_prop(self, prop, now=None):
        """Blow *prop* up now: the model is removed and, at the same moment,
        an EXPLOSION Effect is spawned where it was and explodes."""
        from .change_journal import touch
        from .spatial import set_authored_flag
        logic = self.logic
        now = time.perf_counter() if now is None else now
        props = prop.properties
        centre = self.centre(prop)
        lo, hi = self.box(prop)
        self._put_out(id(prop))
        physics = self._physics()

        # The model goes: hidden, and its collision with it -- or it stays,
        # a husk thrown by the blast.
        self.exploded[id(prop)] = (prop, bool(props.get('hidden', False)))
        self.damage_taken.pop(id(prop), None)
        self._drop_explosive(prop)
        if not (wreck_of(props) != 'pieces' and self._husk(prop, physics, now)):
            set_authored_flag(prop, 'hidden', True)
            touch(prop)
            self._sync_bodies(present=[prop])

        # The Effect, where the model was (standing on its base), explodes.
        hi = self.box(prop)[1]
        effect = barrel_effect(prop, (centre[0], lo[1], centre[2]),
                               (max(hi[0] - lo[0], hi[2] - lo[2]), hi[1] - lo[1]))
        before = self._key()
        logic.session_runtime.add_session_thing(effect)
        # The fireball is an Effect, not an explosive Prop: the standing
        # list is still right for the longer thing list.
        self._after_membership(before, (effect,))
        if logic.io_manager is not None:
            logic.io_manager.fire_output(prop, 'OnExplode')
        explode_effect(effect, logic, now, source=self.blame.pop(id(prop), None))
        # After the blast: the debris is thrown by the barrel, not by its own
        # explosion's push as well. Only a barrel that breaks has any: a
        # husk stays whole.
        if wreck_of(props) == 'pieces':
            self._throw_debris(prop, centre, int(_setting(props, 'debris')), physics, now)
        if _flag(props.get('scorch', True), True):
            self._scorch(prop, (centre[0], lo[1], centre[2]),
                         _number(props, 'explosion_radius'), now)
        return effect

    def explode_at(self, centre, damage, radius, force, now=None, source=None):
        """An explosion at *centre* with no barrel: a projectile's (a
        rocket's). It is the barrel's explosion -- an EXPLOSION Effect
        (fireball, sparks, light flash, sound, shake, the noise monsters
        hear), a scorch on the floor under it -- and its blast, whose damage
        falls off with distance (:meth:`blast`, ``damage_falloff``) and hurts
        whoever is in it, the one who fired it included. *source* takes the
        blame, as for a barrel. Returns the Effect."""
        logic = self.logic
        now = time.perf_counter() if now is None else now
        self._serial += 1
        effect = projectile_effect(centre, radius, 'projectile_explosion_%d' % self._serial)
        before = self._key()
        logic.session_runtime.add_session_thing(effect)
        self._after_membership(before, (effect,))
        self.transient[id(effect)] = effect
        explode_effect(effect, logic, now, source=source)
        if radius > 0.0 and (damage > 0.0 or force > 0.0):
            self.blast(tuple(centre), radius, damage, force, now, source=source,
                       damage_falloff=True)
        self._scorch(None, tuple(centre), radius, now)
        return effect

    def spent(self, finished, now):
        """Of the explosions that have just played (*finished*), the
        projectiles' Effects are due to go :data:`TRANSIENT_LINGER` later."""
        transient = self.transient
        for effect, _type in finished:
            if id(effect) in transient:
                self.transient_due.append((now + TRANSIENT_LINGER, effect))

    def _clear_transient(self, now):
        due = [effect for when, effect in self.transient_due if when <= now]
        if not due:
            return
        self.transient_due = [e for e in self.transient_due if e[0] > now]
        for effect in due:
            self.transient.pop(id(effect), None)
        session = self.logic.session_runtime
        before = self._key()
        session.drop_session_things(due)
        self._after_membership(before, due)

    def _hurt_monster(self, monster, damage, source):
        """*damage* to *monster* from a blast *source* set off: it turns on
        the monster to blame, or on the player; a monster is not angry
        with itself."""
        monster_ai = self.logic.monster_ai
        attacker = source if source is not None and source is not BLAME_PLAYER else None
        if attacker is monster:
            attacker = None
        monster_ai._apply_monster_damage(monster, damage, attacker=attacker)
        if source is BLAME_PLAYER and not monster.properties.get('dead'):
            monster.properties.pop('_aggro_target', None)
            monster.properties['awake'] = True

    def blast(self, centre, radius, damage, force, now=None, source=None,
              damage_falloff=False):
        """Damage and push everything within *radius* of *centre* that the
        blast can see (walls stop it). *source* (:meth:`damage_prop`) takes
        the blame: a monster it hurts turns on whoever that was, and a
        barrel it sets off passes the blame on. The push always falls off
        to nothing at the radius; the damage does too with *damage_falloff*
        (a projectile's blast), and is the whole *damage* everywhere in it
        without (an Effect's, a barrel's)."""
        logic = self.logic
        cx, cy, cz = centre
        grid = logic.session_runtime.spatial_grid

        def seen(x, y, z):
            if grid is None:
                return True
            import glm
            return grid.has_line_of_sight(glm.vec3(cx, cy, cz), glm.vec3(x, y, z))

        def falloff(d):
            return max(0.0, 1.0 - d / radius)

        def hurt(d):
            return damage * falloff(d) if damage_falloff else damage

        # The player.
        runtime = logic.player_runtime
        player = runtime.player
        if player is not None and not runtime.player_dead:
            px, py, pz = float(player.pos.x), float(player.pos.y), float(player.pos.z)
            half = float(getattr(player, 'height', 0.0)) * 0.5
            # The nearest point of the player's height to the blast.
            ny = min(max(cy, py - half), py + half)
            d = ((px - cx) ** 2 + (ny - cy) ** 2 + (pz - cz) ** 2) ** 0.5
            if d <= radius and seen(px, ny, pz):
                if hurt(d) > 0.0:
                    runtime.damage_source = (cx, cy, cz)
                    logic.trigger_runtime._apply_player_damage(hurt(d))
                push = force * self.ACTOR_PUSH * falloff(d)
                if push > 0.0:
                    hx, hz = px - cx, pz - cz
                    flat = (hx * hx + hz * hz) ** 0.5
                    if flat > 1e-3:
                        player.velocity.x += hx / flat * push
                        player.velocity.z += hz / flat * push
                    player.velocity.y = max(float(player.velocity.y),
                                            push * self.PLAYER_LIFT)

        # Monsters.
        hit_sphere = logic.combat_runtime.hit_sphere
        monster_ai = logic.monster_ai
        with logic.session_runtime.monster_lock:
            for monster in list(logic.world_runtime.monster_things):
                mp = monster.properties
                if mp.get('dead') or mp.get('hidden') or mp.get('disabled'):
                    continue
                (mx, my, mz), r = hit_sphere(monster.pos, mp)
                d = max(((mx - cx) ** 2 + (my - cy) ** 2 + (mz - cz) ** 2) ** 0.5 - r, 0.0)
                if d > radius or not seen(mx, my, mz):
                    continue
                amount = hurt(d)
                if amount > 0.0 and (not damage_falloff or int(round(amount)) > 0):
                    self._hurt_monster(monster, int(round(amount)), source)
                # By momentum, as a body is shoved: the push is the speed
                # it gives the standard 20 kg body, so an 85 kg walker goes
                # 20/85 as fast, a 45 kg flyer 20/45.
                push = (force * self.ACTOR_PUSH * falloff(d) * STANDARD_MASS
                        / max(monster_ai.mass_of(monster), 1e-6))
                if push > 0.0:
                    monster_ai.knock_back(monster, mx - cx, mz - cz, push)

        # Other explosive Props: they go off in turn. One already waiting to
        # go off needs nothing more from this blast -- no box, no line of
        # sight -- so a chain reaction tests each barrel's sight until it is
        # caught, not once per blast that reaches it.
        pending = {id(p) for _when, p in self.pending}
        for other in tuple(self.explosives()):
            if id(other) in pending:
                continue
            lo, hi = self.box(other)
            ox, oy, oz = ((a + b) * 0.5 for a, b in zip(lo, hi))
            reach = max(hi[0] - lo[0], hi[2] - lo[2]) * 0.5
            d = max(((ox - cx) ** 2 + (oy - cy) ** 2 + (oz - cz) ** 2) ** 0.5 - reach, 0.0)
            if d > radius:
                continue
            # Its own box would hide its centre: look at the near side.
            if d > 0.0:
                k = reach / max(d + reach, 1e-6)
                tx, ty, tz = ox + (cx - ox) * k, oy + (cy - oy) * k, oz + (cz - oz) * k
                self.sight_tests += 1
                if not seen(tx, ty, tz):
                    continue
            self.damage_prop(other, hurt(d), delay=self.CHAIN_DELAY, now=now, source=source)

        # Physics Props are shoved -- solid or not (the physics engine's own
        # radial push reaches only the solid ones). Only those: a Prop with
        # physics off stays exactly where it is, and with physics switched off
        # for the session (Settings) nothing is pushed at all -- a blast never
        # turns physics on. The Props near the blast come from the Prop
        # runtime's cell index: the cost is what is near.
        session = logic.session_runtime
        physics = session.physics_world if session.physics_enabled else None
        if physics is not None and force > 0.0:
            blame = getattr(physics, 'blame_player', None)
            for prop in logic.prop_runtime.props_within(cx, cz, radius):
                pp = prop.properties
                if not _flag(pp.get('physics_enabled', False), False):
                    continue
                if id(prop) in self.exploded or pp.get('hidden'):
                    continue
                bx, by, bz = self.centre(prop)
                hx, hy, hz = bx - cx, by - cy, bz - cz
                d = (hx * hx + hy * hy + hz * hz) ** 0.5
                if d >= radius:
                    continue
                push = force * falloff(d) * STANDARD_MASS     # an impulse, kg units/s
                if d > 1e-3:
                    vec = (hx / d * push, max(hy / d, 0.25) * push, hz / d * push)
                else:
                    vec = (0.0, push, 0.0)
                # At the side nearest the blast: a barrel blown from low down
                # is kicked over and spun, as well as thrown.
                lo, hi = self.box(prop)
                near = [min(max(c, a), b) for c, a, b in zip(centre, lo, hi)]
                physics.impulse(prop, vec, point=near)
                if source is BLAME_PLAYER and blame is not None:
                    # A monster it lands on is the player's doing.
                    blame(prop)
            # Brushes made prop_physics (engine.physics.brush_body) the same.
            for brush in logic.collision_runtime._physics_brushes:
                entity = brush.get('_physics_entity')
                body = physics.get_body(entity) if entity is not None else None
                if body is None:
                    continue
                bx, by, bz = (float(v) for v in body.centre)
                hx, hy, hz = bx - cx, by - cy, bz - cz
                d = (hx * hx + hy * hy + hz * hz) ** 0.5
                if d >= radius:
                    continue
                push = force * falloff(d) * STANDARD_MASS     # an impulse, kg units/s
                if d > 1e-3:
                    vec = (hx / d * push, max(hy / d, 0.25) * push, hz / d * push)
                else:
                    vec = (0.0, push, 0.0)
                from .brush_placement import world_bounds
                box = world_bounds(brush)
                near = [min(max(c, a), b) for c, a, b in zip(centre, box[:3], box[3:])]
                physics.impulse(entity, vec, point=near)
                if source is BLAME_PLAYER and blame is not None:
                    blame(entity)
