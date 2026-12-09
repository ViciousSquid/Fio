"""The Prop entity classes: Prop, and prop_physics.

A Prop is the generic world-object primitive. It exists identically in the
editor, editor play mode and the standalone player / Android build.

A Prop may independently carry, collect, collide, and render as either a
billboard or a model -- but it never moves by physics: a Prop is where it is
put. **prop_physics** is the Prop that does: the one thing in a Fio world the
physics simulates (Soma, Basic or Advanced). It is a Prop in every other way
-- ``isinstance(thing, Prop)`` holds -- saved as ``prop_physics``. A map
saved before prop_physics existed, with ``physics_enabled`` on a Prop, loads
it as a prop_physics (:meth:`Prop.__new__`); a Prop that is only carried
stays a Prop. Collection is an optional gameplay behaviour on the Prop;
it is not a separate entity type -- and neither is a model. Every 3D model in a
Fio world is a Prop with ``render_mode='model'``; the old ``Model`` entity type
is read from maps as one (see :data:`LEGACY_MODEL_DEFAULTS`).
"""

from __future__ import annotations

import math

from engine.change_journal import TrackedAttribute
from engine.physics.rules import LEGACY_MASS_TO_KG, MIN_MASS as _MIN_BODY_MASS, STANDARD_MASS
from engine.model_rotate import ROTATE_DEFAULTS
from engine.items import DEFAULT_DEFINITIONS, ITEM_IDS

try:
    from editor.things import Thing as _ThingBase
    EDITOR_TIER = True
except ImportError:  # standalone player / Android: no PyQt5
    from plugins.entitybase import Thing as _ThingBase
    EDITOR_TIER = False


DEFAULT_MODEL_PATH = 'assets/models/Oil_Drum.obj'
BALL_MODEL_PATH = 'assets/models/ball.obj'
#: The same ball with a number on every face, like a large die.
BALL_NUMBERS_MODEL_PATH = 'assets/models/ball_numbers.obj'

KEY_SPRITES = {
    'blue_key': 'assets/sprites/bluekey.png',
    'red_key': 'assets/sprites/redkey.png',
    'yellow_key': 'assets/sprites/yellowkey.png',
}
KEY_NAMES = tuple(KEY_SPRITES)
DEFAULT_KEY_NAME = 'blue_key'

#: ``collect_type`` values. ``item`` gives the item ``collect_item`` names --
#: one of the item slots of :mod:`engine.items`, weapon or pickup.
COLLECT_TYPES = ('health', 'ammo', 'item', 'key')

AMMO_SPRITE = 'assets/sprites/ammo.png'
HEALTH_SPRITE = 'assets/sprites/health.png'


def normalise_collect_type(properties):
    """Make ``collect_type`` one of :data:`COLLECT_TYPES`, in place.

    Maps written before items were data name a weapon pickup
    ``collect_type='weapon'`` with ``collect_weapon``; that is the item of the
    same id, ``collect_type='item'`` with ``collect_item``.

    There used to be a fifth type, ``custom``: a pickup that was consumed and
    gave the player nothing. Maps still carry it -- the sample map's shotgun was
    migrated from the old Pickup entity as ``custom`` with the gun's sprite, so
    walking over it made it vanish and handed over no gun. A pickup's sprite
    says what it is meant to be, so an unrecognised type is read from it: an
    item's shipped sprite collects that item, a key's that key, the ammo box
    ammo, and anything else health.
    """
    if 'collect_weapon' in properties:
        # Such a map predates collect_item, so any collect_item here is only
        # the default filled in beside it.
        properties['collect_item'] = properties.pop('collect_weapon')
    kind = str(properties.get('collect_type', 'health') or 'health').lower()
    if kind == 'weapon':
        kind = 'item'
    if kind in COLLECT_TYPES:
        properties['collect_type'] = kind
        return kind
    sprite = str(properties.get('collect_custom_sprite')
                 or properties.get('sprite_path') or '').replace('\\', '/')
    for item_id in ITEM_IDS:
        if sprite == DEFAULT_DEFINITIONS[item_id]['world_sprite']:
            properties['collect_item'] = item_id
            kind = 'item'
            break
    else:
        for key_name, path in KEY_SPRITES.items():
            if sprite == path:
                properties['collect_key_name'] = key_name
                kind = 'key'
                break
        else:
            kind = 'ammo' if sprite == AMMO_SPRITE else 'health'
    if kind != 'health':
        # Only health pickups take a custom sprite; the rest look like what
        # they give.
        properties['collect_custom_sprite'] = ''
    properties['collect_type'] = kind
    return kind

