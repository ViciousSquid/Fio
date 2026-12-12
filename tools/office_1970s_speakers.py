"""The 1970s office's sound: Speaker things placed from the generated map.

    import office_1970s_speakers; office_1970s_speakers.add(data)

``add(data)`` takes the map dict tools/make_office_1970s.py builds and
appends speakers (and the trigger brushes that start and stop them) placed
from the map's own rooms (the ``<Room>_Floor`` / ``<Room>_Ceiling``
brushes) and named things (model paths), so it follows the layout whatever
it is. It also adds the speakers you can see: ceiling PA grilles in the
corridors and the atrium, and a pair of teak hi-fi speakers in the lounge.

The building is deserted, and the mood is calm: only the building's own
soft sounds (tools/make_70s_sounds.py, assets/sounds_1970s.fiopak), every
one a low, steady loop -- no people, no sudden one-shots.

Why triggers: every looping Speaker holds a mixer channel for as long as
it plays, wherever the listener is, and the editor's mixer has eight
(pygame's default; engine/view_audio.py). So no loop plays on start: each
has its own ``Multiple`` trigger brush, the box round everything within its
radius (and a margin for the trigger poll), on its own storey;
``OnStartTouch`` plays it and ``OnEndTouch`` stops it. A loop therefore
starts and stops only where its gain is zero, with no audible cut, and only
the loops near the listener hold channels. ``add`` measures how many loops
can sound at once anywhere on the floors and drops the least important
until that is at most MAX_CONCURRENT; MAX_SPEAKERS caps the total.
"""

import math
import uuid

SOUND = 'assets/sounds/1970s/%s.wav'
PLANT_ROOM_SOUND = 'assets/sounds/engine-room.wav'
PA_MODEL = 'assets/models/1970s/sounds/PA_Ceiling_Speaker_70s.obj'
HIFI_MODEL = 'assets/models/1970s/sounds/HiFi_Speaker_70s.obj'
PREFIX = 'Sounds/'

#: Most looping speakers placed in the map.
MAX_SPEAKERS = 110
#: Most loops whose triggers may overlap at any spot: the editor mixer's
#: eight channels, less two for the game's own sounds (doors, shots).
MAX_CONCURRENT = 6
#: Seconds between a trigger's polls, and the margin round a speaker's
#: radius that covers how far the player walks in one.
POLL = 0.5
MARGIN = 96.0
#: How far a storey's triggers reach past its floor and ceiling.
STOREY_PAD = 32.0

#: Kind: (sound file, radius, volume, priority -- higher is kept first).
KINDS = {
    'plant': (PLANT_ROOM_SOUND, 520.0, 0.22, 9),
    'radio': (SOUND % 'radio_easy', 240.0, 0.22, 9),
    'city': (SOUND % 'city_distant', 560.0, 0.24, 8),
    'rain': (SOUND % 'rain_on_glass', 420.0, 0.16, 8),
    'machine': (SOUND % 'hall_machine_whir', 320.0, 0.17, 8),
    'reel': (SOUND % 'reel_to_reel', 260.0, 0.18, 7),
    'lift': (SOUND % 'lift_hum', 240.0, 0.16, 6),
    'vending': (SOUND % 'vending_hum', 200.0, 0.2, 6),
    'cooler': (SOUND % 'water_cooler', 170.0, 0.28, 5),
    'clock': (SOUND % 'clock_tick', 140.0, 0.16, 5),
    'aircon': (SOUND % 'aircon_whoosh', 300.0, 0.12, 4),
    'hum': (SOUND % 'fluorescent_hum', 240.0, 0.08, 3),
    'rustle': (SOUND % 'paper_rustle', 130.0, 0.12, 2),
}

