"""The dense entity projection -- the other half of T3.

:mod:`engine.render_table` gave Fio's *brushes* a dense projection: one row per
brush, columns of plain NumPy, so the renderer stopped asking every visible
brush what it was on every frame.  Entities did not get one.  The comment in
``renderer_F.render_scene`` says so plainly --

    # Things keep the object path: they are not projected, and their
    # render kinds are entity semantics rather than material state.

-- and the cost of that is two Python walks over every entity in the level,
every frame:

* the logic thread's publish loop, which reads ``thing.pos``, stores two floats
  into a NumPy buffer *one element at a time*, and runs three ``isinstance``
  tests, to produce the position buffer, the light list and the visible set;
* ``_sort_objects``' Thing half, which runs four more ``isinstance`` tests, a
  ``str().lower()``, a tuple build and a tuple compare per entity to decide
  which pass draws it.

Measured at 961 entities that is 0.65 ms and 0.81 ms per frame -- together
about a tenth of a 60 Hz budget, spent re-deriving facts that are fixed for an
entity's lifetime.

"Entity semantics rather than material state" is true and is not a reason to
keep them in Python.  *Which pass draws an entity* is a resolution of its class
and four authored properties; it is as static as a brush's shader.  What is
genuinely dynamic -- where the entity is, whether it is hidden, whether a
Prop has been collected -- is dynamic for brushes too, and the brush table
already has the discipline for it.  So this module applies the same one.

What it is, and is not
----------------------
Identical in kind to :class:`engine.render_table.RenderTable`, deliberately:

* it stores nothing authored.  Every column resolves something the entity
  already says, so rebuilding the table from ``EditorState.things`` gives
  identical bits;
* it is never written back to.  (A ``glm`` vector assigned to ``pos`` is
  stored as a list by the setter, where it is assigned, not repaired here.)
* identity stays the entity's own UUID.  ``slot`` is an *address*, valid within
  one :attr:`generation`; ``properties['id']`` is the *name*.  Frame code
  indexes columns by slot and never looks a name up.

Refresh discipline
------------------
Nothing is re-read per frame. A row is resolved when the row set changes or
the editor's world epoch moves, and again whenever :mod:`engine.change_journal`
names its entity:

* assigning ``Thing.pos`` journals the move itself -- the AI, physics,
  parented lights and portals, plugins and the editor all move entities by
  assignment;
* runtime render state that is not authored -- a carried Prop's yaw, a respawn
  fade, a portal's fade, an Effect's playback clock -- is a
  :class:`~engine.change_journal.TrackedAttribute` and journals itself too;
* everything else a row reads (``hidden``, a Monster's ``dead`` and
  ``is_shooting``, a Light's state) is written by code that calls ``touch``:
  the I/O dispatcher after every input, the parking-aware flag writer, the
  monster AI when a flag actually changes, the console, save restores.

The one per-frame computation is the Effect clock -- elapsed time, liveness and
the flickering light -- and it is column arithmetic over the Effect rows.
A row whose object cannot journal (a raw dict standing in for a Thing) has its
position and ``hidden`` read per frame instead.

Entity classes are imported defensively, the way :mod:`engine.logic_thread`
imports them, so a tier without ``editor.things`` -- the standalone player, a
head-less test -- still imports this module.
"""

from __future__ import annotations

import math
import functools
import os
import time
from itertools import chain, compress, repeat

import glm
import numpy as np

from . import change_detection
from .change_journal import (
    FACING, JOURNAL, MOVED, OVERFLOW, STATE, TURNED, VISIBILITY, is_tracked)
from .light_cookies import cookie_of, cookie_shadow_floor
from .portal_transform import basis_from_rotation
from .render_table import _can_adopt
from .entity_models import model_path, model_rotation, model_scale
from .model_rotate import axis_vector
from . import pickup_look as _pickup_look

# Defensive, as everywhere else in engine/: editor.things pulls in PyQt5, and
# the standalone player tier does not have it.  A tier without the classes
# classifies every entity as a plain Thing, which is what it is there.
try:
    from editor.things import (Thing, PathNode, Portal, Prop, Monster,
                               LogicGate, LogicRelay, LogicTimer, LevelChanger,
                               Light, LogicSpawner, LogicCamera, Effect,
                               ReflectionProbe, LightVolume)
except ImportError:                                   # pragma: no cover
    Thing = PathNode = Portal = Prop = Monster = Effect = None
    LogicGate = LogicRelay = LogicTimer = LevelChanger = Light = None
    LogicSpawner = LogicCamera = ReflectionProbe = LightVolume = None
from .effect_entity import (
    EMITTER_SCALE_RANGE, EXPLOSION_FLASH_DECAY, EXPLOSION_FLASH_GAIN,
    EXPLOSION_LIGHT_FADE_FROM, EXPLOSION_PREVIEW_T, emitter_id,
    explosion_light_scale)


# --------------------------------------------------------------------------
# Classification bits
# --------------------------------------------------------------------------
#
# One uint16 per entity, replacing the isinstance chain and property reads
# ``_sort_objects`` ran per visible entity per frame.  The bits record the
# *inputs* to that chain rather than its verdict, because the verdict also
# depends on two per-frame flags (play mode, show-sprites) and on the live
# hidden flag -- and reproducing the chain as mask arithmetic over the inputs
# is what makes the two paths provably the same answer.

#: Never drawn by the Thing passes: a PathNode (it has its own debug pass), or
#: an object that is not a Thing at all.
ENT_SKIP            = 1 << 0
#: Drawn as a sprite whatever else is true -- a Portal or a Monster.
ENT_ALWAYS_SPRITE   = 1 << 1
#: Carries a ``model_path``.
ENT_HAS_MODEL       = 1 << 2
#: ``render_mode`` resolves to ``'model'`` (the default when unset).
ENT_MODE_MODEL      = 1 << 3
#: ``render_mode`` resolves to ``'billboard'``.
ENT_MODE_BILLBOARD  = 1 << 4
#: Carries a ``sprite_path``.
ENT_HAS_SPRITE      = 1 << 5
#: Private editor model, visible under the same policy as editor sprites.
ENT_EDITOR_MODEL    = 1 << 6
#: Monster / LogicGate / LogicRelay / LogicTimer / LevelChanger -- the classes
#: ``_thing_render_kind`` calls ``entity_sprite``.
ENT_ENTITY_SPRITE   = 1 << 7
#: A Prop.  Drawn as a sprite only when it is a billboard with a sprite.
ENT_PROP            = 1 << 8
#: A Light.  Collected into the frame's light list; never a sprite in play.
ENT_LIGHT           = 1 << 9
#: A Monster.  Its row is re-resolved when the AI journals a change to the
#: flags its sprite is chosen from.
ENT_MONSTER         = 1 << 10
#: A Portal.  Distinct from :data:`ENT_ALWAYS_SPRITE`, which a monster also
#: carries, because the distance cull exempts Portals and Lights and must not
#: exempt monsters.
ENT_PORTAL          = 1 << 11
#: A PathNode: skipped by the entity passes, drawn by the editor's node
#: overlay from :attr:`EntityTable.path_node_slots`.
ENT_PATH_NODE       = 1 << 12
#: Procedural Effect primitive; FIRE and EXPLOSION share one render path.
ENT_EFFECT          = 1 << 13
#: A ReflectionProbe: its radius is :attr:`EntityTable.probe_radius`; water
#: inside it reflects the renderer's snapshot from it (ForwardRenderer).
ENT_PROBE           = 1 << 14

#: Never dropped by the broad-phase distance cull, whatever its distance --
#: ``Renderer_F._cull_keep_thing``'s predicate, as bits.  Lighting and portal
#: rendering are unaffected by the cull, which is deliberate and predates this
#: projection.
ENT_CULL_EXEMPT = ENT_LIGHT | ENT_PORTAL
#: Rows of the frame's light list: Lights, emissive decals and Effects.
_LIGHT_ROW = ENT_LIGHT | ENT_EFFECT

# Numeric portal direction codes.  3 means both directions.
PORTAL_DIRECTION_FORWARD = 1
PORTAL_DIRECTION_REVERSE = 2
PORTAL_DIRECTION_BOTH = 3

#: Indexable for debug text and test failure messages.
BIT_NAMES = (
    (ENT_SKIP, 'SKIP'), (ENT_ALWAYS_SPRITE, 'ALWAYS_SPRITE'),
    (ENT_HAS_MODEL, 'HAS_MODEL'), (ENT_MODE_MODEL, 'MODE_MODEL'),
    (ENT_MODE_BILLBOARD, 'MODE_BILLBOARD'), (ENT_HAS_SPRITE, 'HAS_SPRITE'),
    (ENT_EDITOR_MODEL, 'EDITOR_MODEL'),
    (ENT_ENTITY_SPRITE, 'ENTITY_SPRITE'),
    (ENT_PROP, 'PROP'), (ENT_LIGHT, 'LIGHT'), (ENT_MONSTER, 'MONSTER'),
    (ENT_PORTAL, 'PORTAL'), (ENT_EFFECT, 'EFFECT'),
    (ENT_PATH_NODE, 'PATH_NODE'), (ENT_PROBE, 'PROBE'),
)


def describe(bits) -> str:
    """The set bits of a classification word, for a readable assertion."""
    return '|'.join(name for bit, name in BIT_NAMES if bits & bit) or 'NONE'


# --------------------------------------------------------------------------
# Sprite identity
# --------------------------------------------------------------------------
#
# A monster's sprite follows `dead` and `is_shooting`, a logic gate's its type
# and a Prop's its representation.  All of it is resolved with the rest of the
# row -- at reconcile, and whenever the entity is journalled as changed -- so a
# frame in which no sprite changed builds no recipe.
#
# What is resolved here is a *name*, never a GL id: a tuple of candidate cache
# keys and the recipe for loading each, interned to a dense integer exactly as
# :meth:`engine.render_table.RenderTable.intern_texture` interns face textures.
# The renderer turns that integer into a GL texture id on its own thread.

#: Interned id meaning "this row draws no sprite" -- a Portal (which the sprite
#: pass has always skipped) or an entity with no sprite at all.
SPRITE_NONE = -1

#: A candidate is ``(cache_key, filename, subfolder, cache)``.  The renderer
#: tries each in order: look ``cache_key`` up in its sprite-texture cache, and
#: if that misses and ``filename`` is set, load it -- storing the result under
#: ``cache_key`` when ``cache`` is true.  The ordered list is how the object
#: path's "instance-texture override, else the class's shared sprite" is said
#: as data rather than as control flow.
_LOOKUP_ONLY = ('', '', False)


def _monster_sprite_candidates(props, rotation=None):
    """The monster sprite branch, expressed as numeric texture candidates.

    Reads the same four state fields that branch reads, from a Monster's
    properties, and builds the same ``msprite_`` cache key.  The recipe also carries the fallback behaviour of
    ``Monster.get_sprite_path()``: a missing dead/shoot frame falls back to
    idle rather than making the monster disappear.  The renderer tries the
    candidates in order and caches the first one that actually loads, so this
    stays GL-free and does not add per-frame filesystem checks.
    """
    if props.get('dead'):
        custom, sprite_type = props.get('custom_dead', ''), 'dead'
    elif props.get('is_shooting'):
        custom, sprite_type = props.get('custom_shoot', ''), 'shoot'
    else:
        custom, sprite_type = props.get('custom_idle', ''), 'idle'
    try:
        return _sprite_recipe(custom, sprite_type, props.get('monster_type', 'human'),
                              props.get('variant', '<None>'), rotation)
    except TypeError:               # an unhashable authored value: build it
        return _sprite_recipe.__wrapped__(
            custom, sprite_type, props.get('monster_type', 'human'),
            props.get('variant', '<None>'), rotation)


@functools.lru_cache(maxsize=4096)
def _sprite_recipe(custom, sprite_type, mtype, variant, rotation):
    """The candidates for one monster state. A pure function of its
    arguments, and asked for the same few again on every heading change, so
    the answers are kept."""
    key = 'msprite_%s_%s_%s_%s' % (mtype, variant, sprite_type, custom)

    candidates = []
    if custom:
        clean = custom.replace('assets/', '', 1)
        candidates.append(
            (key, os.path.basename(clean), os.path.dirname(clean), True))

    filename = '%s.png' % sprite_type
    base_folder = 'sprites/monsters/%s' % mtype
    if variant and variant != '<None>':
        variant_folder = '%s/%s' % (base_folder, variant)
        # Match Monster.get_sprite_path(): variant first, then base.
        candidates.append((key, filename, variant_folder, True))
        candidates.append((key, filename, base_folder, True))
        # get_sprite_path() falls back to the chosen idle frame when the
        # requested dead/shoot frame does not exist.
        if sprite_type != 'idle':
            candidates.append((key, 'idle.png', variant_folder, True))
            candidates.append((key, 'idle.png', base_folder, True))
    else:
        candidates.append((key, filename, base_folder, True))
        if sprite_type != 'idle':
            candidates.append((key, 'idle.png', base_folder, True))

    if rotation is not None and sprite_type != 'dead':
        from .monster_facing import rotation_filename
        key += '_rotation_%d' % rotation
        directional = []
        for _, name, folder, cache in candidates:
            directional.append((key, rotation_filename(name, rotation), folder, cache))
        # A missing custom/variant view must not pin every angle to a single
        # front image while a matching built-in directional image exists.
        fallback = [(key, name, folder, cache) for _, name, folder, cache in candidates]
        return tuple(directional + fallback)
    return tuple(candidates)



def _split_asset_path(path):
    """Return ``(filename, subfolder)`` for an authored ``assets/`` path.

    Only a leading ``assets/`` is the textures root; a plugin's own path
    (``plugins/<name>/assets/x.png``) keeps its folders, which
    ``load_texture`` resolves as a project path.
    """
    rel = str(path).replace('\\', '/')
    if rel.startswith('assets/'):
        rel = rel[len('assets/'):]
    return os.path.basename(rel), os.path.dirname(rel)

def sprite_candidates(thing):
    """How this entity's sprite texture is found, as an ordered candidate list.

    Reproduces two chains that between them decide every sprite Fio draws:
    the dense sprite projection, which resolves the per-entity override
    and class texture recipe before the renderer reaches OpenGL.  Returns ``None`` for a row the
    sprite pass draws nothing for.
    """
    if getattr(thing, 'editor_model_path', None):
        return None
    if isinstance(thing, dict):
        return None                # a raw dict row is never drawn
    if Portal is not None and isinstance(thing, Portal):
        return None                # the sprite pass has always skipped Portals
    props = _props_of(thing)
    if Monster is not None and isinstance(thing, Monster):
        return _monster_sprite_candidates(props)

    out = []
    # -- the per-entity override, in the order the object path resolved it --
    if LogicGate is not None and isinstance(thing, LogicGate):
        ltype = str(props.get('logic_type', 'and')).lower()
        out.append(('logic_%s' % ltype, 'logic_%s.png' % ltype, 'sprites', True))
    elif Prop is not None and isinstance(thing, Prop):
        if str(props.get('render_mode', 'model')).lower() == 'billboard':
            path = str(thing.get_sprite_path() or '')
            if path:
                key = 'propsprite__%s' % path.replace('/', '__').replace('.', '_')
                filename, subfolder = _split_asset_path(path)
                out.append((key, filename, subfolder, True))
    elif LevelChanger is not None and isinstance(thing, LevelChanger):
        return (('LevelChanger', 'levelchanger.png', 'sprites', True),)
    elif LogicRelay is not None and isinstance(thing, LogicRelay):
        return (('LogicRelay', 'logic_relay.png', 'sprites', True),)
    elif LogicTimer is not None and isinstance(thing, LogicTimer):
        return (('LogicTimer', 'logic_timer.png', 'sprites', True),)

    # -- and then the class's shared sprite, which draw_sprites falls back to -
    class_name = type(thing).__name__
    if LogicSpawner is not None and isinstance(thing, LogicSpawner):
        out.append(('LogicSpawner', 'logic_spawner.png', 'sprites', True))
    elif LogicCamera is not None and isinstance(thing, LogicCamera):
        out.append(('LogicCamera', 'logic_camera.png', 'sprites', True))
    elif props.get('sprite_path'):
        filename, subfolder = _split_asset_path(props.get('sprite_path'))
        out.append((class_name, filename, subfolder, True))
    elif getattr(type(thing), 'editor_sprite_path', None):
        filename, subfolder = _split_asset_path(type(thing).editor_sprite_path)
        out.append((class_name, filename, subfolder, True))
    else:
        out.append((class_name,) + _LOOKUP_ONLY[:2] + (False,))
    return tuple(out)