#: What only a prop_physics has, and its defaults: being simulated, carried,
#: collected and blown up. A plain Prop is scenery -- its look and its
#: collision -- and has none of these (:func:`is_physics_setting`).
#: Mutable values are copied per Prop instance.
PHYSICS_SETTING_DEFAULTS = {
    # Carry behaviour. Off unless the author turns it on.
    'carry_enabled': False,
    'carry_reach': 110.0,
    'carry_distance': 55.0,
    'carry_offset': [0.0, -6.0, 0.0],
    'drop_velocity': 0.0,
    'drop_angular_velocity': [0.0, 0.0, 0.0],

    # Collection behaviour.
    'collect_enabled': False,
    'collect_type': 'item',
    'collect_value': 25,
    'collect_activation': 'walk_over',
    'collect_collected': False,
    'collect_respawns': False,
    'collect_respawn_time': 20.0,
    'collect_key_name': DEFAULT_KEY_NAME,
    'collect_item': 'gun1',
    'collect_custom_sprite': '',
    # Lit by world (engine.pickup_look): the pickup's sprite is shaded by
    # the lights around it. A map saved before there was a choice gets it.
    'collect_lit': True,

    # Dynamics. Mass is kilograms (engine.physics.rules): a 20 kg crate.
    'mass': STANDARD_MASS,
    'gravity': True,
    'friction': 0.55,
    'linear_damping': 0.08,
    'angular_damping': 0.12,
}

#: The other settings a body has, with no default here: its material
#: (``bounciness``, ``rolls``, ``topples``) and, when it explodes, its
#: explosion's (engine.explosions.EXPLOSIVE_DEFAULTS).
_PHYSICS_SETTINGS = frozenset(PHYSICS_SETTING_DEFAULTS) | {
    'physics_enabled', 'bounciness', 'rolls', 'topples',
    'explosive', 'explosive_health', 'explosion_damage', 'explosion_radius',
    'explosion_force', 'explosion_volume', 'explosion_shake', 'burn_time',
    'fuse', 'wreck', 'husk_launch', 'husk_time', 'debris', 'scorch',
    'impact_damage', 'heat_haze',
}


def is_physics_setting(key):
    """Whether *key* is a setting only a prop_physics has."""
    return key in _PHYSICS_SETTINGS or key.startswith(('carry_', 'collect_', 'drop_'))


def strip_physics_settings(properties):
    """Take every physics setting out of a Prop's *properties*, in place:
    what scenery is left with."""
    for key in [key for key in properties if is_physics_setting(key)]:
        del properties[key]
    return properties


# Authored defaults of every Prop. Mutable values are copied per Prop instance.
PROP_DEFAULTS = {
    'render_mode': 'billboard',
    'sprite_path': 'assets/sprites/pickup.png',
    'sprite_size': [32.0, 32.0],

    # Collision: what a plain Prop has instead of physics.
    'collision_size': [0.0, 0.0, 0.0],
    'no_collision': True,
    'collision_shape': 'aabb',

    'disabled': False,
    'io_enabled': True,

    # Animation: a model's Rotate (engine.model_rotate; the Animation tab).
    **ROTATE_DEFAULTS,

    # Model representation. model_path is deliberately not a default mesh: a
    # billboard Prop must not collide as one (see __init__).
    'rotation': [0, 0, 0],
    'scale': [1, 1, 1],
}

#: What a newly placed, generic model starts as: solid scenery -- Solid on
#: (colliding with its actual triangles), Physics off and Gravity off, so it
#: stays exactly where it is put and the player cannot walk through it. Not
#: carryable. Model-specific presets below override this -- the Ball and Oil
#: Barrel deliberately use their cheaper AABB -- but a Prop never takes their
#: physics (see Prop.for_model). Existing map records do not pass through
#: for_model(), so what they saved is unchanged.
MODEL_PROP_DEFAULTS = {
    'render_mode': 'model',
    'collision_shape': 'mesh',
    'no_collision': False,
    'physics_enabled': False,
    'gravity': False,
}

#: What a map saved with the old ``Model`` entity meant by one: solid, and not
#: something the player picks up. Applied under whatever the record authors,
#: so a saved map keeps playing as it was saved.
LEGACY_MODEL_DEFAULTS = {
    'render_mode': 'model',
    'no_collision': False,
    'collision_shape': 'aabb',      # what it collided as; new Props are Mesh
    'carry_enabled': False,
}


