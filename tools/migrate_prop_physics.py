"""Rewrite maps so every Prop with physics is saved as a PROP_Physics.

    python tools/migrate_prop_physics.py [PATH ...] [--check]

A Prop never has physics; PROP_Physics is the thing physics simulates
(engine/prop_entity.py). A map saved before PROP_Physics existed holds its
physics Props as ``prop`` records with ``physics_enabled`` on. This rewrites
each such record as ``prop_physics`` -- the record's ``type`` and its
properties' ``type`` -- and a LogicSpawner set to spawn a ``Prop`` with
``physics_enabled`` in its ``spawn_properties`` to spawn a ``PROP_Physics``.
Nothing else in the file changes: it is written back in the layout it was
read in (compact, or indented), so the diff is the type tokens alone.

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


def _needs_physics_type(record):
    if not isinstance(record, dict):
        return False
    props = record.get('properties')
    if not isinstance(props, dict) or not props.get('physics_enabled'):
        return False
    token = str(record.get('type') or props.get('type') or '').strip().lower()
    return token in PROP_TYPES


def migrate_record(record):
    """Make one thing record a PROP_Physics where it is a Prop with physics,
    or a spawner of one. Returns whether it changed."""
    if _needs_physics_type(record):
        record['type'] = 'prop_physics'
        record['properties']['type'] = 'prop_physics'
        return True
    props = record.get('properties') if isinstance(record, dict) else None
    if isinstance(props, dict) and str(props.get('spawn_type', '')).lower() == 'prop':
        extra = props.get('spawn_properties')
        if isinstance(extra, dict) and extra.get('physics_enabled'):
            props['spawn_type'] = 'PROP_Physics'
            return True
    return False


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
            print(f"{os.path.relpath(path, ROOT)}: {verb} {changed} PROP_Physics")
    if args.check and total:
        return 1
    if not total:
        print("Every map already saves its physics Props as PROP_Physics.")
    return 0


if __name__ == '__main__':
    sys.exit(main())
