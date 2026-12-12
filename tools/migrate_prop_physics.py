"""Rewrite maps so every Prop that is not scenery is saved as a prop_physics,
and every one that is holds no physics settings.

    python tools/migrate_prop_physics.py [PATH ...] [--check]

A plain Prop is scenery: it collides (Off, AABB or Mesh) and does nothing
else. prop_physics is everything else -- the thing physics simulates, and
the only Prop that is carried, collected or explodes (engine/prop_entity.py).
A map saved before then holds such Props as ``prop`` records with
``physics_enabled``, ``carry_enabled``, ``collect_enabled`` or ``explosive``
on. This rewrites each such record as ``prop_physics`` -- the record's
``type`` and its properties' ``type`` -- and a LogicSpawner set to spawn a
``Prop`` with any of them in its ``spawn_properties`` to spawn a
``prop_physics``. A record that had no physics gets ``physics_enabled``, and
one of those that collides with nothing also ``gravity`` off, so it keeps
still where it was put (walls and floors are for solid bodies) -- exactly what
the loaders make of it (engine.prop_entity.physics_prop_properties).

A Prop that stays scenery keeps its look and its collision and loses every
physics setting -- mass, gravity, friction, damping, carrying, collecting,
exploding (engine.prop_entity.is_physics_setting) -- as the loaders drop
them; so does what a spawner spawns as a ``Prop``. Nothing else in the file
changes: it is written back in the layout it was read in
(compact, or indented), so the diff is those keys alone.

PATH is a map file or a folder searched for ``*.json`` maps; with none, the
repository's maps (``maps/`` and the plugins' bundled maps). ``--check``
rewrites nothing and exits 1 if any map still needs it -- for CI.
"""
import argparse
import json
import os
import sys

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), os.pardir))

PROP_TYPES = ('prop', 'model')          # 'model': the pre-Prop record of one

#: What only a prop_physics does (engine.prop_entity.PHYSICS_ONLY_FLAGS).
PHYSICS_ONLY_FLAGS = ('physics_enabled', 'carry_enabled', 'collect_enabled',
                      'explosive')


#: What a pre-Prop ``model`` record is when it does not say otherwise
#: (engine.prop_entity.LEGACY_MODEL_DEFAULTS, as every loader reads one). A
#: prop_physics record is read with a prop_physics's defaults instead, so a
#: model record is given these before its type changes: a solid model stays
#: solid, and keeps the shape it collided as.
LEGACY_MODEL_DEFAULTS = {
    'render_mode': 'model',
    'no_collision': False,
    'collision_shape': 'aabb',
    'carry_enabled': False,
}


#: The settings only a prop_physics has (engine.prop_entity.is_physics_setting:
#: these, and any ``carry_``, ``collect_`` or ``drop_`` one).
PHYSICS_SETTINGS = frozenset((
    'carry_enabled', 'carry_reach', 'carry_distance', 'carry_offset',
    'drop_velocity', 'drop_angular_velocity', 'mass', 'gravity', 'friction',
    'linear_damping', 'angular_damping', 'physics_enabled', 'bounciness',
    'rolls', 'topples', 'explosive', 'explosive_health', 'explosion_damage',
    'explosion_radius', 'explosion_force', 'explosion_volume',
    'explosion_shake', 'burn_time', 'fuse', 'wreck', 'husk_launch',
    'husk_time', 'debris', 'scorch', 'impact_damage', 'heat_haze'))


def is_physics_setting(key):
    return key in PHYSICS_SETTINGS or key.startswith(('carry_', 'collect_', 'drop_'))


def _strip(props):
    """Take the physics settings out of a scenery Prop's *props*; whether
    there were any."""
    found = [key for key in props if is_physics_setting(key)]
    for key in found:
        del props[key]
    return bool(found)


def _flag(value):
    if isinstance(value, str):
        return value.strip().lower() in ('1', 'true', 'yes', 'on')
    return bool(value)


def _wants_physics(props):
    return isinstance(props, dict) and any(_flag(props.get(k)) for k in PHYSICS_ONLY_FLAGS)


def _record_type(record):
    """A thing record's type token, as the loaders read it: the record's
    ``type``, else its properties' (player/plugin_host.py)."""
    props = record.get('properties')
    props = props if isinstance(props, dict) else {}
    return str(record.get('type') or props.get('type') or '').strip().lower()


def _needs_physics_type(record):
    if not isinstance(record, dict):
        return False
    if not _wants_physics(record.get('properties')):
        return False
    return _record_type(record) in PROP_TYPES