#: The settings a model brings with it. Choosing one of these models for a
#: Prop -- from the Presets list, by Browse..., or from the Asset Browser --
#: applies its settings too; any other model changes only the model path.
#:
#: The Oil Barrel is the default model. It takes back what a Ball sets that
#: only makes sense for a ball, and leaves physics, solidity and carrying as
#: the author has them. As a physics Prop it falls over when knocked hard
#: enough and rolls on its side (``topples``), and stands up again in the
#: player's hands.
OIL_BARREL_SETTINGS = {
    'model_path': DEFAULT_MODEL_PATH,
    'collision_shape': 'aabb',
    'rolls': False,
    'topples': True,
    'bounciness': 0.0,
    'scale': [1.0, 1.0, 1.0],
    'carry_distance': PHYSICS_SETTING_DEFAULTS['carry_distance'],
}
#: A Ball: a solid physics Prop showing a low-poly golf ball 50 units across
#: (half the player's height) that rolls and bounces (engine.physics). Its
#: collision is the model's AABB. ``tint`` colours the white ball.
BALL_SETTINGS = {
    'model_path': BALL_MODEL_PATH,
    'physics_enabled': True,
    'gravity': True,
    'no_collision': False,
    'collision_shape': 'aabb',
    'carry_enabled': True,
    'rolls': True,
    'topples': False,
    'bounciness': 0.5,
    'scale': [1.0, 1.0, 1.0],
    'carry_distance': PHYSICS_SETTING_DEFAULTS['carry_distance'],
}
#: The numbered Ball is a Ball at twice the size.
BALL_NUMBERS_SETTINGS = {
    **BALL_SETTINGS,
    'model_path': BALL_NUMBERS_MODEL_PATH,
    'scale': [2.0, 2.0, 2.0],
}
#: The Presets list of the Prop panel, in order.
MODEL_PRESETS = {
    'Oil Barrel': OIL_BARREL_SETTINGS,
    'Ball': BALL_SETTINGS,
}
#: The Oil Barrel's variants: its Variant list in the Prop panel, each a
#: model file. Every variant is the Oil Barrel (its preset, its settings);
#: only the look differs.
OIL_BARREL_VARIANTS = {
    'None': DEFAULT_MODEL_PATH,
    'Grey': 'assets/models/Oil_Drum_Grey.obj',
}
_MODEL_SETTINGS = {settings['model_path']: settings for settings in (
    OIL_BARREL_SETTINGS, BALL_SETTINGS, BALL_NUMBERS_SETTINGS)}
for _path in OIL_BARREL_VARIANTS.values():
    _MODEL_SETTINGS.setdefault(_path, {**OIL_BARREL_SETTINGS, 'model_path': _path})

#: The models that fall over unless a Prop says otherwise: the oil barrels.
#: A map saved before barrels could fall over has no ``topples`` in it; its
#: barrels take this.
TOPPLING_MODELS = frozenset(OIL_BARREL_VARIANTS.values())


def topples_by_default(model_path):
    """Whether a Prop showing *model_path* falls over when nothing says."""
    return _model_key(model_path) in TOPPLING_MODELS


def _model_key(model_path):
    """*model_path* as the settings are keyed: forward slashes, from assets/."""
    path = str(model_path or '').replace('\\', '/')
    marker = path.rfind('assets/models/')
    return path[marker:] if marker >= 0 else path


def model_settings(model_path):
    """A copy of the settings *model_path* brings with it, or None."""
    settings = _MODEL_SETTINGS.get(_model_key(model_path))
    if settings is None:
        return None
    return {key: list(value) if isinstance(value, list) else value
            for key, value in settings.items()}


def model_preset_name(model_path):
    """The Presets entry showing *model_path*, or None for another model.
    Every Oil Barrel variant is the Oil Barrel."""
    key = _model_key(model_path)
    if oil_barrel_variant(key) is not None:
        return 'Oil Barrel'
    for name, settings in MODEL_PRESETS.items():
        if settings['model_path'] == key:
            return name
    return None


def oil_barrel_variant(model_path):
    """The Oil Barrel variant *model_path* is ('None', 'Grey'), or None when
    it is not an Oil Barrel."""
    key = _model_key(model_path)
    for name, path in OIL_BARREL_VARIANTS.items():
        if path == key:
            return name
    return None


#: Models only the engine places (an exploding barrel's debris shards,
#: engine.explosions.DEBRIS_MODEL_PATH): the asset browser never lists them.
ENGINE_ONLY_MODELS = frozenset(('assets/models/barrel_shard.obj',))


