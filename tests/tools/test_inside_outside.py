"""tools/inside_outside.py and tools/nodraw_outside.py on small made-up maps:
a sealed room, a room with a window, and a room with a door to a terrace."""
import os
import sys

TOOLS = os.path.join(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))), 'tools')
sys.path.insert(0, TOOLS)

import inside_outside  # noqa: E402
import nodraw_outside  # noqa: E402
from engine.brush_faces import is_nodraw_texture  # noqa: E402

TEX = 'cobblestone.jpg'


def box(name, lo, hi, **extra):
    b = {'name': name, 'pos': [(lo[i] + hi[i]) / 2.0 for i in range(3)],
         'size': [hi[i] - lo[i] for i in range(3)], 'textures': {t: TEX for t in inside_outside.FACES}}
    b.update(extra)
    return b


def room(door=False, window=False):
    """A room 0..400 x 0..200 x 0..400 inside 16-thick walls. The south
    wall (z < 0) can hold a doorway or a window in its middle."""
    out = [box('Floor', (-16, -16, -16), (416, 0, 416)), box('Roof', (-16, 200, -16), (416, 216, 416)),
           box('WallW', (-16, 0, 0), (0, 200, 400)), box('WallE', (400, 0, 0), (416, 200, 400)),
           box('WallN', (-16, 0, 400), (416, 200, 416))]
    if door or window:
        bottom = 0 if door else 60
        out += [box('WallS_L', (-16, 0, -16), (150, 200, 0)), box('WallS_R', (250, 0, -16), (416, 200, 0)),
                box('WallS_Top', (150, 140, -16), (250, 200, 0))]
        if window:
            out += [box('WallS_Sill', (150, 0, -16), (250, bottom, 0)),
                    box('Pane', (150, bottom, -10), (250, 140, -6), shader='Glass')]
        if door:
            out.append(box('Door', (150, 0, -10), (250, 140, -6), is_door=True))
    else:
        out.append(box('WallS', (-16, 0, -16), (416, 200, 0)))
    return out


def faces(data, name):
    b = next(b for b in data['brushes'] if b['name'] == name)
    return {tag: is_nodraw_texture(tex) for tag, tex in b['textures'].items()}


def make(brushes):
    return {'brushes': brushes, 'things': [{'type': 'playerstart', 'pos': [200.0, 66.0, 200.0]}]}


def test_sealed_room_hides_every_outer_face():
    data = make(room())
    nodraw_outside.apply(data)
    west = faces(data, 'WallW')
    assert west['east'] is False                     # faces the room
    assert west['west'] is True                      # faces the void
    assert faces(data, 'Roof') == {'down': False, 'top': True, 'north': True, 'south': True,
                                    'east': True, 'west': True}
    assert faces(data, 'Floor')['top'] is False and faces(data, 'Floor')['down'] is True


def test_buried_face_is_left_alone_unless_asked():
    data = make(room() + [box('Skirting', (0, 0, 100), (4, 8, 300))])
    nodraw_outside.apply(data)
    assert not any(faces(data, 'Skirting').values())     # nothing of it faces the void
    nodraw_outside.apply(data, buried=True)
    skirting = faces(data, 'Skirting')
    assert skirting['east'] is False and skirting['top'] is False
    assert skirting['west'] is True                      # pressed into the wall


def test_open_map_with_no_playerstart_keeps_what_can_be_seen():
    """Light_Test's shape: a slab, a pillar and a wall in the open, and
    only a light hanging over them."""
    data = {'brushes': [box('Slab', (-736, -64, -560), (608, 64, 736)),
                        box('Pillar', (-128, 64, 0), (0, 896, 128)),
                        box('Wall', (-896, 64, -560), (-736, 896, 736))],
            'things': [{'type': 'light', 'pos': [288.0, 272.0, -48.0]}]}
    nodraw_outside.apply(data)
    assert faces(data, 'Slab')['top'] is False
    assert faces(data, 'Slab')['down'] is True
    assert not any(faces(data, 'Pillar')[t] for t in ('east', 'west', 'north', 'south'))
    assert faces(data, 'Wall')['east'] is False


def test_terrain_counts_as_ground():
    import json
    root = os.path.dirname(TOOLS)
    with open(os.path.join(root, 'maps', 'Terrain_Test_medium.json')) as handle:
        data = json.load(handle)
    space = inside_outside.classify(data)
    assert space is not None and not space.air.all()
    start = space.cell(data['things'][0]['pos'])
    assert space.air[start]
    below = (start[0], max(start[1] - 30, 0), start[2])
    assert not space.air[below]                          # under the ground


def test_pillar_through_window_stays_drawn():
    data = make(room(window=True) + [box('Pillar', (180, 0, -200), (220, 200, -160)),
                                     box('Ground', (-400, -16, -600), (800, 0, -16))])
    nodraw_outside.apply(data)
    pillar = faces(data, 'Pillar')
    assert pillar['north'] is False                  # faces the window
    assert pillar['south'] is True                   # turned away from it
    assert faces(data, 'WallS_L')['north'] is False
    assert faces(data, 'WallW')['west'] is True      # behind the window's plane
    assert faces(data, 'Roof')['top'] is True


def test_terrace_through_door_keeps_what_a_player_out_there_sees():
    terrace = [box('Terrace', (-100, -16, -300), (500, 0, -16)), box('Parapet', (-100, 0, -316), (500, 80, -300))]
    data = make(room(door=True) + terrace)
    space = inside_outside.classify(data)
    assert len(space.eyes) > 0
    assert all(e[1] < 220 for e in space.eyes)       # nobody stands on the roof
    nodraw_outside.apply(data)
    assert faces(data, 'WallS_L')['south'] is False  # the building's face to the terrace
    assert faces(data, 'Parapet')['north'] is False
    assert faces(data, 'Parapet')['south'] is True   # the drop beyond it
    assert faces(data, 'Roof')['top'] is True        # above every eye on the terrace
    assert faces(data, 'WallN')['north'] is True     # round the back


def test_glass_door_and_movers_keep_their_faces():
    data = make(room(door=True))
    nodraw_outside.apply(data)
    assert not any(faces(data, 'Door').values())


def test_audit_finds_no_nodraw_face_in_sight():
    """The exact-geometry audit agrees with the pass on every room here,
    and catches a visible face made nodraw by hand."""
    terrace = [box('Terrace', (-100, -16, -300), (500, 0, -16)), box('Parapet', (-100, 0, -316), (500, 80, -300))]
    for brushes in (room(), room(window=True), room(door=True) + terrace):
        data = make(brushes)
        nodraw_outside.apply(data)
        assert inside_outside.audit(data, rays=200) == {}
    data = make(room())
    next(b for b in data['brushes'] if b['name'] == 'WallW')['textures']['east'] = 'tools/nodraw.jpg'
    assert ('WallW', 'east') in inside_outside.audit(data, rays=400)