def migrate_record(record):
    """Make one thing record a prop_physics where it is a Prop that is not
    scenery, or a spawner of one; take the physics settings out of one that
    is scenery, or out of what a spawner spawns as one. Returns whether it
    changed."""
    if _needs_physics_type(record):
        props = record['properties']
        if _record_type(record) == 'model':
            for key, value in LEGACY_MODEL_DEFAULTS.items():
                props.setdefault(key, value)
        _as_physics_prop(props)
        record['type'] = 'prop_physics'
        props['type'] = 'prop_physics'
        return True
    props = record.get('properties') if isinstance(record, dict) else None
    if isinstance(props, dict) and str(props.get('spawn_type', '')).lower() == 'prop':
        extra = props.get('spawn_properties')
        if _wants_physics(extra):
            # The spawner made a Prop, which the loader read as a
            # prop_physics; it now makes a prop_physics, read with a
            # prop_physics's defaults -- so what it spawns is written down
            # first, as for a record.
            _as_physics_prop(extra)
            props['spawn_type'] = 'prop_physics'
            return True
        if isinstance(extra, dict):
            # It spawns scenery: with no physics settings.
            return _strip(extra)
    if (isinstance(props, dict) and _record_type(record) in PROP_TYPES
            and str(props.get('type') or 'prop').strip().lower() in PROP_TYPES):
        return _strip(props)
    return False


def _as_physics_prop(props):
    """What the loaders make of a Prop's properties that carry, collect or
    explode (engine.prop_entity.physics_prop_properties), written down: a
    Prop that was never simulated stays where it was put unless it is solid
    (a Prop collides with nothing unless it says otherwise)."""
    if not _flag(props.get('physics_enabled')):
        if _flag(props.get('no_collision', True)):
            props['gravity'] = False
        props['physics_enabled'] = True


def migrate_map(data):
    """Migrate every thing of a loaded map in place; the number changed."""
    things = data.get('things') if isinstance(data, dict) else None
    if not isinstance(things, list):
        return 0
    return sum(1 for record in things if migrate_record(record))


def _layout(raw, data):
    """The json.dumps keyword arguments that reproduce *raw* exactly, and
    whether it ended in a newline; None when no simple layout does."""
    for kwargs in ({'separators': (',', ':')}, {'indent': 4}, {'indent': 2},
                   {'indent': '\t'}, {}):
        for ascii_only in (True, False):
            out = json.dumps(data, ensure_ascii=ascii_only, **kwargs)
            if raw == out or raw == out + '\n':
                return dict(kwargs, ensure_ascii=ascii_only), raw.endswith('\n')
    return None


def migrate_file(path, check=False):
    """Migrate one map file. Returns how many records it changed (or would)."""
    try:
        with open(path, encoding='utf-8') as handle:
            raw = handle.read()
        data = json.loads(raw)
    except (OSError, ValueError):
        return 0
    layout = _layout(raw, data)
    changed = migrate_map(data)
    if not changed or check:
        return changed
    if layout is None:
        kwargs, newline = {'indent': 4, 'ensure_ascii': True}, raw.endswith('\n')
    else:
        kwargs, newline = layout
    out = json.dumps(data, **kwargs) + ('\n' if newline else '')
    with open(path, 'w', encoding='utf-8', newline='') as handle:
        handle.write(out)
    return changed


def default_paths():
    paths = [os.path.join(ROOT, 'maps')]
    plugins = os.path.join(ROOT, 'plugins')
    if os.path.isdir(plugins):
        paths.extend(os.path.join(plugins, name) for name in sorted(os.listdir(plugins))
                     if os.path.isdir(os.path.join(plugins, name)))
    return paths


def map_files(paths):
    for path in paths:
        if os.path.isfile(path):
            yield path
        elif os.path.isdir(path):
            for folder, dirs, files in os.walk(path):
                dirs[:] = sorted(d for d in dirs if d not in ('__pycache__', '.git'))
                for name in sorted(files):
                    if name.lower().endswith('.json'):
                        yield os.path.join(folder, name)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument('paths', nargs='*', help='map files or folders')
    parser.add_argument('--check', action='store_true',
                        help='change nothing; exit 1 if a map needs migrating')
    args = parser.parse_args(argv)
    total = 0
    for path in map_files(args.paths or default_paths()):
        changed = migrate_file(path, check=args.check)
        if changed:
            total += changed
            verb = 'needs' if args.check else 'migrated'
            print(f"{os.path.relpath(path, ROOT)}: {verb} {changed} Props")
    if args.check and total:
        return 1
    if not total:
        print("Every map already saves its non-scenery Props as prop_physics, "
              "and its scenery without physics settings.")
    return 0


if __name__ == '__main__':
    sys.exit(main())
