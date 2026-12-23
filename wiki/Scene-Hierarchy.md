> Applies to Fio 4.0.

# Scene Hierarchy

The **Scene Hierarchy** is a tree of everything in the world. **View > Scene Hierarchy** shows or hides it.

<img width="169" height="568" alt="image" src="https://github.com/user-attachments/assets/0dfad4c8-d0e1-4f52-a8c5-d9835e973bd3" />

## The tree

*New in 4.0*, the hierarchy is a real tree of folders that open and close. An object stands in one place: in its group, if it has one, else under its kind. (The pictures on this page are of 3.6, which listed everything flat.)

| Section | What is in it |
|---|---|
| **Terrain** | One row per terrain in the map. |
| **Things** | Every entity, in a folder for each type (Lights, Monsters, Props...), by its name or as `Thing N`. |
| **Groups** | Each [brush group](https://github.com/ViciousSquid/Fio/wiki/Brush-Groups) and its members, in the group's colour. |
| **Brushes** | Folders for **Triggers**, **Doors**, **Movers**, **Water**, **Fog**, **Physics**, **Gravity Volumes** and **Clip**; then the plain brushes. One with no `name` shows as `Brush N`, `Trigger N` or `Gravity Volume N`. |
| **Curves** | Every [curve](https://github.com/ViciousSquid/Fio/wiki/Curves), as `Curve N` when it has no name. |

A kind that holds only one object has no folder of its own.

- **Selection** is kept in step with the 2D and 3D views in both directions.
- **Marks** for tag, hidden and locked are drawn beside the name.
- **Search** box: shows only the objects whose names match. Once something is typed, **W** matches whole words only, and the cross (or **Esc**) empties the box.
- The **sort** button steps through **Made** (the order they were made), **A-Z** and **Type**.

## The dock

The dock can be resized, floated, or collapsed to a narrow strip. The collapsed state and width are saved with the layout ([Docking, Layouts and Menus](https://github.com/ViciousSquid/Fio/wiki/Docking-Layouts-and-Menus)).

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
| **Tag** submenu | anything | None, Red, Orange, Yellow, Green, Blue, Pink, White. *New in 4.0:* it tags every selected brush, or every selected thing, at once; a tick shows the tag they all have. |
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
| **Add Terrain on Top** | *New in 4.0.* Adds a raised terrain over half of this one, with cliffs. See [Terrain](https://github.com/ViciousSquid/Fio/wiki/Terrain#terrains-in-a-map). |
| **Delete Terrain** | Removes this terrain. |

## Hidden, locked and tagged

- A **hidden** object is not drawn and is not solid. **H** hides the selection and **Shift+H** shows everything hidden.
- A **locked** object cannot be moved. **File > Settings… > Editor > Locked items not selectable** also stops it being selected in the 2D views (`[Display] locked_not_selectable_2d`).
- A **tag** is a coloured marker for keeping track of an object. *In 4.0* it is drawn over brushes and entities in the 2D views too. A brush's tag is stored as its `color`, an entity's as its `tag_colour` (3.6 stored an entity's in `color`, which on a light is the colour of its light).

See [View Filters and VisGroups](https://github.com/ViciousSquid/Fio/wiki/View-Filters-and-VisGroups).

## Source

`hierarchy.rs` (names, order, search), `hierarchy_tree.rs` (the tree), `hierarchy_tree_ui.rs` and `hierarchy_menu.rs`, in `fio-rs/crates/fio-app/src`.