#: Kind: (least distance between two, most of them) -- a sparse grid, not
#: one per lamp or per clock.
SPREAD = {
    'hum': (480.0, 48), 'clock': (700.0, 14), 'cooler': (600.0, 8), 'aircon': (600.0, 12),
    'rustle': (700.0, 6), 'vending': (160.0, 6), 'radio': (400.0, 2), 'reel': (300.0, 8),
    'machine': (400.0, 10), 'lift': (400.0, 4), 'plant': (400.0, 2), 'city': (300.0, 2),
    'rain': (300.0, 3),
}

# Model file names (the part after the last '/'; '.obj' dropped) for each use.
LIT_TUBES = ('Fluorescent_Wrap_70s', 'Troffer_70s', 'Panel_Light_70s', 'Panel_Light_70s_Long')
VENTS = ('Louvre_Vent_70s', 'Vent_Unit_70s', 'Duct_Run_70s')
PAPER = ('Paper_Reams', 'Spoiled_Copies', 'In_Tray_70s', 'Fanfold_Stack_70s', 'Magazine_Pile')
CLOCKS = ('Wall_Clock_70s',)
COOLERS = ('Water_Cooler_70s',)
HUMMERS = ('Vending_Machine', 'Cigarette_Machine', 'Fridge_70s')
RADIOS = ('Radio_70s',)
TAPE = ('Tape_Drive_70s', 'ibm360_magnetic_tape_drive')
TAPE_WORDS = ('reel', 'tape')
MACHINES = ('Computer_Cabinet_70s', 'Monitor_Bank_70s', 'ibm360_mainframe_cabinet',
            'ibm360_disk_storage_unit', 'ibm360_control_console', 'ibm360_peripheral_control_cabinet',
            'ibm360_operator_console', 'ibm360_line_printer', 'ibm360_card_reader')
LIFTS = ('Lift_Doors_70s',)
HIFI_ANCHORS = ('Record_Rack_70s', 'Radio_70s')
#: Rooms (name words) that get ceiling PA grilles.
PA_ROOMS = ('Corridor', 'Atrium', 'Cross', 'Stub', 'Service', 'Lobby', 'Landing')
PA_SPACING = 640.0


def _id(name):
    return str(uuid.uuid5(uuid.NAMESPACE_URL, 'fio/Office_1970s/' + name))


def _stem(thing):
    path = (thing.get('properties') or {}).get('model_path') or ''
    stem = path.rsplit('/', 1)[-1]
    return stem[:-4] if stem.lower().endswith('.obj') else stem


def _matches(stem, names):
    """*stem* is one of *names*, or one of them with a variant suffix
    (``Wall_Clock_70s_T3``), but not an ``_Off`` tube or a fallen clock."""
    if stem.endswith('_Off') or 'Fallen' in stem:
        return False
    return any(stem == n or stem.startswith(n + '_') for n in names)


# ---------------------------------------------------------------- rooms

class Room:
    def __init__(self, name, floor, ceiling):
        (x, y, z), (w, h, d) = floor['pos'], floor['size']
        self.name = name
        self.x0, self.x1 = x - w / 2.0, x + w / 2.0
        self.z0, self.z1 = z - d / 2.0, z + d / 2.0
        self.floor = y + h / 2.0
        if ceiling is not None:
            self.ceiling = ceiling['pos'][1] - ceiling['size'][1] / 2.0
        else:
            self.ceiling = self.floor + 200.0
        self.ceiling = max(self.ceiling, self.floor + 96.0)

    def holds(self, x, y, z, slack=0.0):
        return (self.x0 - slack <= x <= self.x1 + slack and self.z0 - slack <= z <= self.z1 + slack
                and self.floor - 24.0 <= y <= self.ceiling + 24.0)

    @property
    def area(self):
        return (self.x1 - self.x0) * (self.z1 - self.z0)

    @property
    def short(self):
        return self.name.rsplit('/', 1)[-1]


