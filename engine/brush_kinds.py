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
  trigger may still be a mover or a door, as it always could);
* a brush becomes a **light volume** (``editor.things.LightVolume``, which
  replaces it) only while it has no other behaviour;
* a **clip** or **nodraw** brush (every face the clip texture, or every
  face nodraw: :func:`engine.brush_faces.solid_tool_kind`) is always a
  plain solid brush, solid to the player, monsters and physics objects
  alike and never drawn in Play: it is never a trigger, mover, door,
  prop_physics, gravity volume, light volume, water or fog, never
  subtracts, and has no shader, colour or tint. Its only inputs are Hide
  and Show (hidden, it is not solid). The two differ in light alone: a
  nodraw brush blocks it (casts shadows), a clip brush does not.

A brush with no behaviour left is a plain brush: its kind flags and each
kind's own settings go, and the textures its faces had before a trigger or
gravity volume retextured them come back (:data:`STASH_KEY`). The property
editor and the 2D views undo a kind through :func:`unmake_trigger`,
:func:`unmake_mover`, :func:`unmake_door`, :func:`unmake_gravity_volume` and
:mod:`engine.physics.brush_body`'s ``unmake``.

The property editor and the 2D views ask :func:`refusal` before they make a
brush a kind; a map loaded with a combination saved by an older build or by
hand is mended by :func:`sanitise` (printed, never refused); Play start skips
a brush :func:`conflicts` still names. GL-free and Qt-free.
"""

from .constants import is_water_brush
from .gravity_volumes import FLAG as GRAVITY_FLAG
from .physics.brush_body import FLAG as PHYSICS_FLAG, unmake as _unmake_physics

#: The texture a trigger's faces take, and a gravity volume's: invisible in
#: play, and never water (engine.tool_textures).
from .tool_textures import GRAVITY as GRAVITY_TEXTURE, TRIGGER as VOLUME_TEXTURE  # noqa: E402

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
NOT_LIGHT_VOLUME = ("A trigger, mover, door, prop_physics or gravity volume brush "
                    "cannot be a light volume")
#: A clip or nodraw brush (engine.brush_faces.solid_tool_kind) is a plain
#: solid brush only.
NOT_CLIP = ("A clip or nodraw brush is always a plain solid brush: no behaviour, "
            "shader, colour or tint")
#: A curve (engine.patch_geometry) is a surface and nothing else.
NOT_CURVE = "A curve is a surface: it cannot have a behaviour or a shader"

#: The flags that make a brush one of the Behaviours, in the panel's order.
BEHAVIOUR_FLAGS = ('is_trigger', 'is_mover', 'is_door', PHYSICS_FLAG, GRAVITY_FLAG)

#: Each kind's own settings: they go with the kind.
TRIGGER_KEYS = ('trigger_type', 'trigger_filters', 'trigger_poll_interval',
                'trigger_activation', 'trigger_action', 'trigger_save', 'use_label',
                'target_node', 'show_aabb_bounds', 'hurt', 'hurt_amount',
                # A dolly zoom (engine.dolly_zoom.DOLLY_KEYS).
                'dolly_zoom', 'dolly_strength', 'dolly_max_fov', 'dolly_ease_in',
                'dolly_return_time', 'dolly_direction')
MOVER_KEYS = ('speed', 'distance', 'direction', 'path_target', 'start_on',
              'rotate', 'rot_axis')
DOOR_KEYS = ('door_direction', 'door_distance', 'door_lip', 'door_speed',
             'door_auto_open', 'door_locked', 'door_needs_key', 'door_key_name',
             'door_link', 'door_mode', 'door_hinge', 'door_swing_angle',
             'door_swing_side')

#: ``{face key: texture or None}``: what each face showed before the brush
#: became a trigger or gravity volume, put back when it is neither again.
#: Saved with the map.
STASH_KEY = 'plain_face_textures'


def refusal(brush, kind, shader=None):
    """Why *brush* may not become *kind*, or None if it may.

    *kind* is ``'gravity'``, ``'physics'``, ``'trigger'``, ``'mover'``
    (a door as well), ``'light_volume'``, ``'shader'`` (with the *shader*
    asked for) or ``'colour'``.
    """
    if _is_curve(brush):
        # A curve has a material, a colour and Collision on or off; no kind.
        if kind == 'colour' or (kind == 'shader' and shader in _NO_SHADER):
            return None
        return NOT_CURVE
    if is_clip(brush):
        if kind == 'shader' and shader in _NO_SHADER:
            return None
        return NOT_CLIP
    if kind == 'light_volume':
        if has_behaviour(brush):
            return NOT_LIGHT_VOLUME
    elif kind == 'gravity':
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


def solid_tool_kind(brush):
    """'clip', 'nodraw' or None (:func:`engine.brush_faces.solid_tool_kind`)."""
    from .brush_faces import solid_tool_kind as _kind
    return _kind(brush)


def is_clip(brush):
    """Whether *brush* is a clip or nodraw brush: a plain solid brush, never
    drawn in Play, whose rules are the same (:func:`solid_tool_kind`)."""
    return solid_tool_kind(brush) is not None


#: A clip brush's Blocks filter (engine.actor_filters): which of the player,
#: physics props and monsters it is solid to. Missing: all three. A nodraw
#: brush is solid to everything and has none.
CLIP_FILTERS_KEY = 'clip_filters'


def clip_blocks(brush):
    """The actors (engine.actor_filters tokens) *brush* is solid to, when it
    is a clip brush: its :data:`CLIP_FILTERS_KEY`, else all three."""
    from .actor_filters import ACTORS, parse
    return parse(brush.get(CLIP_FILTERS_KEY), default=ACTORS)


def blocks(brush, actor):
    """Whether *brush* -- one the solid-world rules already call solid
    (engine.constants.is_solid_world_brush) -- is solid to *actor* ('player',
    'props' or 'monsters'). False only for a clip brush whose Blocks filter
    leaves *actor* out. One dict lookup for any other brush."""
    if CLIP_FILTERS_KEY not in brush:
        return True
    from .brush_faces import is_clip as _clip_faces
    return not _clip_faces(brush) or actor in clip_blocks(brush)


#: Bits of a solid brush's runtime ``_passes`` (:func:`passes_mask`, set by
#: engine.spatial_grid.SpatialGrid.populate): what goes through it.
from .actor_filters import (ACTOR_PASS, PASS_MONSTERS, PASS_PLAYER,  # noqa: E402
                            PASS_PROPS, PASS_SHOTS, PASSES_KEY)


def passes_mask(brush):
    """What goes through *brush*, as :data:`PASS_PLAYER` ... bits: for a clip
    brush, bullets, projectiles and sight always, and each actor its Blocks
    filter leaves out; 0 for any other brush (nodraw included: it stops
    everything). Asks the brush's faces: worked out once, when the grid is
    built, and read from ``brush['_passes']`` after."""
    from .brush_faces import is_clip as _clip_faces
    if not _clip_faces(brush):
        return 0
    blocked = clip_blocks(brush)
    mask = PASS_SHOTS
    for actor, bit in ACTOR_PASS.items():
        if actor not in blocked:
            mask |= bit
    return mask


def mark_passes(brush):
    """Write *brush*'s :func:`passes_mask` as its runtime ``_passes`` (none
    when 0); returns it."""
    mask = passes_mask(brush)
    if mask:
        brush[PASSES_KEY] = mask
    elif PASSES_KEY in brush:
        del brush[PASSES_KEY]
    return mask


def _clip_conflicts(brush):
    found = [word for key, word in (('is_trigger', 'trigger'), ('is_mover', 'mover'),
                                    ('is_door', 'door'), (PHYSICS_FLAG, 'prop_physics'),
                                    (GRAVITY_FLAG, 'gravity volume'))
             if brush.get(key)]
    if is_fog(brush):
        found.append('fog')
    if brush.get('is_water'):
        found.append('water')
    if has_shader(brush) and brush.get('shader') not in ('Water', 'Fog'):
        found.append(f"shader {brush.get('shader')}")
    elif brush.get('shader') == 'Water':
        found.append('water')
    if any(brush.get(k) is not None for k in COLOUR_KEYS):
        found.append('colour')
    if brush.get('operation') == 'subtract':
        found.append('subtract')
    return found


def make_clip(brush):
    """Make a clip or nodraw brush what one is -- a plain solid brush --
    in place: every behaviour and its settings, any shader and its
    settings, colour, tint and subtraction go. Returns what went, as words
    (empty if nothing). The caller has made every face clip."""
    found = _clip_conflicts(brush)
    if not found:
        return []
    for key in BEHAVIOUR_FLAGS + TRIGGER_KEYS + MOVER_KEYS + DOOR_KEYS:
        if key == PHYSICS_FLAG and brush.get(PHYSICS_FLAG):
            _unmake_physics(brush)
        brush.pop(key, None)
    from .gravity_volumes import DEFAULTS
    for key in DEFAULTS:
        brush.pop(key, None)
    # Its faces are clip now: what they showed before a trigger is gone.
    brush.pop(STASH_KEY, None)
    clear_shader(brush)
    clear_colour(brush)
    if brush.get('operation') == 'subtract':
        brush['operation'] = 'add'
    return found


def has_behaviour(brush):
    """Whether *brush* is any of the Behaviours (trigger, mover, door,
    prop_physics, gravity volume)."""
    return any(brush.get(flag) for flag in BEHAVIOUR_FLAGS)


def _is_curve(brush):
    return isinstance(brush, dict) and isinstance(brush.get('patch'), dict)


def _curve_conflicts(brush):
    found = [word for key, word in (('is_trigger', 'trigger'), ('is_mover', 'mover'),
                                    ('is_door', 'door'), (PHYSICS_FLAG, 'prop_physics'),
                                    (GRAVITY_FLAG, 'gravity volume'))
             if brush.get(key)]
    if is_fog(brush):
        found.append('fog')
    if brush.get('is_water'):
        found.append('water')
    if has_shader(brush) and brush.get('shader') not in ('Water', 'Fog'):
        found.append(f"shader {brush.get('shader')}")
    elif brush.get('shader') == 'Water':
        found.append('water')
    if brush.get('operation') == 'subtract':
        found.append('subtract')
    return found


def strip_from_curve(brush):
    """Remove from a curve everything a curve cannot be: behaviours and
    their settings, shaders and their settings, subtraction. A colour or
    tint stays. Returns what went, as words (empty if nothing)."""
    found = _curve_conflicts(brush)
    if not found:
        return []
    for key in BEHAVIOUR_FLAGS + TRIGGER_KEYS + MOVER_KEYS + DOOR_KEYS:
        if key == PHYSICS_FLAG and brush.get(PHYSICS_FLAG):
            _unmake_physics(brush)
        brush.pop(key, None)
    from .gravity_volumes import DEFAULTS
    for key in DEFAULTS:
        brush.pop(key, None)
    brush.pop(STASH_KEY, None)
    clear_shader(brush)
    if brush.get('operation') == 'subtract':
        brush['operation'] = 'add'
    return found


def conflicts(brush):
    """The kinds *brush* holds that its main kind excludes, as words for a
    message (empty if none). Its main kind is a curve (which excludes every
    kind), else a gravity volume, else a prop_physics, else a trigger."""
    if _is_curve(brush):
        return _curve_conflicts(brush)
    if is_clip(brush):
        return _clip_conflicts(brush)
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
    if _is_curve(brush):
        return strip_from_curve(brush)
    if is_clip(brush):
        return make_clip(brush)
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
    the map loaded. A stray shader or colour is only ignored. A curve is
    never played as a kind."""
    if _is_curve(brush):
        return not _curve_conflicts(brush)
    if is_clip(brush):
        # Only ever played as the plain solid brush it is: never its kinds.
        return not has_behaviour(brush)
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
    stash_face_textures(brush)
    brush[GRAVITY_FLAG] = True
    for key, value in DEFAULTS.items():
        brush.setdefault(key, value)
    for key in ('is_trigger', 'is_mover', 'is_door'):
        brush.pop(key, None)
    if brush.get(PHYSICS_FLAG):
        _unmake_physics(brush)
    clear_for_volume(brush)
    from . import brush_faces
    for face in brush_faces.face_keys(brush):
        brush_faces.set_face_material(brush, face, texture=GRAVITY_TEXTURE)


