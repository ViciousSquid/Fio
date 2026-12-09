"""What a GUI can read: LogicState stores, the player, any named entity, and
whatever a plugin adds (engine.gui_surface's ``{store.key}`` bindings).

A GUI's text and conditions read ``{store.key}``. ``store`` is looked for, in
this order:

1. ``param`` and ``gui``: the face's own parameters and page
   (engine.gui_surface.layout_lookup).
2. A **LogicState** store of that name (engine.gui_surface.store_lookup).
3. A **source**: ``player`` is built in (:func:`player_value`); a plugin adds
   its own with :func:`register_source`.
4. An **entity** of that name -- any Thing or brush: ``{Exit.active}`` is
   whether the portal ``Exit`` is open, ``{Spawner1.spawned}`` how many
   things the LogicSpawner ``Spawner1`` has made (:func:`entity_value`).

So a screen shows, and greys out by, the state of anything in the map
without a LogicState written for it. In play the entity is the live one, by
the session's name index; in the editor, the authored one (what its
properties say), so the GUI Editor shows what the map starts with.

No Qt and no OpenGL: the logic thread, the renderer and the editor import it.
"""

from __future__ import annotations

import threading

#: What a lookup returns for a key that is not there (engine.gui_surface's).
from engine.gui_surface import MISSING  # noqa: E402

#: The built-in source that reads the player.
PLAYER_SOURCE = 'player'

_lock = threading.Lock()
#: ``name (lowercase) -> fn(key) -> value | MISSING``: plugin sources.
_sources = {}
#: ``type (lowercase) -> fn(entity, key) -> value | MISSING``: what a plugin's
#: entity type shows, asked before the generic values.
_entity_readers = {}
#: The running play session's LogicThread, while one is bound.
_world = None


# ---------------------------------------------------------------------------
# Registration
# ---------------------------------------------------------------------------

def register_source(name, reader):
    """Make ``{name.key}`` read ``reader(key)`` (a value, or None /
    :data:`MISSING` for a key it does not have). A LogicState store of the
    same name still wins, as it always has."""
    key = str(name or '').strip().lower()
    if not key or not callable(reader):
        raise ValueError('a GUI source needs a name and a callable')
    with _lock:
        _sources[key] = reader
    _changed()


def unregister_source(name, reader=None):
    """Forget source *name* (only if it is still *reader*, when given)."""
    key = str(name or '').strip().lower()
    with _lock:
        if reader is None or _sources.get(key) is reader:
            _sources.pop(key, None)
    _changed()


def register_entity_reader(entity_type, reader):
    """Make entities of *entity_type* answer ``{Name.key}`` with
    ``reader(entity, key)`` first (None / :data:`MISSING`: the generic
    values, :func:`entity_value`, answer instead)."""
    key = str(entity_type or '').strip().lower()
    if not key or not callable(reader):
        raise ValueError('an entity reader needs a type and a callable')
    with _lock:
        _entity_readers[key] = reader
    _changed()


def unregister_entity_reader(entity_type, reader=None):
    key = str(entity_type or '').strip().lower()
    with _lock:
        if reader is None or _entity_readers.get(key) is reader:
            _entity_readers.pop(key, None)
    _changed()


def sources():
    """The source names a binding can read besides stores and entities."""
    with _lock:
        return sorted({PLAYER_SOURCE, *_sources})


def _changed():
    try:
        from engine import gui_surface
        gui_surface.touch()
    except Exception:
        pass


# ---------------------------------------------------------------------------
# The play session
# ---------------------------------------------------------------------------

def bind_world(logic):
    """Read entities and the player from *logic* (a LogicThread in play)."""
    global _world
    _world = logic
    _changed()


def unbind_world(logic=None):
    """Stop reading the session (only *logic*'s, when given)."""
    global _world
    if logic is None or _world is logic:
        _world = None
        _changed()


def bound_world():
    return _world


# ---------------------------------------------------------------------------
# Values
# ---------------------------------------------------------------------------

def _props(entity):
    if isinstance(entity, dict):
        return entity
    props = getattr(entity, 'properties', None)
    return props if isinstance(props, dict) else {}


def entity_type(entity):
    """*entity*'s type, lowercase ('' unknown); a brush is ``brush``, or
    ``door`` / ``mover`` / ``trigger`` as it is made."""
    props = _props(entity)
    if isinstance(entity, dict):
        for flag, kind in (('is_door', 'door'), ('is_mover', 'mover'),
                           ('is_trigger', 'trigger')):
            if entity.get(flag):
                return kind
        return str(entity.get('type') or 'brush').lower()
    return str(props.get('type') or type(entity).__name__).lower()


def _number(value, default=0):
    try:
        number = float(value)
    except (TypeError, ValueError):
        return default
    return int(number) if number.is_integer() else number


