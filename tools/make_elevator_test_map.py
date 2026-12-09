"""Build maps/Elevator_Test.json: a three-floor building with a working lift.

    python tools/make_elevator_test_map.py [OUT.json]

Three rooms stacked 256 units apart (floor tops at y 0, 256 and 512; 224
units floor to ceiling, a 32-unit slab between), each with a doorway in its
north wall onto one lift shaft. The lift, ``Lift``, is a mover: a platform
that fills the shaft, carrying its side walls, handrails and tablet (brush
group ``LiftCar``) and a light (``parent_mover``). PathNodes ``Floor1``,
``Floor2`` and ``Floor3`` are where its centre stops, 8 units below each
floor so its top is flush with it.

* The lift is worked by GUIs alone (``tools/gui`` faces). Beside each doorway,
  a small call panel (``FloorN_Panel``) is one CALL button, nothing else.
  Inside the car, a tablet on its
  west wall (``Lift_Tablet``, in the car's brush group, so it rides with the
  lift) has buttons 1/2/3 and shows the floor the lift is at, and "Waiting
  for doors to close" from a press until the lift moves off. Every button
  greys out while the lift is on its way, and the tablet's button for the
  floor it is at stays grey. A floor's CALL works while the lift waits there:
  it opens that floor's shaft door. Each screen lights its surroundings with a soft blue light
  (``Lift_Tablet_Glow`` rides the lift).
* A CALL goes through two relays: ``Call_FloorN`` (off while the lift is at
  N) triggers ``Goto_FloorN``; ``Open_FloorN`` (on only while the lift is at
  N) opens ``Door_FN``. Arriving at N turns them round; any ``Goto`` turns
  every ``Call`` relay on and every ``Open`` relay off.
* Every ride goes through one relay per floor, ``Goto_FloorN``: it closes
  the shaft doors, arms ``Arrive_FloorN`` and ``Depart_FloorN`` (disarming
  the others) and, a moment later, triggers ``Depart_FloorN``.
* ``Depart_FloorN`` sends ``Lift`` -> ``MoveToPathNode`` -> ``FloorN`` and
  disarms itself. Every shaft door's ``OnFullyClosed`` triggers the armed
  one, so the lift leaves as soon as the open door is shut; the delayed
  trigger covers a press with every door already shut.
* A shaft door closing on someone in the doorway gives way and opens again
  (an engine door rule). Its ``OnOpen`` cancels the ``Goto`` relays' pending
  departure, so the lift never leaves with a door open: it goes when that
  door does shut (``OnFullyClosed``), its open time after the doorway is
  clear.
* ``Lift.OnPathNodeReached`` triggers the three ``Arrive_Floor`` relays; only
  the armed one passes: it opens that floor's shaft door (``Door_FN``), plays
  its ding and sets the floor indicators above the doors to N.
* Shaft doors are locked doors (only I/O opens them, never the use key) that
  close on their own a few seconds after the lift arrives. The lift waits,
  doors shut, until called.
"""
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))

from editor.editor_state import EditorState  # noqa: E402
from editor.io_system import OutputConnection, add_connection  # noqa: E402
from editor.things import (Decal, Light, LogicRelay, PathNode,  # noqa: E402
                           PlayerStart, Prop, Speaker)
from engine import brush_geometry as bg  # noqa: E402
from engine import gui_surface as gs  # noqa: E402
from tests.helpers.worlds import box_brush, make_thing, stable_id  # noqa: E402

args = [a for a in sys.argv[1:] if not a.startswith('--')]
out_path = Path(args[0]) if args else ROOT / 'maps' / 'Elevator_Test.json'

