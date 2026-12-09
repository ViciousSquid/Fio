"""Build the shipped model packs: ``assets/models_office.fiopak`` and
``assets/models_IBM360.fiopak``.

User packs (engine.asset_archives reads them in place):

* ``models_office.fiopak``, the office furniture, chairs and computer
  equipment: the retro office desk, swivel chair, filing cabinet, the two
  dining chairs, the dining table and the rubber plant; the retro CRT monitor
  and keyboard, the flat-panel monitor and the information kiosk (all three
  carry a GUI ``screen`` material), the IBM 1052 printer-keyboard (and its
  desktop version, tools/make_ibm1052_desktop.py), and the
  two tape mainframes and three tape reels;
* ``models_IBM360.fiopak``, the IBM System/360-era machines under
  ``assets/models/ibm360/`` (unpacked once from the uploaded
  ``tools/ibm360_system360_source.zip``, which lives only in the pack now;
  tools/make_ibm360_models.py rewrote the two that arrived damaged).

Every member is stored at its project path (``assets/models/...``), so a
map that names ``assets/models/Retro_Office_Desk.obj`` finds it in the pack
just as it found the loose file.

The packs are the source of truth: running the tool starts from them as they
are, lays over them the members of the packs they replaced
(``models_furniture.fiopak``, ``models_reel2reel.fiopak``) and the loose
office models in ``assets/models/`` when any are still there, sorts every
member into its pack, and writes both deterministically. A loose file
therefore updates its member; delete the loose copy afterwards
(``--remove-sources`` does that, and removes the replaced packs).

    python tools/make_office_pack.py [--remove-sources]

tools/make_gui_screen_models.py writes the flat-panel monitor into the
office pack, and tools/make_ibm360_models.py its models into the IBM pack,
with :func:`update`.
"""

from __future__ import annotations

import argparse
import os
import sys
import zipfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
ASSETS = os.path.join(ROOT, 'assets')
PACK_NAME = 'models_office.fiopak'
PACK = os.path.join(ASSETS, PACK_NAME)
IBM_PACK_NAME = 'models_IBM360.fiopak'
IBM_PACK = os.path.join(ASSETS, IBM_PACK_NAME)

#: The packs whose members moved into this one.
REPLACED_PACKS = ('models_furniture.fiopak', 'models_reel2reel.fiopak')

#: The loose files (relative to assets/models) that belong in the pack.
LOOSE = (
    'Retro_Office_Desk.obj', 'Retro_Office_Desk.mtl', 'Retro_Office_Desk_README.md',
    'Retro_Office_Desk_Walnut.ppm', 'Retro_Office_Desk_Walnut.mat.json',
    'Retro_Office_Desk_Walnut_m.webp', 'Retro_Office_Desk_Walnut_n.webp',
    'Retro_Chocolate_Swivel_Chair.obj', 'Retro_Chocolate_Swivel_Chair.mtl',
    'Retro_Office_Filing_Cabinet.obj', 'Retro_Office_Filing_Cabinet.mtl',
    'Retro_CRT_Monitor.obj', 'Retro_CRT_Monitor.mtl',
    'Retro_CRT_Keyboard.obj', 'Retro_CRT_Keyboard.mtl',
    'Flat_Panel_Monitor.obj', 'Flat_Panel_Monitor.mtl',
    'Info_Kiosk.obj', 'Info_Kiosk.mtl',
    'IBM_1052_IO_Printer_Keyboard.obj', 'IBM_1052_IO_Printer_Keyboard.mtl',
    'IBM_1052_IO_Printer_Keyboard_README.md',
)

#: Where the IBM System/360-era models sit: every member under it is in the
#: IBM pack, every other in the office pack.
IBM_FOLDER = 'assets/models/ibm360/'

_DATE = (1980, 1, 1, 0, 0, 0)


def member(name):
    """The project path of a model file named relative to assets/models."""
    return 'assets/models/' + name.replace('\\', '/')


def _project_path(name):
    """A pack member's project path: ``models/x`` and ``assets/models/x``
    both mean ``assets/models/x`` (engine.asset_archives reads them alike)."""
    name = name.replace('\\', '/')
    return name if name.startswith('assets/') else 'assets/' + name


def _read_pack(path):
    if not os.path.exists(path):
        return {}
    with zipfile.ZipFile(path) as pack:
        return {_project_path(info.filename): pack.read(info)
                for info in pack.infolist() if not info.is_dir()}


def current(path=PACK):
    """``{project path: bytes}`` of a pack as it is on disk."""
    return _read_pack(path)


def pack_for(name):
    """The pack the member *name* (a project path) belongs in."""
    return IBM_PACK if name.startswith(IBM_FOLDER) else PACK


def write(data, path=PACK):
    """Write *data* (``{project path: bytes}``) to the pack, sorted, with a
    fixed timestamp so the same contents give the same bytes."""
    temporary = path + '.tmp'
    with zipfile.ZipFile(temporary, 'w', zipfile.ZIP_DEFLATED, compresslevel=9) as pack:
        for name in sorted(data):
            info = zipfile.ZipInfo(name, date_time=_DATE)
            info.external_attr = 0o644 << 16
            info.compress_type = zipfile.ZIP_DEFLATED
            pack.writestr(info, data[name])
    with zipfile.ZipFile(temporary) as pack:
        for name, payload in data.items():
            if pack.read(name) != payload:
                raise RuntimeError(f'{name}: read back differs')
    os.replace(temporary, path)


def update(changes):
    """Replace or add members (``{project path: bytes}``), each in its pack."""
    for path in sorted({pack_for(name) for name in changes}):
        data = current(path)
        data.update({name: payload for name, payload in changes.items()
                     if pack_for(name) == path})
        write(data, path)


def build(remove_sources=False):
    found = {}
    for path in (PACK, IBM_PACK) + tuple(os.path.join(ASSETS, name) for name in REPLACED_PACKS):
        found.update(_read_pack(path))
    # The 1052 printer-keyboard was once packed with the System/360 machines;
    # as a keyboard it belongs with the office models, at its own path.
    for name in [n for n in found if n.startswith(IBM_FOLDER + 'IBM_1052_')]:
        found[member(name[len(IBM_FOLDER):])] = found.pop(name)
    loose = [os.path.join(ASSETS, 'models', name) for name in LOOSE]
    for name, path in zip(LOOSE, loose):
        if os.path.isfile(path):
            with open(path, 'rb') as handle:
                found[member(name)] = handle.read()
    missing = [member(name) for name in LOOSE if member(name) not in found]
    if missing:
        raise SystemExit('missing: ' + ', '.join(missing))
    for path in (PACK, IBM_PACK):
        data = {name: payload for name, payload in found.items() if pack_for(name) == path}
        write(data, path)
        print(f'{path}: {len(data)} files')
    if remove_sources:
        for path in loose + [os.path.join(ASSETS, name) for name in REPLACED_PACKS]:
            if os.path.isfile(path):
                os.remove(path)
                print('removed', os.path.relpath(path, ROOT))


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument('--remove-sources', action='store_true',
                        help='delete the loose files and replaced packs once packed')
    build(parser.parse_args().remove_sources)
