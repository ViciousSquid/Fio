> Applies to Fio 4.0.

# Logic Graph Editor

The Logic Graph Editor is a node-graph view of the map's [I/O connections](https://github.com/ViciousSquid/Fio/wiki/Triggers-&-The-I-O-Logic-System). Every named entity is a node, its declared outputs and inputs are pins, and every `OutputConnection` is a wire. It edits the same connection records as the Property editor's I/O tab; it is a second editor for them, not a second data model.

Open it with **Ctrl+L** or **Tools → Logic Graph Editor…**. It is a window of its own beside the editor, and *in 4.0* it hides during Play.

<img src="https://github.com/user-attachments/assets/22283623-21a2-4776-a2ae-71649f5276f0" width="800">

> Changes made in the graph are **not** written to the entities until you press **Apply** (or **Ctrl+S** inside the graph window). Until then the scene, Play and the I/O tab still see the old connections.

## Using it

| Action | How |
| :--- | :--- |
| Create a connection | Drag from an **output pin** (orange, right side of a node) to an **input pin** (blue, left side) of another node |
| Create a connection without aiming at a pin | Drag from an output pin and release anywhere on another node: a menu lists that node's inputs (`●` marks inputs already wired; tooltips show the description of inputs registered for the type) |
| Edit parameter, delay, fire-once | Right-click the wire → **Edit delay / parameter…** (Delay 0–999 s, step 0.1, 2 decimals; *Fire once*) |
| Delete a connection | Right-click the wire → **Delete connection**, or select the wire and press **Delete** |
| Remove every wire touching a node | Right-click the node → **Clear all connections from this node** (incoming and outgoing) |
| Show or hide a node's unused pins | Double-click the node, or right-click → **Show all N pins** / **Show only connected pins** |
| Move a node | Drag it |
| Select several | Rubber-band drag on the background |
| Pan | Middle mouse button drag |
| Zoom | Mouse wheel, or the **+** / **−** buttons in the top-right corner (factor 1.15 per step) |
| Find an entity | **Ctrl+F**, type part of a name or type; matches are selected; **Enter** frames them |
| Frame the selection (or everything) | **F** |
| Fit the whole graph | **Home** |
| Write the graph to the map | **Apply** button or **Ctrl+S** |

Toolbar:

| Control | Effect |
| :--- | :--- |
| *Find entity…* | Search by name or type (case-insensitive substring) |
| **Wire info** (on by default) | Draws each wire's parameter, delay (`2s`) and `once` flag on the wire |
| **All pins** (off by default) | Expands every node to show all declared pins, not only connected ones |
| **Arrange** | Lays the graph out left to right by signal flow and fits it in view |
| **Reload** | Rebuilds the graph from the scene; asks first if there are unapplied changes |
| **Wizard…** | Opens the Logic Wizard against this graph; its connections appear as wires and still need **Apply** |
| **Apply** | Writes the graph to the entities. The button turns amber while there are unapplied changes |

Rules the graph enforces when wiring: a wire starts at an output and ends at an input; source and target must be different nodes (an entity cannot be wired to itself here); a second wire between the same two pins is ignored. New wires are created with an empty parameter, no delay, `fire_once` false, and both the target's name and UUID.

Closing the window with unapplied changes asks **Apply / Discard / Cancel**.

## What is shown

* **Nodes.** One per Thing or brush that has a non-empty `name`. Each node is as wide as its longest input and output names need side by side, counted over every pin, so it keeps its width when expanded. Unnamed entities have no node. The header colour follows the I/O type: `monster` red, `light` yellow, `door` and `mover` blue, `speaker` and `portal` and `logic_camera` purple, `trigger` orange, `logic_relay` / `logic_gate` / `logic_timer` / `prop` / `logic_spawner` green, `playerstart` and `path_node` teal, `levelchanger` pink, `logic_state` ochre, plain `brush` grey-blue; any other type grey.
* **Pins.** The entity's inputs and outputs: the names its type has, then any the entity has of its own. A brush with a [GUI](https://github.com/ViciousSquid/Fio/wiki/GUI-Editor) face, for example, has the GUI inputs and an output per button and list on its faces. A collapsed node shows only pins that carry a wire, plus an "N more…" row; all other nodes' inputs are revealed while a wire is being dragged so there is always somewhere to drop it. The [generic inputs](https://github.com/ViciousSquid/Fio/wiki/Triggers-&-The-I-O-Logic-System) (`Kill`, `SetTint` on a Thing, and so on) are not pins unless the type declares them.
* **Wires.** Resolved by `target_id` first, then by `target_name` (first node with that name). A group is not a node, so a connection that targets a [visgroup or brush group](https://github.com/ViciousSquid/Fio/wiki/Brush-Groups) has no wire.
* **Connections that cannot be drawn.** A connection whose target is not in the map, whose output or input name is not a declared pin of the type, that lives on an unnamed entity, or that is still a raw dict from an old map has no wire. The status bar reports the count (`N connections cannot be shown … click for details`) and clicking it lists them. They are preserved: **Apply** writes them back unchanged after the drawn ones.

## Layout and what is saved

* Node positions are stored per entity UUID in the map file:

  ```json
  "logic_graph": {
    "node_positions": {
      "402c3c0e-4aa7-46f2-915d-16817c6d9e9f": {"x": 260.0, "y": 0.0}
    }
  }
  ```

  The key is written only when at least one position exists.
* A node without a saved position is auto-placed: on a grid, with a source swapped to the left of its target, then packed into columns by real node height. Nodes with saved positions are never moved automatically.
* **Arrange** assigns each node the column of the longest connection chain that reaches it (cycles are handled by limiting the walk), sorts each column by name, and stores the result.
* *New in 4.0:* the graph follows the map. A change made elsewhere (undo, the I/O tab, the console, another map) is drawn at once while the graph has no edits of its own. With some, they are kept until **Apply** or **Reload**, and the status line says the map has changed.

## Apply semantics

1. The whole Apply is one undo step.
2. For every entity that has a node, and every entity holding connections that cannot be drawn, the connections are replaced by the wires leaving its node, followed by those that cannot be drawn, in their original order. Other entities are not touched.
3. A connection you did not edit keeps its record in the map exactly as it was.

Connection edits made elsewhere while the graph has unapplied changes are overwritten by **Apply**. Press **Reload** first to pick them up.

The Logic Wizard opened from this window's **Wizard…** button adds its connections as wires, which still need **Apply**. Opened from the Tools menu it writes to the map itself, as one undo step.

## Source

`logic_graph.rs` in `fio-rs/crates/fio-app/src` is the graph itself (nodes, wires, layout, what Apply writes); `logic_graph_ui.rs` is its window; `logic_wizard.rs` holds the wizard's scenarios.

The node menu's **Select in editor** selects the entity in the editor. (It did nothing in 3.6.)

## See also

[Triggers & The I/O Logic System](https://github.com/ViciousSquid/Fio/wiki/Triggers-&-The-I-O-Logic-System) · [Logic Entities](https://github.com/ViciousSquid/Fio/wiki/Logic-Entities) · [Property editor](https://github.com/ViciousSquid/Fio/wiki/Property-editor) · [Map format (.json)](https://github.com/ViciousSquid/Fio/wiki/Map-format-(.json)) · [Stable UUIDs](https://github.com/ViciousSquid/Fio/wiki/Stable-UUIDs)