def _position(entity):
    pos = entity.get('pos') if isinstance(entity, dict) else getattr(entity, 'pos', None)
    try:
        return float(pos[0]), float(pos[1]), float(pos[2])
    except (TypeError, ValueError, IndexError):
        return None


def _door_state(entity):
    logic = _world
    movers = getattr(logic, 'mover_runtime', None)
    if movers is None:
        return MISSING
    try:
        for index, brush in getattr(movers, 'doors', ()) or ():
            if brush is entity:
                return movers.door_states[index]
    except Exception:
        pass
    return MISSING


def _mover_node(entity):
    logic = _world
    movers = getattr(logic, 'mover_runtime', None)
    if movers is None:
        return MISSING
    try:
        for index, brush in getattr(movers, 'movers', ()) or ():
            if brush is entity:
                state = movers.mover_path_states.get(index)
                return MISSING if state is None else state
    except Exception:
        pass
    return MISSING


def _portal_value(entity, props, key):
    if key in ('active', 'open', 'enabled'):
        active = getattr(entity, 'is_active', None)
        if callable(active):
            try:
                return bool(active())
            except Exception:
                pass
        return bool(props.get('active', props.get('start_active', True)))
    if key == 'target':
        return str(props.get('portal_target', '') or '')
    return MISSING


def _spawner_value(entity, props, key):
    spawned = _number(props.get('_spawn_count', 0))
    most = _number(props.get('max_spawn', 0))
    if key in ('spawned', 'count'):
        return spawned
    if key == 'max':
        return most
    if key == 'remaining':
        return max(0, most - spawned) if most > 0 else MISSING
    if key == 'full':
        return bool(most > 0 and spawned >= most)
    if key == 'spawn_type':
        return str(props.get('spawn_type', '') or '')
    return MISSING


def _door_value(entity, props, key):
    if key not in ('state', 'open', 'closed', 'moving'):
        return MISSING
    state = _door_state(entity)
    name = 'closed' if state is MISSING else str(state.get('state', 'closed'))
    if key == 'state':
        return name
    if key == 'open':
        return name == 'open'
    if key == 'closed':
        return name == 'closed'
    return name in ('opening', 'closing')


def _mover_reached(entity):
    movers = getattr(_world, 'mover_runtime', None)
    if movers is None:
        return ''
    try:
        for index, brush in getattr(movers, 'movers', ()) or ():
            if brush is entity:
                return str(getattr(movers, 'reached_nodes', {}).get(index, '') or '')
    except Exception:
        pass
    return ''


def _mover_value(entity, props, key):
    if key not in ('node', 'target', 'waiting', 'moving'):
        return MISSING
    if key == 'node':
        return _mover_reached(entity)
    state = _mover_node(entity)
    if state is MISSING:
        return '' if key == 'target' else False
    if key == 'target':
        return str(state.get('current_node', '') or '')
    if key == 'waiting':
        return bool(state.get('waiting', False))
    return not bool(state.get('waiting', False))


def _monster_value(entity, props, key):
    if key == 'health':
        return _number(props.get('health', 0))
    if key in ('dead', 'alive'):
        dead = bool(props.get('dead', False)) or _number(props.get('health', 1)) <= 0
        return dead if key == 'dead' else not dead
    return MISSING


_TYPE_VALUES = {
    'portal': _portal_value,
    'logic_spawner': _spawner_value,
    'door': _door_value,
    'mover': _mover_value,
    'monster': _monster_value,
}


def _gui_value(entity, key):
    """``gui_on`` (any of its GUIs is switched on) and ``gui_page`` (the
    page its first GUI shows) of a brush or Prop holding GUIs."""
    from engine import gui_surface
    held = [layout for layout in gui_surface.layouts(entity).values()
            if isinstance(layout, dict)]
    if not held:
        return MISSING
    if key == 'gui_on':
        return any(layout.get('enabled', True) is not False for layout in held)
    return gui_surface.current_page(held[0])