# --- Dimensions --------------------------------------------------------------
FLOORS = (0.0, 256.0, 512.0)          # floor tops, floors 1..3
STOREY, SLAB, WALL = 256.0, 32.0, 32.0
ROOF = FLOORS[-1] + STOREY            # 768: top of the roof slab
RX, RZ0, RZ1 = 320.0, -320.0, 192.0   # room interior: |x| < RX, RZ0 < z < RZ1
NZ1 = RZ1 + WALL                      # 224: shaft side of the north wall
SX, SZ1 = 128.0, 384.0                # shaft interior: |x| < SX, NZ1 < z < SZ1
PIT = -64.0                           # shaft pit floor's underside
DOOR_W, DOOR_H = 128.0, 176.0         # doorway in the north wall
CAR_X, CAR_Z0, CAR_Z1 = 124.0, 228.0, 372.0   # lift platform footprint
CAR_T = 16.0                          # platform thickness
CAR_WALL_H = 200.0
LIFT_SPEED = 110.0
DOOR_SPEED = 160.0                    # 120 units of travel: 0.75 s
DEPART_DELAY = 1.0                    # the doors are shut before it goes
DOOR_OPEN_TIME = 5.0                  # then they close on their own

WALL_TEX = 'sci_fi_metal_wall_panel.jpg'
CEIL_TEX = 'concrete02.png'
FLOOR_TEX = ('Tile_03-512x512.png', 'Metal_08-512x512.png', 'BlackLodgeFloor.png')
SHAFT_TEX = 'sci_fi_texture_275.jpg'
CAR_FLOOR_TEX = 'mtlgrate.jpeg'
CAR_TEX = 'scifipnl01.jpeg'
DOOR_TEX = 'foxhex.jpg'
TRIM_TEX = 'Metal_08-512x512.png'
LAMP_TEX = 'scifi_light_wht.png'
SCREEN_TEX = 'black.jpeg'
GUI_TEX = 'tools/gui.png'
SCREEN_LIGHT = [140, 185, 235]        # a screen's soft blue glow


brushes = []


def tex(name, **faces):
    out = {tag: name for tag in bg.FACE_TAGS}
    out.update(faces)
    return out


def span(name, x0, x1, y0, y1, z0, z1, texture=WALL_TEX, **kw):
    """A box brush from its extents."""
    textures = kw.pop('textures', None) or tex(texture)
    b = box_brush(name, ((x0 + x1) / 2, (y0 + y1) / 2, (z0 + z1) / 2),
                  (x1 - x0, y1 - y0, z1 - z0), textures=textures, **kw)
    brushes.append(b)
    return b


def glow(name, x0, x1, y0, y1, z0, z1, colour, **kw):
    """A glowing brush (the Glow shader, in *colour*): a lit button."""
    return span(name, x0, x1, y0, y1, z0, z1, 'default.png', shader='Glow',
                colour=list(colour), glow_intensity=3.0, **kw)


# --- Outer walls (full height) ----------------------------------------------
span('Wall_South', -RX, RX, -SLAB, ROOF, RZ0 - WALL, RZ0)
span('Wall_West', -RX - WALL, -RX, -SLAB, ROOF, RZ0 - WALL, NZ1)
span('Wall_East', RX, RX + WALL, -SLAB, ROOF, RZ0 - WALL, NZ1)
# The north wall, between the rooms and the shaft: solid either side of the
# doorways, a sill / lintel strip between them.
span('Wall_North_W', -RX, -DOOR_W / 2, -SLAB, ROOF, RZ1, NZ1)
span('Wall_North_E', DOOR_W / 2, RX, -SLAB, ROOF, RZ1, NZ1)
span('Wall_North_Sill', -DOOR_W / 2, DOOR_W / 2, -SLAB, FLOORS[0], RZ1, NZ1,
     textures=tex(WALL_TEX, top=TRIM_TEX))
for i, f in enumerate(FLOORS):
    top = FLOORS[i + 1] if i + 1 < len(FLOORS) else ROOF
    span('Wall_North_Lintel%d' % (i + 1), -DOOR_W / 2, DOOR_W / 2, f + DOOR_H, top,
         RZ1, NZ1, textures=tex(WALL_TEX, top=TRIM_TEX))

# --- Floors and ceilings ------------------------------------------------------
for i, f in enumerate(FLOORS):
    below = 'top'
    span('Floor%d_Slab' % (i + 1), -RX, RX, f - SLAB, f, RZ0, RZ1,
         textures=tex(CEIL_TEX, **{below: FLOOR_TEX[i]}))