def is_preset_only_model(model_path):
    """Whether *model_path* is reached only through a preset (the Oil Barrel
    and its variants) or only by the engine (ENGINE_ONLY_MODELS): the asset
    browser does not list it."""
    return (oil_barrel_variant(model_path) is not None
            or _model_key(model_path) in ENGINE_ONLY_MODELS)


#: The type tokens of the Prop classes, as maps save them.
PROP_TYPE = 'prop'
PROP_PHYSICS_TYPE = 'prop_physics'
PROP_TYPES = frozenset((PROP_TYPE, PROP_PHYSICS_TYPE))

#: A prop_physics always collides as its Simplified shape
#: (engine.collision_simplify): a few convex pieces fitted to its model --
#: close to its real shape, far cheaper than its triangles. There is no
#: choice to make: :func:`physics_collision_shape` holds every prop_physics
#: to it, whatever a map, a preset or a plugin asks for. Engine-made bodies
#: are exempt: a brush made prop_physics is its own faces or box
#: (``brush_body``), and an explosion's shards keep their tuned box
#: (``is_debris``).
PROP_PHYSICS_COLLISION_SHAPE = 'simple'

#: What a newly placed prop_physics starts as, beneath what it is given:
#: after Doom 3's idMoveable -- a solid body the world's gravity pulls,
#: colliding as its Simplified shape (a cheap clip model, never the rendered
#: triangles), and something the player can pick up. Mass, friction and
#: bounciness are Fio's (PHYSICS_SETTING_DEFAULTS).
PROP_PHYSICS_DEFAULTS = {
    'no_collision': False,
    'gravity': True,
    'collision_shape': PROP_PHYSICS_COLLISION_SHAPE,
    'carry_enabled': True,
}


def physics_collision_shape(properties):
    """Hold a prop_physics' *properties* to its Simplified collision
    (:data:`PROP_PHYSICS_COLLISION_SHAPE`), unless the engine made it as a
    brush body or a shard. Returns the shape it has."""
    if not (properties.get('brush_body') or properties.get('is_debris')):
        properties['collision_shape'] = PROP_PHYSICS_COLLISION_SHAPE
    return properties.get('collision_shape')


#: What only a prop_physics does. A plain Prop is scenery: it collides (Off,
#: AABB or Mesh) and does nothing else -- it is not simulated, carried,
#: collected or blown up. A Prop record asking for any of these is a
#: prop_physics (:meth:`Prop.__new__`).
PHYSICS_ONLY_FLAGS = ('physics_enabled', 'carry_enabled', 'collect_enabled',
                      'explosive')

#: A plain Prop's collision when it is given none: solid, as its model's
#: actual triangles.
PROP_COLLISION_DEFAULTS = {
    'no_collision': False,
    'collision_shape': 'mesh',
}


def _flag(value):
    if isinstance(value, str):
        return value.strip().lower() in ('1', 'true', 'yes', 'on')
    return bool(value)


def wants_physics_prop(properties):
    """Whether a Prop record asks for anything only a prop_physics does
    (:data:`PHYSICS_ONLY_FLAGS`)."""
    return (isinstance(properties, dict)
            and any(_flag(properties.get(key)) for key in PHYSICS_ONLY_FLAGS))


def physics_prop_properties(properties):
    """A Prop record that carries, collects or explodes, as the prop_physics
    it now is -- in place, and returned.

    Such a Prop was not simulated, so it stayed where it was put. As a
    prop_physics it is: a solid one keeps the gravity it has and lands on
    what it stood on; one that collides with nothing keeps still (gravity
    off), as walls and floors are for solid bodies and it would otherwise
    fall through them. Nothing else changes.
    """
    if not _flag(properties.get('physics_enabled')):
        if _flag(properties.get('no_collision', PROP_DEFAULTS['no_collision'])):
            properties['gravity'] = False
    properties['physics_enabled'] = True
    properties['type'] = PROP_PHYSICS_TYPE
    return properties


def is_prop_type(token):
    """Whether a type token (a saved record's ``type``) is a Prop's: a Prop
    or a prop_physics."""
    return str(token or '').strip().lower() in PROP_TYPES


def is_physics_prop(thing):
    """Whether *thing* is a prop_physics: the one thing physics simulates."""
    props = getattr(thing, 'properties', None)
    return isinstance(props, dict) and props.get('type') == PROP_PHYSICS_TYPE


def scale_volume(scale):
    """How many times a model's own volume *scale* (one number, or x, y, z)
    makes it; None when it is not a scale."""
    try:
        if isinstance(scale, (int, float)):
            factors = [float(scale)] * 3
        else:
            factors = [float(v) for v in scale]
    except (TypeError, ValueError):
        return None
    if len(factors) != 3:
        return None
    volume = abs(factors[0] * factors[1] * factors[2])
    return volume if volume > 0.0 and volume == volume else None