def entity_value(entity, key):
    """What ``{Name.key}`` shows for *entity*, or :data:`MISSING`.

    Every entity has ``name``, ``type``, ``enabled`` (not disabled),
    ``disabled``, ``hidden``, ``visible`` and ``x`` ``y`` ``z``. Some have
    more: a Portal ``active`` and ``target``; a LogicSpawner ``spawned``,
    ``max``, ``remaining`` (none while unlimited), ``full`` and
    ``spawn_type``; a door ``state`` (closed, opening, open, closing),
    ``open``, ``closed`` and ``moving``; a mover on a path ``node`` (the
    PathNode it last reached), ``target`` (the one it is heading for),
    ``waiting`` and ``moving``; a Monster ``health``, ``dead`` and
    ``alive``; a brush or Prop holding GUIs ``gui_on`` and ``gui_page``. Anything else is the entity's own property of that name
    (one whose name starts with ``_`` is the engine's, and is not shown).
    """
    if entity is None:
        return MISSING
    key = str(key or '').strip()
    lowered = key.lower()
    props = _props(entity)
    kind = entity_type(entity)
    with _lock:
        reader = _entity_readers.get(kind)
    if reader is not None:
        try:
            value = reader(entity, key)
        except Exception:
            value = None
        if value is not None and value is not MISSING:
            return value
    typed = _TYPE_VALUES.get(kind)
    if typed is not None:
        value = typed(entity, props, lowered)
        if value is not MISSING:
            return value
    if lowered == 'name':
        return str(props.get('name', '') or '')
    if lowered == 'type':
        return kind
    if lowered in ('gui_on', 'gui_page'):
        value = _gui_value(entity, lowered)
        if value is not MISSING:
            return value
    if lowered in ('enabled', 'disabled'):
        disabled = bool(props.get('disabled', False))
        return disabled if lowered == 'disabled' else not disabled
    if lowered in ('hidden', 'visible'):
        hidden = bool(props.get('hidden', False))
        return hidden if lowered == 'hidden' else not hidden
    if lowered in ('x', 'y', 'z'):
        pos = _position(entity)
        return MISSING if pos is None else round(pos['xyz'.index(lowered)], 2)
    if key.startswith('_'):
        return MISSING
    if key in props:
        return props[key]
    return MISSING


def player_value(key, logic=None):
    """``{player.key}``: ``health``, ``max_health``, ``armor``, ``dead``,
    ``alive``, ``keys`` (the keys collected, comma-separated), ``key_count``,
    ``has_<key>`` and ``x`` ``y`` ``z``. Missing outside play."""
    logic = logic if logic is not None else _world
    runtime = getattr(logic, 'player_runtime', None)
    if runtime is None:
        return MISSING
    key = str(key or '').strip().lower()
    if key == 'health':
        return _number(getattr(runtime, 'player_health', 0))
    if key == 'max_health':
        return _number(getattr(runtime, 'player_max_health', 0))
    if key == 'armor':
        return _number(getattr(runtime, 'player_armor', 0))
    if key in ('dead', 'alive'):
        dead = bool(getattr(runtime, 'player_dead', False))
        return dead if key == 'dead' else not dead
    keys = getattr(runtime, 'collected_keys', None) or ()
    if key == 'keys':
        return ', '.join(sorted(str(k) for k in keys))
    if key == 'key_count':
        return len(keys)
    if key.startswith('has_'):
        wanted = key[4:]
        return any(str(k).lower() == wanted for k in keys)
    if key in ('x', 'y', 'z'):
        player = getattr(runtime, 'player', None)
        pos = getattr(player, 'pos', None)
        try:
            return round(float(getattr(pos, key) if hasattr(pos, key)
                               else pos['xyz'.index(key)]), 2)
        except Exception:
            return MISSING
    return MISSING


def source_value(store, key):
    """``{store.key}`` from a source (the player, a plugin's), or MISSING."""
    lowered = str(store or '').strip().lower()
    if lowered == PLAYER_SOURCE:
        return player_value(key)
    with _lock:
        reader = _sources.get(lowered)
    if reader is None:
        return MISSING
    try:
        value = reader(key)
    except Exception:
        return MISSING
    return MISSING if value is None else value


def has_source(store):
    lowered = str(store or '').strip().lower()
    if lowered == PLAYER_SOURCE:
        return True
    with _lock:
        return lowered in _sources


def find_entity(name, things=(), brushes=()):
    """The entity called *name*: the session's (in play), else one of
    *things* / *brushes* (the editor's authored world)."""
    if not name:
        return None
    logic = _world
    world = getattr(logic, 'world_runtime', None)
    if world is not None:
        try:
            found = world.find_entity_by_name(name)
        except Exception:
            found = None
        # The session's name index is the whole world in play.
        return found
    for thing in things or ():
        if _props(thing).get('name') == name:
            return thing
    for brush in brushes or ():
        if isinstance(brush, dict) and brush.get('name') == name:
            return brush
    return None


def world_lookup(things=(), brushes=()):
    """A ``lookup(store, key)`` over sources and entities (not stores:
    engine.gui_surface.store_lookup asks those first). Entities are found
    once per name for the lookup's life (a frame)."""
    found = {}

    def lookup(store, key):
        if has_source(store):
            return source_value(store, key)
        if store not in found:
            found[store] = find_entity(store, things, brushes)
        entity = found[store]
        if entity is None:
            return MISSING
        return entity_value(entity, key)

    return lookup