span('Roof_Slab', -RX, RX, ROOF - SLAB, ROOF, RZ0, RZ1, textures=tex(CEIL_TEX))

# --- The shaft ----------------------------------------------------------------
span('Shaft_West', -SX - WALL, -SX, PIT, ROOF, NZ1, SZ1, SHAFT_TEX)
span('Shaft_East', SX, SX + WALL, PIT, ROOF, NZ1, SZ1, SHAFT_TEX)
span('Shaft_Back', -SX - WALL, SX + WALL, PIT, ROOF, SZ1, SZ1 + WALL, SHAFT_TEX)
span('Shaft_Pit', -SX, SX, PIT, PIT + SLAB, NZ1, SZ1, SHAFT_TEX,
     textures=tex(SHAFT_TEX, top=TRIM_TEX))
span('Shaft_Roof', -SX, SX, ROOF - SLAB, ROOF, NZ1, SZ1, SHAFT_TEX)

# --- The lift: a mover, carrying its walls and handrails ---------------------
car_cz = (CAR_Z0 + CAR_Z1) / 2
lift = span('Lift', -CAR_X, CAR_X, FLOORS[0] - CAR_T, FLOORS[0], CAR_Z0, CAR_Z1,
            textures=tex(TRIM_TEX, top=CAR_FLOOR_TEX),
            is_mover=True, start_on=False, speed=LIFT_SPEED, distance=0.0,
            brush_group='LiftCar')
for side, sx in (('W', -1.0), ('E', 1.0)):
    inner = sx * (CAR_X - 4.0)
    x0, x1 = sorted((inner, sx * CAR_X))
    span('Lift_Wall_' + side, x0, x1, FLOORS[0], FLOORS[0] + CAR_WALL_H,
         CAR_Z0, CAR_Z1, CAR_TEX, brush_group='LiftCar')
    rx0, rx1 = sorted((inner, inner - sx * 6.0))
    span('Lift_Rail_' + side, rx0, rx1, FLOORS[0] + 84.0, FLOORS[0] + 90.0,
         CAR_Z0 + 24.0, CAR_Z1 - 24.0, TRIM_TEX, brush_group='LiftCar')
    # A lamp strip along the top of each car wall, facing in.
    glow('Lift_Lamp_' + side, *sorted((inner, inner - sx * 3.0)),
         FLOORS[0] + CAR_WALL_H - 20.0, FLOORS[0] + CAR_WALL_H - 12.0,
         CAR_Z0 + 16.0, CAR_Z1 - 16.0, (1.0, 0.95, 0.8), brush_group='LiftCar')

# A tablet on the car's west wall, above the handrail, facing into the car: a
# GUI face (tools/gui) with a button per floor and the floor the lift is at.
# In the car's group, so it rides with the lift and is used where it is.
WAITING_TEXT = 'Waiting for doors to close'
TABLET_X0 = -CAR_X + 4.0                  # on the wall's inner side
TABLET_Y0, TABLET_H, TABLET_W = FLOORS[0] + 96.0, 60.0, 96.0
tablet = span('Lift_Tablet', TABLET_X0, TABLET_X0 + 3.0, TABLET_Y0, TABLET_Y0 + TABLET_H,
              car_cz - TABLET_W / 2, car_cz + TABLET_W / 2, TRIM_TEX,
              textures=tex(TRIM_TEX, east=GUI_TEX), brush_group='LiftCar')
tablet_gui = gs.new_layout(gs.canvas_for(TABLET_W, TABLET_H))   # 512 x 320
tablet_gui['border_width'] = 6
tablet_gui['elements'] = [
    # The floor: a banner across the top, white on a black strip.
    gs.new_element('text', 'Floor', [6, 6, 500, 80], text='FLOOR 1', size=52,
                   font='Fio UI Bold', colour=[255, 255, 255], fill=[0, 0, 0]),
    # Empty, but for "Waiting for doors to close" between a press and the lift
    # moving off.
    gs.new_element('text', 'Status', [16, 96, 480, 40], text='', size=28),
] + [gs.new_element('button', 'Floor%d' % n, [24 + (n - 1) * 160, 156, 144, 136],
                    text=str(n), size=56, enabled=(n != 1), cut_corner='top_left')
     for n in (1, 2, 3)]
