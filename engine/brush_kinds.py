"""Which brush kinds exclude each other: one rule for the editor, load and Play.

A brush is made a kind by flags on its dict -- ``is_trigger``, ``is_mover``,
``is_door``, ``is_physics`` (:mod:`engine.physics.brush_body`),
``is_gravity_volume`` (:mod:`engine.gravity_volumes`) -- and by its look: a
shader (Glass, Glow, Water, Fog), ``is_fog``, the legacy ``is_water``, water
textures (:func:`engine.constants.is_water_brush`), its ``colour`` and the
console's legacy ``tint``. Some combinations mean nothing, or two systems
would fight over the brush:

* a **gravity volume** is never a trigger, mover, door, prop_physics, water or
  fog, and has no shader, colour or tint (it is invisible in play);
* a **prop_physics** brush is never a trigger, mover, door, water or fog;
* a **trigger** is never water or fog, and has no shader, colour or tint (a
  trigger may still be a mover or a door, as it always could).

The property editor and the 2D views ask :func:`refusal` before they make a
brush a kind; a map loaded with a combination saved by an older build or by
hand is mended by :func:`sanitise` (printed, never refused); Play start skips
a brush :func:`conflicts` still names. GL-free and Qt-free.
"""

from .constants import is_water_brush
from .gravity_volumes import FLAG as GRAVITY_FLAG
from .physics.brush_body import FLAG as PHYSICS_FLAG, unmake as _unmake_physics

#: The texture a trigger's faces take (and a gravity volume's): invisible in
#: play, and never water.
VOLUME_TEXTURE = 'trigger.jpg'

#: A shader's own settings: they go with the shader.
SHADER_KEYS = (
    'glass_color', 'glass_opacity', 'glass_distortion', 'glass_refraction',
    'glass_roughness', 'glass_fresnel', 'glow_color', 'glow_intensity', 'glow_off',
    'emissive', 'emissive_intensity', 'emissive_radius',
    'water_tint', 'water_opacity', 'water_reflectivity', 'water_wave_enabled',
    'water_wave_height', 'water_wave_spread', 'water_plane', 'water_high_quality',
    'water_reflections', 'water_distortion', 'water_refraction', 'water_roughness',
    'water_fresnel', 'water_flow', 'water_flow_speed', 'water_caustics',
    'caustic_strength', 'caustic_reach', 'fog_color', 'fog_density')

#: A brush's own colour (``tint`` is the console's legacy override of it).
COLOUR_KEYS = ('colour', 'tint')

_NO_SHADER = (None, '', '<None>', 'None', 'none', '<none>')


def has_shader(brush):
    return brush.get('shader') not in _NO_SHADER


def is_fog(brush):
    return bool(brush.get('is_fog')) or brush.get('shader') == 'Fog'


def is_water_or_fog(brush):
    return is_fog(brush) or is_water_brush(brush)


def is_gravity_volume(brush):
    return isinstance(brush, dict) and bool(brush.get(GRAVITY_FLAG))


def is_physics(brush):
    return isinstance(brush, dict) and bool(brush.get(PHYSICS_FLAG))


def _mover_or_door(brush):
    return bool(brush.get('is_mover') or brush.get('is_door'))


#: Toast texts, one per refused change.
NOT_GRAVITY = "A trigger, mover, door, prop_physics, water or fog brush cannot be a gravity volume"
NOT_PHYSICS = "A trigger, mover, door, water, fog or gravity volume brush cannot be a prop_physics"
NOT_TRIGGER = "A water, fog, prop_physics or gravity volume brush cannot be a trigger"
NOT_MOVER = "A prop_physics or gravity volume brush cannot be a mover or door"
NOT_SHADER_VOLUME = "A trigger or gravity volume cannot have a shader"
NOT_WATER_FOG = "A trigger, prop_physics or gravity volume brush cannot be water or fog"
NOT_COLOUR = "A trigger or gravity volume has no colour"


def refusal(brush, kind, shader=None):
    """Why *brush* may not become *kind*, or None if it may.

    *kind* is ``'gravity'``, ``'physics'``, ``'trigger'``, ``'mover'``
    (a door as well), ``'shader'`` (with the *shader* asked for) or
    ``'colour'``.
    """
    if kind == 'gravity':
        if (brush.get('is_trigger') or _mover_or_door(brush) or is_physics(brush)
                or is_water_or_fog(brush)):
            return NOT_GRAVITY
    elif kind == 'physics':
        if (brush.get('is_trigger') or _mover_or_door(brush) or is_gravity_volume(brush)
                or is_water_or_fog(brush)):
            return NOT_PHYSICS
    elif kind == 'trigger':
        if is_water_or_fog(brush) or is_physics(brush) or is_gravity_volume(brush):
            return NOT_TRIGGER
    elif kind == 'mover':
        if is_physics(brush) or is_gravity_volume(brush):
            return NOT_MOVER
    elif kind == 'shader':
        if shader in _NO_SHADER:
            return None
        if brush.get('is_trigger') or is_gravity_volume(brush):
            return NOT_SHADER_VOLUME
        if shader in ('Water', 'Fog') and is_physics(brush):
            return NOT_WATER_FOG
    elif kind == 'colour':
        if brush.get('is_trigger') or is_gravity_volume(brush):
            return NOT_COLOUR
    return None