def _prop_sprite_recipe(path):
    """The candidate list a billboard Prop showing *path* resolves to
    (:func:`sprite_candidates`): its face found as any Prop's sprite is."""
    key = 'propsprite__%s' % path.replace('/', '__').replace('.', '_')
    filename, subfolder = _split_asset_path(path)
    return ((key, filename, subfolder, True),)


def _read_only(array):
    array.flags.writeable = False
    return array


def sprite_size(thing):
    """The billboard's world size, in the order ``draw_sprites`` decides it."""
    props = _props_of(thing)
    if Monster is not None and isinstance(thing, Monster):
        return (_float_property(props.get('sprite_width', 128), 128.0),
                _float_property(props.get('sprite_height', 128), 128.0))
    if Light is not None and isinstance(thing, Light):
        return (16.0, 16.0)
    if props.get('sprite_path'):
        size = props.get('sprite_size', [32.0, 32.0])
        try:
            return (float(size[0]), float(size[1]))
        except (TypeError, ValueError, IndexError):
            return (32.0, 32.0)
    return (32.0, 32.0)


def _entity_class_bits(thing) -> int:
    """The classification word for one entity.

    Runs once per entity per *edit*, in place of the per-frame chain in
    ``_sort_objects``.  Reads the same classes and the same property keys that
    chain read, in the same order, so the projection cannot disagree with it.
    """
    if isinstance(thing, dict):
        return ENT_SKIP
    if PathNode is not None and isinstance(thing, PathNode):
        return ENT_SKIP | ENT_PATH_NODE
    if Portal is not None and isinstance(thing, Portal):
        return ENT_ALWAYS_SPRITE | ENT_PORTAL
    if Thing is not None and not isinstance(thing, Thing):
        return ENT_SKIP

    bits = 0
    # A live Monster is published as its render snapshot, so its row classifies
    # as what will actually be handed over -- a dict with 'monster_type'.
    if Monster is not None and isinstance(thing, Monster):
        bits |= ENT_MONSTER | ENT_ALWAYS_SPRITE

    props = getattr(thing, 'properties', None)
    if not isinstance(props, dict):
        props = {}

    if model_path(thing):
        bits |= ENT_HAS_MODEL
    if getattr(thing, 'editor_model_path', None):
        bits |= ENT_EDITOR_MODEL
    if props.get('sprite_path'):
        bits |= ENT_HAS_SPRITE
    render_mode = str(props.get('render_mode', 'model')).lower()
    if bits & ENT_EDITOR_MODEL:
        render_mode = 'model'
    if render_mode == 'model':
        bits |= ENT_MODE_MODEL
    elif render_mode == 'billboard':
        bits |= ENT_MODE_BILLBOARD

    entity_sprite_types = tuple(
        c for c in (Monster, LogicGate, LogicRelay, LogicTimer, LevelChanger)
        if c is not None)
    if entity_sprite_types and isinstance(thing, entity_sprite_types):
        bits |= ENT_ENTITY_SPRITE
    if Prop is not None and isinstance(thing, Prop):
        bits |= ENT_PROP
    if Light is not None and isinstance(thing, Light):
        bits |= ENT_LIGHT
    elif LightVolume is not None and isinstance(thing, LightVolume):
        # A light that lights its box only (engine.light_volumes): a row of
        # the light list, lit from its source.
        bits |= ENT_LIGHT
    elif _is_emissive_decal(props):
        # A decal that glows is a row of the light list, like an Effect's
        # fire. One that does not is not a light in any sense: no bit, no
        # row in light_slots, nothing read or computed for it.
        bits |= ENT_LIGHT
    if ReflectionProbe is not None and isinstance(thing, ReflectionProbe):
        bits |= ENT_PROBE
    if Effect is not None and isinstance(thing, Effect):
        bits |= ENT_EFFECT
    return bits


def _model_tint(props):
    """A Prop's ``tint`` as 0..1 floats, or None for no tint (or white).

    Stored as 0..1 floats; a colour with any component above 1 is read as
    0..255.
    """
    tint = props.get('tint')
    try:
        rgb = [float(tint[0]), float(tint[1]), float(tint[2])]
    except (TypeError, ValueError, IndexError):
        return None
    if any(c > 1.0 for c in rgb):
        rgb = [c / 255.0 for c in rgb]
    rgb = tuple(min(1.0, max(0.0, c)) for c in rgb)
    return None if rgb == (1.0, 1.0, 1.0) else rgb


def _model_recipe(thing):
    """Return the cold model draw recipe for one entity, or ``None``.

    ``(model_path, manual_texture, colour, tint)``: *colour* is the manual
    texture's flat-shaded fallback, *tint* multiplies whatever is drawn.
    """
    props = _props_of(thing)
    path = model_path(thing)
    if not path:
        return None
    path = str(path)
    if getattr(thing, 'editor_model_path', None):
        return (path, None, None, None)
    tint = _model_tint(props)
    manual_texture = props.get('texture')
    if not manual_texture:
        return (path, None, None, tint)
    colour = props.get('color', [0.8, 0.8, 0.8])
    try:
        colour = (float(colour[0]), float(colour[1]), float(colour[2]))
    except (TypeError, ValueError, IndexError):
        colour = (0.8, 0.8, 0.8)
    return (path, str(manual_texture), colour, tint)


def _model_transform_columns(thing):
    """Resolve a model's cold rotation/scale matrices with zero translation."""
    rot = model_rotation(thing)
    scale = model_scale(thing)
    scale_vec = (scale, scale, scale) if isinstance(scale, (int, float)) else scale
    try:
        mat = glm.rotate(glm.mat4(1.0), glm.radians(float(rot[1])), glm.vec3(0, 1, 0))
        mat = glm.rotate(mat, glm.radians(float(rot[0])), glm.vec3(1, 0, 0))
        mat = glm.rotate(mat, glm.radians(float(rot[2])), glm.vec3(0, 0, 1))
        # A rotating model (engine.model_rotate): about its own axis, after
        # its scale and before its placed rotation. Runtime state on the
        # Prop, 0 outside Play and Preview.
        turn = float(getattr(thing, '_rotate_angle', 0.0) or 0.0)
        if turn:
            axis = axis_vector(getattr(thing, '_rotate_axis', 2))
            mat = glm.rotate(mat, glm.radians(turn), glm.vec3(*axis))
        mat = glm.scale(mat, glm.vec3(*scale_vec))
        normal = glm.transpose(glm.inverse(glm.mat3(mat)))
    except Exception:
        mat = glm.mat4(1.0)
        normal = glm.mat3(1.0)
    model = np.array([
        mat[0][0], mat[0][1], mat[0][2], 0.0,
        mat[1][0], mat[1][1], mat[1][2], 0.0,
        mat[2][0], mat[2][1], mat[2][2], 0.0,
        mat[3][0], mat[3][1], mat[3][2], 1.0,
    ], dtype=np.float32)
    normal_np = np.array([
        normal[0][0], normal[0][1], normal[0][2], 0.0,
        normal[1][0], normal[1][1], normal[1][2], 0.0,
        normal[2][0], normal[2][1], normal[2][2], 0.0,
    ], dtype=np.float32)
    return model, normal_np


def _turnable_scale(thing):
    """The model's scale as three floats when its matrices are its
    ``rotation`` and that scale alone; None when they are more (an editor
    model's heading, a Rotate turn) or the scale cannot be inverted."""
    if getattr(thing, 'editor_model_path', None):
        return None
    if float(getattr(thing, '_rotate_angle', 0.0) or 0.0):
        return None
    scale = model_scale(thing)
    try:
        if isinstance(scale, (int, float)):
            scale = (float(scale),) * 3
        else:
            scale = (float(scale[0]), float(scale[1]), float(scale[2]))
    except (TypeError, ValueError, IndexError):
        return None
    if not all(abs(v) > 1e-9 and math.isfinite(v) for v in scale):
        return None
    return scale


def _turned_columns(angles, scale):
    """``(model (n, 16), normal (n, 12))`` float32 columns, as
    :func:`_model_transform_columns` makes them, for models turned by
    *angles* (Fio ``rotation`` rows: Y, then X, then Z, degrees) and scaled
    by *scale* ``(n, 3)``. Below :data:`TURNS_VECTOR_FROM` rows, a loop."""
    count = len(angles)
    if count < TURNS_VECTOR_FROM:
        return _turned_columns_small(angles, scale)
    a = np.radians(np.asarray(angles, dtype=np.float64).reshape(count, 3))
    ca, sa = np.cos(a[:, 0]), np.sin(a[:, 0])
    cb, sb = np.cos(a[:, 1]), np.sin(a[:, 1])
    cc, sc = np.cos(a[:, 2]), np.sin(a[:, 2])
    # R = Ry(b) Rx(a) Rz(c), by columns.
    columns = np.empty((count, 3, 3))
    columns[:, 0] = np.stack((cb * cc + sb * sa * sc, ca * sc, cb * sa * sc - sb * cc), axis=1)
    columns[:, 1] = np.stack((sb * sa * cc - cb * sc, ca * cc, sb * sc + cb * sa * cc), axis=1)
    columns[:, 2] = np.stack((sb * ca, -sa, cb * ca), axis=1)
    scale = np.asarray(scale, dtype=np.float64)
    model = np.zeros((count, 4, 4), dtype=np.float32)
    normal = np.zeros((count, 3, 4), dtype=np.float32)
    model[:, :3, :3] = columns * scale[:, :, None]
    model[:, 3, 3] = 1.0
    normal[:, :, :3] = columns / scale[:, :, None]
    return model.reshape(count, 16), normal.reshape(count, 12)


def _turned_columns_small(angles, scale):
    """:func:`_turned_columns` as a loop, for a few rows."""
    model, normal = [], []
    cos, sin, radians = math.cos, math.sin, math.radians
    for (x, y, z), (sx, sy, sz) in zip(angles, scale.tolist()):
        a, b, c = radians(x), radians(y), radians(z)
        ca, sa, cb, sb, cc, sc = cos(a), sin(a), cos(b), sin(b), cos(c), sin(c)
        c0 = (cb * cc + sb * sa * sc, ca * sc, cb * sa * sc - sb * cc)
        c1 = (sb * sa * cc - cb * sc, ca * cc, sb * sc + cb * sa * cc)
        c2 = (sb * ca, -sa, cb * ca)
        model.append((c0[0] * sx, c0[1] * sx, c0[2] * sx, 0.0,
                      c1[0] * sy, c1[1] * sy, c1[2] * sy, 0.0,
                      c2[0] * sz, c2[1] * sz, c2[2] * sz, 0.0,
                      0.0, 0.0, 0.0, 1.0))
        normal.append((c0[0] / sx, c0[1] / sx, c0[2] / sx, 0.0,
                       c1[0] / sy, c1[1] / sy, c1[2] / sy, 0.0,
                       c2[0] / sz, c2[1] / sz, c2[2] / sz, 0.0))
    return (np.array(model, dtype=np.float32).reshape(-1, 16),
            np.array(normal, dtype=np.float32).reshape(-1, 12))


#: Turned rows from which :func:`_turned_columns` builds the model matrices
#: with NumPy; below it, a loop (:func:`_turned_columns_small`). Both agree
#: with :func:`_model_transform_columns` (tests/engine/test_entity_table.py).
#: Measured on the development container, microseconds (re-measure with
#: TURNS_VECTOR_FROM at 0 and at 1 << 30 around ``_turned_columns``)::
#:
#:     rows   loop   NumPy
#:        1    2.5    21.7
#:        4    6.6    22.6
#:       12   17.9    24.6
#:       16   22.8    25.3
#:       20   30.1    25.9
#:       32   45.7    29.5
TURNS_VECTOR_FROM = 18


#: How far in front of its surface an emissive decal's light stands, world
#: units: on the face, to all intents, but not in the wall.
DECAL_LIGHT_STANDOFF = 1.0


def _is_emissive_decal(props):
    if props.get('type') != 'decal':
        return False
    from engine.decal_table import is_emissive
    return is_emissive(props)


def _decal_light(thing):
    """``(colour, (intensity, radius), offset)`` of an emissive decal.

    The colour is the main colour of its image (``decal_textures.
    dominant_colour``) times its tint. The light is emitted from the decal's
    face: it stands on the surface the decal is painted on, at its middle
    (a hair's breadth -- :data:`DECAL_LIGHT_STANDOFF` -- in front, so it is
    not inside the wall). Light from there reaches everything in front of
    the face and only grazes the wall the decal is on, as a screen's does:
    the room is lit, the wall around the screen is not.
    """
    props = _light_props(thing)
    from engine.decal_table import tint_of
    from engine.decal_textures import dominant_colour
    colour = np.asarray(dominant_colour(props.get('texture')), dtype=np.float32)
    colour = colour * np.asarray(tint_of(props.get('tint')), dtype=np.float32)
    intensity = max(0.0, _light_float(thing, 'emissive_intensity', 1.0))
    radius = max(0.01, _light_float(thing, 'emissive_radius', 256.0))
    yaw = math.radians(_light_float(thing, 'yaw', 0.0))
    pitch = math.radians(_light_float(thing, 'pitch', -90.0))
    throw = (math.cos(pitch) * math.cos(yaw), math.sin(pitch),
             -math.cos(pitch) * math.sin(yaw))
    offset = tuple(-DECAL_LIGHT_STANDOFF * axis for axis in throw)
    if not all(math.isfinite(v) for v in offset + (intensity, radius)):
        return colour, (0.0, 0.01), (0.0, 0.0, 0.0)
    return colour, (intensity, radius), offset


def _light_props(thing):
    props = getattr(thing, 'properties', thing if isinstance(thing, dict) else {})
    return props if isinstance(props, dict) else {}


def _light_float(thing, key, default):
    try:
        return float(_light_props(thing).get(key, default))
    except (TypeError, ValueError):
        return float(default)


def _light_shadow_filter(thing):
    """A Light's ``(shadow_softness, shadow_bias, shadow_map_size)`` for the
    ``light_shadow`` column: each clamped to a sane range, and 0 -- the
    renderer's default -- when unset, non-positive or not a number."""
    def value(key, low, high):
        v = _light_float(thing, key, 0.0)
        if not math.isfinite(v) or v <= 0.0:
            return 0.0
        return min(max(v, low), high)
    return (value('shadow_softness', 0.05, 16.0),
            value('shadow_bias', 0.05, 16.0),
            value('shadow_map_size', 64.0, 4096.0))