# Greyed out: every button while the lift is on its way, and the button of the
# floor it is at (floor 1 to begin with). See the wiring below.
gs.set_layout(tablet, 'east', tablet_gui)
# Also kept as a GUI file, to load onto any face (GUI Editor > GUI > Load GUI).
gs.save_gui_file(tablet_gui, str(ROOT / 'assets' / 'gui' / 'lift_tablet.fiogui'))

# Each floor's call panel: a small GUI beside the shaft door that is just one
# CALL button, greyed out while the lift moves and while it is at this floor.
PANEL_X, PANEL_W, PANEL_H, PANEL_Y0 = 112.0, 36.0, 48.0, 44.0


def call_gui(n):
    layout = gs.new_layout(gs.canvas_for(PANEL_W, PANEL_H))       # 384 x 512
    layout['border_width'] = 6
    layout['elements'] = [
        gs.new_element('button', 'Call', [32, 32, 320, 448], text='CALL', size=96,
                       font='Fio UI Bold', cut_corner='top_left'),
    ]
    return layout


# --- Each floor: shaft door, frame, call panel, lamps -------------------------
DOOR_Z0, DOOR_Z1 = RZ1 + 12.0, RZ1 + 20.0     # inside the north wall
for i, f in enumerate(FLOORS):
    n = i + 1
    # The shaft door: locked (only I/O opens it), it slides east into the
    # wall, and closes on its own a few seconds after it opens.
    span('Door_F%d' % n, -DOOR_W / 2, DOOR_W / 2, f, f + DOOR_H, DOOR_Z0, DOOR_Z1,
         DOOR_TEX, is_door=True, door_direction='east', door_distance=DOOR_W,
         door_lip=8.0, door_speed=DOOR_SPEED, door_locked=True,
         open_time=DOOR_OPEN_TIME)
    # Its frame, on the room side.
    fz0, fz1 = RZ1 - 4.0, RZ1
    span('F%d_Frame_W' % n, -DOOR_W / 2 - 16.0, -DOOR_W / 2, f, f + DOOR_H + 16.0,
         fz0, fz1, TRIM_TEX)
    span('F%d_Frame_E' % n, DOOR_W / 2, DOOR_W / 2 + 16.0, f, f + DOOR_H + 16.0,
         fz0, fz1, TRIM_TEX)
    span('F%d_Frame_Top' % n, -DOOR_W / 2, DOOR_W / 2, f + DOOR_H, f + DOOR_H + 16.0,
         fz0, fz1, TRIM_TEX)
    # Floor indicator above the door: a dark screen the indicator decal is on.
    span('F%d_Indicator_Screen' % n, -32.0, 32.0, f + DOOR_H + 20.0, f + DOOR_H + 48.0,
         RZ1 - 3.0, RZ1, SCREEN_TEX)

    # The call panel, right of the door: a GUI facing into the room.
    panel = span('Floor%d_Panel' % n, PANEL_X - PANEL_W / 2, PANEL_X + PANEL_W / 2,
                 f + PANEL_Y0, f + PANEL_Y0 + PANEL_H, RZ1 - 3.0, RZ1, TRIM_TEX,
                 textures=tex(TRIM_TEX, south=GUI_TEX))
    gs.set_layout(panel, 'south', call_gui(n))

    # Ceiling lamps.
    for j, (lx, lz) in enumerate(((-160.0, -64.0), (160.0, -64.0), (0.0, -220.0))):
        span('F%d_Lamp_%d' % (n, j + 1), lx - 64.0, lx + 64.0, f + STOREY - SLAB - 4.0,
             f + STOREY - SLAB, lz - 24.0, lz + 24.0,
             textures=tex(TRIM_TEX, down=LAMP_TEX))
    # A baseboard along the room's walls, so the floor meets them cleanly.
    span('F%d_Base_S' % n, -RX, RX, f, f + 8.0, RZ0, RZ0 + 3.0, TRIM_TEX)
    span('F%d_Base_W' % n, -RX, -RX + 3.0, f, f + 8.0, RZ0 + 3.0, RZ1, TRIM_TEX)
    span('F%d_Base_E' % n, RX - 3.0, RX, f, f + 8.0, RZ0 + 3.0, RZ1, TRIM_TEX)

