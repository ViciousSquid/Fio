"""Stage the Fio engine for the Android player: the same engine, unmodified.

The Android app runs the engine the desktop does. Every ``engine/**/*.py`` is
copied byte for byte from the checkout, verified, and recorded in the build
receipt; nothing is patched. What Android needs of the engine -- analog
movement axes, models read from a package, AI stepped on the logic thread, a
level-change request -- the engine provides to any host (see ``player/world.py``
for the handful of attributes it sets).

The one thing staging arranges is where five runtime modules live. Entities
and their I/O are still in ``editor/`` on the desktop; the player ships no
editor, so each is copied -- also byte for byte -- into ``engine/`` under the
name in :data:`RUNTIME_MODULES`, and ``editor.<name>`` becomes an alias for
it. The code is the desktop's; only its address differs.
"""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import shutil

RUNTIME_MODULES = {
    'things': 'entities', 'io_system': 'io_system',
    'io_handlers': 'io_handlers', 'state_values': 'state_values',
    'portal_links': 'portal_links',
}


def engine_sources(project):
    """Every engine source the player runs, relative to the checkout."""
    project = Path(project).resolve()
    return sorted(path.relative_to(project).as_posix()
                  for path in (project / 'engine').rglob('*.py')
                  if '__pycache__' not in path.parts)


def player_source_hashes(project):
    """Build receipt for player code, excluding tests and host/build tools."""
    project = Path(project).resolve()
    return {path.relative_to(project).as_posix(): hashlib.sha256(path.read_bytes()).hexdigest()
            for path in sorted((project / 'player').rglob('*.py'))
            if path.relative_to(project / 'player').parts[0]
            not in ('tests', 'tools', 'p4a-recipes', '.buildozer', 'bin')}


#: Fonts GUI screens and text decals fall back to when a world brings none
#: (engine.decal_text's default, engine.gui_surface's terminal font).
CLASSIC_FONTS = ('assets/fonts/editor/FioUI-Regular.ttf', 'assets/fonts/editor/FioUI-Bold.ttf',
                 'assets/fonts/VT323-Regular.ttf',
                 # message3's font (player.messages), as the desktop's.
                 'assets/fonts/Rushfordclean-rgz89.otf')


#: The editor's own models a played world still names (inside this archive).
EDITOR_ARCHIVE = 'assets/editor.fiopak'
EDITOR_MODELS = ('assets/editor/playerstart.obj', 'assets/editor/playerstart.mtl')


def _literal_values(path, *names):
    """Top-level ``NAME = literal`` values of a source file, read without
    importing it (the build's staging Python has no numpy, which the engine
    modules pull in). A dict with non-literal keys yields its values only."""
    import ast
    tree = ast.parse(Path(path).read_text(encoding='utf-8'))
    found = {}
    for node in tree.body:
        if not isinstance(node, ast.Assign) or not isinstance(node.value, (ast.Constant, ast.Tuple, ast.List, ast.Dict)):
            continue
        for target in node.targets:
            if isinstance(target, ast.Name) and target.id in names:
                value = node.value
                if isinstance(value, ast.Dict):
                    found[target.id] = [ast.literal_eval(item) for item in value.values]
                else:
                    found[target.id] = ast.literal_eval(value)
    missing = set(names) - set(found)
    if missing:
        raise ValueError(f'{path}: no literal {", ".join(sorted(missing))}')
    return found


def classic_sprite_files(project):
    """``(subfolder, file)`` of every sprite Classic's Play passes load:
    :func:`engine.play_passes.sprite_files`, read from the sources."""
    project = Path(project)
    passes = _literal_values(project / 'engine/play_passes.py', 'THING_SPRITES', 'KEY_SPRITES')
    glasses = _literal_values(project / 'engine/glasses.py', 'GLASSES_STYLES', 'GLASSES_SUBFOLDER')
    alerts = _literal_values(project / 'engine/monster_constants.py', 'ALERT_ICON_FILES')
    files = [('sprites', name) for name in passes['THING_SPRITES']]
    files += [(glasses['GLASSES_SUBFOLDER'], name) for _style, _label, name in glasses['GLASSES_STYLES']]
    files += [('sprites', name) for name in passes['KEY_SPRITES']]
    files += [('sprites', 'projectile.png'), ('sprites', 'rocket.png')]
    files += [('sprites', name) for name in alerts['ALERT_ICON_FILES']]
    return files


def classic_assets(project):
    """The engine's own assets Classic and its host passes load by project
    path in Play, relative to the checkout: what no world package carries."""
    project = Path(project).resolve()
    files = ['assets/noise_3d.bin', 'assets/textures/water_normal.png']
    files += sorted(f'assets/textures/decals/{path.name}'
                    for path in (project / 'assets/textures/decals').glob('blood_*.png'))
    files += [f'assets/{folder}/{name}' for folder, name in classic_sprite_files(project)]
    files += list(CLASSIC_FONTS)
    return list(dict.fromkeys(files))


