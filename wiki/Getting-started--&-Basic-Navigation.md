> Applies to Fio 4.0.

# Getting started & Basic Navigation

Fio 4.0 is Fio rewritten in Rust. The editor looks and works as 3.6 did. The pictures on this page are of 3.6.

Fio is a world editor and the engine that runs the world. You build with **brushes** (boxes of geometry) and **things** (lights, monsters, props, logic), press **Play**, and the world you are editing runs — no compile or bake step. To run Fio from source, see [Building and Running from Source](https://github.com/ViciousSquid/Fio/wiki/Building-and-Running-from-Source).

## Starting Fio

*New in 4.0.1.0.* Start Fio and it asks what for, every time:

- **Start Editor** opens the editor.
- **More options > Start Multiplayer** plays [Multiplayer](https://github.com/ViciousSquid/Fio/wiki/Multiplayer) in full screen, and closes Fio when you leave it.

A file opened with Fio goes straight in. Double-click a game package (`.fiopak`) on Windows, macOS or Linux and the game plays. To work on its map instead, see [.fiopak archive](https://github.com/ViciousSquid/Fio/wiki/.fiopak-archive).

This page walks you through the editor window, the toolbar and the right-click menu, then builds a first room you can walk around in.

## The editor window

<img src="images/getting-started/editor-default.png" width="900" alt="The Fio editor with its default layout">

*New in 4.0:* Fio opens with no map, and in grey, with only the green **Play** button in colour. The colour fades in after three seconds, or as soon as you open a map or play. While there is no map, **Play** asks you to choose one.

| Area | What it is for |
| --- | --- |
| **Scene** (left) | Every brush and thing in the map, grouped and searchable ([Scene Hierarchy](https://github.com/ViciousSquid/Fio/wiki/Scene-Hierarchy)). |
| **3D View** | The world as it looks, and as it plays. |
| **2D Views** | Top (XZ), Side (YZ) and Front (XY) plans, where most building happens. **Ctrl+Tab** cycles between them. The grid is drawn coarser as you zoom out, and what you draw still snaps to the step shown in the corner. |
| **Asset Browser** | Textures, models, maps and audio ([Asset Browser](https://github.com/ViciousSquid/Fio/wiki/Asset-Browser)). |
| **Properties / Debug Console** | The selected object's settings ([Property editor](https://github.com/ViciousSquid/Fio/wiki/Property-editor)), and the console ([Debug console](https://github.com/ViciousSquid/Fio/wiki/Debug-console)). |
| **Menu bar** | File, Edit, Select, View, Filter, Curve, Tools, Debug and Help.  |
| **Toolbar** (right edge) | The editing tools — see below. |
| **Bottom bar** | **Grid Size** (how far the 3D view's ground grid reaches, 512 to 16384) and **Cull Dist** (how far you can see, 500 to 20000). How much is drawn, from Low to Ultra, is chosen in **View > Quality** ([Renderer and Quality](https://github.com/ViciousSquid/Fio/wiki/Renderer)), and how brushes are drawn (Wireframe, Solid Lit, Textured or Overlay) in **View > Display**. **View > Camera** is Play's [camera](https://github.com/ViciousSquid/Fio/wiki/Camera): First Person, Third Person or Overhead. The snap step is not on the bar: **[** and **]** change it. **Play** is on its right. Messages are in the [Debug console](https://github.com/ViciousSquid/Fio/wiki/Debug-console). |

Every panel can be resized, closed, or floated in its own window. Drag a floating panel past the edge of Fio's window and it becomes a window of the desktop, which can go on a second monitor; Fio opens it there again next time. Drag it back over Fio to bring it in. A floating panel stays where you put it; hold **Shift** while dragging it to dock it again. **View > Reset Layout** puts everything back. See [Docking, Layouts and Menus](https://github.com/ViciousSquid/Fio/wiki/Docking-Layouts-and-Menus) for the menus and saved layouts.

### Moving around

| | 3D View | 2D Views |
| --- | --- | --- |
| **Look / pan** | Hold the **right mouse button** and move the mouse | Drag with the **middle mouse button** |
| **Move** | **W A S D** while holding the right mouse button; **Space** and **C** go up and down, **Shift** is faster | — |
| **Zoom** | Mouse wheel (moves forwards and back) | Mouse wheel (zooms at the cursor) |
| **Freelook** | **Z** toggles it on and off (Esc releases the mouse) | — |
| **Switch view** | — | **Ctrl+Tab** cycles the Top, Side and Front tabs (in the Hammer-inspired layout all three are on show) |

## The toolbar

The toolbar sits down the right-hand edge of the window. The strip under a button lights up while its tool or window is active. Hovering over any button shows its name and shortcut.

<img src="images/getting-started/toolbar-labelled.png" width="420" alt="The toolbar with every button labelled">

The picture is of version 3.6. In 4.0 the buttons are in coloured groups with a line between them, as in the table.

| Group | Button | What it does |
| --- | --- | --- |
| Tools | **Select tool** (1 or Shift+A) | Click to select; drag a box in a 2D view to marquee-select; click empty space to deselect. |
| Tools | **Brush tool** (2 or Shift+B) | Drag in a 2D view to draw a new box brush. A plain click always starts a new brush; **Shift+click** selects one instead. |
| Arrange | **Clone** (Shift+Space) | Copies the selection, and selects the copy. |
| Arrange | **Rotate 90°** | Turns the selection a quarter turn clockwise, as seen in the 2D view you used last. **Shift+click** turns it the other way. Textures turn with the brush. |
| Arrange | **Drop to Floor** | Lowers the selection until it rests on whatever is beneath it. Something sunk in the floor is lifted out. |
| Shape | **Merge** | Joins the selected brushes into one, where together they make one solid shape without gaps or dents. If they cannot be joined, the Debug Console says why. |
| Shape | **Subtract** | Cuts the selected brush out of the brushes it overlaps — for doorways, windows and alcoves — and out of the terrain. |
| Shape | **Scissor / Clip** (X) | Click two points in a 2D view to draw a cutting line, then choose what to keep in the strip over the 3D view. **Enter** cuts, **Shift+Enter** splits the brush in two. |
| Build | **Curves** | Opens the Curves panel, for curved surfaces (patches) ([Curves](https://github.com/ViciousSquid/Fio/wiki/Curves)). |
| Build | **Terrain** | Opens the terrain editor ([Terrain](https://github.com/ViciousSquid/Fio/wiki/Terrain)). |
| Build | **World generator** (the die) | Opens the world generator ([Procedural world generator](https://github.com/ViciousSquid/Fio/wiki/Procedural-level-generator)). |
| Windows | **Surface Inspector** (T) | Opens and closes the Surface Inspector ([Surface Inspector and Texturing](https://github.com/ViciousSquid/Fio/wiki/Surface-Inspector-and-Texturing)). |
| Windows | **Cutscenes** | Opens the cutscene wizard ([Cutscenes](https://github.com/ViciousSquid/Fio/wiki/Cutscenes)). |
| View | **Snap to grid** (the magnet) | With something selected, moves it onto the grid at the present grid step, as **Ctrl+G** does. With nothing selected, or all of it on the grid already, turns snapping on and off. |
| View | **Toggle 3D grid** (G) | Shows or hides the 3D view's ground grid. **[** and **]** halve and double the grid step. |
| View | **Visibility** (the eye) | Shows and hides groups of objects, and limits the view to a box ([View Filters and VisGroups](https://github.com/ViciousSquid/Fio/wiki/View-Filters-and-VisGroups)). |
| View | **Isolate** | Shows only what is selected. Press it again to bring everything back. The map itself is not changed. |

### The strip over the 3D view

*New in 4.0.* A dark strip appears along the top of the 3D view with the buttons for what you are doing. It goes away when there is nothing to show.

| When | What it has |
| --- | --- |
| **A terrain is selected** | Vertex (3), edge (4) and face (5) editing. |
| **A brush is selected** | **Move**, **Rotate** and **Scale**; vertex (3 or Shift+V), edge (4 or Shift+E) and face (5 or Shift+F) editing; **Room** and **Hollow**. |
| **Something else is selected** | **Move**, **Rotate** and **Scale**. |
| **The Clip tool is on** | Which side to keep (**This side**, **Other side** or **Both**), **Cut** and **Start again**. The side that stays is marked in the 2D view. |

- **Vertex, edge and face editing:** drag a corner, an edge or a face of the selected brush. Ctrl-drag shears a face. On a terrain they go up and down: [Terrain](https://github.com/ViciousSquid/Fio/wiki/Terrain#vertices-edges-and-faces).
- **Room** asks for a wall thickness, hollows the brush into six walls, and hangs lights from the ceiling (one for every 1024 × 1024 units of floor).
- **Hollow** makes a hollow shell of the thickness you choose, without lights.

**Play** (F5) is the green button that fills the bottom of the window, right of **Cull Dist** (*in 4.0*; it was on the toolbar in 3.6). It lights up under the pointer. It drops you into the world and plays it, and turns into a red **Stop**. Press it again, or F5, to return to the editor. **Debug > PLAY** does the same.

The number keys **1** and **2** pick the Select and Brush tools. Rotating has no button: **Shift+R** turns rotate mode on and off (hold and drag in a 2D view to spin the selection).

### Choosing the buttons

*New in 4.0.* Right-click the toolbar for a list of every button. Untick those you do not use, and they leave the toolbar; **Show All** brings them back.

### Moving the toolbar to the top

The toolbar doesn't have to stay on the right. Drag it by its handle (the grip at its top end) to the top of the window, under the menu bar, and it docks there as a horizontal strip. Right-clicking the toolbar offers **Position > Top** and **Right** too (*new in 4.0*):

<img src="images/getting-started/toolbar-top-closeup.png" width="700" alt="The toolbar docked horizontally under the menu bar">

<img src="images/getting-started/editor-toolbar-top.png" width="900" alt="The editor with the toolbar docked at the top">

It can also be docked along the bottom of the window, or dragged out to float on its own. Fio remembers where you left it.

**Settings > Display > Large Toolbar Buttons** makes the buttons bigger.

## The right-click menu

Right-click (without dragging) on empty space in a 2D view to add a **thing** where you clicked:

<img src="images/getting-started/right-click-menu.png" width="180" alt="The 2D view's right-click menu">

| Item | Adds |
| --- | --- |
| **Pickup ›** | *New in 4.0.* Weapons, ammo and health, ready to take: **Pistol**, **Shotgun**, **Rocket launcher**, **Shot ammo**, **Rocket ammo**, **Sml Health**, **Lrg Health** ([Pickup](https://github.com/ViciousSquid/Fio/wiki/Pickup)). |
| **Multiplayer ›** | *New in 4.0.* On a map [Multiplayer](https://github.com/ViciousSquid/Fio/wiki/Multiplayer) can play: **Orange Flag**, **Green Flag**, **Orange spawn** and **Green spawn**. |
| **BigWorld** | Makes the map a [Big World](https://github.com/ViciousSquid/Fio/wiki/BigWorld-Plugin), loaded piece by piece. |
| **Light** | A point light ([Light](https://github.com/ViciousSquid/Fio/wiki/Light)). |
| **Effect** | A fire, orb, explosion or custom animated effect, with an optional light. |
| **PlayerStart** | Where the player begins. **Play needs one** ([Player Start](https://github.com/ViciousSquid/Fio/wiki/Player-Start)). |
| **Prop** | A model: scenery that only collides ([Prop](https://github.com/ViciousSquid/Fio/wiki/Prop)). |
| **Prop Physics** | A Prop the physics simulates: it falls, is pushed and stacks, and can be carried, collected or explode. |
| **Monster** | An enemy ([Monster](https://github.com/ViciousSquid/Fio/wiki/Monster)). |
| **Speaker** | A sound source ([Speaker](https://github.com/ViciousSquid/Fio/wiki/Speaker)). |
| **Spawner** | Spawns things when triggered ([Spawner](https://github.com/ViciousSquid/Fio/wiki/Spawner)). |
| **WorldChanger** | Takes the player to another map ([WorldChanger](https://github.com/ViciousSquid/Fio/wiki/LevelChanger)). |
| **Reflection Probe** | Captures reflections for nearby surfaces ([Reflection Probe](https://github.com/ViciousSquid/Fio/wiki/Reflection-Probe)). |
| **Shaker** | Shakes the screen when its Shake input fires ([Effects, Explosions and Shaker](https://github.com/ViciousSquid/Fio/wiki/Effects-Explosions-and-Shaker)). |
| **Goal**, **Receptacle** | *New in 4.0.* A task for the player, and a place where things are put ([Goals and Receptacles](https://github.com/ViciousSquid/Fio/wiki/Goals-and-Receptacles)). |
| **Logic Entities ›** | LogicRelay, LogicTimer, LogicGate, LogicCommand, LogicDice, LogicSwap and State Store ([Logic Entities](https://github.com/ViciousSquid/Fio/wiki/Logic-Entities)). |
| **Nodes ›** | Camera nodes and PathNodes ([PathNodes](https://github.com/ViciousSquid/Fio/wiki/PathNodes), [Camera](https://github.com/ViciousSquid/Fio/wiki/Camera)). |
| **Portal ›** | A single portal, or a pair already linked to each other ([Portal](https://github.com/ViciousSquid/Fio/wiki/Portal)). |

Right-clicking a **selected brush** gives that brush's own menu instead of the list above:

- three buttons along the top that make it a **Cylinder**, a **Bevel** or a **Mesh** curve ([Curves](https://github.com/ViciousSquid/Fio/wiki/Curves));
- **Convert To:** with **Light Volume** (replaces it with a [light that fills exactly its box](https://github.com/ViciousSquid/Fio/wiki/Light-Volumes-and-Cookies)), **Terrain** (replaces it with a terrain covering its footprint) and **Prop Physics** (the brush falls and tumbles in Play, and *in 4.0* can be carried). **Gravity Volume** (turns the selected brushes into [gravity volumes](https://github.com/ViciousSquid/Fio/wiki/Gravity-Volumes));
- **Select Inside**: selects what is inside the brush (also `Ctrl+I`).

A brush that is already a prop_physics offers **Convert back to brush** instead. A brush that is under the cursor but not selected counts as empty space. Right-clicking a Prop offers **Convert To: Prop Physics** (or back to **Prop**).

## Your first room

**1. Draw a brush.** Pick the **Brush tool** (2) and drag a box out in the Top view. Make it large — 1024 × 1024 units is a good first room. The new brush is selected. Drag its top edge in the Side or Front view to set its height, about 256.

<img src="images/getting-started/room-1-brush.png" width="900" alt="A large box brush drawn and selected">

**2. Make it a room.** With the brush still selected, click **Room**, in the strip over the 3D view, and accept the default wall thickness of 16. The box becomes six walls — `room_left`, `room_right`, `room_bottom`, `room_top`, `room_front` and `room_back` in the Scene list — with a light in the ceiling:

<img src="images/getting-started/room-2-done.png" width="900" alt="The finished room: six walls and a ceiling light">

**3. Add a Player Start.** Right-click inside the room in the Top view and choose **PlayerStart**. Added from the Top view, it stands at height 0; press **Ctrl+Tab** to switch to the Side view and check it stands on the floor, dragging it up if it is inside the floor brush.

**4. Play.** Press **Play** or **F5**. You are standing in your room: **W A S D** to move, **Space** to jump, **Esc** for the pause menu. Press **F5** again to go back to the editor.

From here, try texturing the walls from the [Asset Browser](https://github.com/ViciousSquid/Fio/wiki/Asset-Browser), cutting a doorway with **Subtract**, or drawing a second room next door. [Basic concept: Brushes](https://github.com/ViciousSquid/Fio/wiki/Basic-concept:--Brushes) covers brushes in depth.

## Shortcuts

**Help > Keys...** lists every shortcut that works, and the keys you have bound with the console's `bind`. Type in its box to find one.

### Editing

| Keys | Action |
| --- | --- |
| Ctrl+Z / Ctrl+Y | Undo / redo (Ctrl+Shift+Z redoes too) |
| Ctrl+C / Ctrl+V | Copy / paste the selection (pasted one grid step away) |
| Shift+Space | Clone the selection |
| Ctrl+G | Snap the selection to the grid (**Edit > Snap to Grid**): each brush or curve moves to the nearest grid line, and keeps its size. What is grouped moves together |
| Del / Backspace | Delete the selection |
| Esc | Back out of rotate mode, Face Mode or a drag |
| H / Shift+H | Hide the selection / unhide everything |
| Arrow keys (Shift: further) | Nudge the selection in the 2D view under the pointer, or else the one in front |
| Shift+R | Rotate mode on / off |
| Ctrl+T / Ctrl+I | Select touching / inside |
| Ctrl+Shift+T / Ctrl+Shift+I | Select partial tall / complete tall |
| 1 / 2 (or Shift+A / Shift+B) | Select tool / Brush tool |
| F | Face Mode: click a face to texture it |
| Page Up / Page Down | Rotate the selected face's texture 90° |
| T or Shift+S | Surface Inspector ([Surface Inspector and Texturing](https://github.com/ViciousSquid/Fio/wiki/Surface-Inspector-and-Texturing)) |
| Shift+5 | Fit the textures |

### View and panels

| Keys | Action |
| --- | --- |
| Ctrl+Tab | Cycle the 2D view between the Top, Side and Front tabs (Radiant-inspired layout) |
| Z | Freelook in the 3D view (Esc releases the mouse) |
| G, [ , ] | Show or hide the grid; halve / double its size |
| P | Show or hide the Property editor |
| Ctrl+L | Logic Graph |
| Ctrl+Shift+W / Ctrl+Shift+C | Logic wizard / Cutscene wizard |
| ` | Debug console |
| F3 | System Monitor |
| F12 | Connection lines on / off |
| Ctrl+Shift+S / Ctrl+Shift+R | Save Layout / Reset Layout |
| F5 | Play / Stop |
| Shift+F5 | Play just this map, without [Multiplayer](https://github.com/ViciousSquid/Fio/wiki/Multiplayer) (*new in 4.0*) |

### In Play

| Keys | Action |
| --- | --- |
| W A S D, Space, C, Shift | Move, jump, crouch, sprint |
| E | Use / interact |
| 1 2 3 4 5 | Select weapon |
| Left click | Fire; throw what you are carrying; press a button on a screen |
| Tab | Leave a zoomed screen |
| Esc | Pause menu (Save, Load, Options, Exit to Editor) |
| ` | In-game console |
| F6 | Model collision on / off |
| F1 | Kiosk (full-screen) mode on / off |
| F7 | Shows what each monster is doing ([Monster](https://github.com/ViciousSquid/Fio/wiki/Monster)) |
| F9 | A second player joins or leaves ([Split‐Screen](https://github.com/ViciousSquid/Fio/wiki/Split%E2%80%90Screen)) |
| F11 | Next level of [quality](https://github.com/ViciousSquid/Fio/wiki/Renderer) (*new in 4.0*) |
| F5 | Stop, back to the editor |

Console commands can be bound to keys with `bind <key> <command>` ([Console commands](https://github.com/ViciousSquid/Fio/wiki/Console-commands)).

## Saving and sharing

**File > Save** (Ctrl+S) writes the map as JSON ([Map format](https://github.com/ViciousSquid/Fio/wiki/Map-format-(.json))), and the editor also autosaves. **Save As** has no shortcut (Ctrl+Shift+S is **View > Save Layout**). **Tools > Export Game Package...** (Ctrl+Shift+E) puts a map and all it needs in one file, a [`.fiopak`](https://github.com/ViciousSquid/Fio/wiki/.fiopak-archive), for your friends: they double-click it and play.

## Where next

- [Fio Algebra and Verbs](https://github.com/ViciousSquid/Fio/wiki/Algebra-and-Verbs) — a world is a program, and its objects have verbs
- [Basic concept: Brushes](https://github.com/ViciousSquid/Fio/wiki/Basic-concept:--Brushes) — boxes, angled brushes, faces, brush entities
- [Entities (Things)](https://github.com/ViciousSquid/Fio/wiki/Entities-(Things)) — every entity type
- [Triggers & The I/O Logic System](https://github.com/ViciousSquid/Fio/wiki/Triggers-&-The-I-O-Logic-System) — making things happen
- [Logic Graph Editor](https://github.com/ViciousSquid/Fio/wiki/Logic-Graph-Editor) — wiring I/O visually
- [Terrain](https://github.com/ViciousSquid/Fio/wiki/Terrain) · [Water](https://github.com/ViciousSquid/Fio/wiki/Water) · [Light](https://github.com/ViciousSquid/Fio/wiki/Light) · [Monster](https://github.com/ViciousSquid/Fio/wiki/Monster) · [Prop](https://github.com/ViciousSquid/Fio/wiki/Prop)
- [Asset Browser](https://github.com/ViciousSquid/Fio/wiki/Asset-Browser) · [Property editor](https://github.com/ViciousSquid/Fio/wiki/Property-editor) · [Scene Hierarchy](https://github.com/ViciousSquid/Fio/wiki/Scene-Hierarchy)
- [Console commands](https://github.com/ViciousSquid/Fio/wiki/Console-commands) · [Save Games](https://github.com/ViciousSquid/Fio/wiki/Save-Games)
- [Renderer Technical overview](https://github.com/ViciousSquid/Fio/wiki/Renderer-Technical-overview) — how a frame is drawn
