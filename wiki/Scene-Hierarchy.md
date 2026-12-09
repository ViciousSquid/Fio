> Applies to Fio 3.6.0.0.

# Scene Hierarchy

The **Scene Hierarchy** is a tree of everything in the level. Module: `editor/scene_hierarchy.py`. **View > Scene Hierarchy** shows or hides it.

<img width="169" height="568" alt="image" src="https://github.com/user-attachments/assets/0dfad4c8-d0e1-4f52-a8c5-d9835e973bd3" />

## The tree

The tree has four sections:

| Section | Rows |
|---|---|
| **Terrain** | One row per terrain in the map. |
| **Brushes** | Every brush. One with no `name` shows as `Brush N`, `Trigger N` or `Gravity Volume N`. |
| **Curves** | Every [curve](https://github.com/ViciousSquid/Fio/wiki/Curves), as `Curve N` when it has no name. |
| **Things** | Every entity, by its name or as `Thing N`. |

- **Selection** is kept in step with the 2D and 3D views in both directions.
- **Indicators** for tag, hidden and locked are drawn left of the name.
- **Groups**: the members of a [brush group](https://github.com/ViciousSquid/Fio/wiki/Brush-Groups) sit next to each other, tinted and boxed in the group's colour.
- **Search** box: filters and highlights matches by name; the clear button empties it.
- **Sort** button cycles `Default`, `A-Z`, `By Type`.

## The dock

The dock (`editor/hierarchy_dock.py`) opens 200 px wide and can be resized between 140 and 400 px. The arrow button at its top collapses it to a 28 px strip, and clicking it again opens it to its last width. The collapsed state and width are saved with the layout ([Docking, Layouts and Menus](https://github.com/ViciousSquid/Fio/wiki/Docking-Layouts-and-Menus)).

## Context menu

<img width="266" height="266" alt="image" src="https://github.com/user-attachments/assets/7c551a43-73f0-415f-ab27-ae5eb38cab79" />

Section headers have no menu. What a row's menu offers depends on what is selected.

### Brushes and things

| Item | Shown for | What it does |
|---|---|---|
| Curve actions | a single curve | The curve's own actions, at the top. |
| **Focus on** / **Focus on N objects** | anything | Centres the 2D and 3D views on the selection. |
| **Select Group '*name*'** | members of a group | One entry per visgroup or brush group the selection is in. |
| **Visgroup** submenu | anything | **New Visgroup from Selection...**, **Add to '*name*'**, **Remove from '*name*'**, **Manage Visgroups...** |
| **Add to Group...** / **Edit Group...** | anything | Opens the **Group** dialog ([Brush Groups](https://github.com/ViciousSquid/Fio/wiki/Brush-Groups)). |
| **Ungroup**, **Hide Group** / **Show Group** | grouped objects | Dissolve the group, or hide or show all its members. |
| **Lock All**, **Unlock All**, **Hide All**, **Show All** | several brushes, or several things | Applies to every selected row. |
| **Lock** / **Unlock**, **Hide** / **Show** | a single brush or thing | |
| **Tag** submenu | a single brush or thing | None, Red, Orange, Yellow, Green, Blue, Pink, White. |
| **Inspect** | a single thing | Opens a live, read-only view of the entity. |
| **Properties** | a single brush or thing | Shows it in the [Property editor](https://github.com/ViciousSquid/Fio/wiki/Property-editor). |

### Terrain rows

| Item | What it does |
|---|---|
| Sculpt / Stamp | Sculpts or stamps this terrain in the 3D view; choosing it again stops. |
| **Edit Terrain...** | Opens the terrain settings. |
| **Lock** / **Unlock** | A locked terrain cannot be sculpted or edited. |
| **Rename...** | Renames this terrain. |
| **Add Terrain Beside** | Adds a terrain next to this one: West (-X), East (+X), North (-Z) or South (+Z). |
| **Delete Terrain** | Removes this terrain. |

## Hidden, locked and tagged

- A **hidden** object is not drawn and is not solid. **H** hides the selection and **Shift+H** shows everything hidden.
- A **locked** object cannot be moved. **File > Settings… > Editor > Locked items not selectable** also stops it being selected in the 2D views (`[Display] locked_not_selectable_2d`).
- A **tag** is a coloured marker for keeping track of an object, stored as its `color`. Tagged objects show the tag in the corner of their outline in the 2D views too.

See [View Filters and VisGroups](https://github.com/ViciousSquid/Fio/wiki/View-Filters-and-VisGroups). The refresh is guarded by tests that count work rather than time (`tests/editor/`, `tests/performance/test_hierarchy_refresh_benchmark.py`).