def _light_bool(thing, key, default=False):
    value = _light_props(thing).get(key, default)
    if isinstance(value, str):
        return value.strip().lower() in ('1', 'true', 'yes', 'on')
    return bool(value)


def _light_color_of(thing):
    value = _light_props(thing).get('colour', [255, 255, 255])
    try:
        rgb = np.asarray(value[:3], dtype=np.float32)
        if rgb.size != 3:
            raise ValueError
        return np.clip(rgb / 255.0, 0.0, 1.0)
    except (TypeError, ValueError, IndexError):
        return np.asarray((1.0, 1.0, 1.0), dtype=np.float32)


def _effect_float(props, key, default):
    try:
        return float(props.get(key, default))
    except (TypeError, ValueError):
        return float(default)


def _effect_bool(props, key, default=True):
    value = props.get(key, default)
    if isinstance(value, str):
        return value.strip().lower() in ('1', 'true', 'yes', 'on')
    return bool(value)


_EFFECT_FIRE_TEXTURES = tuple(
    f"assets/textures/effects/fire{i:02d}.gif" for i in range(1, 6)
)
_EFFECT_FIRE_TEXTURE_TO_INDEX = {
    path: index for index, path in enumerate(_EFFECT_FIRE_TEXTURES)
}
_EFFECT_ORB_TEXTURES = tuple(
    f"assets/textures/effects/orb{i:02d}.gif" for i in range(1, 6)
)
_EFFECT_ORB_TEXTURE_TO_INDEX = {
    path: index for index, path in enumerate(_EFFECT_ORB_TEXTURES)
}

# FIRE's emitted light follows the dominant colour of the selected texture.
# These are authored by the effect variant, not by a global ambient setting.
_EFFECT_FIRE_LIGHT_COLOURS = np.asarray((
    (0xE4, 0x92, 0x34),  # fire01 #e49234
    (0xFF, 0x9A, 0x00),  # fire02 #ff9a00
    (0xFC, 0x24, 0x00),  # fire03 #fc2400
    (0xFE, 0xAC, 0x1D),  # fire04 #feac1d
), dtype=np.float32) / 255.0

_EFFECT_ORB_LIGHT_COLOUR = np.asarray(
    (0x4A, 0x9B, 0xFF), dtype=np.float32
) / 255.0

#: Explosions a tick from which their lights are worked out by NumPy rather
#: than a Python loop. A small-N crossover (the invariant in
#: tests/performance/test_small_n_invariant.py): a map plays a handful of
#: explosions at once, and below this the loop's per-row cost is less than
#: NumPy's fixed cost a call. Measured (CPython 3.13, NumPy 2; re-measure
#: with ``pytest tests/performance/test_small_n_invariant.py -k benchmark -s
#: --run-benchmarks``)::
#:
#:     explosions    loop      NumPy
#:              1     1.1 us   18.5 us
#:              8     4.2 us   18.7 us
#:             32    15.4 us   19.1 us
#:             48    23.1 us   19.1 us
#:            128    60.0 us   22.3 us
EXPLOSION_LIGHT_VECTOR_FROM = 40

#: Journalled changes from which a frame's changes are sorted as arrays
#: (EntityTable._sort_changes_table) rather than in a loop
#: (_sort_changes_loop). Measured on CPython 3.13, every change a move with
#: its position (re-measure with ``pytest
#: tests/performance/test_small_n_invariant.py -k benchmark -s
#: --run-benchmarks``)::
#:
#:     changes    loop       table
#:           1     0.7 us    12.5 us
#:          32     5.7 us    16.5 us
#:         128    21.2 us    28.7 us
#:         512    84.3 us    78.6 us
#:        2000   317.5 us   246.4 us
CHANGES_VECTOR_FROM = 448

def _effect_fire_variant(props):
    value = str(
        props.get("fire_texture", _EFFECT_FIRE_TEXTURES[0])
    ).replace("\\", "/")
    return _EFFECT_FIRE_TEXTURE_TO_INDEX.get(value, 0)


def _effect_orb_variant(props):
    value = str(
        props.get("orb_texture", _EFFECT_ORB_TEXTURES[0])
    ).replace("\\", "/")
    return _EFFECT_ORB_TEXTURE_TO_INDEX.get(value, 0)


def _effect_colour(props, key, default):
    value = props.get(key, default)
    try:
        rgb = np.asarray(value[:3], dtype=np.float32)
        if rgb.size != 3:
            raise ValueError
        return np.clip(rgb / 255.0, 0.0, 1.0)
    except (TypeError, ValueError, IndexError):
        return np.asarray(default, dtype=np.float32) / 255.0


def _effect_flicker(seed, elapsed):
    """Deterministic scalar noise shared conceptually with the Effect shader."""
    phase = np.asarray(elapsed, dtype=np.float32) * 10.0 + np.asarray(seed, dtype=np.float32) * 0.013
    cell = np.floor(phase)
    frac = phase - cell
    smooth = frac * frac * (3.0 - 2.0 * frac)
    a = np.mod(np.sin((cell + seed) * 12.9898) * 43758.5453123, 1.0)
    b = np.mod(np.sin((cell + 1.0 + seed) * 12.9898) * 43758.5453123, 1.0)
    return a * (1.0 - smooth) + b * smooth


def _carry_sprite_yaw(thing):
    """Return the numeric carry yaw, or the sentinel for a free billboard."""
    value = getattr(thing, '_carry_sprite_yaw', -10000.0)
    try:
        return -10000.0 if value is None else float(value)
    except (TypeError, ValueError):
        return -10000.0


def _render_alpha(thing):
    """Return the runtime render opacity for an entity."""
    try:
        return max(0.0, min(1.0, float(
            getattr(thing, '_respawn_fade_alpha', 1.0)
        )))
    except (TypeError, ValueError):
        return 1.0


#: Every per-row column: ``(name, trailing shape, dtype, fill)``. One list, so
#: growing the table and moving surviving rows at a reconcile cannot miss one.
#: A Portal's ``shimmer`` property: its choices, and their codes in the
#: ``portal_shimmer`` column (engine.renderer.core.portal_shimmer draws them).
SHIMMER_CHOICES = ('off', 'feather', 'rim')
SHIMMER_CODES = {'off': 0, 'feather': 1, 'rim': 2}
SHIMMER_FEATHER, SHIMMER_RIM = 1, 2

#: What a Portal has when it does not say: a feathered edge that pulses and
#: flickers. The editor gives a new portal these (editor.things.Portal).
SHIMMER_DEFAULT = 'feather'
SHIMMER_PULSE_DEFAULT = True

#: A Portal's ``glasses`` when it does not say: off, so looking into a
#: portal does not show your own glasses back at you.
GLASSES_DEFAULT = False


def shimmer_of(props) -> int:
    """The shimmer code of a Portal's properties: :data:`SHIMMER_DEFAULT`
    unless set. A map saved when Shimmer was a checkbox reads True as
    ``feather``."""
    if not isinstance(props, dict):
        return SHIMMER_CODES[SHIMMER_DEFAULT]
    value = props.get('shimmer', SHIMMER_DEFAULT)
    if isinstance(value, str):
        return SHIMMER_CODES.get(value.strip().lower(), 0)
    return SHIMMER_FEATHER if value is True else 0


_COLUMNS = (
    # float64 to match the brush table's centre column, so the two can be
    # compared and combined without a cast.
    ('pos', (3,), np.float64, 0.0),
    ('class_bits', (), np.uint16, 0),
    #: The authored ``hidden`` flag (Big World parks through it).
    ('hidden', (), bool, False),
    #: Per-light GL colour 0..1, (intensity, radius), on/off, shadows.
    ('light_color', (3,), np.float32, 0.0),
    ('light_params', (2,), np.float32, 0.0),
    ('light_enabled', (), bool, False),
    ('light_casts_shadows', (), bool, False),
    #: A shadow-casting Light's (softness, bias, shadow map size); 0 in any
    #: of them means the default (engine.shaders / [Renderer] shadow_map_size).
    ('light_shadow', (3,), np.float32, 0.0),
    #: Where a row's light stands relative to its entity: zero for all but an
    #: emissive decal, whose light is just off the surface it is painted on.
    #: Folded into ``pos`` wherever that is written (the row draws nothing
    #: itself), so every reader of a light's position is unchanged.
    ('light_offset', (3,), np.float64, 0.0),
    #: The size of a light's source, world units: 0 for a point (every Light,
    #: Effect and decal), half its length for an emissive brush, whose light
    #: fades in over that distance (shaders.LIGHT_SOURCE_SIZE_GLSL).
    ('light_size', (), np.float32, 0.0),
    #: The light's projected image (engine.light_cookies): its interned id,
    #: 0 for every light that has none -- the default, and anything but a
    #: Light whose ``cookie_enabled`` is true and ``cookie_texture`` is set.
    ('light_cookie', (), np.int32, 0),
    #: A cookie light's visibility in its own shadow never drops below this
    #: (``cookie_shadow_floor``, 0..1); unused without a cookie.
    ('light_cookie_floor', (), np.float32, 0.0),
    #: A water caustic's light (engine.water_caustics): (mode, half width x,
    #: half width z, half depth) of the water it projects from -- mode bits
    #: 1 up, 2 sideways; zeros for every other light. Only the lights that
    #: are not entities have it.
    ('light_caustic', (4,), np.float32, 0.0),
    #: A light volume's box (engine.light_volumes): its half sizes (x, y, z)
    #: and its falloff (1 round, 2 flat); zeros for every other light. The
    #: box's centre is the row's position less its ``light_offset`` (the
    #: row's position is the light's source).
    ('light_volume', (4,), np.float32, 0.0),
    #: Portal topology/render columns. Target links are resolved to integer
    #: entity slots at reconcile.
    ('portal_target_slot', (), np.int32, -1),
    ('portal_active', (), bool, False),
    ('portal_direction', (), np.uint8, 0),
    ('portal_width_height', (2,), np.float32, 0.0),
    ('portal_basis', (3, 3), np.float64, 0.0),
    ('portal_fade', (), np.float32, 0.0),
    #: How far from the camera the portal's view is drawn ("Fade Distance").
    ('portal_fade_distance', (), np.float32, 0.0),
    ('portal_color', (3,), np.float32, 1.0),
    ('portal_show_rim', (), bool, False),
    #: The portal's "Shimmer" property: its edges feathered into what is
    #: around and behind it -- SHIMMER_CODES (0: off, 1: feather, 2: rim).
    ('portal_shimmer', (), np.int8, 0),
    #: Its "Pulse and flicker": the shimmering edge breathes and flickers.
    #: A free row's fill; a portal's row takes SHIMMER_PULSE_DEFAULT unless set.
    ('portal_shimmer_pulse', (), bool, False),
    #: The portal's "Glasses" property: looking into it shows your own
    #: glasses reflected back at you.
    ('portal_glasses', (), bool, False),
    #: Procedural Effect state. Authored data and the playback runtime the
    #: Effect owns are resolved per row; elapsed/alive are advanced per frame
    #: from those, numerically.
    ('effect_type', (), np.uint8, 0),
    ('effect_fire_variant', (), np.uint8, 0),
    ('effect_custom_id', (), np.int32, 0),
    ('effect_custom_loop', (), bool, True),
    ('effect_preview', (), bool, False),
    ('effect_params', (4,), np.float32, 0.0),
    #: The Effect's particle emitter: preset id (0 = none, see
    #: effect_entity.EMITTER_PRESETS), (rate 0..1, scale, extent width,
    #: extent height) and tint 0..1. Authored, so resolved with the other
    #: static Effect columns and never touched by the clock.
    #: Where an explosion's playback starts, 0..0.9 (explosion_skip).
    ('effect_skip', (), np.float32, 0.0),
    #: Heat haze (``heat_haze``): over a FIRE, and where an EXPLOSION goes
    #: off, unless turned off.
    ('effect_haze', (), bool, False),
    ('effect_emitter', (), np.uint8, 0),
    ('effect_emitter_params', (4,), np.float32, 0.0),
    ('effect_emitter_tint', (3,), np.float32, 1.0),
    ('effect_color', (3,), np.float32, 1.0),
    ('effect_light_color', (3,), np.float32, 1.0),
    ('effect_light_enabled', (), bool, False),
    ('effect_lifetime', (), np.float32, 0.5),
    ('effect_seed', (), np.float32, 1.0),
    # Dense execution row; valid only for ENT_EFFECT rows. The row order is
    # identical to EntityTable.effect_slots.
    ('effect_store_index', (), np.int32, -1),
    #: When the animation started: the Effect's playback start, or the shared
    #: clock origin for one that has none (see :data:`_CLOCK_ORIGIN`).
    ('effect_spawn_time', (), np.float64, 0.0),
    # Fraction of the animation cycle at which this Effect starts.
    ('effect_phase', (), np.float32, 0.0),
    ('effect_elapsed', (), np.float32, 0.0),
    ('effect_active', (), bool, False),
    ('effect_alive', (), bool, False),
    #: A ReflectionProbe's radius (0 for every other row).
    ('probe_radius', (), np.float32, 0.0),
    #: The billboard's world size.
    ('sprite_size', (2,), np.float32, 0.0),
    #: Runtime opacity (a respawning Prop fades in).
    ('render_alpha', (), np.float32, 1.0),
    # Blood on the sprite: 2 * (steps + 16 * pattern), steps 0..15 from the
    # entity's '_wounds', pattern 0..15 its own. Even, so the sprite pass adds
    # it to render_alpha (0..1) and the shader takes the two apart.
    ('sprite_wound', (), np.float32, 0.0),
    #: Locked world-facing yaw for a carried billboard; -10000 means an
    #: ordinary camera-facing billboard.
    ('sprite_fixed_yaw', (), np.float32, -10000.0),
    #: Carried icons sort just after a coplanar body, while retaining world
    #: depth testing and the normal order relative to other actors.
    ('sprite_overlay', (), bool, False),
    #: Interned sprite recipe id; :data:`SPRITE_NONE` for a row that draws none.
    ('sprite_key_id', (), np.int32, SPRITE_NONE),
    #: Weapon pickups (engine.pickup_look). The icon a pickup shows (an index
    #: of WEAPON_ICONS; -1: none), the sprite its own properties name (the
    #: Flat face) -- ``sprite_key_id`` is the face the pickup look chooses --
    #: and how it spins under that look (SPIN_*), the colour of its edge and
    #: where in its turn it starts. ``pickup_angle`` is the play clock's
    #: share: written by :meth:`EntityTable.advance_pickups`, it moves no
    #: version, as the Effect clock does not.
    ('pickup_icon', (), np.int8, -1),
    ('pickup_flat_key', (), np.int32, SPRITE_NONE),
    ('pickup_spin', (), np.uint8, 0),
    ('pickup_edge', (3,), np.float32, 0.0),
    ('pickup_phase', (), np.float32, 0.0),
    ('pickup_angle', (), np.float32, 0.0),
    #: A collectible sprite shaded by the world's lights (``collect_lit``),
    #: and the light at it (rgb; 1 for a row that is not lit), written by
    #: :meth:`EntityTable.light_pickups` when the lights or the pickups
    #: change.
    ('pickup_lit', (), bool, False),
    ('pickup_light', (3,), np.float32, 1.0),
    #: Camera-relative recipes, chosen independently for each viewport.
    ('sprite_direction_ids', (8,), np.int32, SPRITE_NONE),
    ('monster_angle', (), np.float64, 0.0),
    #: The icon over a monster's head (engine.monster_constants.ALERT_ICON_*,
    #: its ``alert_icon``): 0 for none, and for a dead or hidden monster.
    ('monster_alert', (), np.uint8, 0),
    #: Interned model recipe id; -1 means no model.
    ('model_recipe_id', (), np.int32, -1),
    #: Model transform, a flattened mat4, and its normal matrix padded to 12.
    ('model_base_matrix', (16,), np.float32, 0.0),
    ('model_normal_matrix', (12,), np.float32, 0.0),
    #: The model's scale, and whether its matrices are its ``rotation`` and
    #: that scale alone (no editor heading, no Rotate turn, no zero scale):
    #: then a journalled turn's angles make them, as a table
    #: (:func:`_turned_columns`).
    ('model_scale', (3,), np.float64, 1.0),
    ('model_turnable', (), bool, False),
)

