> Applies to Fio 3.6.0.0.

# Brush Groups

A **brush group** is a set of brushes and entities attached to one another. Grouped objects always move together in the editor. In Play, a group with a mover or a door carries its other members along: a door and the glass set into it, a lift and the lights and props on it.

A group can also be the target of an I/O connection, so one signal reaches every member.

Brush groups are not visgroups. A visgroup only hides and shows objects in the editor ([View Filters and VisGroups](https://github.com/ViciousSquid/Fio/wiki/View-Filters-and-VisGroups)); a brush group ties objects together.

## Making and editing a group

Select the brushes and entities, then do one of these:

- In the [Scene Hierarchy](https://github.com/ViciousSquid/Fio/wiki/Scene-Hierarchy), right-click and choose **Add to Group...** (or **Edit Group...** when the selection is already grouped).
- In the **Visgroups & Cordon** window, on the **Groups** tab, press **Group Selection...**.

Both open the **Group** dialog:

| Control | What it does |
|---|---|
| **Group name:** | Type a new name, or pick an existing group to join. A new group is offered a free name, `Group N`. |
| Hint line | Says what OK will do: make a new group, add the selection to a group, or rename the group. |
| **Members of the group** | Every member, ticked. Untick one to take it out of the group. |
| **Ungroup** | Dissolves the group. Its members stay where they are, detached. |
| **OK** / **Cancel** | OK refuses while the group would hold more than one mover or door, and the hint says "Maximum of 1 mover per group: untick one of the movers." |

Typing a name no group has, while editing a group, renames that group. Renaming a group to a name that is already in use merges the two groups.

### Other ways to manage groups

| Where | Action |
|---|---|
| Scene Hierarchy right-click | **Select Group '*name*'**, **Ungroup**, **Hide Group** / **Show Group** |
| Visgroups & Cordon window, **Groups** tab | **Select Members**, **Edit...**, **Ungroup**. Double-click a group's name to rename it; double-click a member to select it. |

In the Scene Hierarchy, a group's members sit next to each other, tinted and boxed in the group's colour. Each group gets one of 12 colours, in the order the groups first appear.

## Rules

- A group holds at most one mover or door. The Property editor refuses to make a second member a mover or door.
- Taking members out of a group with **Ungroup** in the Scene Hierarchy dissolves any group left with a single member.
- Copying grouped objects (clone or paste) does not add the copies to the original group. Copies of two or more members of one group become a new group, `<name> (copy)`; a lone copy is not grouped.
- Some curve tools, such as **Thicken**, put the result in a group with the curve so they move together ([Curves](https://github.com/ViciousSquid/Fio/wiki/Curves)).

## In the editor

Moving or rotating one member moves or rotates every member. A locked member is not moved.

## In Play

A group whose members include a mover or a door is carried by it. That brush is the group's **leader**; if the group somehow has more than one, a door is chosen first. See [Doors and Movers](https://github.com/ViciousSquid/Fio/wiki/Doors-and-Movers).

- **Brushes** in the group follow the leader: each keeps its offset from the leader and turns with it. A player standing on one is carried, as on the mover itself.
- **Entities** in the group are carried by position only; they keep their own facing. An entity with `parent_mover` set follows that mover instead.
- A solid model **Prop** in the group takes its collision with it. A physics Prop (`prop_physics`) is a body of its own, and the group does not move its collision.
- When Play stops, every member is put back where it was authored.

A group with no mover or door does nothing in Play.

## Groups as I/O targets

A connection's target can be a group. Every member receives the input, in scene order, as if it were the target. A member that does not accept the input ignores it: a `TurnOff` sent to a group of lights and a door turns the lights off, and the door does nothing.

- In the I/O editor, the target list has a **GROUPS** section. Each entry reads `name [group: N]`, where N is the number of members. The inputs offered are every input that any member accepts.
- Both visgroups and brush groups can be targets. A visgroup is stored by its UUID in the connection's `target_id`, so renaming it keeps the connection. A brush group is found by its name.
- Targets are resolved in this order: an entity's id, a group's id, an entity's name, a group's name. A group never shadows an entity with the same name.

See [Triggers & The I/O Logic System](https://github.com/ViciousSquid/Fio/wiki/Triggers-&-The-I-O-Logic-System). The [Logic Graph Editor](https://github.com/ViciousSquid/Fio/wiki/Logic-Graph-Editor) has no node for a group, so connections to groups are not drawn there.

## Storage

A group is every object with the same `brush_group` name. On a brush it is a key of the brush itself; on an entity it is one of its `properties`:

```json
{"id": "…", "pos": [0, 64, 0], "size": [128, 8, 128], "is_mover": true, "brush_group": "Lift"}
```

In a saved game, a carried brush is marked `group_follower`, so loading the save does not mistake it for a mover of its own.

## Source

| Concern | Code |
|---|---|
| Groups in the editor | `editor/brush_groups.py` |
| The Group dialog | `editor/brush_group_dialog.py` |
| Groups in Play | `engine/logic_groups.py` |
| Groups as I/O targets | `engine/io_groups.py`, `editor/io_editor_widget.py` |
| Tests | `tests/editor/test_brush_groups.py`, `tests/editor/test_io_group_dialog.py`, `tests/logic/test_brush_groups_play.py`, `tests/logic/test_io_group_targets.py` |