def conflicts(brush):
    """The kinds *brush* holds that its main kind excludes, as words for a
    message (empty if none). Its main kind is a gravity volume, else a
    prop_physics, else a trigger."""
    found = []
    if is_gravity_volume(brush):
        for key, word in (('is_trigger', 'trigger'), ('is_mover', 'mover'),
                          ('is_door', 'door'), (PHYSICS_FLAG, 'prop_physics')):
            if brush.get(key):
                found.append(word)
        if is_water_brush(brush):
            found.append('water')
        if is_fog(brush):
            found.append('fog')
        if has_shader(brush) and brush.get('shader') not in ('Water', 'Fog'):
            found.append(f"shader {brush.get('shader')}")
        if any(k in brush for k in COLOUR_KEYS):
            found.append('colour')
    elif is_physics(brush):
        for key, word in (('is_trigger', 'trigger'), ('is_mover', 'mover'),
                          ('is_door', 'door')):
            if brush.get(key):
                found.append(word)
        if is_water_brush(brush):
            found.append('water')
        if is_fog(brush):
            found.append('fog')
    elif brush.get('is_trigger'):
        if is_water_brush(brush):
            found.append('water')
        if is_fog(brush):
            found.append('fog')
        if has_shader(brush) and brush.get('shader') not in ('Water', 'Fog'):
            found.append(f"shader {brush.get('shader')}")
        if any(k in brush for k in COLOUR_KEYS):
            found.append('colour')
    return found


def clear_shader(brush):
    """No shader, and none of a shader's settings."""
    brush.pop('shader', None)
    brush.pop('is_fog', None)
    brush.pop('is_water', None)
    for key in SHADER_KEYS:
        brush.pop(key, None)


def clear_colour(brush):
    for key in COLOUR_KEYS:
        brush.pop(key, None)


def _dewater_faces(brush):
    """Every face named for water takes :data:`VOLUME_TEXTURE` (in place: a
    loader that must not touch its source passes a copy).

    A convex brush has every stored plane checked, as
    :func:`engine.constants.is_water_brush` does: a redundant plane (or every
    plane of a degenerate brush) has no face but would keep it water."""
    from . import brush_faces
    if brush_faces.has_geometry(brush):
        for index, plane in enumerate(brush['geometry']['planes']):
            texture = plane.get('texture')
            if isinstance(texture, str) and 'water' in texture.lower():
                # '#<index>' names the plane itself, face or no face.
                brush_faces.set_face_material(brush, f'#{index}', texture=VOLUME_TEXTURE)
        return
    for face in brush_faces.face_keys(brush):
        texture = brush_faces.face_record(brush, face).get('texture')
        if isinstance(texture, str) and 'water' in texture.lower():
            brush_faces.set_face_material(brush, face, texture=VOLUME_TEXTURE)


def clear_for_volume(brush):
    """What a trigger or gravity volume cannot keep: shader, water, fog,
    colour and tint."""
    clear_shader(brush)
    clear_colour(brush)
    if is_water_brush(brush):
        _dewater_faces(brush)


def sanitise(brush):
    """Mend *brush* so its kinds agree with the rules above, in place.

    Its main kind keeps; what it excludes goes. A prop_physics brush that is
    water by its textures alone stops being a prop_physics (its textures are
    what it looks like). Returns what was dropped, for a warning; empty (and
    nothing touched) if the brush was fine. Cheap for a plain brush: a few
    dict lookups.
    """
    if not (brush.get(GRAVITY_FLAG) or brush.get(PHYSICS_FLAG) or brush.get('is_trigger')):
        return []
    dropped = conflicts(brush)
    if not dropped:
        return []
    if is_gravity_volume(brush):
        for key in ('is_trigger', 'is_mover', 'is_door'):
            brush.pop(key, None)
        if brush.get(PHYSICS_FLAG):
            _unmake_physics(brush)
        clear_for_volume(brush)
    elif is_physics(brush):
        for key in ('is_trigger', 'is_mover', 'is_door'):
            brush.pop(key, None)
        if brush.get('shader') in ('Water', 'Fog'):
            clear_shader(brush)
        brush.pop('is_fog', None)
        brush.pop('is_water', None)
        if is_water_brush(brush):
            _unmake_physics(brush)
    else:
        clear_for_volume(brush)
    return dropped


def playable(brush):
    """Whether Play may treat *brush* as its main kind (a gravity volume or a
    prop_physics): False if it is also a kind that excludes it -- a trigger,
    mover, door, water, fog (or, for a volume, a prop_physics) -- set since
    the map loaded. A stray shader or colour is only ignored."""
    if brush.get(GRAVITY_FLAG):
        return not (brush.get('is_trigger') or _mover_or_door(brush)
                    or brush.get(PHYSICS_FLAG) or is_water_or_fog(brush))
    if brush.get(PHYSICS_FLAG):
        return not (brush.get('is_trigger') or _mover_or_door(brush)
                    or is_water_or_fog(brush))
    return True


def make_gravity_volume(brush):
    """Make *brush* a gravity volume (:mod:`engine.gravity_volumes`), keeping
    any volume settings it had: what a volume excludes goes. The caller asks
    :func:`refusal` first."""
    from .gravity_volumes import DEFAULTS
    brush[GRAVITY_FLAG] = True
    for key, value in DEFAULTS.items():
        brush.setdefault(key, value)
    for key in ('is_trigger', 'is_mover', 'is_door'):
        brush.pop(key, None)
    if brush.get(PHYSICS_FLAG):
        _unmake_physics(brush)
    clear_for_volume(brush)


def unmake_gravity_volume(brush):
    """Make *brush* a plain brush again: its volume settings go with it."""
    from .gravity_volumes import DEFAULTS
    brush.pop(GRAVITY_FLAG, None)
    for key in DEFAULTS:
        brush.pop(key, None)