# --- Entities -----------------------------------------------------------------
things = [make_thing(PlayerStart, 'PlayerStart_1', (40.0, 52.0, -170.0),
                     angle=270.0, primary=True)]
for i, f in enumerate(FLOORS):
    n = i + 1
    things.append(make_thing(PathNode, 'Floor%d' % n, (0.0, f - CAR_T / 2, car_cz)))
    for j, (lx, lz) in enumerate(((-160.0, -64.0), (160.0, -64.0), (0.0, -220.0))):
        things.append(make_thing(Light, 'F%d_Light_%d' % (n, j + 1),
                                 (lx, f + 176.0, lz), radius=520.0, intensity=0.9))
    things.append(make_thing(Light, 'F%d_Light_Shaft' % n, (0.0, f + 150.0, SZ1 - 40.0),
                             radius=360.0, intensity=1.0, colour=[200, 230, 255]))
    things.append(make_thing(Light, 'Floor%d_Panel_Glow' % n,
                             (PANEL_X, f + PANEL_Y0 + PANEL_H / 2, RZ1 - 12.0),
                             radius=110.0, intensity=0.5, colour=list(SCREEN_LIGHT)))
    things.append(make_thing(Speaker, 'Ding_F%d' % n, (0.0, f + 120.0, RZ1 - 24.0),
                             sound_file='activate.wav', radius=700.0, volume=0.8))
    # Signs: the floor's number left of the door, the indicator above it,
    # and the floor's number on the shaft's back wall (seen from the car).
    things.append(make_thing(Decal, 'F%d_Sign' % n, (-130.0, f + 110.0, RZ1),
                             texture='', text='FLOOR\n%d' % n, font='Fio UI Bold',
                             text_colour='Black', width=72.0, height=96.0, depth=8.0,
                             yaw=-90.0, pitch=0.0))
    things.append(make_thing(Decal, 'F%d_Indicator' % n, (0.0, f + DOOR_H + 34.0, RZ1 - 3.0),
                             texture='', text='1', font='Fio UI Bold',
                             text_colour='White', width=60.0, height=26.0, depth=6.0,
                             yaw=-90.0, pitch=0.0, emissive=True,
                             emissive_intensity=0.4, emissive_radius=64.0))
    things.append(make_thing(Decal, 'F%d_Shaft_Number' % n, (0.0, f + 150.0, SZ1),
                             texture='', text=str(n), font='Fio UI Bold',
                             text_colour='White', width=64.0, height=64.0, depth=8.0,
                             yaw=-90.0, pitch=0.0, emissive=True,
                             emissive_intensity=0.3, emissive_radius=96.0))
    things.append(make_thing(LogicRelay, 'Goto_Floor%d' % n, (-200.0, f + 120.0, 300.0)))
    things.append(make_thing(LogicRelay, 'Arrive_Floor%d' % n, (-240.0, f + 120.0, 300.0),
                             disabled=(n != 1)))
    things.append(make_thing(LogicRelay, 'Depart_Floor%d' % n, (-280.0, f + 120.0, 300.0),
                             disabled=True))
    # A CALL: a ride from elsewhere, or the door where the lift waits.
    things.append(make_thing(LogicRelay, 'Call_Floor%d' % n, (-320.0, f + 120.0, 300.0),
                             disabled=(n == 1)))
    things.append(make_thing(LogicRelay, 'Open_Floor%d' % n, (-360.0, f + 120.0, 300.0),
                             disabled=(n != 1)))
things.append(make_thing(Light, 'Lift_Light', (0.0, FLOORS[0] + 170.0, car_cz),
                         radius=420.0, intensity=1.4, colour=[255, 240, 215],
                         parent_mover='Lift',
                         parent_offset=[0.0, 170.0 + CAR_T / 2, 0.0]))