def unmake_gravity_volume(brush):
    """Make *brush* a plain brush again: its volume settings go with it, and
    its faces show what they did before it was one."""
    from .gravity_volumes import DEFAULTS
    brush.pop(GRAVITY_FLAG, None)
    for key in DEFAULTS:
        brush.pop(key, None)
    settle_face_textures(brush)


# -- the Behaviours, made and unmade -----------------------------------------------

def stash_face_textures(brush):
    """Keep what each face of *brush* shows (:data:`STASH_KEY`), before a
    trigger or gravity volume retextures it. A stash already there is the
    older one -- the brush's own look -- and stays."""
    if isinstance(brush.get(STASH_KEY), dict):
        return
    from . import brush_faces
    brush[STASH_KEY] = {key: brush_faces.face_record(brush, key).get('texture')
                        for key in brush_faces.face_keys(brush)}


def settle_face_textures(brush):
    """Once *brush* is neither a trigger nor a gravity volume, put back the
    textures its faces had before (and drop the stash). A face the stash
    does not name (an old map's brush, or one clipped since) that still
    shows :data:`VOLUME_TEXTURE` takes the editor's default texture."""
    if brush.get('is_trigger') or brush.get(GRAVITY_FLAG):
        return
    from . import brush_faces
    stash = brush.pop(STASH_KEY, None)
    if not isinstance(stash, dict):
        stash = {}
    for key in brush_faces.face_keys(brush):
        current = brush_faces.face_record(brush, key).get('texture')
        if key in stash:
            if current != stash[key]:
                brush_faces.set_face_material(brush, key, texture=stash[key])
        elif current in (VOLUME_TEXTURE, GRAVITY_TEXTURE):
            brush_faces.set_face_material(brush, key,
                                          texture=brush_faces.DEFAULT_TEXTURE)