#: The least mass (kilograms) scaling leaves a prop_physics (the Mass
#: field's least): the lightest body Soma takes.
MIN_MASS = _MIN_BODY_MASS


#: The map (and save) key that says the masses it stores are kilograms. A
#: document written before mass was kilograms has none: its masses are in
#: the old unit (the standard body weighing 1), and loading it multiplies
#: each by :data:`engine.physics.rules.LEGACY_MASS_TO_KG` -- once, as it is
#: read; saved again it carries the marker.
MASS_UNIT_KEY = 'mass_unit'
MASS_UNIT_KG = 'kg'


def masses_are_kg(document) -> bool:
    """Whether the map or save *document* stores its masses in kilograms."""
    return isinstance(document, dict) and document.get(MASS_UNIT_KEY) == MASS_UNIT_KG


def migrate_legacy_mass(properties) -> bool:
    """Bring the ``mass`` in *properties* -- a thing's, read from a document
    without the kilogram marker (:func:`masses_are_kg`) -- from the old unit
    to kilograms. The caller decides it is legacy, and calls this once per
    record it read. Returns whether a mass was changed."""
    if not isinstance(properties, dict) or 'mass' not in properties:
        return False
    value = properties['mass']
    if isinstance(value, bool):
        return False
    try:
        number = float(value)
    except (TypeError, ValueError):
        return False
    if not math.isfinite(number):
        return False
    properties['mass'] = number * LEGACY_MASS_TO_KG
    return True


def legacy_record_in_kg(record):
    """A thing *record* read from a document without the kilogram marker,
    with its stored mass in kilograms: a copy (the record's properties
    copied too) when it stores one, *record* itself when it does not -- a
    mass it does not store is the default, which is kilograms already."""
    props = record.get('properties') if isinstance(record, dict) else None
    if not isinstance(props, dict) or 'mass' not in props:
        return record
    out = dict(record)
    out['properties'] = dict(props)
    migrate_legacy_mass(out['properties'])
    return out


def migrate_legacy_records(records) -> int:
    """:func:`migrate_legacy_mass` on each thing record (a map's ``things``
    dicts, changed in place). Returns how many masses changed."""
    changed = 0
    for record in records or ():
        if isinstance(record, dict):
            changed += migrate_legacy_mass(record.get('properties'))
    return changed


def scaled_mass(mass, old_scale, new_scale):
    """*mass* for a body rescaled from *old_scale* to *new_scale*: it goes
    with the volume, so twice the size is eight times the mass. *mass* as
    it is when either scale is not one."""
    old, new = scale_volume(old_scale), scale_volume(new_scale)
    try:
        mass = float(mass)
    except (TypeError, ValueError):
        return mass
    if old is None or new is None or old == new:
        return mass
    return max(MIN_MASS, round(mass * new / old, 4))


def rescale_mass(thing, old_scale):
    """A prop_physics whose scale was *old_scale* and is now its own:
    its mass goes with the change in volume. Anything else is left be.
    Returns whether the mass changed."""
    if not is_physics_prop(thing):
        return False
    props = thing.properties
    mass = props.get('mass', STANDARD_MASS)
    new = scaled_mass(mass, old_scale, props.get('scale'))
    if new == mass:
        return False
    props['mass'] = new
    return True


def set_physics(prop, enabled):
    """Make *prop* a prop_physics (*enabled*) or a plain Prop, in place: the
    same object -- what holds it, selects it or connects to it is unchanged --
    with its class, ``type`` and ``physics_enabled`` saying which. Returns
    whether it changed. Not a Prop: nothing happens."""
    if not isinstance(prop, Prop):
        return False
    enabled = bool(enabled)
    props = prop.properties
    target = prop_physics if enabled else Prop
    changed = type(prop) is not target
    if changed:
        prop.__class__ = target
    if not enabled:
        # A plain Prop is scenery: nothing a prop_physics does stays on it --
        # nor the carry setting a collected body put by, which resetting the
        # collection would otherwise turn back on.
        strip_physics_settings(props)
        prop._carry_before_collect = False
        props['type'] = PROP_TYPE
        return changed
    _physics_defaults(props)
    props['physics_enabled'] = True
    props['type'] = PROP_PHYSICS_TYPE
    physics_collision_shape(props)
    # Solid and the rest stay as authored: dynamics and collision are
    # separate choices (a Prop made solid is not thereby made to fall).
    return changed


