> Applies to Fio 4.0.

# Visibility
## View Filters and VisGroups

View filters decide what the editor's views show while editing. There are four independent mechanisms:

- **Filter groups** ("auto visgroups") — every brush and entity belongs to exactly one kind (world brushes, triggers, lights, …) and each kind can be shown or hidden.
- **User visgroups** — named sets of brushes and entities, by stable id, each shown or hidden. A visgroup has its own UUID and can also be the target of an I/O connection.
- **[Sections](https://github.com/ViciousSquid/Fio/wiki/Sections)** (*new in 4.0*) — parts of the map that come and go as one in Play; here they can be hidden while you work.
- **The cordon** — a box; while it is on, only what reaches into it is shown.

They hide objects from the 3D view, the 2D views, picking and connection lines. They never change the map's objects and they never apply in Play: Play always shows the world as it is. They are separate from the per-object `hidden` and `lock` flags, which are authored map state (see [Per-object hidden and lock flags](#per-object-hidden-and-lock-flags)).

## Using it

- **Filter menu** (menu bar): one checkable entry per kind of object, ticked while it shows, then *Show All*.
- **Visibility window**: the eye button on the toolbar, or *View → Visibility*.
- **Scene hierarchy**: right-click objects → *Visgroup* → *New Visgroup from Selection...*, add to / remove from an existing visgroup, or *Manage Visgroups...*.

### Filter groups

In menu order:

| Key | Menu label | Members |
|---|---|---|
| `world` | World brushes | Every brush that is none of the kinds below (including Glow and subtract brushes) |
| `tools` | Tool brushes | *New in 4.0.* Plain brushes with the clip, trigger or GUI texture on any face, or nodraw on every face |
| `nodraw` | Nodraw | *New in 4.0.* A filter of faces, not of brushes: unticked, the 3D view leaves out every nodraw face, and a brush that is only nodraw is hidden everywhere |
| `movers` | Movers & doors | Brushes with `is_mover` or `is_door` |
| `triggers` | Triggers | Brushes with `is_trigger` (unless they are water, fog, glass or glow), and `Trigger` entities |
| `gravity` | Gravity volumes | Brushes with `is_gravity_volume` ([Gravity Volumes](https://github.com/ViciousSquid/Fio/wiki/Gravity-Volumes)) |
| `water` | Water | Water brushes |
| `glass` | Glass | Brushes with shader `Glass` |
| `fog` | Fog | Brushes with `is_fog` or shader `Fog` |
| `terrain` | Terrain | The map's terrain |
| `lights` | Lights | Light entities. An emissive [Decal](https://github.com/ViciousSquid/Fio/wiki/Decals) is in the renderer's light list but is not counted as a light |
| `pathnodes` | Path nodes | `PathNode` entities |
| `monsters` | Monsters | `Monster` entities |
| `props` | Props & models | Props and any entity with a model (not the private editor model of e.g. a player start) |
| `effects` | Effects | Effect entities |
| `portals` | Portals | `Portal` entities |
| `logic` | Logic entities | `LogicRelay`, `LogicGate`, `LogicTimer`, `LogicDice`, `LogicSwap`, `LogicCommand`, `LogicCamera`, `LogicSpawner`, `LogicState`, `LevelChanger` |
| `sounds` | Speakers | `Speaker` entities |
| `player` | Player starts | `PlayerStart` entities |
| `entities` | Other entities | Every other entity |

Filter-group state is session state: it is not written to the map or to `settings.ini`, and loading a map does not reset it.

### The Visibility window

A window with five tabs: **User**, **Groups**, **Auto**, **Sections** and **Cordon**. The padlock button keeps it on top of everything; that choice is stored as `[Visgroups] always_on_top` in `settings.ini`.

**User tab** — a list of visgroups with a checkbox (shown/hidden) and the number of members that still exist in the map.

| Button | Effect |
|---|---|
| New from Selection | Creates `Visgroup N` holding the selected objects |
| Add Selection / Remove Selection | Adds the selection to / removes it from the current visgroup |
| Select Members | Selects every brush and entity in the current visgroup |
| Delete | Deletes the visgroup; its objects stay |

Double-click a name to rename it; untick a visgroup to hide its members. An object can be in several visgroups and is hidden if any of them is hidden.

**Groups tab** — the map's [brush groups](https://github.com/ViciousSquid/Fio/wiki/Brush-Groups), each with its members and member count. These are groups of objects that move together, not view filters.

| Button | Effect |
|---|---|
| Group Selection... | Opens the **Group** dialog for the selected brushes and entities |
| Select Members | Selects every member of the current group |
| Edit... | Opens the **Group** dialog to rename the group or add and remove members |
| Ungroup | Dissolves the group; its members stay |

Double-click a group's name to rename it; double-click a member to select it.

**Auto tab** — the same twenty filters as the Filter menu, as a checklist, plus *Show All*.

**Sections tab** — the map's [sections](https://github.com/ViciousSquid/Fio/wiki/Sections), each with a tick and how much belongs to it. The tick shows or hides it in the editor only: nothing is saved, and every section is shown when a map is opened. The buttons are on the [Sections](https://github.com/ViciousSquid/Fio/wiki/Sections#the-sections-tab) page.

**Cordon tab** — *Cordon on: show only what is inside the box*, Min/Max X, Y, Z (whole units, step 16, range ±1 000 000) and *Set from Selection*, which fits the box round the selected objects (brush bounds, entity positions) and turns the cordon on. The default box is −512..512 on every axis. Corners are reordered so min ≤ max.

Changing visgroups or the cordon marks the map as modified; changing filter groups does not.

## What a filter does

An object is filtered out when any of these holds:

1. its filter group is hidden;
2. its id is in a hidden visgroup;
3. the cordon is on and the object does not reach into it: a brush by its bounds, an entity by its position.

| Where | Effect |
|---|---|
| 3D view | Filtered brushes and entities are not drawn. |
| Terrain | Hidden by the `terrain` filter. The cordon and visgroups do not apply to terrain |
| 2D views | Filtered objects are not drawn and cannot be hit by clicks or the drag box. The cordon is drawn as a dashed orange rectangle |
| Picking in the 3D view | Skips filtered objects |
| Connection lines | Drawn only between objects the filters show |
| Selection | Filtering does not deselect anything. A filtered object simply cannot be picked in the views; it can still be selected from the scene hierarchy or with *Select Members* |
| Play | Ignored |
| Saving | Unaffected: filtered objects are saved like any other |

## Storage in the map

Two top-level keys are added when the map has at least one visgroup or the cordon is on:

```json
{
  "visgroups": [
    {"id": "<uuid>", "name": "Upper floor", "visible": true, "ids": ["<brush or entity id>", "…"]}
  ],
  "cordon": {"enabled": false, "min": [-512.0, -512.0, -512.0], "max": [512.0, 512.0, 512.0]}
}
```

| Key | Meaning |
|---|---|
| `visgroups[].id` | The visgroup's UUID, made once and kept. An I/O connection that targets the visgroup stores it, so renaming the visgroup does not break the connection. A visgroup loaded without one gets a new one, kept from the next save |
| `visgroups[].name` | Display name; entries without a name are skipped on load |
| `visgroups[].visible` | Shown (default true) |
| `visgroups[].ids` | Stable ids of members, sorted. Ids of objects that no longer exist are dropped when saving |
| `cordon.enabled` | Default false |
| `cordon.min`, `cordon.max` | Box corners; default ±512. Malformed values fall back to the default cordon |

Membership is by id, so it survives undo/redo and renames; see [Stable UUIDs](https://github.com/ViciousSquid/Fio/wiki/Stable-UUIDs). Visgroup and cordon edits are not undo steps.

## Per-object hidden and lock flags

These are map data, not view filters, but they interact with what the views show:

| Flag | Stored | Effect |
|---|---|---|
| `hidden` | `brush['hidden']`, `thing.properties['hidden']` | The object is hidden in the editor views and in Play. It is the same flag the I/O `Hide` / `Show` inputs write. The 2D views treat an object as hidden when it is `hidden` *or* filtered; 3D picking skips hidden brushes |
| `lock` | `brush['lock']`, `thing.properties['lock']` | The object cannot be dragged or nudged in the 2D views and is skipped by 3D click-picking. With `[Display] locked_not_selectable_2d` on, locked objects also cannot be selected in the 2D views |

Both are toggled from the scene hierarchy context menu (*Lock* / *Unlock*, *Hide* / *Show* on one object; *Lock All*, *Unlock All*, *Hide All*, *Show All* with several brushes or several things selected) and shown there as an icon before the name (hidden takes precedence over lock).

The same menu's **Tag** submenu marks objects with a colour (None, Red, Orange, Yellow, Green, Blue, Pink, White); *in 4.0* it works on several selected objects at once. A tag is only a marker: it is drawn in the scene hierarchy and in the 2D views, and hides nothing. See [Scene Hierarchy](https://github.com/ViciousSquid/Fio/wiki/Scene-Hierarchy).

`hidden` also has keyboard shortcuts, the same as *Edit → Hide Selected* / *Unhide All*:

| Key | Effect |
|---|---|
| `H` | Sets `hidden` on every selected brush and entity, then clears the selection. One undo step. Does nothing without a selection |
| `Shift+H` | Clears `hidden` on every brush and entity in the map, whether or not anything is selected. One undo step; does nothing when nothing is hidden |

## View menu entries

| Entry | Effect |
|---|---|
| Dock toggles | Show or hide the Scene Hierarchy, 3D View, 2D Views and Properties/Console docks (`P` toggles Properties/Console) |
| HD preview | Checkable; draws the editor's 3D view with full lighting, as Play is. Enabled only with it ([Renderer](https://github.com/ViciousSquid/Fio/wiki/Renderer)) |
| Asset Browser, *Thumbnail Size* | Asset browser visibility and thumbnail size (Medium, Small, Smallest) |
| Surface Inspector (T) | Show or hide the [Surface Inspector](https://github.com/ViciousSquid/Fio/wiki/Surface-Inspector-and-Texturing) |
| Visibility | Shows or hides the Visibility window |
| Connection Links | Checkable; I/O connection links in the editor views (`F12`) |
| Quality | The level of [quality](https://github.com/ViciousSquid/Fio/wiki/Renderer): Automatic, Low, Medium, High or Ultra |
| Display | How brushes are drawn: Wireframe, Solid Lit, Textured or Overlay |
| Camera | The view in Play: First person, Third person or Overhead. **Editor > Streaming** is for a [Big World](https://github.com/ViciousSquid/Fio/wiki/BigWorld-Plugin) map: On loads the cells round the camera, Off the whole world |
| Save Layout / Restore Layout / Reset Layout | Dock layout (Save Layout is `Ctrl+Shift+S`); see [Docking, Layouts and Menus](https://github.com/ViciousSquid/Fio/wiki/Docking-Layouts-and-Menus) |
| Opaque Triggers | Checkable; draws trigger and gravity volumes filled, not just their edges, in the 3D view |

## Console commands

No console command changes filter groups, visgroups or the cordon. The related commands act on the per-object `hidden` flag:

| Command | Effect |
|---|---|
| `hide <name>` | Sets `hidden` on the named brush or entity (as the I/O `Hide` input does; in Play the collision grid is rebuilt for a brush) |
| `show <name>` | Clears `hidden` |

See [Console commands](https://github.com/ViciousSquid/Fio/wiki/Console-commands).

## Source

`filters.rs` (the filters, visgroups and cordon) and `visgroups_ui.rs` (the window) in `app/fio-app/src`.