def make_trigger(brush):
    """Make *brush* a trigger, keeping any trigger settings it had: no
    shader, colour or tint, every face :data:`VOLUME_TEXTURE` (what they
    showed is kept, :func:`stash_face_textures`). The caller asks
    :func:`refusal` first."""
    from . import brush_faces
    stash_face_textures(brush)
    brush['is_trigger'] = True
    clear_shader(brush)
    clear_colour(brush)
    brush.setdefault('trigger_type', 'Once')
    brush.setdefault('trigger_filters', ['player'])
    brush.setdefault('trigger_poll_interval', 1.0)
    # Every face through its one record: a box's six sides, an angled
    # brush's planes.
    for face in brush_faces.face_keys(brush):
        brush_faces.set_face_material(brush, face, texture=VOLUME_TEXTURE)


def unmake_trigger(brush):
    """*brush* is no longer a trigger: its trigger settings go, and its
    faces show what they did before (a mover or door it also is stays)."""
    brush.pop('is_trigger', None)
    for key in TRIGGER_KEYS:
        brush.pop(key, None)
    settle_face_textures(brush)


def unmake_mover(brush):
    """*brush* is no longer a mover: its mover settings go."""
    brush.pop('is_mover', None)
    for key in MOVER_KEYS:
        brush.pop(key, None)


def unmake_door(brush):
    """*brush* is no longer a door: its door settings go."""
    brush.pop('is_door', None)
    for key in DOOR_KEYS:
        brush.pop(key, None)