def prepare_runtime(private, project=None):
    project = Path(project or Path(__file__).resolve().parents[2]).resolve()
    private = Path(private).resolve()
    if private == project or project.is_relative_to(private):
        raise ValueError('Android staging must be separate from the project sources')
    private.mkdir(parents=True, exist_ok=True)
    sources = {}

    def copy_source(source, target):
        original = (project / source).resolve()
        destination = (private / target).resolve()
        if not original.is_relative_to(project) or not destination.is_relative_to(private):
            raise ValueError('Runtime staging path escapes its source or destination')
        raw = original.read_bytes()
        sources[source] = hashlib.sha256(raw).hexdigest()
        destination.parent.mkdir(parents=True, exist_ok=True)
        destination.write_bytes(raw)

    # Never retain a fallback archive generated by an older staging version.
    (private / 'player/builtin.fiopak').unlink(missing_ok=True)
    # Buildozer lowercases patterns but not filenames in nested directories,
    # so its lowercase exclusion misses the committed uppercase _SHOWCASE.
    # Keep this fixture separate from the installable app on every build.
    (private / 'player/_SHOWCASE.fiopak').unlink(missing_ok=True)

    # The checkout's engine, whole and unmodified, on every build -- including
    # a repeated hook over a private tree an earlier build left behind.
    for source in engine_sources(project):
        copy_source(source, source)
    for old, new in RUNTIME_MODULES.items():
        copy_source(f'editor/{old}.py', f'engine/{new}.py')
    # Nothing that would have to be patched to run: a module only the staged
    # tree has is one of the relocated five.
    relocated = {f'engine/{new}.py' for new in RUNTIME_MODULES.values()}
    for path in sorted((private / 'engine').rglob('*.py')):
        name = path.relative_to(private).as_posix()
        if name not in sources and name not in relocated:
            raise RuntimeError(f'Staged engine has a module the checkout does not: {name}')

    editor = private / 'editor'
    editor.mkdir(exist_ok=True)
    (editor / '__init__.py').write_text('"""APK runtime compatibility imports; no desktop UI is shipped."""\n')
    for old, new in RUNTIME_MODULES.items():
        (editor / f'{old}.py').write_text(
            f'import sys\nfrom engine import {new} as _runtime\nsys.modules[__name__] = _runtime\n')
    # Built-in and installed plugins use the same full Thing class on Android.
    (private / 'plugins').mkdir(exist_ok=True)
    (private / 'plugins/entitybase.py').write_text(
        'from engine.entities import Thing\n'
        'def __getattr__(name):\n'
        '    if name == "Prop":\n'
        '        from engine.prop_entity import Prop\n'
        '        return Prop\n'
        '    raise AttributeError(name)\n')
    copy_source('player/android_entrypoint.py', 'main.py')
    # The Fio logo on the start page.
    copy_source('assets/logo.png', 'player/runtime/logo.png')
    # Copies an older staging made for the player's own renderer.
    for stale in ('noise_3d.bin', 'water_normal.png'):
        (private / 'player/runtime' / stale).unlink(missing_ok=True)
    shutil.rmtree(private / 'player/runtime/decals', ignore_errors=True)
    # Classic (player/render/classic_view.py) loads the engine's own assets
    # by their project paths, as it does on desktop.
    for relative in classic_assets(project):
        copy_source(relative, relative)
    # The player start's sign: hidden in a played game, but Classic sizes
    # every model row for culling before hiding any (classic_view.play_hidden).
    import zipfile
    archive = project / EDITOR_ARCHIVE
    sources[EDITOR_ARCHIVE] = hashlib.sha256(archive.read_bytes()).hexdigest()
    with zipfile.ZipFile(archive) as editor_assets:
        for member in EDITOR_MODELS:
            destination = (private / member).resolve()
            if not destination.is_relative_to(private):
                raise ValueError('Runtime staging path escapes its destination')
            destination.parent.mkdir(parents=True, exist_ok=True)
            destination.write_bytes(editor_assets.read(member))
    for source, digest in sources.items():
        if hashlib.sha256((project / source).read_bytes()).hexdigest() != digest:
            raise RuntimeError(f'Project source changed during staging: {source}')
    player_sources = player_source_hashes(project)
    for source, digest in player_sources.items():
        staged = private / source
        if not staged.is_file() or hashlib.sha256(staged.read_bytes()).hexdigest() != digest:
            raise RuntimeError(f'Private player source does not match the checkout: {source}')
    # The claim the receipt makes: what is staged is what the desktop runs.
    for source, digest in sources.items():
        target = (f'engine/{RUNTIME_MODULES[Path(source).stem]}.py'
                  if source.startswith('editor/') else source)
        staged = private / target
        if (source.startswith(('engine/', 'editor/'))
                and hashlib.sha256(staged.read_bytes()).hexdigest() != digest):
            raise RuntimeError(f"Android's engine differs from the desktop's: {target}")
    receipt = {'desktop_sources_unchanged': True, 'same_engine': True,
               'source_sha256': sources,
               'player_source_sha256': player_sources}
    (private / 'player').mkdir(exist_ok=True)
    (private / 'player/runtime-build.json').write_text(json.dumps(receipt, indent=2) + '\n')
    return receipt


def stage_tree(destination, project=None):
    """Stage the same source tree for isolated host tests, without Buildozer."""
    project = Path(project or Path(__file__).resolve().parents[2]).resolve()
    destination = Path(destination).resolve()
    if destination.exists():
        raise FileExistsError(f'Choose an empty staging destination: {destination}')
    destination.mkdir(parents=True)
    for name in ('engine', 'plugins', 'player', 'maps'):
        shutil.copytree(project / name, destination / name,
                        ignore=shutil.ignore_patterns('.buildozer', 'bin', '__pycache__',
                                                     '*.pyc', '.git', 'p4a-recipes'))
    shutil.copy2(project / 'python_runtime.py', destination / 'python_runtime.py')
    return prepare_runtime(destination, project)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('destination')
    args = parser.parse_args(argv)
    receipt = stage_tree(args.destination)
    print(f'Staged the desktop engine for Android, unmodified; '
          f'{len(receipt["source_sha256"])} source hashes recorded.')


if __name__ == '__main__':
    main()
