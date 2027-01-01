> Applies to Fio 4.0.

# Docking, Layouts and Menus

The editor window is made of dockable panels, toolbars and a menu bar. This page covers how panels dock and float, how the arrangement is saved, and what every menu holds. For a first tour of the window, see [Getting started & Basic Navigation](https://github.com/ViciousSquid/Fio/wiki/Getting-started--&-Basic-Navigation).

## Panels

The panels are the **Scene Hierarchy**, the **3D View**, the **2D Views**, **Properties/Console** and the **Asset Browser**. Each one can be shown or hidden from the **View** menu. `P` shows or hides Properties/Console from anywhere in the editor.

### Floating and docking

Drag a panel by its title bar, or double-click it, to float it. A floating panel stays where you put it, even when you move it across the window.

- To dock a panel, hold **Shift** while dragging it. It docks where you let go; panels in one place become tabs.
- To put a floating panel back where it was docked, double-click its title bar.
- The first time you float a panel, a message reminds you: "Floating - hold Shift while dragging to dock it; double-click its title bar to put it back".

The Scene Hierarchy can also collapse to a narrow strip; see [Scene Hierarchy](https://github.com/ViciousSquid/Fio/wiki/Scene-Hierarchy).

### Toolbars

The tool toolbar can be docked at the top, the bottom or the right of the window, or float. On the right it turns vertical. It cannot be docked on the left. Drag it by its grip, or right-click the toolbar and choose **Position > Top** or **Right**.

The same right-click menu lists every button with a tick. Untick one to take it off the toolbar; **Show All** brings them all back. The others slide to make room for a button or to close its gap. The menu stays open while you choose, and the choice is remembered.

**Large Toolbar Buttons** in **File > Settings… > Display** makes its buttons bigger. Every button is always on screen: the window cannot be made too small for them, large buttons shrink towards the default size when there is less room, and on a screen too short for a vertical toolbar it lies along the top instead. The Toolbar Zoom of 3.6 is not in 4.0.

### The 2D views

**File > Settings… > Editor > Layout** (*new in 4.0*) chooses between **Radiant-inspired**, one 2D Views panel with Top, Side and Front tabs, and **Hammer-inspired**, the four views at once in a square, as in Hammer: 3D and Top, with Front and Side beneath. It changes as soon as you press OK.

In the Hammer-inspired layout:

- Properties and the Console stand over the Asset Browser, to the right of the views.
- The Scene Hierarchy starts folded to a thin strip on the left. Its arrow opens it.
- Drag the lines between the views to resize them.

Each layout keeps its own arrangement of panels, so you can switch between them without losing either.

### Tool windows

*New in 4.0:* a tool window opens beside the 3D view, or over as little of it as its size lets it: the Surface Inspector, Decal tool, Visibility, Debug Tables, Profiler, Terrain Editor, Procedural Map Generator, Logic Graph and Cutscenes. The GUI Editor and windows that ask a question open in the middle.

## Layouts

The layout is the place and size of the window, of every panel and of the toolbar, and the Scene Hierarchy's width and collapsed state.

| Action | Where | Key | What it does |
|---|---|---|---|
| **Save Layout** | **View** menu | `Ctrl+Shift+S` | Saves the current layout to `settings.ini`. The Debug Console says "Layout saved." |
| **Restore Layout** | **View** menu | `Ctrl+Shift+L` | Puts back the saved layout, and the window's size and place, without restarting. With nothing saved, the Debug Console says "No saved layout found. Save a layout first." |
| **Reset Layout** | **View** menu | `Ctrl+Shift+R` | Asks first, then removes the saved layout and puts back Fio's default arrangement. |

The layout is also saved when Fio closes, so the editor opens as you left it. It is kept in `[Layout]` in `settings.ini`, apart from the layout of Fio 3.6, so the two do not disturb each other. The keys are fixed.

## Menu bar

On macOS the menus are in the menu bar at the top of the screen, and **About**, **Settings…** and **Quit** are in the **Fio** menu there. On Windows and Linux they are in the window.

The menus are, in order: **File**, **Edit**, **Select**, **View**, **Filter**, **Curve**, **Tools**, **Debug** and **Help**. (3.6 had a **Plugins** menu too.)

An entry is dimmed while there is nothing for it to act on.

### File

| Entry | Key |
|---|---|
| **New Map** | `Ctrl+N` |
| **Open...** | `Ctrl+O` |
| **Recent** | submenu |
| **Save** | `Ctrl+S` |
| **Save As...** | none |
| **Settings...** | opens the [Settings Window](https://github.com/ViciousSquid/Fio/wiki/Settings-Window) |
| **Exit** | `Ctrl+Q` |

### Edit

| Entry | Key |
|---|---|
| **Undo** | `Ctrl+Z` |
| **Redo** | `Ctrl+Y` |
| **Copy** | `Ctrl+C` |
| **Paste** | `Ctrl+V` |
| **Snap to Grid** | `Ctrl+G`; moves what is selected onto the grid |
| **Hide Selected** | `H` |
| **Unhide All** | `Shift+H` |
| **Colours…** | Two tabs: the grid colours (major, minor, background) and the title bar colour of Fio's floating windows, such as SysMon and the pause menu. Saved as `[GridColours]` and `[WindowColours]`. |

### Select

| Entry | Key |
|---|---|
| **Object Mode** | `Shift+O` |
| **Vertex Mode** | `Shift+V` |
| **Edge Mode** | `Shift+E` |
| **Face Mode (geometry)** | `Shift+F` |
| **Surface Inspector…** | `T` or `Shift+S`; see [Surface Inspector and Texturing](https://github.com/ViciousSquid/Fio/wiki/Surface-Inspector-and-Texturing) |
| **Cycle Tool / Component Mode** | `Q` |
| **Select Touching** | `Ctrl+T` (Thicken when only curves are selected) |
| **Select Inside** | `Ctrl+I` (Invert when only curves are selected) |
| **Select Partial Tall** | `Ctrl+Shift+T` |
| **Select Complete Tall** | `Ctrl+Shift+I` |

### View

| Entry | What it does |
|---|---|
| **Quality** | Automatic, Low, Medium, High or Ultra: see [Renderer and Quality](https://github.com/ViciousSquid/Fio/wiki/Renderer). `F11` goes to the next. |
| **Display** | How brushes, models and terrain are drawn: Wireframe, Solid Lit, Textured or Overlay. |
| **Camera** | Play's [camera](https://github.com/ViciousSquid/Fio/wiki/Camera): First Person, Third Person or Overhead. Above them **Editor > Streaming**: whether the 3D view of a [Big World](https://github.com/ViciousSquid/Fio/wiki/BigWorld-Plugin) map holds only what is near its camera (On) or the whole map (Off). |
| **Scene Hierarchy**, **3D View**, **2D Views**, **Properties/Console** | Show or hide each panel. `P` toggles Properties/Console. |
| **HD preview** | Full lighting in the editor's 3D view too. Play always has it, from [quality](https://github.com/ViciousSquid/Fio/wiki/Renderer) Medium up. |
| **Asset Browser** | Shows or hides the [Asset Browser](https://github.com/ViciousSquid/Fio/wiki/Asset-Browser). |
| **Thumbnail Size** | Medium, Small or Smallest thumbnails in the Asset Browser. |
| **Surface Inspector** | `T`. |
| **Visibility** | Shows or hides the [Visibility window](https://github.com/ViciousSquid/Fio/wiki/View-Filters-and-VisGroups): visgroups, groups, layers and the cordon. |
| **Connection Links** | `F12`; I/O links in the editor views |
| **Save Layout**, **Restore Layout**, **Reset Layout** | See [Layouts](#layouts). |
| **Opaque Triggers** | Draws trigger and gravity volumes filled in the 3D view, not just their edges. |

### Filter

One entry per kind of object, ticked while it is shown, then **Show All**. See [View Filters and VisGroups](https://github.com/ViciousSquid/Fio/wiki/View-Filters-and-VisGroups).

### Curve

| Entry | Key |
|---|---|
| **Curves Panel...**, the curve shapes, **Simple Patch Mesh...** | |
| **Insert** and **Delete** submenus (rows and columns) | `Ctrl+Shift+Num++`, `Ctrl+Num++`, `Ctrl+Shift+Num+-`, `Ctrl+Num+-` |
| **Invert** | `Ctrl+I` (Invert when only curves are selected) |
| **Matrix > Transpose** | `Ctrl+Shift+M` |
| **Redisperse > Rows** (also Columns and intermediates) | `Ctrl+E` |
| **Space Columns/Rows Evenly** | |
| **Cap Selection** | `Shift+C` |
| **Cap Texture (flat)** | `Ctrl+Shift+N` |
| **Match Corner Texture** | `Shift+6` |
| **Thicken...** | `Ctrl+T` (Thicken when only curves are selected) |
| **Bend Mode** | `B` |

See [Curves](https://github.com/ViciousSquid/Fio/wiki/Curves).

### Tools

| Entry | Key |
|---|---|
| **GUI Editor** | the interactive screens; see [GUI Editor](https://github.com/ViciousSquid/Fio/wiki/GUI-Editor) |
| **Autocaulk...** | see [Autocaulk](https://github.com/ViciousSquid/Fio/wiki/Autocaulk) |
| **Cutscenes...** | `Ctrl+Shift+C` |
| **Networking** | playing with other machines; see [Networking](https://github.com/ViciousSquid/Fio/wiki/Networking) |
| **Navigation** | how monsters find their way; see [Navigation](https://github.com/ViciousSquid/Fio/wiki/Navigation) |
| **Custom Items…** | the two custom slots; see [Items](https://github.com/ViciousSquid/Fio/wiki/Items) |
| **Logic Graph Editor…** | `Ctrl+L`; see [Logic Graph Editor](https://github.com/ViciousSquid/Fio/wiki/Logic-Graph-Editor) |
| **Logic Wizard…** | `Ctrl+Shift+W` |
| **HD Readiness Report...** | lists each texture the map uses and where its material maps come from; see [Material Maps](https://github.com/ViciousSquid/Fio/wiki/Material-Maps) |
| **Terrain Generator…** | the Terrain Editor; see [Terrain](https://github.com/ViciousSquid/Fio/wiki/Terrain) |
| **Procedural Map Generator…** | see [Procedural level generator](https://github.com/ViciousSquid/Fio/wiki/Procedural-level-generator) |
| **Decal Tool** | checkable; see [Decals](https://github.com/ViciousSquid/Fio/wiki/Decals) |
| **Export Game Package...** | `Ctrl+Shift+E`; the map, the maps it leads to and all they use in one [`.fiopak`](https://github.com/ViciousSquid/Fio/wiki/.fiopak-archive) |
| **Play Game Package...** | plays a `.fiopak` |

### Debug

| Entry | Key |
|---|---|
| **PLAY** (reads **STOP** while playing) | `F5` |
| **PLAY just this map** | `Shift+F5`; without the game and the bots it is made for, for example [Multiplayer](https://github.com/ViciousSquid/Fio/wiki/Multiplayer) |
| **Sysmon (F3)** | `F3`; ticked while [SysMon](https://github.com/ViciousSquid/Fio/wiki/System-Monitor-(SysMon)) shows |
| **Dice** | rolls dice, and shows the rolls of the running map; see [LogicDice](https://github.com/ViciousSquid/Fio/wiki/LogicDice) |
| **Position (Ctrl+P)** | the live camera-position window; the console's `pos` opens it too |
| **Project Overview…** | what the map contains, and when it was made and saved |
| **Validate All Connections…** | checks every connection for a missing target, input or output |
| **Debug Tables** | see [Debug Tables](https://github.com/ViciousSquid/Fio/wiki/Debug-Tables) |
| **Monster Debug** | `F7` in Play: what every monster sees, hears and does |
| **Bot Debug** | each monster's and bot's decisions; see [Bots](https://github.com/ViciousSquid/Fio/wiki/Bots) |
| **Profiler** | *new in 4.0*: every thread's work on one timeline |

### Help

- **Keys...** lists every keyboard shortcut that works, and your own `[KeyBindings]`.
- **About**.

## Source

| Concern | Code (in `app/fio-app/src`) |
|---|---|
| Menus | `menus.rs` |
| Toolbar | `toolbar.rs` |
| Panels, floating, docking, layouts | `docks.rs`, `dock_ui.rs` |
| Tool windows beside the 3D view | `window_place.rs` |
| Keys | `menus.rs` (`OTHER_KEYS`), `ui.rs` (`shortcuts`) |