#: Seconds since import: the clock an Effect with no playback origin animates
#: on. Both render buffers read the same one, and it stays small enough for the
#: float32 elapsed column to keep millisecond precision.
_CLOCK_ORIGIN = time.perf_counter()


class EntityTable:
    """A dense projection of a Thing list, kept current by change, not polling.

    Rows are addressed by ``slot`` and named by ``properties['id']``. Build
    one, :meth:`begin_frame` it once per frame, and read its columns.
    """

    __slots__ = (tuple(name for name, *_ in _COLUMNS) + (
        'generation', 'count', 'ids', 'slot_of_id', 'things', '_aux_base', 'has_caustics',
        'refs', 'all_slots', 'light_slots', 'portal_slots', 'monster_slots',
        'path_node_slots',
        'effect_slots',
        '_sprite_ids', '_sprite_recipes', '_model_ids', '_model_recipes',
        '_effect_custom_ids', '_effect_custom_paths',
        '_epoch', '_slot_of_obj', '_poll_slots', '_row_tuple', '_row_list',
        '_row_list_version', 'rows_read', 'full_reconciles',
        '_light_offsets', '_aux_lights',
        '_effect_published', '_effect_static',
        'draw_version', 'class_version', '_aux_given',
        'light_version', '_explosions_lit',
        'alert_version', '_alert_key', '_alert_rows',
        'pickup_look', 'pickup_version', '_pickup_neon_keys', '_pickup_rows_key',
        '_pickup_rows', '_pickup_spin_rows', '_pickup_lit_rows', '_pickup_faced',
        '_pickup_lighting', '_pickup_light_key',
        '__weakref__'))

    def __init__(self):
        self.generation = 0
        #: Moves when a column an entity pass draws from is written for any
        #: row -- a position, a model matrix, a sprite, an opacity, ``hidden``
        #: -- or the row set changes. The Effect clock and the light columns
        #: do not move it: they belong to passes that run on a clock anyway.
        #: A renderer keeps what it derived from the rows while this stands
        #: (see ``engine/renderer/core/entity_rows.py``).
        self.draw_version = 0
        #: Moves when any row's ``class_bits`` or ``hidden`` may have changed,
        #: or the row set did: what decides which pass draws a row.
        self.class_version = 0
        #: Moves when a light column is written without a row being
        #: re-resolved: a fire's flicker, an explosion's flash, the Effect
        #: rows republished. With ``generation`` and ``draw_version`` (a
        #: light moved, switched or edited; the light list changed) it says
        #: whether the lights are what they were.
        self.light_version = 0
        #: Whether an explosion's light was playing at the last tick: the
        #: tick after the last one ends still writes its lights (off).
        self._explosions_lit = True
        #: Moves when any row's ``monster_alert`` changes (alert_slots).
        self.alert_version = 0
        self._alert_key = None
        self._alert_rows = np.empty(0, dtype=np.int32)
        #: The pickup settings the rows are resolved under
        #: (engine.pickup_look.PickupLook; set_pickup_look).
        self.pickup_look = _pickup_look.DEFAULT_LOOK
        #: Moves when any row's ``pickup_spin`` or ``pickup_lit`` may have
        #: changed: which rows the pickup pass draws (pickup_rows).
        self.pickup_version = 0
        #: The Neon faces' sprite ids, interned with the first icon row.
        self._pickup_neon_keys = None
        self._pickup_rows_key = None
        self._pickup_rows = self._pickup_spin_rows = self._pickup_lit_rows = (
            _read_only(np.empty(0, dtype=np.int32)))
        self._pickup_lighting = None
        self._pickup_light_key = None
        #: The spinning rows last turned to face the overhead camera (None
        #: while they spin): advance_pickups writes their angle once.
        self._pickup_faced = None
        self.count = 0
        #: slot -> the entity's stable UUID.  Never indexed in the frame loop.
        self.ids: list = []
        #: UUID -> slot.  Cache-boundary mechanism, not a per-frame lookup.
        self.slot_of_id: dict = {}
        #: slot -> the live entity.  A reference; the object's data still lives
        #: in exactly one place.
        self.things: list = []
        #: ``id(entity)`` -> slot, for applying the change journal.
        self._slot_of_obj: dict = {}
        #: Rows whose object does not journal its changes (a raw dict standing
        #: in for a Thing); their position and ``hidden`` are read per frame.
        self._poll_slots = np.empty(0, dtype=np.intp)
        for name, shape, dtype, fill in _COLUMNS:
            setattr(self, name, np.full((0,) + shape, fill, dtype=dtype))

        #: slot -> the live entity. Retained for cache-boundary resolution;
        #: frame rendering consumes the dense numeric columns.
        self.refs = np.empty(0, dtype=object)
        #: Every row, as a slot vector; rebuilt only when the rows change.
        self.all_slots = np.empty(0, dtype=np.int32)
        self.light_slots = np.empty(0, dtype=np.int32)
        #: Whether any row has ever had a light_offset: while none has, the
        #: position writes skip the offset altogether.
        self._light_offsets = False
        #: How many rows past ``count`` are lights that are not entities
        #: (:meth:`set_aux_lights`): emissive brushes.
        self._aux_lights = 0
        #: The first of those rows (``count`` then): where they are cleared
        #: from before rows are written again, entities' or lights'.
        self._aux_base = 0
        #: Whether a water caustic light is in the list (set_aux_lights): the
        #: renderers build their lit shaders with caustics only while one is.
        self.has_caustics = False
        #: ``(lights, generation, count)`` when :meth:`set_aux_lights` last
        #: ran: the same lights over the same rows are already in place.
        self._aux_given = None
        self.portal_slots = np.empty(0, dtype=np.int32)
        self.path_node_slots = np.empty(0, dtype=np.int32)
        self.monster_slots = np.empty(0, dtype=np.int32)
        self.effect_slots = np.empty(0, dtype=np.int32)
        # Recipe intern tables.  GL-free, like the brush table's texture
        # names: these are ids for *recipes*, and the renderer maps them to GL
        # objects once per unique recipe on the thread that has a context.
        self._sprite_ids: dict = {}
        self._sprite_recipes: list = []
        self._model_ids = {}
        self._model_recipes = []
        #: Interned CUSTOM GIF paths; these remain cold data outside numeric rows.
        self._effect_custom_ids = {}
        self._effect_custom_paths = []

        self._epoch = None
        #: The row set as a tuple, for :meth:`needs_reconcile`.
        self._row_tuple = ()
        #: The live RowList the rows were last taken from and its version
        #: (see RenderTable._row_list, M4).
        self._row_list = None
        self._row_list_version = None
        #: Rows whose entity the last :meth:`begin_frame` read (Debug Tables).
        self.rows_read = 0
        #: How many times this table has re-matched its whole row set
        #: (:meth:`_reconcile`) -- a membership change at the end of the list
        #: never should (see :meth:`_reconcile_tail`).
        self.full_reconciles = 0
        #: ``(effect store, its generation)`` the Effect rows' static columns
        #: were last published from, or None when they must be published
        #: again (see :meth:`_publish_effect_rows`).
        self._effect_published = None
        #: What :meth:`_advance_effects` reads every tick, gathered once per
        #: publication.
        self._effect_static = None
        JOURNAL.subscribe(self)

    # -- recipe interning --------------------------------------------------

    def intern_sprite(self, candidates) -> int:
        """The dense id for a candidate list, assigning one on first sight."""
        if not candidates:
            return SPRITE_NONE
        sid = self._sprite_ids.get(candidates)
        if sid is None:
            sid = len(self._sprite_recipes)
            self._sprite_ids[candidates] = sid
            self._sprite_recipes.append(candidates)
        return sid

    def _intern_fight_frames(self, props):
        """Intern the frames a fight switches an alive monster to -- shooting,
        plain and from each of its eight facings, and dead -- so the renderer
        loads them, and puts them in its sprite array, with everything else
        (PassesMixin._warm_sprite_layers) instead of at the first shot. Once
        per kind of monster."""
        shooting = dict(props, dead=False, is_shooting=True)
        last = _monster_sprite_candidates(shooting, 8)
        dead = _monster_sprite_candidates(dict(props, dead=True))
        if last in self._sprite_ids and dead in self._sprite_ids:
            return
        self.intern_sprite(_monster_sprite_candidates(shooting))
        for rotation in range(1, 9):
            self.intern_sprite(_monster_sprite_candidates(shooting, rotation))
        self.intern_sprite(dead)

    def sprite_recipes(self) -> list:
        """Interned candidate lists, indexed by id."""
        return self._sprite_recipes

    def intern_effect_custom_path(self, path) -> int:
        """Intern a CUSTOM Effect GIF path as a stable dense id."""
        value = str(path or "").strip().replace("\\", "/")
        if not value:
            return 0
        custom_id = self._effect_custom_ids.get(value)
        if custom_id is None:
            custom_id = len(self._effect_custom_paths) + 1
            self._effect_custom_ids[value] = custom_id
            self._effect_custom_paths.append(value)
        return custom_id

    def effect_custom_path(self, custom_id: int) -> str:
        """Resolve a dense CUSTOM GIF id without touching entity objects."""
        index = int(custom_id) - 1
        if index < 0 or index >= len(self._effect_custom_paths):
            return ""
        return self._effect_custom_paths[index]

    def intern_model_recipe(self, recipe) -> int:
        if recipe is None:
            return -1
        mid = self._model_ids.get(recipe)
        if mid is None:
            mid = len(self._model_recipes)
            self._model_ids[recipe] = mid
            self._model_recipes.append(recipe)
        return mid

    def model_recipes(self) -> list:
        """Interned model recipes, indexed by dense entity column id."""
        return self._model_recipes

    @property
    def center(self):
        """``pos`` under the name :class:`engine.render_table.RenderTable` uses.

        The slot helpers on the renderer -- ``_distance_cull_slots``,
        ``_sort_slots_by_distance`` -- are written against a projection with a
        ``center`` column, and an entity's position *is* its centre.  Exposing
        the same name is what lets one implementation of "narrow these slots to
        a radius" and "depth-order these slots" serve both halves of the world
        rather than growing a second copy.
        """
        return self.pos

    def slots_of_objects(self, object_ids):
        """The slots of the rows whose entity's ``id()`` is in *object_ids*
        (those that have a row), in no particular order. A lookup per id:
        no entity is read."""
        slot_of = self._slot_of_obj
        return [slot_of[oid] for oid in object_ids if oid in slot_of]

    # -- capacity ----------------------------------------------------------

    def _resize(self, n):
        capacity = len(self.pos)
        if n <= capacity:
            return
        grown = max(16, capacity * 2, n)
        for name, shape, dtype, fill in _COLUMNS:
            old = getattr(self, name)
            new = np.full((grown,) + shape, fill, dtype=dtype)
            new[:capacity] = old
            setattr(self, name, new)

    # -- synchronisation ---------------------------------------------------

    def needs_reconcile(self, things, epoch=None) -> bool:
        """Whether the next :meth:`begin_frame` will rebuild the row mapping.

        The epoch says the editor changed something; the row comparison
        catches what changes the entity list without one -- a Kill and a
        spawn in the same frame leave the count alone. Comparing two tuples
        of the same objects is an identity check per element in C, a few
        nanoseconds a row, and reads nothing from any entity.
        """
        if epoch is None or epoch != self._epoch:
            return True
        return tuple(things) != self._row_tuple

    def begin_frame(self, things, epoch=None, dirty_objects=None,
                    effect_runtime=False, peer=None, peer_dirty=None,
                    effect_store=None):
        """Bring the table into line with *things*; return the ``hidden`` mask.

        Nothing here visits an entity that has not changed. The row set is
        reconciled when the editor's world epoch moves; after that, the rows
        that change are the ones :mod:`engine.change_journal` names -- entities
        that moved (``pos`` assignment journals itself) and entities whose
        render state changed (``touch``). The only per-frame work over the
        whole table is the Effect clock, which is column arithmetic.
        """
        # The logic thread normally hands us EditorState.things, a live list
        # the editor thread can also append to. Freeze it at the frame
        # boundary so every step below sees the same rows.
        started = change_detection.now()
        version = getattr(things, 'row_version', None)
        if (version is not None and things is self._row_list
                and version == self._row_list_version
                and epoch is not None and epoch == self._epoch):
            # The same RowList at the same version: the same rows (M4).
            if change_detection.ORACLE and tuple(things) != self._row_tuple:
                change_detection.missed(
                    "the entity list changed without moving its version")
            things = self._row_tuple
            n = len(things)
            reconcile = False
            examined = 0
        else:
            live = things
            things = tuple(things)
            n = len(things)
            reconcile = self.needs_reconcile(things, epoch)
            examined = n
            self._row_list = live if version is not None else None
            self._row_list_version = version
        change_detection.DETECT.add('entity_table.rows', examined,
                                    change_detection.now() - started)
        changes = JOURNAL.drain(self)
        changed_positions = JOURNAL.drain_positions(self)
        changed_turns = JOURNAL.drain_turns(self)
        self.rows_read = 0
        resolved_all = False
        if reconcile:
            if self._refresh_in_place(
                    things, epoch, dirty_objects, effect_store=effect_store):
                pass
            elif _can_adopt(peer, things, epoch, dirty_objects, peer_dirty):
                # The other buffer's table already resolved exactly these
                # rows, at this epoch or a precisely journalled edit or two
                # behind it: copy rather than re-derive, then catch up.
                self.adopt(peer)
                if (peer_dirty and not self._refresh_in_place(
                        things, epoch, peer_dirty, effect_store=effect_store)):
                    self._reconcile(
                        things, dirty_objects=peer_dirty, effect_store=effect_store)
            elif not self._reconcile_tail(
                    things, dirty_objects=dirty_objects, effect_store=effect_store):
                resolved_all = self._reconcile(
                    things, dirty_objects=dirty_objects, effect_store=effect_store)
            self._epoch = epoch
        # A reconcile that re-resolved every row has read everything the
        # journal could name.
        if resolved_all:
            pass
        elif changes is OVERFLOW:
            self.refresh_rows(things, range(n), effect_store=effect_store)
            self._resolve_portal_links(things)
        elif changes:
            self._apply_changes(
                things, changes, changed_positions, effect_store=effect_store,
                turns=changed_turns)
        if len(self._poll_slots):
            self._poll(things)
        if len(self.effect_slots):
            self._advance_effects(effect_runtime, effect_store=effect_store)
        return self.hidden[:n]

    def adopt(self, peer):
        """Become a copy of *peer*: its rows, columns and intern tables."""
        for name, *_ in _COLUMNS:
            setattr(self, name, getattr(peer, name).copy())
        self.count = peer.count
        self._light_offsets = peer._light_offsets
        self._aux_lights = peer._aux_lights
        self._aux_base = peer._aux_base
        self.has_caustics = peer.has_caustics
        self.ids = list(peer.ids)
        self.slot_of_id = dict(peer.slot_of_id)
        self.things = list(peer.things)
        self.refs = peer.refs.copy()
        for name in ('all_slots', 'light_slots', 'portal_slots', 'monster_slots',
                     'path_node_slots', 'effect_slots', '_poll_slots'):
            setattr(self, name, getattr(peer, name).copy())
        self._sprite_ids = dict(peer._sprite_ids)
        self._sprite_recipes = list(peer._sprite_recipes)
        self._model_ids = dict(peer._model_ids)
        self._model_recipes = list(peer._model_recipes)
        self._effect_custom_ids = dict(peer._effect_custom_ids)
        self._effect_custom_paths = list(peer._effect_custom_paths)
        self._epoch = peer._epoch
        self._row_tuple = peer._row_tuple
        self._row_list = None               # compared once, next frame
        self._slot_of_obj = dict(peer._slot_of_obj)
        self._effect_published = None
        self._explosions_lit = True
        self.pickup_look = peer.pickup_look
        self._pickup_neon_keys = peer._pickup_neon_keys
        self.pickup_version += 1
        self._pickup_lighting = None
        self._pickup_light_key = None
        self._pickup_faced = None
        self.generation += 1
        self.draw_version += 1
        self.class_version += 1
        for name in ('all_slots', 'light_slots', 'portal_slots', 'monster_slots',
                     'path_node_slots', 'effect_slots'):
            getattr(self, name).flags.writeable = False

    # -- weapon pickups (engine.pickup_look) ---------------------------------

    def _neon_keys(self):
        """The Neon faces' sprite ids, by icon: interned once."""
        keys = self._pickup_neon_keys
        if keys is None:
            keys = self._pickup_neon_keys = np.array(
                [self.intern_sprite(_prop_sprite_recipe(icon.neon_sprite))
                 for icon in _pickup_look.WEAPON_ICONS], dtype=np.int32)
        return keys

    def _resolve_pickup(self, slot, thing, props):
        """A row's pickup columns, from its properties and the pickup look.
        Runs where the row's sprite is resolved, after it."""
        flat = self.sprite_key_id[slot]
        icon, lit = -1, False
        if Prop is not None and isinstance(thing, Prop):
            icon = _pickup_look.icon_of(props)
            lit = _pickup_look.is_lit_pickup(props)
        spin = 0
        self.pickup_flat_key[slot] = flat
        self.pickup_icon[slot] = icon
        if icon >= 0:
            look = self.pickup_look
            if look.neon:
                self.sprite_key_id[slot] = self._neon_keys()[icon]
            if look.rotates:
                spin = (_pickup_look.SPIN_SQUARE if look.neon
                        else _pickup_look.SPIN_ROUND)
            self.pickup_edge[slot] = _pickup_look.EDGE_COLOURS[int(look.neon), icon]
            self.pickup_phase[slot] = _pickup_look.spin_phase(props.get('id'))
        if self.pickup_spin[slot] != spin or self.pickup_lit[slot] != lit:
            self.pickup_version += 1
        self.pickup_spin[slot] = spin
        self.pickup_lit[slot] = lit
        if not lit:
            self.pickup_light[slot] = 1.0

    def set_pickup_look(self, look):
        """Resolve the weapon pickups under *look* (a PickupLook): their faces,
        spins and edges, as one gather over the icon rows. Nothing happens
        while the look is the one the rows have."""
        if look == self.pickup_look:
            return False
        self.pickup_look = look
        n = self.count
        rows = np.flatnonzero(self.pickup_icon[:n] >= 0)
        if len(rows):
            icons = self.pickup_icon[rows].astype(np.intp)
            if look.neon:
                self.sprite_key_id[rows] = self._neon_keys()[icons]
            else:
                self.sprite_key_id[rows] = self.pickup_flat_key[rows]
            self.pickup_spin[rows] = (
                0 if not look.rotates
                else _pickup_look.SPIN_SQUARE if look.neon
                else _pickup_look.SPIN_ROUND)
            self.pickup_edge[rows] = _pickup_look.EDGE_COLOURS[int(look.neon), icons]
            self.draw_version += 1
            self.pickup_version += 1
        return True

    def _pickup_row_sets(self):
        key = (self.generation, self.pickup_version, self.count)
        if self._pickup_rows_key != key:
            n = self.count
            spin = self.pickup_spin[:n] != 0
            lit = self.pickup_lit[:n]
            self._pickup_rows = _read_only(np.flatnonzero(spin | lit).astype(np.int32))
            self._pickup_spin_rows = _read_only(np.flatnonzero(spin).astype(np.int32))
            self._pickup_lit_rows = _read_only(np.flatnonzero(lit).astype(np.int32))
            self._pickup_rows_key = key
        return self._pickup_rows, self._pickup_spin_rows, self._pickup_lit_rows

    def pickup_rows(self):
        """The rows the pickup pass draws: spinning or lit (read-only, the
        same array while they are the same rows)."""
        return self._pickup_row_sets()[0]

    def spinning_rows(self):
        """The rows that spin under the pickup look (read-only)."""
        return self._pickup_row_sets()[1]

    def lit_pickup_rows(self):
        """The pickups lit by the world (read-only)."""
        return self._pickup_row_sets()[2]

    def advance_pickups(self, clock, facing=False):
        """Turn the spinning pickups to play-clock time *clock* (seconds): one
        vectorised step over their rows. A table with none does nothing.

        *facing* (the overhead camera) holds every spinning pickup still with
        its face to the camera (angle 0) instead: written once when the rows
        change, not each frame."""
        rows = self._pickup_row_sets()[1]
        if len(rows):
            if facing:
                if self._pickup_faced is not rows:
                    self.pickup_angle[rows] = 0.0
                    self._pickup_faced = rows
            else:
                self._pickup_faced = None
                self.pickup_angle[rows] = _pickup_look.spin_angles(
                    clock, self.pickup_phase[rows])
        return len(rows)

    def light_pickups(self, play_mode=False, sight=None):
        """Write the light at each lit pickup (``pickup_light``) from the
        table's lights. Worked out again only when a light, a pickup or the
        rows may have changed (the versions say so); a table without a lit
        pickup does nothing. *sight(start, end)*, when given, says whether a
        wall stands between two points (traced to shadow-casting lights)."""
        rows = self._pickup_row_sets()[2]
        if not len(rows):
            return False
        key = (self.generation, self.draw_version, self.light_version,
               self.pickup_version, bool(play_mode), sight is not None)
        if key == self._pickup_light_key:
            return False
        lights = self.light_slots
        if len(lights):
            keep = self.light_enabled[lights].copy()
            entity = lights < self.count
            if play_mode:
                # In the running world a hidden light gives no light.
                keep[entity] &= ~self.hidden[lights[entity]]
            # Water caustics light the water's floor, not what is above it.
            keep &= self.light_caustic[lights, 0] <= 0.0
            lights = lights[keep]
        lighting = self._pickup_lighting
        if lighting is None:
            lighting = self._pickup_lighting = _pickup_look.PickupLighting()
        lighting.update(self, rows, lights, sight)
        self._pickup_light_key = key
        return True

    def alert_slots(self):
        """The monster rows showing an icon over their heads.

        Worked out again only when a row's icon changed or the rows did; with
        no monster alerted it is the same empty array every frame.
        """
        key = (self.generation, self.alert_version)
        if self._alert_key != key:
            monsters = self.monster_slots
            if len(monsters):
                self._alert_rows = monsters[self.monster_alert[monsters] != 0]
            else:
                self._alert_rows = np.empty(0, dtype=np.int32)
            self._alert_key = key
        return self._alert_rows

    def _refresh_in_place(self, things, epoch, dirty_objects, effect_store=None):
        """An editor transaction on an unchanged row set: re-resolve its rows.

        A reconcile walks every row -- ids, identities, the slot maps -- which
        on a few thousand entities is most of an editor frame, for an edit
        that touched one. When the rows are exactly the ones already
        reconciled and the journal names the changed objects, only their rows
        can be stale. Returns False, having changed nothing, otherwise.
        """
        if (epoch is None or self._epoch is None or dirty_objects is None
                or things != self._row_tuple):
            return False
        slot_of = self._slot_of_obj
        slots = [slot_of[oid] for oid in dirty_objects if oid in slot_of]
        for slot in slots:
            if _props_of(things[slot]).get('id') != self.ids[slot]:
                return False                # renamed: the id map moves
        portal_rows = any(self.class_bits[slot] & ENT_PORTAL for slot in slots)
        self.refresh_rows(things, slots, effect_store=effect_store)
        if portal_rows or any(self.class_bits[slot] & ENT_PORTAL for slot in slots):
            # A portal's name or target may be what changed.
            self._resolve_portal_links(things)
        return True

    def _apply_changes(self, things, changes, positions=None, effect_store=None,
                       turns=None):
        """Apply journalled changes without re-reading unchanged entities.

        MOVED notifications carry the assigned position as a dense payload, so
        the normal runtime path can update ``pos`` without dereferencing the
        Thing object at all. Older/manual journal writers still fall back to
        the object read when no payload was supplied.
        """
        positions = positions or {}
        if len(changes) >= CHANGES_VECTOR_FROM:
            moved_slots, moved_values, fallback, state, shown, facing, turned = (
                self._sort_changes_table(changes, positions))
        else:
            moved_slots, moved_values, fallback, state, shown, facing, turned = (
                self._sort_changes_loop(changes, positions))
        if facing:
            state = state + self._apply_facing(things, facing)
        if turned:
            self._apply_turns(things, turned, turns or {})
        if len(moved_slots):
            self.rows_read += len(moved_slots)
            self.draw_version += 1
            moved_slots_array = np.asarray(moved_slots, dtype=np.intp)
            self.pos[moved_slots_array] = np.asarray(
                moved_values, dtype=np.float64)
            if self._light_offsets:
                self.pos[moved_slots_array] += self.light_offset[moved_slots_array]
            if effect_store is not None:
                effect_mask = (
                    self.class_bits[moved_slots_array] & ENT_EFFECT
                ) != 0
                effect_slots = moved_slots_array[effect_mask]
                if len(effect_slots):
                    store_indices = self.effect_store_index[effect_slots]
                    valid = store_indices >= 0
                    if valid.any():
                        effect_store.pos[store_indices[valid]] = self.pos[
                            effect_slots[valid]
                        ]
        if fallback:
            self._read_positions(things, fallback)
        if shown:
            # A park or unpark: the live flag alone, nothing authored.
            self.rows_read += len(shown)
            self.draw_version += 1
            self.class_version += 1
            self.hidden[shown] = [
                bool(_props_of(things[s]).get('hidden', False)) for s in shown]
        if state:
            self.refresh_rows(things, state, effect_store=effect_store)
            # I/O can retarget or rename a portal; links are resolved by name.
            if (len(self.portal_slots)
                    and (self.class_bits[state] & ENT_PORTAL).any()):
                self._resolve_portal_links(things)

    def _sort_changes_loop(self, changes, positions):
        """The journalled *changes* by what each asks of its row:
        ``(moved slots, their positions, moved slots with no position
        payload, re-resolved slots, slots whose hidden flag alone changed,
        slots whose heading alone changed, ``(id, slot)`` of those whose
        model alone turned)``.
        A loop: what a handful of changes costs least."""
        slot_of = self._slot_of_obj
        moved_slots = []
        moved_values = []
        fallback = []
        state = []
        shown = []
        facing = []
        turned = []
        for oid, flags in changes.items():
            slot = slot_of.get(oid)
            if slot is None:
                continue
            if flags & STATE:
                state.append(slot)
                continue
            if flags & VISIBILITY:
                shown.append(slot)
            if flags & FACING:
                facing.append(slot)
            if flags & TURNED:
                turned.append((oid, slot))
            if flags & MOVED:
                payload = positions.get(oid)
                if payload is not None:
                    moved_slots.append(slot)
                    moved_values.append(payload)
                else:
                    fallback.append(slot)
        return moved_slots, moved_values, fallback, state, shown, facing, turned

    def _sort_changes_table(self, changes, positions):
        """:meth:`_sort_changes_loop` for many changes -- a battle journals
        every monster each tick: the slots and flags as two arrays, sorted by
        masks; no Python runs per change. The same slots, in the same order."""
        count = len(changes)
        slots = np.fromiter(map(self._slot_of_obj.get, changes, repeat(-1)),
                            dtype=np.intp, count=count)
        flags = np.fromiter(changes.values(), dtype=np.int64, count=count)
        known = slots >= 0
        re_resolved = known & ((flags & STATE) != 0)
        rest = known & ~re_resolved
        state = slots[re_resolved].tolist()
        shown = slots[rest & ((flags & VISIBILITY) != 0)].tolist()
        facing = slots[rest & ((flags & FACING) != 0)].tolist()
        turning = rest & ((flags & TURNED) != 0)
        turned = (list(zip(compress(changes, turning.tolist()), slots[turning].tolist()))
                  if turning.any() else [])
        moved_mask = rest & ((flags & MOVED) != 0)
        moved = slots[moved_mask]
        if not len(moved):
            return moved, [], [], state, shown, facing, turned
        if moved_mask.all():
            payloads = list(map(positions.get, changes))
        else:
            payloads = list(map(positions.get, compress(changes, moved_mask.tolist())))
        if None not in payloads:
            return moved, payloads, [], state, shown, facing, turned
        # Some writer journalled a move without its position: those rows are
        # read from their entities (rare, so sorted out one by one).
        carried = np.fromiter((p is not None for p in payloads), dtype=bool,
                              count=len(payloads))
        return (moved[carried], [p for p in payloads if p is not None],
                moved[~carried].tolist(), state, shown, facing, turned)

    def _apply_turns(self, things, turned, turns):
        """Rows whose model alone turned, ``(id, slot)`` each: their model and
        normal matrices from the journalled angles and the row's scale, as a
        table (:func:`_turned_columns`). A row the angles cannot make (no
        payload, an editor heading, a Rotate turn) re-reads its entity."""
        slots, angles, whole = [], [], []
        turnable, recipe = self.model_turnable, self.model_recipe_id
        for oid, slot in turned:
            payload = turns.get(oid)
            if payload is not None and turnable[slot]:
                slots.append(slot)
                angles.append(payload)
            elif recipe[slot] >= 0:
                whole.append(slot)
        self.rows_read += len(slots) + len(whole)
        if slots or whole:
            self.draw_version += 1
        if slots:
            model, normal = _turned_columns(angles, self.model_scale[slots])
            self.model_base_matrix[slots] = model
            self.model_normal_matrix[slots] = normal
        for slot in whole:
            model, normal = _model_transform_columns(things[slot])
            self.model_base_matrix[slot] = model
            self.model_normal_matrix[slot] = normal

    def _apply_facing(self, things, slots):
        """Entities whose heading alone changed: re-read ``angle`` for the
        rows that resolve nothing else from it (monsters); return the rows
        that do -- a Portal's basis, an editor model's matrix -- to be
        re-resolved whole."""
        bits = self.class_bits[slots]
        simple = ((bits & ENT_MONSTER) != 0) & (
            (bits & (ENT_PORTAL | ENT_EDITOR_MODEL)) == 0)
        if simple.all():
            turned, whole = slots, []
        else:
            turned = [s for s, ok in zip(slots, simple.tolist()) if ok]
            whole = [s for s, ok in zip(slots, simple.tolist()) if not ok]
        if turned:
            self.rows_read += len(turned)
            self.draw_version += 1
            self.monster_angle[turned] = [
                _float_property(_props_of(things[s]).get('angle', 0.0))
                for s in turned]
        return whole

    def _read_positions(self, things, slots):
        self.rows_read += len(slots)
        slots = np.asarray(slots, dtype=np.intp)
        fresh = np.fromiter(
            chain.from_iterable(_pos_of(things[s]) for s in slots.tolist()),
            dtype=np.float64, count=len(slots) * 3).reshape(-1, 3)
        if self._light_offsets:
            fresh += self.light_offset[slots]
        # Written, and the version moved, only when a value differs: the rows
        # that cannot journal are read every frame, and most frames find
        # them where they were.
        if not np.array_equal(self.pos[slots], fresh):
            self.pos[slots] = fresh
            self.draw_version += 1

    def _poll(self, things):
        """Rows whose objects cannot journal: read what may have changed."""
        slots = self._poll_slots
        self._read_positions(things, slots)
        hidden = np.fromiter(
            (bool(_props_of(things[s]).get('hidden', False)) for s in slots.tolist()),
            dtype=bool, count=len(slots))
        if not np.array_equal(self.hidden[slots], hidden):
            self.hidden[slots] = hidden
            self.draw_version += 1
            self.class_version += 1

    def _publish_effect_rows(self, effect_store):
        """Copy the store's execution columns into the Effect rows, if stale.

        ``effect_type``, ``effect_lifetime``, ``effect_spawn_time``,
        ``effect_phase`` and ``effect_active`` change only when the store
        does (a rebuild, ``sync_authored``, ``set_type``,
        ``trigger_explosion``) or when this table re-resolves or re-slots
        an Effect row -- never with the clock.  They used to be copied
        every tick (~0.14 ms a showcase frame); now they are published when
        the store's ``generation`` or this table's Effect rows have moved
        since the last publication, and :meth:`_advance_effects` reads the
        gathered copies kept here.  The two tables of the double buffer
        publish independently: each remembers the generation it last saw.

        Rows are paired with store rows by object identity
        (:meth:`EffectStore.index_of`), not by position, so a row the store
        appended out of world order still reaches its own Effect;
        ``effect_store_index`` is refreshed to match.  A row the store does
        not hold keeps the values :meth:`_resolve_row` gave it.

        Also gathered here, because they too change only on a re-resolve:
        the preview flags, the authored light switch and parameters, the
        flicker seeds and the explosion/fire split.

        Without a store (tables driven directly, as tests do) the columns
        are the execution state and are gathered again every tick, as
        before.
        """
        generation = None if effect_store is None else effect_store.generation
        published = self._effect_published
        if (published is not None and published[0] is effect_store
                and published[1] == generation):
            return self._effect_static
        effect_ls = self.effect_slots
        if effect_store is not None and len(effect_ls):
            things = self.things
            rows = np.fromiter(
                (effect_store.index_of(things[slot]) for slot in effect_ls.tolist()),
                dtype=np.int64, count=len(effect_ls))
            held = rows >= 0
            if held.all():
                target = effect_ls
            else:
                target, rows = effect_ls[held], rows[held]
            self.effect_store_index[target] = rows
            self.effect_type[target] = effect_store.family_id[rows]
            self.effect_lifetime[target] = np.maximum(
                effect_store.lifetime[rows], 0.01)
            # The animation's origin, as _resolve_row derives it: an Effect
            # with no playback start runs on the shared clock origin.
            spawn = effect_store.spawn_time[rows]
            self.effect_spawn_time[target] = np.where(
                spawn > 0.0, spawn, _CLOCK_ORIGIN)
            self.effect_phase[target] = np.clip(
                effect_store.phase[rows], 0.0, 1.0)
            self.effect_active[target] = effect_store.active[rows]

        family = self.effect_type[effect_ls]
        explosion = family == 1
        fire = ~explosion
        # The authored light, which the clock modulates from tick to tick:
        # an explosion's flash overwrites its rows every tick, a fire's
        # flicker its intensity, so these hold between ticks.
        self.light_enabled[effect_ls] = self.effect_light_enabled[effect_ls]
        self.light_params[effect_ls, 0] = self.effect_params[effect_ls, 2]
        self.light_params[effect_ls, 1] = self.effect_params[effect_ls, 3]
        fire_slots = effect_ls[fire]
        explosion_slots = effect_ls[explosion]
        if len(effect_ls):
            self.light_version += 1
        self._effect_static = (
            explosion,
            fire,
            self.effect_active[effect_ls],
            np.maximum(self.effect_lifetime[effect_ls], 0.01),
            self.effect_spawn_time[effect_ls],
            self.effect_phase[effect_ls],
            self.effect_preview[effect_ls],
            explosion.any(),
            fire.any(),
            explosion_slots,
            self.effect_light_enabled[explosion_slots],
            self.effect_params[explosion_slots, 2],
            fire_slots,
            self.effect_seed[fire_slots],
            self.effect_params[fire_slots, 2],
        )
        # Without a store the columns themselves are the execution state
        # (anything may write them between ticks), so nothing is kept.
        self._effect_published = (
            None if effect_store is None else (effect_store, generation))
        return self._effect_static

    def _advance_effects(self, effect_runtime, effect_store=None):
        """Advance Effect execution state: the clock's share only.

        Everything that does not move with the clock is published by
        :meth:`_publish_effect_rows` when it changes; what is left per tick
        is the elapsed time, which explosions are still playing, their flash
        and the fires' flicker.
        """
        effect_ls = self.effect_slots
        now = time.perf_counter()
        (explosion, fire, active, lifetime, spawn, phase, preview,
         any_explosion, any_fire, explosion_slots, explosion_light,
         explosion_intensity, fire_slots, fire_seed,
         fire_intensity) = self._publish_effect_rows(effect_store)

        if effect_runtime:
            elapsed = np.maximum(now - spawn, 0.0).astype(
                np.float32, copy=False
            )
            explosion_active = (
                explosion & active & (elapsed < lifetime)
            )
            preview_explosion = None
        else:
            elapsed = np.where(
                fire,
                np.float32(now - _CLOCK_ORIGIN),
                np.float32(0.0),
            ).astype(np.float32)
            explosion_active = None
            preview_explosion = explosion & preview
            if any_explosion:
                # An explosion played in the editor (the panel's Play): it
                # runs on its own clock, lit, as it would in a game, and the
                # frozen Preview frame stands aside while it does.
                playing = explosion & active
                if playing.any():
                    elapsed = np.where(
                        playing, np.maximum(now - spawn, 0.0), elapsed
                    ).astype(np.float32)
                    explosion_active = playing & (elapsed < lifetime)
                    preview_explosion = preview_explosion & ~playing
                    if not explosion_active.any():
                        explosion_active = None     # played out: as if idle

        # The light columns move with the clock only while a fire flickers or
        # an explosion's flash plays (and for the one tick that puts it out).
        playing_now = bool(any_explosion and explosion_active is not None
                           and explosion_active.any())
        if any_fire or playing_now or self._explosions_lit:
            self.light_version += 1
        self._explosions_lit = playing_now

        if any_explosion:
            if explosion_active is not None:
                self._explosion_lights(
                    explosion_slots, elapsed[explosion], lifetime[explosion],
                    explosion_active[explosion], explosion_light,
                    explosion_intensity)
            else:
                self.light_enabled[explosion_slots] = False
                self.light_params[explosion_slots, 0] = explosion_intensity

        if preview_explosion is not None and preview_explosion.any():
            elapsed = np.where(
                preview_explosion,
                (lifetime * EXPLOSION_PREVIEW_T).astype(np.float32),
                elapsed,
            )
        self.effect_elapsed[effect_ls] = elapsed

        if any_fire:
            flicker = _effect_flicker(
                fire_seed,
                elapsed[fire] + phase[fire],
            )
            self.light_params[fire_slots, 0] = (
                fire_intensity
                * (0.78 + 0.38 * flicker)
            )

        if effect_runtime:
            self.effect_alive[effect_ls] = fire | explosion_active
        elif explosion_active is not None:
            self.effect_alive[effect_ls] = (
                fire | explosion_active | preview_explosion)
        else:
            self.effect_alive[effect_ls] = fire | preview_explosion

    def _explosion_lights(self, slots, elapsed, lifetime, playing, light_on,
                          intensity):
        """Light the explosions in *slots* for this tick: on for as long as
        each plays, at ``light_intensity`` times
        :func:`~engine.effect_entity.explosion_light_scale` -- a flash that
        eases to nothing as the fireball fades. A Python loop below
        :data:`EXPLOSION_LIGHT_VECTOR_FROM` explosions, NumPy from it; the
        same lights either way."""
        if len(slots) < EXPLOSION_LIGHT_VECTOR_FROM:
            self._explosion_lights_loop(
                slots, elapsed, lifetime, playing, light_on, intensity)
        else:
            self._explosion_lights_table(
                slots, elapsed, lifetime, playing, light_on, intensity)

    def _explosion_lights_loop(self, slots, elapsed, lifetime, playing,
                               light_on, intensity):
        enabled, params = self.light_enabled, self.light_params
        for slot, e, life, play, on, base in zip(
                slots.tolist(), elapsed.tolist(), lifetime.tolist(),
                playing.tolist(), light_on.tolist(), intensity.tolist()):
            scale = explosion_light_scale(e, life) if play else 0.0
            enabled[slot] = on and scale > 0.0
            params[slot, 0] = base * scale

    def _explosion_lights_table(self, slots, elapsed, lifetime, playing,
                                light_on, intensity):
        e = elapsed.astype(np.float64)
        t = e / lifetime.astype(np.float64)
        flash = 1.0 + EXPLOSION_FLASH_GAIN * np.exp(
            -np.maximum(e, 0.0) / EXPLOSION_FLASH_DECAY)
        u = np.clip((t - EXPLOSION_LIGHT_FADE_FROM)
                    / (1.0 - EXPLOSION_LIGHT_FADE_FROM), 0.0, 1.0)
        scale = np.where(playing & (t < 1.0),
                         flash * (1.0 - u * u * (3.0 - 2.0 * u)), 0.0)
        self.light_enabled[slots] = light_on & (scale > 0.0)
        self.light_params[slots, 0] = intensity * scale

    def has_light_volumes(self) -> bool:
        """Whether a light volume is in the light list: the renderers build
        their lit shaders with light volumes only while one is."""
        slots = self.light_slots
        return bool(len(slots)) and bool(self.light_volume[slots, 0].any())

    def set_aux_lights(self, lights):
        """Put the lights that are not entities into the frame's light list.

        *lights* is ``(positions, colours, (intensity, radius), on, sizes)`` -- what
        ``RenderTable.brush_lights`` gives for the emissive Glow brushes --
        or None for none. A sixth array, ``(k, 4)``, marks water caustic
        lights (``light_caustic``: the mode and the water's half sizes, zeros
        for the rest; ``RenderTable.aux_lights``). A seventh and eighth,
        ``(k, 4)`` and ``(k, 3)``, make lights light volumes
        (``light_volume``: the box's half sizes and falloff, zeros for a point
        light; ``light_offset``: the source less the box's centre) -- the
        emissive screens' (engine.screen_light). They are written as rows past ``count``: no entity
        owns them, nothing draws them, and every reader of the light list
        (which reads these columns by slot) lights from them unchanged. They
        cast no shadows.

        Called after :meth:`begin_frame`, every frame. With none now and none
        before -- any map without an emissive brush -- it returns at once.
        """
        k = 0 if lights is None else len(lights[0])
        if not k and not self._aux_lights:
            return
        given = self._aux_given
        if (given is not None and given[0] is lights
                and given[1] == self.generation and given[2] == self.count):
            # The tuple RenderTable.brush_lights hands out while no brush
            # changed, over rows that have not changed either.
            return
        n = self.count
        slots = self.light_slots
        if self._aux_lights or (len(slots) and int(slots[-1]) >= n):
            slots = slots[slots < n]
        # The rows the last lights were written to may be an entity's now: a
        # caustic mark must not outlive them.
        old = slice(self._aux_base, self._aux_base + self._aux_lights)
        if self._aux_lights and old.start < len(self.light_caustic):
            self.light_caustic[old] = 0.0
        self._aux_base = n
        if k:
            self._resize(n + k)
            rows = slice(n, n + k)
            positions, colours, params, on, sizes = lights[:5]
            caustic = lights[5] if len(lights) > 5 else None
            volume = lights[6] if len(lights) > 6 else None
            offset = lights[7] if len(lights) > 7 else None
            # The renderer uploads the light list again when the table's
            # generation moves: a neon that moved, or changed colour, has to
            # move it. One that did not must not.
            changed = (k != self._aux_lights
                       or not np.array_equal(self.pos[rows], positions)
                       or not np.array_equal(self.light_color[rows], colours)
                       or not np.array_equal(self.light_params[rows], params)
                       or not np.array_equal(self.light_enabled[rows], on)
                       or not np.array_equal(self.light_size[rows], sizes)
                       or (caustic is not None
                           and not np.array_equal(self.light_caustic[rows], caustic))
                       or not np.array_equal(self.light_volume[rows],
                                             np.zeros_like(self.light_volume[rows]) if volume is None else volume)
                       or not np.array_equal(self.light_offset[rows],
                                             np.zeros_like(self.light_offset[rows]) if offset is None else offset))
            self.pos[rows] = positions
            self.light_color[rows] = colours
            self.light_params[rows] = params
            self.light_enabled[rows] = on
            self.light_size[rows] = sizes
            self.light_casts_shadows[rows] = False
            self.light_shadow[rows] = 0.0
            self.light_cookie[rows] = 0
            self.light_caustic[rows] = 0.0 if caustic is None else caustic
            self.light_volume[rows] = 0.0 if volume is None else volume
            self.light_offset[rows] = 0.0 if offset is None else offset
            if offset is not None:
                # A row an entity takes later must have this cleared.
                self._light_offsets = True
            self.hidden[rows] = False
            self.class_bits[rows] = 0
            slots = np.concatenate(
                (slots, np.arange(n, n + k, dtype=np.int32))).astype(np.int32)
        else:
            changed = True
        self.light_slots = slots
        self._aux_lights = k
        self.has_caustics = bool(k) and bool(self.light_caustic[n:n + k, 0].any())
        if changed:
            self.generation += 1
        self._aux_given = (lights, self.generation, self.count)

    def sync(self, things, epoch=None, dirty_objects=None) -> bool:
        """Reconcile without the frame's journal step.  Returns whether it did.

        :meth:`begin_frame` is what the render path calls; this is for callers
        bringing the columns up to date on their own schedule -- tests, and
        anything preparing a pass outside the frame loop.
        """
        before = self.generation
        self._row_list = None               # rows taken as given, next frame compares
        if self.needs_reconcile(things, epoch):
            self._reconcile(things, dirty_objects=dirty_objects)
            self._epoch = epoch
        return self.generation != before

    #: Most rows (old tail plus new tail) :meth:`_reconcile_tail` takes on;
    #: past it the full reconcile is no slower.
    TAIL_RECONCILE_MAX = 512

    def _reconcile_tail(self, things, dirty_objects=None, effect_store=None) -> bool:
        """:meth:`_reconcile` for a row set that changed only at its end.

        A Play session's own things -- a barrel's fire, fireball and debris,
        a spawn -- are appended to the world and later taken out again, so
        every row before the first one that differs is the row it was.
        Those are not visited at all: their columns, ids and slots stand,
        and only the tail is mapped and resolved. The full reconcile walked
        every row of the world for each of them. Returns False, having
        changed nothing, when the change is not of that shape (or the
        journal cannot say which rows are dirty).
        """
        if dirty_objects is None or not isinstance(things, tuple):
            return False
        old = self._row_tuple
        old_count = len(old)
        if not old_count or old_count != self.count or len(self.ids) != old_count:
            return False
        n = len(things)
        m = min(old_count, n)
        if old[:m] == things[:m]:
            k = m
        else:
            k = next((i for i, a, b in zip(range(m), old, things) if a is not b), m)
        if (n - k) + (old_count - k) > self.TAIL_RECONCILE_MAX:
            return False
        slot_of = self._slot_of_obj
        prefix_dirty = [slot_of[oid] for oid in dirty_objects
                        if oid in slot_of and slot_of[oid] < k]
        for slot in prefix_dirty:
            if _props_of(things[slot]).get('id') != self.ids[slot]:
                return False                # renamed: the id map moves
        old_tail = old[k:]
        if effect_store is not None and not effect_store.rebuild_tail(things, k, old_tail):
            return False

        self._resize(max(n, 16))
        old_ids = self.ids
        old_slot = {id(thing): k + j for j, thing in enumerate(old_tail)}
        survivors = set()
        move_src, move_dst = [], []
        tail_ids = []
        for slot in range(k, n):
            thing = things[slot]
            eid = _props_of(thing).get('id')
            tail_ids.append(eid)
            if eid is None or id(thing) in dirty_objects:
                continue
            previous = old_slot.get(id(thing))
            if previous is None or old_ids[previous] != eid:
                continue
            survivors.add(slot)
            if previous != slot:
                move_src.append(previous)
                move_dst.append(slot)
        if move_src:
            src = np.asarray(move_src, dtype=np.intp)
            dst = np.asarray(move_dst, dtype=np.intp)
            for name, *_ in _COLUMNS:
                column = getattr(self, name)
                column[dst] = column[src]

        slot_of_id = self.slot_of_id
        for slot in range(k, old_count):
            eid = old_ids[slot]
            if eid is not None and slot_of_id.get(eid, -1) >= k:
                del slot_of_id[eid]
            if slot_of.get(id(old[slot]), -1) >= k:
                del slot_of[id(old[slot])]
        for j, eid in enumerate(tail_ids):
            if eid is not None:
                slot_of_id[eid] = k + j
            slot_of[id(things[k + j])] = k + j
        self.ids = old_ids[:k] + tail_ids
        self.things = list(things)
        self._row_tuple = things
        refs = np.empty(n, dtype=object)
        refs[:k] = self.refs[:k]
        for slot in range(k, n):
            refs[slot] = things[slot]
        self.refs = refs
        self.count = n
        self.refresh_rows(
            things,
            [slot for slot in range(k, n) if slot not in survivors] + prefix_dirty,
            effect_store=effect_store,
        )
        bits = self.class_bits[:n]
        self.all_slots = np.arange(n, dtype=np.int32)
        self.effect_slots = np.flatnonzero(bits & ENT_EFFECT).astype(np.int32)
        self._effect_published = None
        self.light_slots = np.flatnonzero(
            bits & (ENT_LIGHT | ENT_EFFECT)).astype(np.int32)
        self.portal_slots = np.flatnonzero(bits & ENT_PORTAL).astype(np.int32)
        self.monster_slots = np.flatnonzero(bits & ENT_MONSTER).astype(np.int32)
        self.path_node_slots = np.flatnonzero(
            bits & ENT_PATH_NODE).astype(np.int32)
        polled = self._poll_slots
        self._poll_slots = np.concatenate((
            polled[polled < k],
            np.asarray([slot for slot in range(k, n) if not is_tracked(things[slot])],
                       dtype=np.intp))).astype(np.intp)
        self._resolve_portal_links(things)
        self.generation += 1
        self.draw_version += 1
        self.class_version += 1
        for slots in (self.all_slots, self.effect_slots, self.light_slots,
                      self.portal_slots, self.monster_slots, self.path_node_slots):
            slots.flags.writeable = False
        return True

    def _reconcile(self, things, dirty_objects=None, effect_store=None) -> bool:
        """Rebuild the slot mapping, keeping surviving rows' resolved columns.

        Returns whether every row was re-resolved.
        """
        self.full_reconciles += 1
        n = len(things)
        self._resize(max(n, 16))
        if effect_store is not None:
            effect_store.rebuild(things, reset_runtime=False)

        old_slot_of_id = self.slot_of_id
        old_things = self.things
        old_count = len(old_things)
        ids = [None] * n
        survivors = set()
        move_src, move_dst = [], []

        for slot, thing in enumerate(things):
            eid = _props_of(thing).get('id')
            ids[slot] = eid
            if eid is None:
                continue
            if dirty_objects is None or id(thing) in dirty_objects:
                continue
            old = old_slot_of_id.get(eid)
            if old is None or old >= old_count or old_things[old] is not thing:
                continue
            survivors.add(slot)
            if old != slot:
                move_src.append(old)
                move_dst.append(slot)

        if move_src:
            src = np.asarray(move_src, dtype=np.intp)
            dst = np.asarray(move_dst, dtype=np.intp)
            for name, *_ in _COLUMNS:
                column = getattr(self, name)
                column[dst] = column[src]

        self.ids = ids
        self.slot_of_id = {eid: slot for slot, eid in enumerate(ids)
                           if eid is not None}
        self._slot_of_obj = {id(thing): slot for slot, thing in enumerate(things)}
        self.things = list(things)
        self._row_tuple = tuple(things)
        refs = np.empty(n, dtype=object)
        for slot, thing in enumerate(things):
            refs[slot] = thing
        self.refs = refs
        self.count = n
        # Rows before the class columns below are recomputed: a row resolved
        # here has its own class bits by the time the slot vectors are built.
        self.refresh_rows(
            things,
            [slot for slot in range(n) if slot not in survivors],
            effect_store=effect_store,
        )
        bits = self.class_bits[:n]
        self.all_slots = np.arange(n, dtype=np.int32)
        self.effect_slots = np.flatnonzero(bits & ENT_EFFECT).astype(np.int32)
        self._effect_published = None
        self.light_slots = np.flatnonzero(
            bits & (ENT_LIGHT | ENT_EFFECT)).astype(np.int32)
        self.portal_slots = np.flatnonzero(bits & ENT_PORTAL).astype(np.int32)
        self.monster_slots = np.flatnonzero(bits & ENT_MONSTER).astype(np.int32)
        self.path_node_slots = np.flatnonzero(
            bits & ENT_PATH_NODE).astype(np.int32)
        self._poll_slots = np.asarray(
            [slot for slot, thing in enumerate(things) if not is_tracked(thing)],
            dtype=np.intp)
        self._resolve_portal_links(things)
        self.generation += 1
        self.draw_version += 1
        self.class_version += 1
        # Published as they are: the same objects until the rows change, and
        # never written in place, so a consumer knows them by identity.
        for slots in (self.all_slots, self.effect_slots, self.light_slots,
                      self.portal_slots, self.monster_slots, self.path_node_slots):
            slots.flags.writeable = False
        return not survivors

    def _resolve_portal_links(self, things):
        """Resolve authored portal names to integer entity slots."""
        self.portal_target_slot[:self.count] = -1
        if not len(self.portal_slots):
            return
        name_to_slot = {
            _props_of(thing).get('name'): slot
            for slot, thing in enumerate(things)
            if _props_of(thing).get('name')
        }
        for slot_value in self.portal_slots:
            slot = int(slot_value)
            target = _props_of(things[slot]).get('portal_target', '')
            target_slot = name_to_slot.get(target, -1)
            if (target_slot >= 0
                    and (self.class_bits[target_slot] & ENT_PORTAL)):
                self.portal_target_slot[slot] = int(target_slot)

    @staticmethod
    def _portal_direction_code(value):
        value = str(value or 'both').strip().lower()
        if value == 'forward':
            return PORTAL_DIRECTION_FORWARD
        if value == 'reverse':
            return PORTAL_DIRECTION_REVERSE
        if value == 'both':
            return PORTAL_DIRECTION_BOTH
        return 0


    def _resolve_row(self, slot, thing, effect_store=None):
        """Resolve authored render state for one entity row."""
        self.class_bits[slot] = _entity_class_bits(thing)
        props = _props_of(thing)
        self.hidden[slot] = bool(props.get('hidden', False))

        # Sprite identity/size is cold for authored entities.  This must be
        # resolved at the same edit boundary as class_bits/model_recipe_id:
        # switching a Prop model -> billboard changes the render class and the
        # sprite recipe without changing the entity row itself.
        self.sprite_size[slot] = sprite_size(thing)
        self.render_alpha[slot] = _render_alpha(thing)
        wounds = int(props.get('_wounds', 0) or 0)
        self.sprite_wound[slot] = (
            2.0 * (min(15, wounds) + 16 * ((id(thing) >> 4) % 16)) if wounds > 0 else 0.0)
        carry_yaw = _carry_sprite_yaw(thing)
        if '_sprite_up' in props and self.class_bits[slot] & ENT_MONSTER:
            # A monster stood along another up in a gravity volume
            # (engine.monster_gravity): a code no fixed yaw can be, which
            # the sprite shader turns into that up.
            from .monster_gravity import sprite_up_code
            code = sprite_up_code(props)
            if code is not None:
                carry_yaw = code
        self.sprite_fixed_yaw[slot] = carry_yaw
        self.sprite_overlay[slot] = bool(props.get('_sprite_overlay', False))
        self.sprite_key_id[slot] = self.intern_sprite(sprite_candidates(thing))
        self._resolve_pickup(slot, thing, props)
        self.sprite_direction_ids[slot] = SPRITE_NONE
        self.monster_angle[slot] = _float_property(props.get('angle', 0.0))
        alert = 0
        if (self.class_bits[slot] & ENT_MONSTER and not props.get('dead')
                and not props.get('hidden')):
            try:
                alert = int(props.get('alert_icon', 0) or 0)
            except (TypeError, ValueError):
                alert = 0
        if self.monster_alert[slot] != alert:
            self.monster_alert[slot] = alert
            self.alert_version += 1
        if self.class_bits[slot] & ENT_MONSTER and not props.get('dead'):
            self.sprite_direction_ids[slot] = [
                self.intern_sprite(_monster_sprite_candidates(props, rotation))
                for rotation in range(1, 9)]
            self._intern_fight_frames(props)

        if self.class_bits[slot] & ENT_EFFECT:
            self._effect_published = None
            props = _props_of(thing)
            effect_type = str(props.get('effect_type', 'FIRE')).strip().upper()
            store_index = -1
            if effect_store is not None:
                store_index = effect_store.index_of(thing)
                if store_index < 0:
                    store_index = effect_store.sync_authored(thing)
                else:
                    # Refresh authored position/lifetime without clobbering
                    # execution state such as an active explosion.
                    effect_store.refresh_authored(store_index, thing)
                self.effect_store_index[slot] = store_index
                self.effect_type[slot] = effect_store.family_id[store_index]
            else:
                self.effect_store_index[slot] = -1
                self.effect_type[slot] = (
                    1 if effect_type == 'EXPLOSION'
                    else 2 if effect_type == 'ORB'
                    else 3 if effect_type == 'CUSTOM'
                    else 4 if effect_type == 'PARTICLES'
                    else 0
                )
            self.effect_fire_variant[slot] = (
                _effect_orb_variant(props)
                if effect_type == 'ORB'
                else _effect_fire_variant(props)
                if effect_type == 'FIRE'
                else 0
            )
            self.effect_custom_id[slot] = (
                self.intern_effect_custom_path(props.get('custom_gif', ''))
                if effect_type == 'CUSTOM'
                else 0
            )
            self.effect_custom_loop[slot] = _effect_bool(
                props, 'custom_loop', True
            )
            self.effect_preview[slot] = _effect_bool(
                props, 'preview', False
            )
            width = max(0.01, _effect_float(props, 'width', 32.0))
            height = max(
                0.01,
                _effect_float(
                    props,
                    'height',
                    32.0 if effect_type == 'ORB' else 46.0,
                ),
            )
            visual_intensity = max(0.0, _effect_float(props, 'intensity', 1.0))
            light_intensity = max(0.0, _effect_float(props, 'light_intensity', 2.5))
            light_radius = max(0.01, _effect_float(props, 'light_radius', 128.0))
            lifetime = max(0.01, _effect_float(props, 'lifetime', 0.5))
            try:
                seed = float((int(props.get('effect_seed', 1)) % 1000003) + 1)
            except (TypeError, ValueError):
                seed = 1.0

            self.effect_params[slot] = (
                width, visual_intensity, light_intensity, light_radius
            )
            self.effect_emitter[slot] = emitter_id(props)
            self.effect_skip[slot] = max(0.0, min(0.9, _effect_float(
                props, 'explosion_skip', 0.0)))
            self.effect_haze[slot] = (
                effect_type in ('FIRE', 'EXPLOSION')
                and _effect_bool(props, 'heat_haze', True))
            self.effect_emitter_params[slot] = (
                max(0.0, min(1.0, _effect_float(props, 'emitter_rate', 1.0))),
                max(EMITTER_SCALE_RANGE[0], min(EMITTER_SCALE_RANGE[1],
                    _effect_float(props, 'emitter_scale', 1.0))),
                width,
                height,
            )
            self.effect_emitter_tint[slot] = _effect_colour(
                props, 'emitter_tint', [255, 255, 255]
            )
            self.effect_color[slot] = _effect_colour(
                props, 'colour', [255, 110, 25]
            )
            if effect_type == 'FIRE' and self.effect_fire_variant[slot] < len(_EFFECT_FIRE_LIGHT_COLOURS):
                self.effect_light_color[slot] = _EFFECT_FIRE_LIGHT_COLOURS[
                    self.effect_fire_variant[slot]
                ]
            elif effect_type == 'ORB':
                self.effect_light_color[slot] = _EFFECT_ORB_LIGHT_COLOUR
            else:
                self.effect_light_color[slot] = _effect_colour(
                    props, 'light_colour', [255, 165, 70]
                )
            self.effect_light_enabled[slot] = _effect_bool(
                props, 'light_enabled', True
            )
            if effect_store is not None:
                self.effect_lifetime[slot] = effect_store.lifetime[store_index]
                spawn = effect_store.spawn_time[store_index]
                self.effect_spawn_time[slot] = (
                    spawn if spawn > 0.0 else _CLOCK_ORIGIN
                )
                self.effect_phase[slot] = max(
                    0.0, min(1.0, float(effect_store.phase[store_index]))
                )
                self.effect_active[slot] = bool(
                    effect_store.active[store_index]
                )
            else:
                self.effect_lifetime[slot] = lifetime
                spawn = _float_property(
                    getattr(thing, '_effect_spawn_time', 0.0), 0.0)
                self.effect_spawn_time[slot] = (
                    spawn if spawn > 0.0 else _CLOCK_ORIGIN
                )
                self.effect_phase[slot] = max(
                    0.0, min(1.0, _float_property(
                        getattr(thing, '_effect_animation_phase', 0.0), 0.0))
                )
                self.effect_active[slot] = bool(
                    getattr(thing, '_effect_active',
                            effect_type != 'EXPLOSION')
                )
            self.effect_elapsed[slot] = 0.0
            self.effect_alive[slot] = (
                self.effect_type[slot] != 1
                or self.effect_active[slot]
            )

            self.sprite_size[slot] = (width, height)
            self.light_color[slot] = self.effect_light_color[slot]
            self.light_params[slot] = (light_intensity, light_radius)
            self.light_enabled[slot] = _effect_bool(
                props, 'light_enabled', True
            )
            self.light_casts_shadows[slot] = False
            self.light_shadow[slot] = 0.0
            self.light_cookie[slot] = 0
        else:
            if (self._effect_published is not None
                    and (self.effect_slots == slot).any()):
                # A row the Effect slots still list (it stopped being an
                # Effect without a reconcile): publish over it again, as the
                # per-tick copy did.
                self._effect_published = None
            self.effect_type[slot] = 0
            self.effect_fire_variant[slot] = 0
            self.effect_custom_id[slot] = 0
            self.effect_custom_loop[slot] = True
            self.effect_preview[slot] = False
            self.effect_params[slot].fill(0.0)
            self.effect_emitter[slot] = 0
            self.effect_skip[slot] = 0.0
            self.effect_haze[slot] = False
            self.effect_emitter_params[slot].fill(0.0)
            self.effect_emitter_tint[slot] = 1.0
            self.effect_color[slot] = 1.0
            self.effect_light_color[slot] = 1.0
            self.effect_light_enabled[slot] = False
            self.effect_lifetime[slot] = 0.5
            self.effect_seed[slot] = 1.0
            self.effect_store_index[slot] = -1
            self.effect_spawn_time[slot] = 0.0
            self.effect_phase[slot] = 0.0
            self.effect_elapsed[slot] = 0.0
            self.effect_active[slot] = False
            self.effect_alive[slot] = False

        # Model rendering is part of the dense entity projection too. The
        # classifier already sends Model-mode entities here, so their cold
        # recipe and transform columns must be populated at the same cache
        # boundary. Leaving model_recipe_id at its sentinel value (-1) makes
        # draw_models_instanced silently skip an otherwise valid model slot.
        recipe_id = self.intern_model_recipe(_model_recipe(thing))
        self.model_recipe_id[slot] = recipe_id
        if recipe_id >= 0:
            model, normal = _model_transform_columns(thing)
            self.model_base_matrix[slot] = model
            self.model_normal_matrix[slot] = normal
            scale = _turnable_scale(thing)
            self.model_turnable[slot] = scale is not None
            self.model_scale[slot] = scale if scale is not None else (1.0, 1.0, 1.0)
        else:
            self.model_turnable[slot] = False
            self.model_scale[slot] = (1.0, 1.0, 1.0)
            # Clear stale state when an edited entity loses its model_path.
            self.model_base_matrix[slot].fill(0.0)
            self.model_base_matrix[slot, 15] = 1.0
            self.model_normal_matrix[slot].fill(0.0)
            self.model_normal_matrix[slot, 0] = 1.0
            self.model_normal_matrix[slot, 5] = 1.0
            self.model_normal_matrix[slot, 10] = 1.0

        offset = None
        is_volume = (LightVolume is not None and isinstance(thing, LightVolume)
                     and (self.class_bits[slot] & ENT_LIGHT))
        if is_volume:
            from engine.light_volumes import volume_light
            colour, params, offset, shape = volume_light(thing)
            self.light_color[slot] = colour
            self.light_params[slot] = params
            self.light_enabled[slot] = _light_bool(thing, 'state', True)
            self.light_casts_shadows[slot] = _light_bool(thing, 'casts_shadows', False)
            self.light_shadow[slot] = _light_shadow_filter(thing)
            self.light_cookie[slot] = 0
            self.light_cookie_floor[slot] = 0.0
            self.light_volume[slot] = shape
        else:
            self.light_volume[slot] = 0.0
        if is_volume:
            pass
        elif ((self.class_bits[slot] & (ENT_LIGHT | ENT_EFFECT)) == ENT_LIGHT
                and _is_emissive_decal(props)):
            colour, params, offset = _decal_light(thing)
            self.light_color[slot] = colour
            self.light_params[slot] = params
            # A hidden decal paints nothing, in the editor too: nor does it glow.
            self.light_enabled[slot] = not self.hidden[slot]
            self.light_casts_shadows[slot] = False
            self.light_shadow[slot] = 0.0
            self.light_cookie[slot] = 0
        elif (self.class_bits[slot] & (ENT_LIGHT | ENT_EFFECT)) == ENT_LIGHT:
            self.light_color[slot] = _light_color_of(thing)
            self.light_params[slot] = (_light_float(thing, 'intensity', 1.0),
                                       _light_float(thing, 'radius', 512.0))
            self.light_enabled[slot] = _light_bool(thing, 'state', True)
            self.light_casts_shadows[slot] = _light_bool(
                thing, 'casts_shadows', False)
            self.light_shadow[slot] = _light_shadow_filter(thing)
            # Independent of shadows: a cookie light that casts them darkens
            # its image in its own shadow, down to this floor.
            self.light_cookie[slot] = cookie_of(_light_props(thing))
            self.light_cookie_floor[slot] = (
                cookie_shadow_floor(_light_props(thing))
                if self.light_cookie[slot] else 0.0)
        elif not (self.class_bits[slot] & ENT_EFFECT):
            # A reused slot must not keep its previous occupant's light.
            self.light_color[slot] = 0.0
            self.light_params[slot] = 0.0
            self.light_enabled[slot] = False
            self.light_casts_shadows[slot] = False
            self.light_shadow[slot] = 0.0
            self.light_cookie[slot] = 0

        if offset is not None:
            self.light_offset[slot] = offset
            self._light_offsets = True
        elif self._light_offsets:
            self.light_offset[slot] = 0.0

        self.probe_radius[slot] = (thing.get_radius()
                                   if self.class_bits[slot] & ENT_PROBE else 0.0)

        if self.class_bits[slot] & ENT_PORTAL:
            self.portal_active[slot] = _bool_property(
                props.get('active', True), True)
            self.portal_fade[slot] = max(0.0, min(1.0, _float_property(
                getattr(thing, '_fade_alpha', 1.0), 1.0)))
            self.portal_fade_distance[slot] = max(64.0, _float_property(
                props.get('fade_distance', 2048.0), 2048.0))
            self.portal_direction[slot] = self._portal_direction_code(
                props.get('portal_direction', 'both'))
            self.portal_width_height[slot] = (
                max(16.0, _float_property(props.get('width', 128.0), 128.0)),
                max(16.0, _float_property(props.get('height', 256.0), 256.0)),
            )
            colour = props.get('color', [255, 255, 255])
            try:
                rgb = np.asarray(colour[:3], dtype=np.float32) / 255.0
                if rgb.size != 3:
                    raise ValueError
                self.portal_color[slot] = np.clip(rgb, 0.0, 1.0)
            except (TypeError, ValueError, IndexError):
                self.portal_color[slot] = 1.0
            self.portal_show_rim[slot] = _bool_property(
                props.get('show_rim', True), True)
            self.portal_shimmer[slot] = shimmer_of(props)
            self.portal_shimmer_pulse[slot] = _bool_property(
                props.get('shimmer_pulse', SHIMMER_PULSE_DEFAULT),
                SHIMMER_PULSE_DEFAULT)
            self.portal_glasses[slot] = _bool_property(
                props.get('glasses', GLASSES_DEFAULT), GLASSES_DEFAULT)
            self.portal_basis[slot] = np.asarray(
                basis_from_rotation(props.get(
                    'rotation', [props.get('angle', 0.0), 0.0, 0.0])),
                dtype=np.float64)
        else:
            self.portal_active[slot] = False
            self.portal_fade[slot] = 0.0
            self.portal_fade_distance[slot] = 0.0
            self.portal_direction[slot] = 0
            self.portal_width_height[slot] = 0.0
            self.portal_color[slot] = 1.0
            self.portal_show_rim[slot] = False
            self.portal_shimmer[slot] = 0
            self.portal_shimmer_pulse[slot] = False
            self.portal_glasses[slot] = False
            self.portal_basis[slot] = 0.0

    def refresh_rows(self, things, slots, effect_store=None):
        """Re-resolve every column of *slots* from their entities."""
        slots = list(slots)
        self.rows_read += len(slots)
        if slots:
            self.draw_version += 1
            self.class_version += 1
        lights_changed = False
        for slot in slots:
            slot = int(slot)
            thing = things[slot]
            self.pos[slot] = _pos_of(thing)
            was_light = self.class_bits[slot] & _LIGHT_ROW
            if effect_store is None:
                self._resolve_row(slot, thing)
            else:
                self._resolve_row(slot, thing, effect_store=effect_store)
            if self._light_offsets:
                self.pos[slot] += self.light_offset[slot]
            if (self.class_bits[slot] & _LIGHT_ROW) != was_light:
                lights_changed = True
        if lights_changed:
            # A decal's Emissive box ticked or cleared: the one way a row
            # joins or leaves the light list without the row set changing.
            self.light_slots = np.flatnonzero(
                self.class_bits[:self.count] & _LIGHT_ROW).astype(np.int32)
            self.generation += 1


