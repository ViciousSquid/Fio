"""Build the shipped model packs: ``assets/models_office.fiopak`` and
``assets/models_IBM360.fiopak``.

User packs (engine.asset_archives reads them in place):

* ``models_office.fiopak``, the office furniture, chairs and computer
  equipment: the retro office desk, swivel chair, filing cabinet, the two
  dining chairs and the dining table; the retro CRT monitor
  and keyboard, the flat-panel monitor and the information kiosk (all three
  carry a GUI ``screen`` material), the IBM 1052 printer-keyboard (and its
  desktop version, tools/make_ibm1052_desktop.py), and the
  two tape mainframes and three tape reels;
* ``models_plants.fiopak``, every plant, under ``assets/models/plants/``:
  the rubber plant and the late-1970s plants and planters
  (tools/make_70s_plants.py writes those with :func:`update`);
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
PLANTS_PACK_NAME = 'models_plants.fiopak'
PLANTS_PACK = os.path.join(ASSETS, PLANTS_PACK_NAME)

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
#: Where every plant sits: each member under it is in the plants pack
#: (tools/make_70s_plants.py writes most of them).
PLANTS_FOLDER = 'assets/models/plants/'
#: Plants that once sat in the office pack at the top of assets/models.
MOVED_PLANTS = ('Retro_Rubber_Plant.obj', 'Retro_Rubber_Plant.mtl')

_DATE = (1980, 1, 1, 0, 0, 0)

#: A model modelled in centimetres, at Fio's scale: the player is 100 units
#: tall, 1.8 m, so a centimetre is 100 / 180 of a unit.
CM = 0.5556

#: Each model's scale to the player, by file name: written into the model
#: (``# fio:scale=`` in an OBJ, ``asset.extras.fio_scale`` in a GLB), which
#: the loaders apply, so the file keeps the coordinates it was modelled in.
#:
#: The furniture was modelled in centimetres, near enough; each is set so it
#: sits right beside a 100-unit player and fits what it goes with: the swivel
#: chair slides under the desk between its pedestals (arms 30.2 wide and 37
#: high into a knee space 31.4 by 41), a dining chair's seat (28.6) under the
#: dining table's apron (30.4). The info kiosk and the rubber plant were made
#: at the player's height (100) and keep it.
#:
#: The System/360 machines are generic recreations: each is sized to the
#: real unit it stands for (approximate, from period dimensions and
#: photographs with people beside them): a tape unit with its control box
#: 168 cm tall, about a person's height; a CPU frame 152; the big lamp-panel
#: console 183 (its panel stands above head height); a control unit 152; a
#: 1403 printer 127; a card reader 122; a 2311 disk drive 97. The
#: reel-to-reel machines are tape units too (168 cm), and their reels, and
#: the rack of reels, take the same factor so the reels stay on their hubs.
TAPE = 0.464
SCALES = {
    'Retro_Office_Desk.obj': 0.57,
    'Retro_Chocolate_Swivel_Chair.obj': 0.52,
    'Retro_Office_Filing_Cabinet.obj': CM,
    'Retro_Dining_Chair_Cream.obj': 0.68,
    'Retro_Dining_Chair_Orange.obj': 0.68,
    'Retro_Simple_Dining_Table.obj': 0.95,
    'Retro_Rubber_Plant.obj': 1.0,
    'Retro_CRT_Monitor.obj': CM,
    'Retro_CRT_Keyboard.obj': CM,
    'Flat_Panel_Monitor.obj': CM,
    'IBM_1052_IO_Printer_Keyboard.obj': CM,
    'IBM_1052_Desktop.obj': CM,
    'ibm360_magnetic_tape_drive.obj': 0.648,
    'ibm360_mainframe_cabinet.obj': 0.571,
    'ibm360_control_console.obj': CM,
    'ibm360_peripheral_control_cabinet.obj': CM,
    'ibm360_line_printer.obj': 0.716,
    'ibm360_card_reader.obj': CM,
    'ibm360_disk_storage_unit.obj': 0.442,
    'ibm360_operator_console.obj': CM,
    'tape_reel_rack.obj': TAPE,
    'reel_mainframe_tall.glb': TAPE,
    'reel_mainframe_wide.glb': TAPE,
    'tape_reel_blue.glb': TAPE,
    'tape_reel_cream.glb': TAPE,
    'tape_reel_orange.glb': TAPE,
}


def scale_for(name):
    """The scale of the model *name* (a file or project path), or None."""
    name = name.replace('\\', '/')
    base = name.rsplit('/', 1)[-1]
    if base in SCALES:
        return SCALES[base]
    if base.startswith('ibm360_') and base.endswith('.obj'):
        return CM                               # a System/360 machine not listed
    return None


def scale_line(name):
    """The ``# fio:scale=`` line for the OBJ *name*, or None."""
    factor = scale_for(name)
    return None if factor is None else '# fio:scale=%g' % factor


def _obj_tagged(text, line):
    lines = text.split('\n')
    tagged = [i for i, l in enumerate(lines)
              if l.strip().lower().replace(' ', '').startswith('#fio:scale=')]
    if tagged:
        # A scale changed in SCALES replaces the one written before.
        lines[tagged[0]] = line
        return '\n'.join(lines)
    at = 0
    while at < len(lines) and lines[at].startswith('#'):
        at += 1
    return '\n'.join(lines[:at] + [line] + lines[at:])


def _glb_tagged(data, factor):
    import json
    import struct
    length = struct.unpack('<I', data[12:16])[0]
    document = json.loads(data[20:20 + length])
    extras = document.setdefault('asset', {}).setdefault('extras', {})
    if extras.get('fio_scale') == factor:
        return data
    extras['fio_scale'] = factor
    chunk = json.dumps(document, separators=(',', ':')).encode('utf-8')
    chunk += b' ' * (-len(chunk) % 4)
    rest = data[20 + length:]
    total = 12 + 8 + len(chunk) + len(rest)
    return (data[:4] + struct.pack('<II', struct.unpack('<I', data[4:8])[0], total)
            + struct.pack('<I', len(chunk)) + b'JSON' + chunk + rest)


def tagged(name, payload):
    """*payload* (the member *name*) carrying its scale: unchanged when it
    has none or carries it already."""
    factor = scale_for(name)
    if factor is None:
        return payload
    if name.endswith('.obj'):
        return _obj_tagged(payload.decode('utf-8'), scale_line(name)).encode('utf-8')
    if name.endswith('.glb'):
        return _glb_tagged(payload, factor)
    return payload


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
    if name.startswith(IBM_FOLDER):
        return IBM_PACK
    if name.startswith(PLANTS_FOLDER):
        return PLANTS_PACK
    return PACK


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
        data.update({name: tagged(name, payload) for name, payload in changes.items()
                     if pack_for(name) == path})
        write(data, path)


def build(remove_sources=False):
    found = {}
    for path in (PACK, IBM_PACK, PLANTS_PACK) + tuple(os.path.join(ASSETS, name) for name in REPLACED_PACKS):
        found.update(_read_pack(path))
    # The rubber plant moved to the plants pack, beside the other plants.
    for name in MOVED_PLANTS:
        if member(name) in found:
            found[PLANTS_FOLDER + name] = found.pop(member(name))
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
    for path in (PACK, IBM_PACK, PLANTS_PACK):
        data = {name: tagged(name, payload) for name, payload in found.items()
                if pack_for(name) == path}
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