def rooms(data):
    brushes = {b.get('name'): b for b in data.get('brushes') or () if isinstance(b, dict) and b.get('name')}
    out = []
    for name, b in brushes.items():
        if name.endswith('_Floor') and b.get('pos') and b.get('size') and not b.get('is_trigger'):
            base = name[:-len('_Floor')]
            out.append(Room(base, b, brushes.get(base + '_Ceiling')))
    return out


def room_at(all_rooms, x, y, z):
    """The smallest room holding (x, y, z), or None."""
    best = None
    for r in all_rooms:
        if r.holds(x, y, z) and (best is None or r.area < best.area):
            best = r
    return best


# ---------------------------------------------------------------- placing

class Plan:
    """The speakers to add: ``(kind, name, pos, room)``."""

    def __init__(self, all_rooms):
        self.rooms = all_rooms
        self.items = []
        self.names = set()

    def add(self, kind, label, pos, room=None, **extra):
        x, y, z = pos
        room = room or room_at(self.rooms, x, y, z)
        base = PREFIX + (room.short + '_' if room else '') + label
        name, k = base, 1
        while name in self.names:
            k += 1
            name = '%s_%d' % (base, k)
        self.names.add(name)
        self.items.append(dict(kind=kind, name=name, pos=[round(x, 1), round(y, 1), round(z, 1)],
                               room=room, **extra))


def clusters(things, cell):
    """Things grouped by a *cell*-sized grid square (per room): each group's
    centroid, one per occupied square, in a stable order."""
    groups = {}
    for t, room in things:
        x, y, z = t['pos']
        key = (room.name if room else '', int(math.floor(x / cell)), int(math.floor(z / cell)))
        groups.setdefault(key, []).append(t)
    out = []
    for key in sorted(groups):
        g = groups[key]
        out.append(([sum(t['pos'][i] for t in g) / len(g) for i in range(3)], g))
    return out


def _thinned(points, spacing):
    """*points* ``(pos, payload)`` with none closer than *spacing* to one kept."""
    kept = []
    for p, payload in points:
        if all(math.dist(p, q) >= spacing for q, _ in kept):
            kept.append((p, payload))
    return kept