_EMPTY: dict = {}


def _props_of(thing) -> dict:
    """The property dict of a Thing-like object or a raw dict, never None."""
    props = getattr(thing, 'properties', None)
    if isinstance(props, dict):
        return props
    return thing if isinstance(thing, dict) else _EMPTY


def _bool_property(value, default=False):
    if value is None:
        return bool(default)
    if isinstance(value, str):
        return value.strip().lower() not in ('false', '0', 'no')
    return bool(value)


def _float_property(value, default=0.0):
    try:
        return float(value)
    except (TypeError, ValueError):
        return float(default)


def _pos_of(thing):
    """The position of a Thing-like object or a raw dict.

    The table is built over the authoritative Thing list, so the ordinary row
    has a ``pos`` attribute.  A caller projecting a *published* list instead --
    where every Monster row is a render-snapshot dict -- gets the same answer
    rather than an AttributeError.
    """
    pos = getattr(thing, 'pos', None)
    if pos is not None:
        return pos
    if isinstance(thing, dict):
        return thing.get('pos') or (0.0, 0.0, 0.0)
    return (0.0, 0.0, 0.0)


# Only these authored bits decide the draw kind. Other uint16 flags (lights,
# portal cull exemptions, etc.) do not enlarge the lookup domain.
_CLASSIFY_BITS = (ENT_SKIP | ENT_EFFECT | ENT_ALWAYS_SPRITE | ENT_HAS_MODEL |
                  ENT_MODE_MODEL | ENT_MODE_BILLBOARD | ENT_HAS_SPRITE |
                  ENT_ENTITY_SPRITE | ENT_PROP | ENT_EDITOR_MODEL)


