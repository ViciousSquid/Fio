> Applies to Fio 3.6.0.0.

# Docking, Layouts and Menus

The editor window is made of dockable panels, toolbars and a menu bar. This page covers how panels dock and float, how the arrangement is saved, and what every menu holds. For a first tour of the window, see [Getting started & Basic Navigation](https://github.com/ViciousSquid/Fio/wiki/Getting-started--&-Basic-Navigation).

## Panels

The panels are the **Scene Hierarchy**, the **3D View**, the **2D Views**, **Properties/Console** and the **Asset Browser**. Each one can be shown or hidden from the **View** menu. `P` shows or hides Properties/Console from anywhere in the editor.

### Floating and docking

Drag a panel by its title bar to float it. A floating panel stays where you put it, even when you move it across the window.

- To dock a panel, hold **Shift** while dragging it. Qt shows where it would dock, and it docks there when you let go.
- To put a floating panel back where it was docked, double-click its title bar.
- The first time you float a panel, a toast reminds you: "Floating — hold Shift while dragging to dock it; double-click its title bar to put it back".

A floating panel is kept on a screen: if it would end up off every screen, it is moved back onto one.

The Scene Hierarchy can also collapse to a narrow strip; see [Scene Hierarchy](https://github.com/ViciousSquid/Fio/wiki/Scene-Hierarchy).

### Toolbars

The tool toolbar can be docked at the top, the bottom or the right of the window, or float. On the right it turns vertical. It cannot be docked on the left.

**Toolbar Zoom** makes the toolbar's icons swell under the cursor. Turn it on in **File > Settings… > Display** or with the `toolbarzoom` console command (`[Display] ToolbarZoom`). The Play button keeps its size, and its label grows instead.

## Layouts

The layout is the size and place of the window, every panel and toolbar, and the Scene Hierarchy's width and collapsed state.

| Action | Where | Key | What it does |
|---|---|---|---|
| **Save Layout** | **View** menu | `Ctrl+Shift+S` | Saves the current layout to `settings.ini`. The status bar says "Layout saved." |
| **Restore Layout** | **View** menu | see below | Puts back the saved layout without restarting. With nothing saved, a toast says "No saved layout found. Save a layout first." |
| **Reset Layout** | **View** menu | see below | Asks first, then removes the saved layout and puts back Fio's default arrangement. |

The layout is also saved every time Fio closes and when kiosk mode starts, so the editor opens as you left it.

The keys come from `[Controls] save_layout`, `restore_layout` and `reset_layout` in `settings.ini`. Save Layout's key is set when the editor starts. Restore Layout's and Reset Layout's keys (`Ctrl+Shift+L` and `Ctrl+Shift+R` when the file has none) are only applied after you press **OK** in the [Settings Window](https://github.com/ViciousSquid/Fio/wiki/Settings-Window). Until then those two have no key.

### When a saved layout is not used

- If the saved panel arrangement cannot be restored, Fio uses the default and says so in a toast.
- When a new version of Fio changes the default arrangement, a saved arrangement from before is dropped once, with the toast "Dock layout reset to the new default". The window's size and place are kept.

## Menu bar

The menus are, in order: **File**, **Edit**, **Select**, **View**, **Filter**, **Curve**, **Tools**, **Debug**, **Plugins** and **Help**.

On macOS the menus are in the system menu bar at the top of the screen. To keep them in the editor window instead, set `[Display] macos_native_menu_bar = False` in `settings.ini` and restart Fio.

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
| **Scene Hierarchy**, **3D View**, **2D Views**, **Properties/Console** | Show or hide each panel. `P` toggles Properties/Console. |
| **HD preview** | Draws the editor's 3D view as HD_High draws Play. Ticked by default; enabled only with the [HD_High](https://github.com/ViciousSquid/Fio/wiki/HD_High-Renderer) renderer. |
| **Asset Browser** | Shows or hides the [Asset Browser](https://github.com/ViciousSquid/Fio/wiki/Asset-Browser). |
| **Thumbnail Size** | Medium, Small or Smallest thumbnails in the Asset Browser. |
| **Surface Inspector** | `T`. |
| **Visgroups / Cordon** | Shows or hides the [Visgroups & Cordon window](https://github.com/ViciousSquid/Fio/wiki/View-Filters-and-VisGroups). |
| **Connection Links** | `F1`. I/O links in the editor views. |
| **Show whole world** | For streamed Big World maps; see [View Filters and VisGroups](https://github.com/ViciousSquid/Fio/wiki/View-Filters-and-VisGroups). |
| **Save Layout**, **Restore Layout**, **Reset Layout** | See [Layouts](#layouts). |
| **Opaque Triggers** | Draws trigger brushes solid in the 3D view. |

### Filter

One entry per kind of object, ticked while it is shown, then **Show All**. See [View Filters and VisGroups](https://github.com/ViciousSquid/Fio/wiki/View-Filters-and-VisGroups).

### Curve

| Entry | Key |
|---|---|
| **Curves Panel...**, the curve shapes, **Simple Patch Mesh...** | |
| **Insert** and **Delete** submenus (rows and columns) | `Ctrl+Shift+Num++`, `Ctrl+Num++`, `Ctrl+Shift+Num+-`, `Ctrl+Num+-` |
| **Invert** | `Ctrl+I` |
| **Matrix > Transpose** | `Ctrl+Shift+M` |
| **Redisperse > Rows** (also Columns and intermediates) | `Ctrl+E` |
| **Space Columns/Rows Evenly** | |
| **Cap Selection** | `Shift+C` |
| **Cap Texture (flat)** | `Ctrl+Shift+N` |
| **Match Corner Texture** | `Shift+6` |
| **Thicken...** | `Ctrl+T` |
| **Bend Mode** | `B` |

See [Curves](https://github.com/ViciousSquid/Fio/wiki/Curves).

### Tools

| Entry | Key |
|---|---|
| **Autocaulk** | see [Autocaulk](https://github.com/ViciousSquid/Fio/wiki/Autocaulk) |
| **Cutscenes...** | `Ctrl+Shift+C` |
| **Custom Items…** | |
| **Logic Graph Editor…** | `Ctrl+L`; see [Logic Graph Editor](https://github.com/ViciousSquid/Fio/wiki/Logic-Graph-Editor) |
| **Logic Wizard…** | `Ctrl+Shift+W` |
| **HD Readiness Report...** | |
| **Terrain Generator…** | |
| **Procedural Map Generator…** | see [Procedural level generator](https://github.com/ViciousSquid/Fio/wiki/Procedural-level-generator) |
| **Decal Tool** | checkable; see [Decals](https://github.com/ViciousSquid/Fio/wiki/Decals) |
| **Export Game Package...** | `Ctrl+Shift+E` |
| **Play Game Package...** | |

### Debug

| Entry | Key |
|---|---|
| **PLAY** (reads **STOP** while playing) | |
| **Sysmon (F3)** | `F3`; ticked while [SysMon](https://github.com/ViciousSquid/Fio/wiki/System-Monitor-(SysMon)) shows |
| **Position (Ctrl+P)** | `Ctrl+P`; the live camera-position window |
| **Project Overview…** | |
| **Validate All Connections…** | |
| **Debug Tables** | see [Debug Tables](https://github.com/ViciousSquid/Fio/wiki/Debug-Tables) |

### Plugins

One submenu per loaded plugin: the plugin's own actions (shown only while it is on), then **Enabled** to turn it on or off. With no plugins it says "No plugins loaded". See [Plugin API](https://github.com/ViciousSquid/Fio/wiki/Plugin-API).

### Help

- **Keys...** opens the **Keyboard Shortcuts** window: every keyboard shortcut in two columns, **Shortcut** and **Action**, grouped by category, including your own `[KeyBindings]`. Type in **Find** to filter by key or description. It reads the shortcuts afresh each time it opens.
- **About**.

## Source

| Concern | Code |
|---|---|
| Menus and toolbars | `editor/ui.py` |
| Floating and docking | `editor/dock_floating.py` (`FloatingDockGuard`) |
| Layouts | `editor/main_window.py` (`save_layout`, `restore_layout`, `reset_layout`, `load_layout`) |
| Toolbar Zoom | `editor/toolbar_zoom.py` |
| macOS menu bar | `editor/desktop_style.py`, `main.py` |
| Help > Keys | `editor/shortcuts.py`, `editor/shortcuts_window.py` |