def convert_prop(prop, physics):
    """The editor's Convert To: make *prop* a prop_physics (*physics*) or a
    plain Prop, in place -- the same object, so its name, id, transform,
    model, look, parent and I/O connections are all kept. Returns whether
    it changed; anything not a Prop, or already the kind asked for, is
    left be.

    Made a prop_physics, it starts as a newly placed one does
    (:data:`PROP_PHYSICS_DEFAULTS`: solid, collides as its box, falls,
    carryable), with the material its model brings (:func:`model_settings`:
    the Ball rolls and bounces, a barrel topples) and the standard mass
    scaled with its volume (:func:`scaled_mass`), as scaling a newly placed
    one would weigh it. Made a Prop, it loses every physics setting
    (:func:`set_physics`) -- carrying, collecting and exploding included, so
    the record does not load back as a prop_physics (:meth:`Prop.__new__`).
    """
    if not isinstance(prop, Prop):
        return False
    physics = bool(physics)
    if is_physics_prop(prop) == physics:
        return False
    if not physics:
        return set_physics(prop, False)
    props = prop.properties
    model = props.get('model_path') if props.get('render_mode') == 'model' else ''
    material = {key: value for key, value in (model_settings(model) or {}).items()
                if is_physics_setting(key)}
    for key, value in PROP_PHYSICS_DEFAULTS.items():
        props[key] = list(value) if isinstance(value, list) else value
    props.update(material)
    physics_collision_shape(props)
    if 'mass' not in material:
        props['mass'] = scaled_mass(STANDARD_MASS, [1.0, 1.0, 1.0], props.get('scale'))
    if 'topples' not in props:
        props['topples'] = bool(model) and topples_by_default(model)
    set_physics(prop, True)
    normalise_collect_type(props)
    prop._carry_before_collect = bool(props.get('carry_enabled', False))
    return True


def _physics_defaults(properties):
    """Give a prop_physics' *properties* every physics setting it lacks."""
    for key, value in PHYSICS_SETTING_DEFAULTS.items():
        properties.setdefault(key, list(value) if isinstance(value, list) else value)
    return properties


def legacy_model_properties(properties):
    """A pre-Prop ``Model`` record's properties, read as a Prop's.

    Every loader that meets the old ``model`` type token -- the editor's, the
    plugin fallback base's, the standalone player's -- reads it through this,
    so a model is the same Prop wherever the map is opened.
    """
    return {**LEGACY_MODEL_DEFAULTS, **dict(properties or {}), 'type': 'prop'}



