"""Build ``assets/models_office.fiopak``: the office and computer-room models.

One user pack (engine.asset_archives reads it in place) for the office
furniture, chairs and computer equipment:

* furniture: the retro office desk, swivel chair, filing cabinet, the two
  dining chairs, the dining table and the rubber plant;
* computers: the retro CRT monitor and keyboard, the flat-panel monitor and
  the information kiosk (all three carry a GUI ``screen`` material), the two
  tape mainframes and three tape reels, and the IBM System/360-era equipment
  under ``assets/models/ibm360/`` (the IBM 1052 printer-keyboard among them;
  the others were unpacked once from the uploaded
  ``tools/ibm360_system360_source.zip``; it lives only in the pack now).

Every member is stored at its project path (``assets/models/...``), so a
map that names ``assets/models/Retro_Office_Desk.obj`` finds it in the pack
just as it found the loose file.

The pack is the source of truth: running the tool starts from the pack as it
is, lays over it the members of the packs it replaced
(``models_furniture.fiopak``, ``models_reel2reel.fiopak``) and the loose
office models in ``assets/models/`` when any are still there, and writes the
result deterministically. A loose file therefore updates its member; delete
the loose copy afterwards (``--remove-sources`` does that, and removes the
replaced packs).

    python tools/make_office_pack.py [--remove-sources]

tools/make_gui_screen_models.py writes the flat-panel monitor into the pack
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
)

#: Loose IBM System/360-era models (relative to assets/models) and where in
#: the pack they go, beside the others in ibm360/.
LOOSE_IBM = (
    'IBM_1052_IO_Printer_Keyboard.obj', 'IBM_1052_IO_Printer_Keyboard.mtl',
    'IBM_1052_IO_Printer_Keyboard_README.md',
)

#: Where the IBM System/360-era models sit in the pack.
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


def current():
    """``{project path: bytes}`` of the pack as it is on disk."""
    return _read_pack(PACK)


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
    """Replace or add members (``{project path: bytes}``) in the pack."""
    data = current()
    data.update(changes)
    write(data)


def build(remove_sources=False):
    data = current()
    for name in REPLACED_PACKS:
        data.update(_read_pack(os.path.join(ASSETS, name)))
    loose = [os.path.join(ASSETS, 'models', name) for name in LOOSE]
    for name, path in zip(LOOSE, loose):
        if os.path.isfile(path):
            with open(path, 'rb') as handle:
                data[member(name)] = handle.read()
    loose_ibm = [os.path.join(ASSETS, 'models', name) for name in LOOSE_IBM]
    for name, path in zip(LOOSE_IBM, loose_ibm):
        if os.path.isfile(path):
            with open(path, 'rb') as handle:
                data[member('ibm360/' + name)] = handle.read()
    loose += loose_ibm
    missing = [member(name) for name in LOOSE if member(name) not in data]
    missing += [member('ibm360/' + name) for name in LOOSE_IBM
                if member('ibm360/' + name) not in data]
    if missing:
        raise SystemExit('missing: ' + ', '.join(missing))
    write(data)
    print(f'{PACK}: {len(data)} files')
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