def _render_kind_words(bits, is_hidden, show_ordinary):
    """Cold construction of the original classification truth table."""
    is_hidden = np.bool_(is_hidden)

    skip = (bits & ENT_SKIP) != 0
    effect = (bits & ENT_EFFECT) != 0
    skip = skip | effect | (((bits & ENT_EDITOR_MODEL) != 0) & ~np.bool_(show_ordinary))
    always_sprite = (bits & ENT_ALWAYS_SPRITE) != 0

    has_model = (bits & ENT_HAS_MODEL) != 0
    mode_model = (bits & ENT_MODE_MODEL) != 0
    mode_billboard = (bits & ENT_MODE_BILLBOARD) != 0
    has_sprite = (bits & ENT_HAS_SPRITE) != 0
    entity_sprite = (bits & ENT_ENTITY_SPRITE) != 0
    prop = (bits & ENT_PROP) != 0

    # Step 3. `model_visible` in the loop; the only place the live flag is read.
    model = ~skip & ~always_sprite & has_model & mode_model & ~is_hidden

    # Step 4's `kind`, in the order _thing_render_kind tries the classes.
    kind_sprite = ~entity_sprite & mode_billboard & has_sprite

    remainder = ~skip & ~always_sprite & ~model
    # A Prop is a sprite only as a billboard with a sprite, and is never
    # reached by the clauses below -- the loop returns through its own branch.
    prop_sprite = remainder & prop & mode_billboard & kind_sprite
    others = remainder & ~prop
    sprite = (
        prop_sprite
        | (others & entity_sprite)
        # `elif model_path and render_mode == 'model'` draws nothing: that is
        # the hidden model, already excluded from `model` above.
        | (others & ~entity_sprite & ~(has_model & mode_model)
           & (kind_sprite | (show_ordinary)))
    )
    return model.astype(np.uint8) | ((sprite | (~skip & always_sprite)).astype(np.uint8) << 1)