class Prop(_ThingBase):
    """Scenery: a model or sprite that collides (Off, AABB or Mesh) and does
    nothing else. Anything that is simulated, carried, collected or explodes
    is a :class:`prop_physics`."""

    def __new__(cls, pos=None, properties=None):
        # A Prop asked to have physics, or to be carried, collected or blown
        # up, is a prop_physics: a map saved before there was one, a plugin,
        # a preset (the Ball), a spawner. Prop only.
        adopted = (cls is Prop and wants_physics_prop(properties)
                   and str(properties.get('type') or PROP_TYPE).lower() in PROP_TYPES)
        instance = super().__new__(prop_physics if adopted else cls)
        # prop_physics.__init__ reads what such a record says; one made as a
        # prop_physics gets a prop_physics's defaults instead.
        if adopted:
            instance._adopted_prop_record = True
        return instance

    DEFAULT_MODEL_PATH = DEFAULT_MODEL_PATH
    KEY_SPRITES = KEY_SPRITES
    KEY_NAMES = KEY_NAMES
    DEFAULT_KEY_NAME = DEFAULT_KEY_NAME
    COLLECT_TYPES = COLLECT_TYPES

    pixmap_path = "assets/sprites/pickup.png"
    # These are serialized implementation fields, not an inspector checklist.
    # The Prop editor presents them as Representation / Interaction /
    # Collection / Carry settings and only reveals type-relevant controls.
    EDITOR_PRIMARY_PROPERTIES = (
        'disabled',
    )
    #: Carrying is a prop_physics's: a plain Prop has no advanced settings.
    EDITOR_ADVANCED_PROPERTIES = ()

    #: Runtime render state the projection resolves; assignment journals it.
    _respawn_fade_alpha = TrackedAttribute(1.0)
    _carry_sprite_yaw = TrackedAttribute(None)
    #: The Rotate animation's angle (degrees) and model axis (0, 1, 2),
    #: driven during Play by PropSession and by the Animation tab's
    #: Preview; 0 / Z otherwise.
    _rotate_angle = TrackedAttribute(0.0)
    _rotate_axis = TrackedAttribute(2)

    def __init__(self, pos=None, properties=None):
        super().__init__(pos, properties)
        self.properties['type'] = 'prop'
        # Runtime-only render state; never serialized into the map.
        self._respawn_fade_alpha = 1.0

        authored_render_mode = 'render_mode' in self.properties
        authored_sprite_path = 'sprite_path' in self.properties
        authored_collect_value = 'collect_value' in self.properties
        if type(self) is Prop:
            # Scenery collides as its model's actual shape unless told not to.
            for key, value in PROP_COLLISION_DEFAULTS.items():
                self.properties.setdefault(key, value)
        # Present on every Prop, empty unless it shows a model.
        self.properties.setdefault('model_path', '')
        for key, value in PROP_DEFAULTS.items():
            self.properties.setdefault(
                key, list(value) if isinstance(value, list) else value)
        if type(self) is not Prop:
            _physics_defaults(self.properties)
            normalise_collect_type(self.properties)

        if not authored_render_mode:
            self.properties['render_mode'] = self._implied_render_mode()

        # Model representation must always have a usable mesh, even for a map
        # authored with render_mode="model" but no model_path. This keeps the
        # representation switch a complete editor operation rather than a blank
        # entity waiting for an implementation detail to be filled in.
        if (
            self.properties.get('render_mode') == 'model'
            and not self.properties.get('model_path')
        ):
            self.properties['model_path'] = self.DEFAULT_MODEL_PATH

        # A barrel falls over; anything else does not, unless it is told to.
        if type(self) is not Prop and 'topples' not in self.properties:
            self.properties['topples'] = (
                self.properties.get('render_mode') == 'model'
                and topples_by_default(self.properties.get('model_path')))

        # Ammo boxes have a stock amount just like the stock health/weapon/key
        # pickups have a stock appearance. An explicitly authored amount wins.
        if (self.properties.get('collect_type') == 'ammo'
                and not authored_collect_value):
            self.properties['collect_value'] = 8

        # A collectible Prop with no explicit appearance follows its collection
        # payload. An authored sprite_path always wins.
        if (self.properties.get('collect_enabled', False)
                and not authored_sprite_path):
            self.properties['sprite_path'] = self.get_collect_sprite_path()

        if type(self) is Prop:
            # Scenery is not simulated, carried, collected or blown up: none
            # of that is on it (a map saved when every Prop had it all loses
            # it here).
            strip_physics_settings(self.properties)

        # Collected Props are not useful as carry targets. What the author set
        # is kept, so resetting the collection restores it rather than forcing
        # every Prop carryable.
        self._carry_before_collect = bool(
            self.properties.get('carry_enabled', False))
        if self.properties.get('collect_collected'):
            self.properties['carry_enabled'] = False

    def reset_collection(self):
        """Un-collect this Prop, restoring the carry setting it was authored with.
        Scenery is never collected, and has neither setting."""
        if type(self) is Prop:
            return
        if self.properties.get('collect_collected'):
            self.properties['carry_enabled'] = self._carry_before_collect
        self.properties['collect_collected'] = False

    @classmethod
    def for_model(cls, model_path, pos=None, properties=None):
        """A Prop showing the model at *model_path*, with the Prop defaults.

        The one way a model enters a world from the editor -- the Asset
        Browser and the 2D view's Add Model both come here -- so a model is
        always a Prop, never a separate kind of entity -- and never a
        prop_physics. It is solid scenery (:data:`MODEL_PROP_DEFAULTS`: Solid
        on, Simplified collision -- Mesh with settings.ini's [Settings]
        simplified_collision = False); a model that brings settings with it
        (:func:`model_settings`, the Ball) brings its look, never physics,
        carrying, collecting or exploding.
        """
        props = dict(MODEL_PROP_DEFAULTS)
        # Simplified collision for a generic model, when settings.ini asks
        # for it (the default); a preset that names its own shape keeps it.
        from engine.collision_simplify import default_shape
        props['collision_shape'] = default_shape()
        props.update(model_settings(model_path) or {})
        if cls is Prop:
            # A model added from the Asset Browser is always scenery, a Ball
            # too: what only a prop_physics does is not brought along.
            for key in PHYSICS_ONLY_FLAGS:
                props.pop(key, None)
        props.update(properties or {})
        props['model_path'] = str(model_path).replace('\\', '/')
        return cls(pos=list(pos) if pos is not None else [0, 0, 0],
                   properties=props)

    def _implied_render_mode(self):
        """Resolve representation from authored assets when no mode was saved."""
        if self.properties.get('model_path'):
            return 'model'
        if self.properties.get('sprite_path'):
            return 'billboard'
        return PROP_DEFAULTS['render_mode']

    def get_sprite_path(self):
        """Return the authored billboard texture path."""
        return self.properties.get('sprite_path', '')

    def get_collect_sprite_path(self):
        """Return the conventional sprite for the current collection payload."""
        collect_type = self.properties.get('collect_type', 'health')
        if collect_type == 'key':
            return self.KEY_SPRITES.get(
                self.properties.get('collect_key_name', self.DEFAULT_KEY_NAME),
                'assets/sprites/pickup.png')
        if collect_type == 'item':
            # The item's shipped sprite; the world's own definition is applied
            # by EditorState.sync_item_props once the Prop is in a world.
            definition = DEFAULT_DEFINITIONS.get(self.properties.get('collect_item'))
            return definition['world_sprite'] if definition else 'assets/sprites/pickup.png'
        if collect_type == 'ammo':
            return AMMO_SPRITE
        return self.properties.get('collect_custom_sprite') or HEALTH_SPRITE

    def get_instance_pixmap(self):
        """2D editor icon from the authored Prop sprite."""
        loader = getattr(self, '_pixmap_for_path', None)
        sprite_path = self.get_sprite_path()
        if loader is not None and sprite_path:
            return loader(sprite_path)
        base = getattr(super(), 'get_instance_pixmap', None)
        return base() if base is not None else None

    @classmethod
    def get_key_sprite_path(cls, key_name):
        return cls.KEY_SPRITES.get(key_name, 'assets/sprites/pickup.png')

    @classmethod
    def get_key_pixmap(cls, key_name):
        """Editor-only key icon helper used by the HUD."""
        if not EDITOR_TIER:
            return None
        sprite_path = cls.get_key_sprite_path(key_name)
        try:
            import os
            from engine.asset_qt import load_pixmap
            project_root = os.path.abspath(
                os.path.join(os.path.dirname(__file__), os.pardir))
            absolute_path = os.path.join(project_root, sprite_path)
            pixmap = load_pixmap(absolute_path)
            return None if pixmap.isNull() else pixmap
        except Exception:
            return None

    @classmethod
    def clear_sprite_cache(cls):
        """Keep the old editor invalidation seam for the unified Prop."""
        cache = getattr(cls, '_pixmap_cache', None)
        if isinstance(cache, dict):
            cache.clear()


