> Applies to Fio 3.6.0.0.

# Getting started & Basic Navigation

Fio is a world editor and the engine that runs the world. You build with **brushes** (boxes of geometry) and **things** (lights, monsters, props, logic), press **Play**, and the world you are editing runs — no compile or bake step. To run Fio from source, see [Building and Running from Source](https://github.com/ViciousSquid/Fio/wiki/Building-and-Running-from-Source).

This page walks you through the editor window, the toolbar and the right-click menu, then builds a first room you can walk around in.

## The editor window

<img src="images/getting-started/editor-default.png" width="900" alt="The Fio editor with its default layout">

| Area | What it is for |
| --- | --- |
| **Scene** (left) | Every brush and thing in the map, grouped and searchable ([Scene Hierarchy](https://github.com/ViciousSquid/Fio/wiki/Scene-Hierarchy)). |
| **3D View** | The world as it looks, and as it plays. |
| **2D Views** | Top (XZ), Side (YZ) and Front (XY) plans, where most building happens. **Ctrl+Tab** cycles between them. |
| **Asset Browser** | Textures, models, maps and audio ([Asset Browser](https://github.com/ViciousSquid/Fio/wiki/Asset-Browser)). |
| **Properties / Debug Console** | The selected object's settings ([Property editor](https://github.com/ViciousSquid/Fio/wiki/Property-editor)), and the console ([Debug console](https://github.com/ViciousSquid/Fio/wiki/Debug-console)). |
| **Menu bar** | File, Edit, Select, View, Filter, Curve, Tools, Debug, Plugins and Help. On macOS the menus are in the system menu bar at the top of the screen. |
| **Toolbar** (right edge) | The editing tools and the **Play** button — see below. |
| **Bottom bar** | **Grid Size** (the size of the world the 2D grid covers, 512 to 16384), **Cull Dist**, **Display** mode, **Cam** (the Play camera: First Person or Overhead) and **Renderer**. The snap step is not on the bar: **[** and **]** change it. |

Every panel can be resized, closed, or floated in its own window. A floating panel stays where you put it; hold **Shift** while dragging it to dock it again. **View > Reset Layout** puts everything back. See [Docking, Layouts and Menus](https://github.com/ViciousSquid/Fio/wiki/Docking-Layouts-and-Menus) for the menus, saved layouts and the macOS menu bar.

### Moving around

| | 3D View | 2D Views |
| --- | --- | --- |
| **Look / pan** | Hold the **right mouse button** and move the mouse | **Right-drag** |
| **Move** | **W A S D** while holding the right mouse button | — |
| **Zoom** | Mouse wheel | Mouse wheel (zooms at the cursor) |
| **Freelook** | **Z** toggles it on and off (Esc releases the mouse) | — |
| **Switch view** | — | **Ctrl+Tab** cycles the Top, Side and Front tabs |

## The toolbar

The toolbar sits down the right-hand edge of the window. Its buttons are grouped by the coloured strip underneath them: **orange** for tools and modes, **green** for editing actions, **blue** for procedural and view tools, and **Play** last. On a tool or mode button the strip lights up while it is active. Hovering over any button shows its name and shortcut.

<img src="images/getting-started/toolbar-labelled.png" width="420" alt="The toolbar with every button labelled">

The picture predates the **Curves** button, which sits between **Procedural Tools** and **Visgroups & Cordon**; the table below is current.

| # | Button | What it does |
| --- | --- | --- |
| 1 | **Select tool** (1 or Shift+A) | Click to select; drag a box in a 2D view to marquee-select; click empty space to deselect. |
| 2 | **Brush tool** (2 or Shift+B) | Drag in a 2D view to draw a new box brush. A plain click always starts a new brush; **Shift+click** selects one instead. |
| 3 | **Vertex mode** (3 or Shift+V) | Drag a corner of the selected brush. |
| 4 | **Edge mode** (4 or Shift+E) | Drag an edge of the selected brush. |
| 5 | **Face mode** (5 or Shift+F) | Drag a face to move its plane; Ctrl-drag shears it. Click a mode's button again to go back to moving whole objects. **Q** steps through Select, Brush, Vertex, Edge and Face. |
| 6 | **Room** | Turns the selected brush into a room: asks for a wall thickness, hollows it into six walls, and hangs lights from the ceiling (one for every 1024 × 1024 units of floor). |
| 7 | **Hollow** | Turns the selected brush into a hollow shell of the thickness you choose, without lights. |
| 8 | **Clone** (Shift+Space) | Copies the selection; click to place the copy (right-click throws it away). |
| 9 | **Subtract** | Cuts the selected brush out of the brushes it overlaps — for doorways, windows and alcoves — and out of the terrain. |
| 10 | **Scissor / Clip** (X) | Click two points to draw a cutting line; **Enter** cuts and keeps one side, **Shift+Enter** splits the brush in two. |
| 11 | **Cutscenes** | Opens the cutscene wizard ([Cutscenes](https://github.com/ViciousSquid/Fio/wiki/Cutscenes)). |
| 12 | **Procedural Tools** | A menu with the terrain editor ([Terrain](https://github.com/ViciousSquid/Fio/wiki/Terrain)) and the level generator ([Procedural level generator](https://github.com/ViciousSquid/Fio/wiki/Procedural-level-generator)). |
| 13 | **Curves** | Opens the Curves panel, for curved surfaces (patches) ([Curves](https://github.com/ViciousSquid/Fio/wiki/Curves)). |
| 14 | **Visgroups & Cordon** | Shows and hides groups of objects, and limits the view to a box ([View Filters and VisGroups](https://github.com/ViciousSquid/Fio/wiki/View-Filters-and-VisGroups)). |
| 15 | **Toggle 3D grid** (G) | Shows or hides the grid. **[** and **]** halve and double the grid size. |
| 16 | **Play** (F5) | Drops you into the world and plays it. Press it again, or F5, to stop and return to the editor. **Debug > PLAY** does the same. |

The number keys **1** to **5** pick the five orange tools in order. Rotating has no button: **Shift+R** turns rotate mode on and off (hold and drag in a 2D view to spin the selection).

### Moving the toolbar to the top

The toolbar doesn't have to stay on the right. Drag it by its handle (the grip at its top end) to the top of the window, under the menu bar, and it docks there as a horizontal strip with **Play** at the end:

<img src="images/getting-started/toolbar-top-closeup.png" width="700" alt="The toolbar docked horizontally under the menu bar">

<img src="images/getting-started/editor-toolbar-top.png" width="900" alt="The editor with the toolbar docked at the top">

It can also be docked along the bottom of the window, or dragged out to float on its own. Fio remembers where you left it.

**Toolbar Zoom:** with **Settings > Display > Toolbar Zoom** on (or the console command `toolbarzoom on`), the icon under the mouse swells, as the macOS Dock does.

## The right-click menu

Right-click (without dragging) on empty space in a 2D view to add a **thing** where you clicked:

<img src="images/getting-started/right-click-menu.png" width="180" alt="The 2D view's right-click menu">

| Item | Adds |
| --- | --- |
| **Light** | A point light ([Light](https://github.com/ViciousSquid/Fio/wiki/Light)). |
| **Effect** | A fire, orb, explosion or custom animated effect, with an optional light. |
| **PlayerStart** | Where the player begins. **Play needs one** ([Player Start](https://github.com/ViciousSquid/Fio/wiki/Player-Start)). |
| **Prop** | A model: scenery that only collides ([Prop](https://github.com/ViciousSquid/Fio/wiki/Prop)). |
| **Prop Physics** | A Prop the physics simulates: it falls, is pushed and stacks, and can be carried, collected or explode. |
| **Monster** | An enemy ([Monster](https://github.com/ViciousSquid/Fio/wiki/Monster)). |
| **Speaker** | A sound source ([Speaker](https://github.com/ViciousSquid/Fio/wiki/Speaker)). |
| **Spawner** | Spawns things when triggered ([Spawner](https://github.com/ViciousSquid/Fio/wiki/Spawner)). |
| **LevelChanger** | Takes the player to another map ([LevelChanger](https://github.com/ViciousSquid/Fio/wiki/LevelChanger)). |
| **Reflection Probe** | Captures reflections for nearby surfaces ([Reflection Probe](https://github.com/ViciousSquid/Fio/wiki/Reflection-Probe)). |
| **Shaker** | Shakes the screen when its Shake input fires ([Effects, Explosions and Shaker](https://github.com/ViciousSquid/Fio/wiki/Effects-Explosions-and-Shaker)). |
| **Logic Entities ›** | LogicRelay, LogicTimer, LogicGate, LogicCommand and State Store ([Logic Entities](https://github.com/ViciousSquid/Fio/wiki/Logic-Entities)). |
| **Nodes ›** | Camera nodes and PathNodes ([PathNodes](https://github.com/ViciousSquid/Fio/wiki/PathNodes), [Camera](https://github.com/ViciousSquid/Fio/wiki/Camera)). |
| **Portal ›** | A single portal, or a linked pair ([Portal](https://github.com/ViciousSquid/Fio/wiki/Portal)). |
| **Plugins ›** | Things added by enabled plugins (only shown when there are any). |

Right-clicking a **selected brush** gives that brush's own menu instead of the list above:

- three buttons along the top that make it a **Cylinder**, a **Bevel** or a **Mesh** curve ([Curves](https://github.com/ViciousSquid/Fio/wiki/Curves));
- **Convert To:** with **Light Volume** (replaces the brush with a light that lights exactly its box, see [Light Volumes and Cookies](https://github.com/ViciousSquid/Fio/wiki/Light-Volumes-and-Cookies)), **Terrain** (replaces it with a terrain covering its footprint), **Prop Physics** (the brush falls and tumbles in play) and **Gravity Volume** ([Gravity Volumes](https://github.com/ViciousSquid/Fio/wiki/Gravity-Volumes));
- **Select Inside**, which selects everything inside that brush.

A brush that is already a prop_physics or gravity volume offers **Convert back to brush** instead. A brush that is under the cursor but not selected counts as empty space. Right-clicking a Prop offers **Convert To: Prop Physics** (or back to **Prop**).

## Your first room

**1. Draw a brush.** Pick the **Brush tool** (2) and drag a box out in the Top view. Make it large — 1024 × 1024 units is a good first room — and switch to the Side or Front view (**Ctrl+Tab**) to drag its height to about 256. The new brush is selected (yellow in the 3D view):

<img src="images/getting-started/room-1-brush.png" width="900" alt="A large box brush drawn and selected">

**2. Make it a room.** With the brush still selected, click **Room** (6) and accept the default wall thickness of 16. The box becomes six walls — `room_left`, `room_right`, `room_bottom`, `room_top`, `room_front` and `room_back` in the Scene list — with a light in the ceiling:

<img src="images/getting-started/room-2-done.png" width="900" alt="The finished room: six walls and a ceiling light">

**3. Add a Player Start.** Right-click inside the room in the Top view and choose **PlayerStart**. Added from the Top view, it stands at height 0; press **Ctrl+Tab** to switch to the Side view and check it stands on the floor, dragging it up if it is inside the floor brush.

**4. Play.** Press **Play** (16) or **F5**. You are standing in your room: **W A S D** to move, **Space** to jump, **Esc** for the pause menu. Press **F5** again to go back to the editor.

From here, try texturing the walls from the [Asset Browser](https://github.com/ViciousSquid/Fio/wiki/Asset-Browser), cutting a doorway with **Subtract** (9), or drawing a second room next door. [Basic concept: Brushes](https://github.com/ViciousSquid/Fio/wiki/Basic-concept:--Brushes) covers brushes in depth.

## Shortcuts

**Help > Keys** lists every shortcut, including any you have rebound; these are the defaults. (Its Play-mode list calls F9 the lighting debug view; F9 toggles split-screen, as below.)

### Editing

| Keys | Action |
| --- | --- |
| Ctrl+Z / Ctrl+Y | Undo / redo |
| Ctrl+C / Ctrl+V | Copy / paste the selection (pasted one grid step away) |
| Shift+Space | Clone the selection and place the copy |
| Del / Backspace | Delete the selection |
| Esc | Back out: cancel a drag, leave a mode, or deselect |
| H / Shift+H | Hide the selection / unhide everything |
| Arrow keys | Nudge the selection one grid step |
| Shift+R | Rotate mode on / off |
| Ctrl+K | Drag an arrow from the selected entity to another to link them |
| Ctrl+T / Ctrl+I | Select touching / inside |
| Ctrl+Shift+T / Ctrl+Shift+I | Select partial tall / complete tall |
| Q | Step Select, Brush, Vertex, Edge, Face |
| Shift+V / Shift+E / Shift+F | Vertex / Edge / Face mode |
| X, then Enter / Shift+Enter | Clip: keep one side / keep both sides |
| 1 2 3 4 5 | Select tool, Brush tool, Vertex, Edge, Face mode |
| Page Up / Page Down | Rotate the selected face's texture 90° |
| T | Surface Inspector ([Surface Inspector and Texturing](https://github.com/ViciousSquid/Fio/wiki/Surface-Inspector-and-Texturing)) |

### View and panels

| Keys | Action |
| --- | --- |
| Ctrl+Tab | Cycle the 2D view between the Top, Side and Front tabs |
| Z | Freelook in the 3D view (Esc releases the mouse) |
| G, [ , ] | Show or hide the grid; halve / double its size |
| P | Show or hide the Property editor |
| Ctrl+L | Logic Graph |
| Ctrl+Shift+W / Ctrl+Shift+C | Logic wizard / Cutscene wizard |
| Ctrl+Shift+E | Export Game Package |
| ` | Debug console |
| F1 / F2 / F3 | Connection lines / wireframe / System Monitor |
| Ctrl+P | Camera-position window |
| Ctrl+Shift+S | Save Layout |
| F5 | Play / Stop |

### In Play

| Keys | Action |
| --- | --- |
| W A S D, Space, C, Shift | Move, jump, crouch, sprint |
| E | Use / interact |
| 1 2 3 4 | Select weapon |
| Esc | Pause menu (Save, Load, Options, Exit to Editor) |
| ` | In-game console |
| F6 / F7 | Model collision / Monster Debug window |
| F9 | Split-screen on / off ([Split-Screen](https://github.com/ViciousSquid/Fio/wiki/Split‐Screen)) |
| F12 | Kiosk (full-screen) mode on / off |

Console commands can be bound to keys with `bind <key> <command>` ([Console commands](https://github.com/ViciousSquid/Fio/wiki/Console-commands)).

## Saving and sharing

**File > Save** (Ctrl+S) writes the map as JSON ([Map format](https://github.com/ViciousSquid/Fio/wiki/Map-format-(.json))), and the editor also autosaves. **Save As** has no shortcut (Ctrl+Shift+S is **View > Save Layout**). **Export Game Package** (Ctrl+Shift+E) writes a self-contained [`.fiopak`](https://github.com/ViciousSquid/Fio/wiki/.fiopak-archive) that plays in another Fio install and in the [Android player](https://github.com/ViciousSquid/Fio/wiki/Fio-Player-(Android)).

## Where next

- [Fio Algebra and Verbs](https://github.com/ViciousSquid/Fio/wiki/Algebra-and-Verbs) — a world is a program, and its objects have verbs
- [Basic concept: Brushes](https://github.com/ViciousSquid/Fio/wiki/Basic-concept:--Brushes) — boxes, angled brushes, faces, brush entities
- [Entities (Things)](https://github.com/ViciousSquid/Fio/wiki/Entities-(Things)) — every entity type
- [Triggers & The I/O Logic System](https://github.com/ViciousSquid/Fio/wiki/Triggers-&-The-I-O-Logic-System) — making things happen
- [Logic Graph Editor](https://github.com/ViciousSquid/Fio/wiki/Logic-Graph-Editor) — wiring I/O visually
- [Terrain](https://github.com/ViciousSquid/Fio/wiki/Terrain) · [Water](https://github.com/ViciousSquid/Fio/wiki/Water) · [Light](https://github.com/ViciousSquid/Fio/wiki/Light) · [Monster](https://github.com/ViciousSquid/Fio/wiki/Monster) · [Prop](https://github.com/ViciousSquid/Fio/wiki/Prop)
- [Asset Browser](https://github.com/ViciousSquid/Fio/wiki/Asset-Browser) · [Property editor](https://github.com/ViciousSquid/Fio/wiki/Property-editor) · [Scene Hierarchy](https://github.com/ViciousSquid/Fio/wiki/Scene-Hierarchy)
- [Console commands](https://github.com/ViciousSquid/Fio/wiki/Console-commands) · [Save Games](https://github.com/ViciousSquid/Fio/wiki/Save-Games)
- [Renderer Technical overview](https://github.com/ViciousSquid/Fio/wiki/Renderer-Technical-overview) — Classic and HD_High