# The tablet's own glow: a soft light the screen's blue, just in front of it,
# riding the lift with it. It lights the wall round the screen and spills
# into the cab, fading across it.
SCREEN_GLOW = (TABLET_X0 + 3.0 + 10.0, TABLET_Y0 + TABLET_H / 2, car_cz)
things.append(make_thing(Light, 'Lift_Tablet_Glow', SCREEN_GLOW,
                         radius=200.0, intensity=0.8, colour=list(SCREEN_LIGHT),
                         parent_mover='Lift',
                         parent_offset=[SCREEN_GLOW[0], SCREEN_GLOW[1] - (FLOORS[0] - CAR_T / 2),
                                        0.0]))
things.append(make_thing(Light, 'Shaft_Top_Light', (0.0, ROOF - 80.0, 300.0),
                         radius=520.0, intensity=0.7, colour=[200, 230, 255]))

# --- Furniture: a little of the bundled furniture pack on each floor ----------
PLANT = 'assets/models/Retro_Rubber_Plant.obj'
CHAIR = 'assets/models/Retro_Dining_Chair_%s.obj'
TABLE = 'assets/models/Retro_Simple_Dining_Table.obj'
DESK = 'assets/models/Retro_Office_Desk.obj'


def prop(name, path, x, floor, z, yaw=0.0, foot=0.0):
    """A model standing on *floor* (*foot*: the model's lowest y)."""
    things.append(Prop.for_model(path, pos=[x, floor - foot, z], properties={
        'name': name, 'id': stable_id('Elevator_Test/' + name),
        'rotation': [0.0, float(yaw), 0.0]}))


def dining(prefix, x, floor, z, colour):
    prop(prefix + '_Table', TABLE, x, floor, z)
    for j, (dx, dz, yaw) in enumerate(((0.0, -62.0, 0.0), (0.0, 62.0, 180.0),
                                       (-40.0, -62.0, 0.0), (40.0, 62.0, 180.0))):
        prop('%s_Chair_%d' % (prefix, j + 1), CHAIR % colour, x + dx, floor, z + dz,
             yaw, foot=-0.3)


f1, f2, f3 = FLOORS
prop('F1_Desk', DESK, -200.0, f1, -230.0, foot=0.1)
prop('F1_Desk_Chair', CHAIR % 'Orange', -200.0, f1, -282.0, 0.0, foot=-0.3)
prop('F1_Plant_W', PLANT, -270.0, f1, 140.0)
prop('F1_Plant_E', PLANT, 270.0, f1, 140.0)
dining('F2_Dining', 180.0, f2, -170.0, 'Cream')
prop('F2_Plant', PLANT, -270.0, f2, 140.0)
dining('F3_Dining', -170.0, f3, -170.0, 'Orange')
prop('F3_Plant_W', PLANT, -230.0, f3, 150.0)
prop('F3_Plant_E', PLANT, 230.0, f3, 150.0)

state = EditorState()
state.load_from_data({'brushes': [dict(b) for b in brushes],
                      'things': [t.to_dict() for t in things],
                      'mass_unit': 'kg'}, save_undo=False)

by_name = {b['name']: b for b in state.brushes}
by_name.update({t.properties['name']: t for t in state.things})


def wire(source, output, target, input_name, parameter='', delay=0.0):
    tgt = by_name[target]
    target_id = tgt['id'] if isinstance(tgt, dict) else tgt.properties['id']
    add_connection(by_name[source], OutputConnection(
        output_name=output, target_name=target, input_name=input_name,
        parameter=parameter, delay=float(delay), target_id=target_id))