class prop_physics(Prop):
    """A Prop the physics simulates: the definitive thing with physics.

    Mass, gravity, friction, damping, bounciness, rolling and toppling are its
    material, simulated by Soma. ``physics_enabled`` is always on: a
    prop_physics without physics would be a Prop (:func:`set_physics` turns
    one into the other, in place).
    """

    #: The type token a map saves it as, underscores dropped as the loaders
    #: compare it (editor.things.Thing.from_dict).
    map_type = 'propphysics'
    pixmap_path = "assets/sprites/pickup.png"
    EDITOR_ADVANCED_PROPERTIES = (
        'carry_reach',
        'carry_distance',
        'carry_offset',
        'drop_velocity',
        'drop_angular_velocity',
    )

    def __init__(self, pos=None, properties=None):
        props = dict(properties or {})
        adopted = self.__dict__.pop('_adopted_prop_record', False)
        if adopted and not _flag(props.get('physics_enabled')):
            # A Prop record that carried, collected or exploded, from before
            # only a prop_physics could: what it says, simulated.
            physics_prop_properties(props)
        elif not _flag(props.get('physics_enabled')):
            # Placed as one: Doom 3's moveable defaults. A Prop record that
            # had physics (an older map, a preset) keeps what it says.
            for key, value in PROP_PHYSICS_DEFAULTS.items():
                props.setdefault(key, list(value) if isinstance(value, list) else value)
            if ('render_mode' not in props and not props.get('sprite_path')
                    and not props.get('model_path')):
                props['render_mode'] = 'model'  # a body is a model
        props['physics_enabled'] = True
        super().__init__(pos, props)
        self.properties['type'] = PROP_PHYSICS_TYPE
        self.properties['physics_enabled'] = True
        physics_collision_shape(self.properties)


if EDITOR_TIER:
    # editor.things registers its core entity types as they are first asked
    # for; prop_physics is in the registry from the moment it exists, so a
    # spawner or a plugin asking ENTITY_TYPES for it finds it.
    from editor import things as _editor_things
    _editor_things.ENTITY_TYPES.setdefault('Prop', Prop)
    _editor_things.ENTITY_TYPES.setdefault('prop_physics', prop_physics)