# 64 KiB: ordinary-sprite policy x live hidden flag x classification word.
# One native lookup replaces the per-frame chain of temporary mask arrays.
_CLASSIFY_WORDS = np.arange(1 << _CLASSIFY_BITS.bit_length(), dtype=np.uint16)
_RENDER_KIND = np.stack([
    np.stack([_render_kind_words(_CLASSIFY_WORDS, hidden, show)
              for hidden in (False, True)])
    for show in (False, True)])
_RENDER_KIND.flags.writeable = False
del _CLASSIFY_WORDS


def classify_slots(table, slots, hidden, is_play, show_sprites):
    """Split entity slots into the model pass and the sprite pass, numerically.

    The array form of ``_sort_objects``' Thing half.  That loop asked every
    visible entity what it was, once per frame, to reach a verdict that only
    changes when the entity is edited; the projection resolved the inputs into
    :attr:`EntityTable.class_bits`, so the same split is a handful of masks.

    *hidden* is the live flag, indexed by slot -- not gathered for *slots*,
    because the caller holds the whole-table mask :meth:`EntityTable.begin_frame`
    returned.

    The chain being reproduced, in its original order:

    1. a PathNode, or a non-Thing, is skipped;
    2. a Portal, or a monster snapshot, is a sprite;
    3. a visible model (``model_path``, ``render_mode == 'model'``, not hidden)
       goes to the model pass;
    4. otherwise the entity's *kind* decides -- the
       entity-sprite classes, then billboard-with-a-sprite, then ordinary --
       with a Prop drawn only as a billboard, a model-but-hidden entity drawn
       nowhere, and an ordinary entity drawn only while editing or with
       show-sprites on.

    Returns ``(model_slots, sprite_slots)`` as slot arrays. No entity is
    materialised here. At large N a read-only numeric truth table resolves
    the classification in one gather; up to eight rows use scalar lookup.
    """
    if not len(slots):
        return slots, slots

    policy = int(bool(not is_play or show_sprites))
    if len(slots) <= 8:
        # Measured crossover: scalar lookup avoids the fixed array setup at
        # small N (1.8 us at N=1; 5.3 us at N=8, versus 6-9 us batched).
        models, sprites = [], []
        for slot in slots:
            kind = int(_RENDER_KIND[policy, int(hidden[slot]),
                                   int(table.class_bits[slot]) & _CLASSIFY_BITS])
            if kind & 1:
                models.append(slot)
            if kind & 2:
                sprites.append(slot)
        return (np.asarray(models, dtype=slots.dtype),
                np.asarray(sprites, dtype=slots.dtype))

    bits = table.class_bits[slots] & _CLASSIFY_BITS
    kinds = _RENDER_KIND[policy,
                         np.asarray(hidden)[slots].astype(np.uint8), bits]
    return slots[(kinds & 1) != 0], slots[(kinds & 2) != 0]