def plan_sounds(data, all_rooms):
    plan = Plan(all_rooms)
    things = [t for t in data.get('things') or () if isinstance(t, dict) and t.get('pos')]
    by_use = {}
    for t in things:
        stem = _stem(t)
        if not stem:
            continue
        room = room_at(all_rooms, *t['pos'])
        for use, names in (('tube', LIT_TUBES), ('vent', VENTS), ('paper', PAPER), ('clock', CLOCKS),
                           ('cooler', COOLERS), ('hummer', HUMMERS), ('radio', RADIOS),
                           ('machine', MACHINES), ('lift', LIFTS)):
            if _matches(stem, names) or (use == 'hummer' and any(n in stem for n in names)):
                by_use.setdefault(use, []).append((t, room))
        low = stem.lower()
        if _matches(stem, TAPE) or any(w in low for w in TAPE_WORDS):
            by_use.setdefault('tape', []).append((t, room))

    # A soft hum under the lit fluorescent tubes: one per grid square, in
    # rooms with more than one tube lit.
    tubes = [(t, r) for t, r in by_use.get('tube', ()) if r]
    lit = {}
    for _t, r in tubes:
        lit[r.name] = lit.get(r.name, 0) + 1
    for pos, group in clusters(tubes, 560.0):
        room = room_at(all_rooms, *group[0]['pos'])
        if lit.get(room.name, 0) >= 2:
            plan.add('hum', 'Tube_Hum', (pos[0], room.ceiling - 24.0, pos[2]), room)
    # Air through the vents, sparser; and papers stirring in the draught.
    vents = clusters(by_use.get('vent', ()), 900.0)
    for pos, group in vents:
        plan.add('aircon', 'Air', (pos[0], pos[1], pos[2]))
    papers = by_use.get('paper', ())
    rustles = []
    for pos, group in vents:
        near = [t for t, _ in papers if math.dist(t['pos'], pos) < 260.0]
        if near:
            p = min(near, key=lambda t: math.dist(t['pos'], pos))['pos']
            rustles.append((p, None))
    for p, _ in _thinned(rustles, 700.0)[:8]:
        plan.add('rustle', 'Paper_Rustle', (p[0], p[1] + 8.0, p[2]))
    # One ticking clock a room.
    seen = set()
    for t, room in by_use.get('clock', ()):
        key = room.name if room else id(t)
        if key not in seen:
            seen.add(key)
            x, y, z = t['pos']
            plan.add('clock', 'Clock_Tick', (x, y + 8.0, z), room)
    # Water coolers: one a room.
    seen = set()
    for t, room in by_use.get('cooler', ()):
        key = room.name if room else id(t)
        if key not in seen:
            seen.add(key)
            x, y, z = t['pos']
            plan.add('cooler', 'Water_Cooler', (x, y + 40.0, z), room)
    # Vending and cigarette machines, fridges.
    for p, (t, room) in _thinned([(t['pos'], (t, r)) for t, r in by_use.get('hummer', ())], 160.0):
        plan.add('vending', _stem(t).split('_70s')[0] + '_Hum', (p[0], p[1] + 30.0, p[2]), room)
    # The radios left on: the lounge's first, then the break room's.
    radios = sorted(by_use.get('radio', ()), key=lambda tr: (
        0 if tr[1] and 'Lounge' in tr[1].name else 1 if tr[1] and 'Break' in tr[1].name else 2,
        tr[0]['properties'].get('name', '')))
    for t, room in radios[:2]:
        x, y, z = t['pos']
        plan.add('radio', 'Radio', (x, y + 10.0, z), room)
    # Tape transports spooling; the halls' machines whirring.
    for pos, group in clusters(by_use.get('tape', ()), 520.0):
        plan.add('reel', 'Tape_Reels', (pos[0], pos[1] + 40.0, pos[2]))
    for pos, group in clusters(by_use.get('machine', ()), 640.0):
        plan.add('machine', 'Machine_Whir', (pos[0], pos[1] + 40.0, pos[2]))
    # Lift machinery behind the doors, one per bank of lifts.
    banks = {}
    for t, _room in by_use.get('lift', ()):
        rot = (t['properties'].get('rotation') or [0, 0, 0])[1] or 0.0
        banks.setdefault((round(float(rot)), round(t['pos'][0] / 200.0), round(t['pos'][1] / 200.0)), []).append(t)
    for key in sorted(banks):
        group = sorted(banks[key], key=lambda t: (t['pos'][2], t['pos'][0]))
        t = group[len(group) // 2]
        yaw = math.radians(float(((t['properties'].get('rotation') or [0, 0, 0])[1]) or 0.0))
        x, y, z = t['pos']
        plan.add('lift', 'Lift_Machinery', (x - 40.0 * math.sin(yaw), y + 150.0, z - 40.0 * math.cos(yaw)))
    # The plant room's machinery.
    for room in all_rooms:
        if 'Plant_Room' in room.name:
            cx, cz = (room.x0 + room.x1) / 2.0, (room.z0 + room.z1) / 2.0
            plan.add('plant', 'Machinery', (cx, room.floor + 80.0, cz), room)
    # The city and the rain through the atrium's glass front.
    glass = [b for b in data.get('brushes') or () if isinstance(b, dict)
             and 'Atrium' in str(b.get('name', '')) and str(b.get('name', '')).endswith('_Glass')]
    if glass:
        atrium = next((r for r in all_rooms if r.short == 'Atrium'), None)
        cx = sum(b['pos'][0] for b in glass) / len(glass)
        cz = sum(b['pos'][2] for b in glass) / len(glass)
        xs = [b['pos'][0] for b in glass]
        inward = 1.0 if atrium is None or (atrium.z0 + atrium.z1) / 2.0 >= cz else -1.0
        y = (atrium.floor + 96.0) if atrium else glass[0]['pos'][1]
        span = (max(xs) - min(xs)) / 2.0
        plan.add('city', 'City_Through_Glass', (cx, y, cz + inward * 60.0), atrium)
        for i, dx in enumerate((-span, span) if span > 200 else (0.0,)):
            plan.add('rain', 'Rain_On_Glass', (cx + dx, y + 40.0, cz + inward * 24.0), atrium)
    return plan


# ---------------------------------------------------------------- building

def _trigger_box(item):
    """The trigger box of a speaker: everything within its radius (and the
    margin), kept to its own storey."""
    sound, radius, _volume, _p = KINDS[item['kind']]
    reach = radius + MARGIN
    x, y, z = item['pos']
    room = item['room']
    lo = [x - reach, y - reach, z - reach]
    hi = [x + reach, y + reach, z + reach]
    if room is not None:
        lo[1] = max(lo[1], room.floor - STOREY_PAD)
        hi[1] = min(hi[1], room.ceiling + STOREY_PAD)
        if hi[1] - lo[1] < 64.0:
            lo[1], hi[1] = room.floor - STOREY_PAD, room.ceiling + STOREY_PAD
    return lo, hi


def _concurrency(boxes, all_rooms, step=96.0):
    """``(max, mean, where)``: how many boxes overlap at listener spots on a
    *step* grid over every room's floor (feet and eye height)."""
    best, total, count, where = 0, 0, 0, None
    for room in all_rooms:
        nx = max(1, int((room.x1 - room.x0) // step))
        nz = max(1, int((room.z1 - room.z0) // step))
        for i in range(nx):
            for j in range(nz):
                x = room.x0 + (i + 0.5) * (room.x1 - room.x0) / nx
                z = room.z0 + (j + 0.5) * (room.z1 - room.z0) / nz
                for y in (room.floor + 8.0, room.floor + 64.0):
                    n = [k for k, (lo, hi) in enumerate(boxes)
                         if lo[0] <= x <= hi[0] and lo[1] <= y <= hi[1] and lo[2] <= z <= hi[2]]
                    total += len(n)
                    count += 1
                    if len(n) > best:
                        best, where = len(n), ((x, y, z), n)
    return best, (total / count if count else 0.0), where


def _fit(items, all_rooms, most_at_once=MAX_CONCURRENT):
    """Drop the least important speakers until at most MAX_SPEAKERS remain
    and no spot hears more than *most_at_once*."""
    spread = []
    for kind in KINDS:
        gap, most = SPREAD[kind]
        mine = [(it['pos'], it) for it in items if it['kind'] == kind]
        spread += [it for _p, it in _thinned(mine, gap)[:most]]
    items = sorted(spread, key=lambda it: -KINDS[it['kind']][3])[:MAX_SPEAKERS]
    while True:
        boxes = [_trigger_box(it) for it in items]
        best, _mean, where = _concurrency(boxes, all_rooms)
        if best <= most_at_once:
            return items
        _spot, overlapping = where
        drop = min(overlapping, key=lambda k: (KINDS[items[k]['kind']][3], -k))
        items.pop(drop)


def _speaker(item):
    sound, radius, volume, _p = KINDS[item['kind']]
    if 'sound' in item:
        sound = item['sound']
    return {'type': 'speaker', 'pos': item['pos'],
            'properties': {'type': 'speaker', 'io_enabled': True, 'name': item['name'],
                           'id': _id(item['name']), 'sound_file': sound, 'radius': radius,
                           'global': False, 'show_radius': False, 'volume': volume, 'looping': True,
                           'play_on_start': False, 'state': 'off', 'hidden': False, 'disabled': False},
            'io_connections': []}


def _trigger(item, speaker):
    lo, hi = _trigger_box(item)
    name = item['name'] + '_Zone'
    target, target_id = speaker['properties']['name'], speaker['properties']['id']
    textures = {f: 'tools/trigger.jpg' for f in ('north', 'south', 'east', 'west', 'top', 'down')}

    def link(output, input_name):
        return {'output': output, 'target': target, 'input': input_name, 'parameter': '',
                'delay': 0.0, 'fire_once': False, 'target_id': target_id}

    return {'name': name, 'id': _id(name),
            'pos': [round((lo[i] + hi[i]) / 2.0, 1) for i in range(3)],
            'size': [round(hi[i] - lo[i], 1) for i in range(3)],
            'textures': textures, 'is_trigger': True, 'trigger_type': 'Multiple',
            'trigger_activation': 'touch', 'trigger_filters': ['player'], 'trigger_poll_interval': POLL, 'lock': True,
            'io_connections': [link('OnStartTouch', 'PlaySound'), link('OnEndTouch', 'StopSound')]}


def _prop(name, model, pos, yaw, collide=True):
    return {'type': 'prop', 'pos': [round(v, 1) for v in pos],
            'properties': {'render_mode': 'model', 'rotation': [0, round(yaw, 1), 0], 'model_path': model,
                           'type': 'prop', 'io_enabled': True, 'name': name, 'id': _id(name),
                           'sprite_path': 'assets/sprites/pickup.png', 'sprite_size': [32.0, 32.0],
                           'collision_size': [0.0, 0.0, 0.0], 'no_collision': not collide,
                           'collision_shape': 'aabb', 'disabled': False, 'scale': [1, 1, 1],
                           'rotate_enabled': False, 'rotate_mode': 'continuous', 'rotate_axis': 'auto',
                           'rotate_speed': 90.0, 'rotate_angle': 90.0, 'rotate_ease': 0.6,
                           'rotate_autostart': False},
            'io_connections': []}


def _clear(points, p, gap):
    return all(abs(p[0] - q[0]) >= gap or abs(p[2] - q[2]) >= gap for q in points)


def _hifi_pair(anchor, room, things):
    """Two clear floor spots either side of *anchor* (along its own width),
    or both on one side where a wall or furniture is in the way; None if
    there are not two."""
    yaw = float(((anchor['properties'].get('rotation') or [0, 0, 0])[1]) or 0.0)
    a = math.radians(yaw)
    x, _y, z = anchor['pos']
    taken = [u['pos'] for u in things if u is not anchor and abs(u['pos'][1] - room.floor) < 60.0
             and room.holds(u['pos'][0], u['pos'][1], u['pos'][2], 8.0)]

    def spots(side):
        for off in range(24, 130, 12):
            dx = side * off
            px, pz = x + dx * math.cos(a), z - dx * math.sin(a)
            if (room.x0 + 14 <= px <= room.x1 - 14 and room.z0 + 14 <= pz <= room.z1 - 14
                    and _clear(taken, (px, 0, pz), 18.0)):
                yield px, pz

    left, right = list(spots(-1.0)), list(spots(1.0))
    if left and right:
        return left[0], right[0]
    one = left or right
    for p in one[1:]:
        if math.dist(p, one[0]) >= 32.0:
            return one[0], p
    return None


def visible_speakers(data, all_rooms):
    """Ceiling PA grilles along the corridors and the atrium, and a pair of
    teak hi-fi speakers by the lounge's records or radio."""
    things = [t for t in data.get('things') or () if isinstance(t, dict) and t.get('pos')]
    out = []
    ceiling_things = [t['pos'] for t in things if t['pos'][1] > 120.0]
    for room in sorted(all_rooms, key=lambda r: r.name):
        if not any(w in room.short for w in PA_ROOMS):
            continue
        along_x = (room.x1 - room.x0) >= (room.z1 - room.z0)
        a0, a1 = (room.x0, room.x1) if along_x else (room.z0, room.z1)
        mid = (room.z0 + room.z1) / 2.0 if along_x else (room.x0 + room.x1) / 2.0
        n = max(1, int((a1 - a0) // PA_SPACING))
        near = [p for p in ceiling_things if abs(p[1] - room.ceiling) < 24.0 and room.holds(p[0], p[1], p[2], 16.0)]
        for i in range(n):
            a = a0 + (i + 0.5) * (a1 - a0) / n
            for shift in (0.0, 24.0, -24.0, 48.0, -48.0, 72.0, -72.0):
                x, z = ((a + shift, mid) if along_x else (mid, a + shift))
                if _clear(near, (x, 0, z), 20.0):
                    name = '%sPA_%s_%d' % (PREFIX, room.short, i)
                    out.append(_prop(name, PA_MODEL, (x, room.ceiling, z), 0.0, collide=False))
                    near.append((x, room.ceiling, z))
                    break
    # The hi-fi pair: by the lounge's records or radio, else the break room's.
    anchors = []
    for t in things:
        stem = _stem(t)
        if _matches(stem, HIFI_ANCHORS):
            room = room_at(all_rooms, *t['pos'])
            if room is None:
                continue
            rank = (0 if 'Lounge' in room.name else 1 if 'Break' in room.name else 2,
                    0 if 'Record' in stem else 1)
            anchors.append((rank, t['properties'].get('name', ''), t, room))
    for _rank, _n, t, room in sorted(anchors, key=lambda a: (a[0], a[1])):
        pair = _hifi_pair(t, room, things)
        if pair:
            yaw = float(((t['properties'].get('rotation') or [0, 0, 0])[1]) or 0.0)
            for side, (px, pz) in zip(('L', 'R'), pair):
                name = '%sHiFi_%s_%s' % (PREFIX, room.short, side)
                out.append(_prop(name, HIFI_MODEL, (px, room.floor, pz), yaw))
            break
    return out


def add(data):
    """Append the office's speakers, their trigger brushes and the visible
    speakers to *data*; returns a summary dict."""
    all_rooms = rooms(data)
    things = data.setdefault('things', [])
    brushes = data.setdefault('brushes', [])
    if any(str((t.get('properties') or {}).get('name', '')).startswith(PREFIX) for t in things):
        return {'speakers': 0}                                  # already added
    # Speakers the map has already: a radio's own speaker (its knob toggles
    # it) plays the soft radio tune; any that loops from the start holds a
    # channel everywhere, so leaves one fewer for the zones.
    existing = [t for t in things if t.get('type') == 'speaker']
    for t in existing:
        props = t.setdefault('properties', {})
        if str(props.get('name', '')).endswith('Radio_Sound'):
            sound, radius, volume, _p = KINDS['radio']
            props.update(sound_file=sound, radius=radius, volume=volume, looping=True)
    always = sum(1 for t in existing if t['properties'].get('looping') and t['properties'].get('play_on_start'))
    plan = plan_sounds(data, all_rooms)
    plan.items = [it for it in plan.items if not (it['kind'] == 'radio' and any(
        math.dist(it['pos'], t['pos']) < 120.0 for t in existing))]
    items = _fit(plan.items, all_rooms, MAX_CONCURRENT - always)
    for item in sorted(items, key=lambda it: it['name']):
        sp = _speaker(item)
        things.append(sp)
        brushes.append(_trigger(item, sp))
    visible = visible_speakers(data, all_rooms)
    things.extend(visible)
    boxes = [_trigger_box(it) for it in items]
    best, mean, _where = _concurrency(boxes, all_rooms)
    kinds = {}
    for it in items:
        kinds[it['kind']] = kinds.get(it['kind'], 0) + 1
    return {'speakers': len(items), 'planned': len(plan.items), 'kinds': kinds,
            'visible': len(visible), 'always_on': always, 'max_concurrent': best + always,
            'mean_concurrent': round(mean + always, 2)}