ALL = range(1, len(FLOORS) + 1)
for n in ALL:
    # The only controls: each floor's CALL, and the tablet's floor buttons.
    # CALL sends for the lift, or, while it waits at this floor, opens its door.
    wire('Floor%d_Panel' % n, 'OnCall', 'Call_Floor%d' % n, 'Trigger')
    wire('Floor%d_Panel' % n, 'OnCall', 'Open_Floor%d' % n, 'Trigger')
    wire('Call_Floor%d' % n, 'OnTrigger', 'Goto_Floor%d' % n, 'Trigger')
    wire('Open_Floor%d' % n, 'OnTrigger', 'Door_F%d' % n, 'Open')
    wire('Lift_Tablet', 'OnFloor%d' % n, 'Goto_Floor%d' % n, 'Trigger')

    goto = 'Goto_Floor%d' % n
    for m in ALL:
        wire(goto, 'OnTrigger', 'Door_F%d' % m, 'Close')
    for m in ALL:
        wire(goto, 'OnTrigger', 'Arrive_Floor%d' % m, 'Enable' if m == n else 'Disable')
    for m in ALL:
        wire(goto, 'OnTrigger', 'Depart_Floor%d' % m, 'Enable' if m == n else 'Disable')
    # Leaving: no floor has the lift waiting at it.
    for m in ALL:
        wire(goto, 'OnTrigger', 'Call_Floor%d' % m, 'Enable')
        wire(goto, 'OnTrigger', 'Open_Floor%d' % m, 'Disable')
    # Queued by the Goto relay itself, so a door reopening for a player
    # (its OnOpen, below) can cancel it.
    wire(goto, 'OnTrigger', 'Depart_Floor%d' % n, 'Trigger', delay=DEPART_DELAY)
    # On its way: every button greys out until it arrives.
    for m in ALL:
        wire(goto, 'OnTrigger', 'Lift_Tablet', 'DisableElement', 'Floor%d' % m)
        wire(goto, 'OnTrigger', 'Floor%d_Panel' % m, 'DisableElement', 'Call')
    # Until the doors are shut and it moves off, the tablet says why it waits.
    wire(goto, 'OnTrigger', 'Lift_Tablet', 'SetGuiText', 'Status,' + WAITING_TEXT)

    depart = 'Depart_Floor%d' % n
    wire(depart, 'OnTrigger', 'Lift', 'MoveToPathNode', 'Floor%d' % n)
    wire(depart, 'OnTrigger', depart, 'Disable')
    wire(depart, 'OnTrigger', 'Lift_Tablet', 'SetGuiText', 'Floor,IN MOTION')
    wire(depart, 'OnTrigger', 'Lift_Tablet', 'SetGuiText', 'Status,')

    door = 'Door_F%d' % n
    for m in ALL:
        # The open door shut: the armed departure goes now.
        wire(door, 'OnFullyClosed', 'Depart_Floor%d' % m, 'Trigger')
    for m in ALL:
        # A door opening -- on arrival, or for someone in the doorway --
        # holds any departure until it shuts again.
        wire(door, 'OnOpen', 'Goto_Floor%d' % m, 'CancelPending')

    arrive = 'Arrive_Floor%d' % n
    wire('Lift', 'OnPathNodeReached', arrive, 'Trigger')
    wire(arrive, 'OnTrigger', door, 'Open')
    wire(arrive, 'OnTrigger', 'Ding_F%d' % n, 'PlaySound')
    for m in ALL:
        wire(arrive, 'OnTrigger', 'F%d_Indicator' % m, 'SetText', str(n))
    wire(arrive, 'OnTrigger', 'Lift_Tablet', 'SetGuiText', 'Floor,FLOOR %d' % n)
    # Arrived: every CALL comes back (this floor's now opens the door), and
    # the tablet's other floors; its button for this floor stays grey.
    wire(arrive, 'OnTrigger', 'Call_Floor%d' % n, 'Disable')
    wire(arrive, 'OnTrigger', 'Open_Floor%d' % n, 'Enable')
    for m in ALL:
        wire(arrive, 'OnTrigger', 'Floor%d_Panel' % m, 'EnableElement', 'Call')
        if m != n:
            wire(arrive, 'OnTrigger', 'Lift_Tablet', 'EnableElement', 'Floor%d' % m)

# Saved as the editor saves a map (version 5).
data = state.get_level_data()
data['created'] = '2026-12-08T00:00:00'
out_path.write_text(json.dumps(data, indent=4, allow_nan=False) + '\n', encoding='utf-8')
print('brushes', len(data['brushes']), 'things', len(data['things']), '->', out_path)
