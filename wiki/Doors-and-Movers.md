> Applies to Fio 3.6.0.0.

# Doors and Movers

A **door** and a **mover** are brushes that move in Play. A door slides open in one of six directions, waits, and closes again; the player can open it, or it can be locked, need a key, or open only by I/O. A mover travels back and forth along a direction, spins, or follows a chain of [PathNodes](https://github.com/ViciousSquid/Fio/wiki/PathNodes), and can be sent to a named node and stop there, which is how a lift reaches a floor. Both carry a player standing on them, carry the brushes and entities grouped with them, and are driven through the [I/O system](https://github.com/ViciousSquid/Fio/wiki/Triggers-&-The-I-O-Logic-System).

| | |
| :--- | :--- |
| Make one | Select a brush; in the Property editor's **General** tab, tick **Door** or **Mover** under **Behaviours**. The **Door** or **Mover** tab appears |
| Flags on the brush | `is_door`, `is_mover` |
| I/O types | `door`, `mover` |
| Runtime | `engine/logic_movers.py: LogicMovers` (set-up, path following); `engine/mover_table.py: MoverTable` (per-tick motion of every mover and door as NumPy columns) |
| Player activation | `engine/logic_interaction.py` |
| Groups riding movers | `engine/logic_groups.py` |
| Input handlers | `editor/io_handlers.py` (`door_*`, `mover_*`, `brush_glow_*`) |
| Worked example | `maps/Elevator_Test.json` |

Moving brushes are never written to while they move: the mover table holds where each one is now, and rendering, collision, picking and saved games ask it. When Play stops every door and mover is back where it was built.

## Doors

### Door tab

| Key | Editor | Default | Meaning |
| :--- | :--- | :--- | :--- |
| `door_mode` | **Mode** | `slide` | `slide`: the leaf moves along **Open Direction**. `swing`: it turns on a hinge like a real door (below) |
| `door_direction` | **Open Direction** (slide) | `up` | `up`, `down`, `north` (+Z), `south` (-Z), `east` (+X), `west` (-X) |
| `door_distance` | **Open Distance** | `128.0` (else the brush's `distance`) | How far it travels, units |
| `door_lip` | **Lip (stay closed)** | absent (the field shows 8) | Subtracted from the distance, so this much of the door stays in the opening. Travel never drops below 1 unit |
| `door_speed` | **Speed** | the brush's `speed`, else `128` (the field shows 64) | Units a second |
| `door_auto_open` | **Auto-open when player is near** | `false` | Opens by itself when the player comes near, unless it is locked or needs a key |
| `door_locked` | **Locked (requires trigger to open)** | `false` | The player cannot open it; I/O can |
| `door_needs_key` | **Requires key to open** | `false` | The player needs a key to open it |
| `door_key_name` | **Key Name** (shown with **Requires key**) | `blue_key` | `blue_key`, `red_key`, `yellow_key` or `custom` |
| `door_link` | **Linked Doors** | `""` | A name shared by doors that give way together: a double door's leaves (see below) |
| `door_hinge` | **Hinge** (swing) | `min` | The end of the leaf's long side it hangs from: `min` the -X / -Z end, `max` the +X / +Z end |
| `door_swing_angle` | **Swing Angle** (swing) | `90` | How wide it opens, 1 – 180 degrees |
| `door_swing_side` | **Opens** (swing) | `away` | `away`: away from whoever opens it (the player; I/O opens it away from the player too). `positive` / `negative`: always towards + / - its thin axis |
| `open_time` | — (map file) | `3.0` | Seconds it stays fully open before it closes |

**▶ Preview Door** plays the door in the editor. With a key set, the tab says which key collectable gives it and **Select Key Prop ▸** selects that Prop.

### How a door behaves

A door is `closed`, `opening`, `open`, `closing` or `stopped`. Opening, it moves at a constant speed; fully open, it waits `open_time` seconds, fires `OnClose` and closes. Every door closes by itself once it has been open for its `open_time`.

**The player.** When the player is within 80 units of a closed door's sides (64 above or below), Fio checks it in this order:

| Door | What happens |
| :--- | :--- |
| **Auto-open**, not locked, no key | It opens |
| **Locked** | Nothing is shown, unless it also needs a key, which shows `Locked`. Pressing Use fires `OnLockedUse` |
| **Requires key**, player has the key | `[E] Use` with the key's icon; Use opens it |
| **Requires key**, no key | `Need` with the key's icon |
| None of these | `[E] Open`; Use opens it |

The player gets a key by collecting a key collectable (`collect_type: key` with the same `collect_key_name`; see [Pickup](https://github.com/ViciousSquid/Fio/wiki/Pickup)). Locking stops only the player: the `Open` input opens a locked door. A lift's shaft doors are locked doors opened by I/O.

**Doors give way to the player.** A door never moves into a player. One that is closing across a player turns back and opens again (firing `OnOpen`, as a lift's doors do); one that is opening into a player stops and waits until the way is clear. A player standing on a door is carried by it instead, and a player with physics off (noclip, a spectator) is in no door's way.

**Swinging doors.** With **Mode** `swing` the same door brush turns on a hinge instead of sliding: the vertical edge at its **Hinge** end, on the face it swings towards, so the leaf clears its frame. It opens by **Swing Angle**; **Speed** is the speed of its free edge, and the distance is that edge's arc (the slide settings are not used). It opens away from the player who opens it, unless **Opens** fixes the way, and keeps that way until it is shut again. Everything else is a door's: `open_time`, locks and keys, the I/O, giving way (a leaf that would swing into a player waits, one closing on them opens again) and **Preview Door**. The leaf is drawn turned and collides as its turned box; mid-swing that box is wider than the leaf. `Office_Corridor`'s four doors in the south wall are swinging doors. Hang a leaf from the end away from its handle: both faces map the texture along +X (or +Z), so a handle on the image's left is at the leaf's -X (-Z) end from either side, and the leaf hangs from `max`.

**Sounds.** A swinging door plays `door_swing_open.wav` as it starts to open (nothing as it shuts); a sliding door plays `door_slide.wav` each time it starts to open or to close. Both come from the door, heard out to 900 units (`engine/gameplay_sounds.py`). A door that waited for a player and then goes on is not a new start.

| `door_link` | **Linked Doors** | `""` | A name shared by doors that give way together: a double door's leaves (see below) |
| `door_hinge` | **Hinge** (swing) | `min` | The end of the leaf's long side it hangs from: `min` the -X / -Z end, `max` the +X / +Z end |
| `door_swing_angle` | **Swing Angle** (swing) | `90` | How wide it opens, 1 – 180 degrees |
| `door_swing_side` | **Opens** (swing) | `away` | `away`: away from whoever opens it (the player; I/O opens it away from the player too). `positive` / `negative`: always towards + / - its thin axis | its own `door_direction` (`west` and `east` to part from the middle) and the same **Linked Doors** name (`door_link`). Wire `Open` and `Close` to both leaves. When one leaf turns back for a player, every closing leaf of its link turns back with it, firing `OnOpen` too. The leaves then stay in step, and none shuts while another has opened again. Without the link, a player in front of one leaf stops only that leaf, and the other one shuts.

### Door inputs

| Input | Parameter | Effect |
| :--- | :--- | :--- |
| `Open` | — | Opens it from closed, closing or stopped; fires `OnOpen`. Works on a locked door |
| `Close` | — | Closes it from open, opening or stopped; fires `OnClose` |
| `Toggle` | — | Closed: `Open`. Open: `Close`. Moving: nothing |
| `Stop` | — | Halts a moving door where it is |
| `Reverse` | — | Sends it back the way it came. A stopped door goes towards the nearer end's opposite: past halfway it closes, otherwise it opens |
| `Lock` / `Unlock` | — | Sets / clears `door_locked` |
| `SetSpeed` | float; blank = 128 | Writes the brush's `speed`. A door reads its speed (`door_speed`, else `speed`) when Play starts, so this does not change a door already in play |
| `GlowOn` / `GlowOff` / `ToggleGlow` | — | See [Glow](#glow) |
| `Hide` / `Show` / `ToggleVisibility`, `SetTint` / `ClearTint` | | As any brush |

### Door outputs

| Output | Fired when |
| :--- | :--- |
| `OnOpen` | It starts opening (input, player, auto-open, or giving way) |
| `OnClose` | It starts closing (input, or its `open_time` running out) |
| `OnFullyOpen` | It reaches fully open |
| `OnFullyClosed` | It reaches fully closed |
| `OnLockedUse` | The player presses Use on a locked door |

## Movers

### Mover tab

| Key | Editor | Default | Meaning |
| :--- | :--- | :--- | :--- |
| `speed` | **Speed** | `64.0` | Units a second along its travel. Spinning, degrees a second (45 if the key is absent) |
| `distance` | **Distance** | `128.0` | Length of its travel |
| `direction` | **Direction** (X, Y, Z) | `[0, 1, 0]` | Which way it travels |
| `path_target` | **PathNode Waypoint → Path Target** | `""` | First PathNode of a chain to follow |
| `start_on` | **Start moving immediately** | `false` | Moving from the start of Play |
| `rotate` | **Rotate continuously (func_rotating)** | `false` | Spins about `rot_axis` instead of travelling. Ticking it zeroes the direction |
| `rot_axis` | X, Y, Z (shown with **Rotate**) | `[0, 1, 0]` | Spin axis |

**▶ Preview Movement** plays the mover in the editor.

### How a mover behaves

* **Back and forth.** While `start_on` is on, a mover travels `distance` along `direction` at `speed`, easing in and out at each end, then reverses. It fires `OnFullyOpen` at the far end and `OnFullyClosed` back at the start, and keeps going until it is stopped. Stopped, it keeps where it is and which way it was going.
* **Spinning.** With `rotate` on it turns about `rot_axis` at `speed` degrees a second. A portal or decal parented to it turns with it.
* **Following a path.** With `path_target` set and `start_on` on (or after `FollowPath`), it glides to that PathNode, then on along each node's `next_node`. The speed of each leg is `speed` times the Speed of the node it is heading to, eased in and out at every node. It waits at a node for the node's Wait Time. At each node it fires `OnPathNodeReached` (value: the node's name) and `OnFullyOpen`; at the end of an open chain it fires `OnFullyClosed` and stops.
* **Going to a node and stopping.** `MoveToPathNode <node>` sends it from wherever it is now straight to that node, where it stops: the node's `next_node` and Wait Time are ignored. On arrival it fires `OnPathNodeReached` (value: the node's name). A mover already on its way somewhere turns for the new node from where it has got to. An unknown node name is ignored.

### Mover inputs

| Input | Parameter | Effect |
| :--- | :--- | :--- |
| `Open` | — | Starts it moving towards its end position |
| `Close` | — | Starts it moving towards its start position |
| `Toggle` | — | Flips `start_on` (moving / stopped) |
| `Stop` | — | Halts it where it is (`start_on` off), keeping its progress and direction |
| `Reverse` | — | Reverses the direction of travel without stopping |
| `SetPosition` | 0–1 | Jumps to that point of its travel |
| `SetSpeed` | float; blank = 64 | `speed` (minimum 0) |
| `Enable` / `Disable` | — | `start_on` on / off |
| `FollowPath` | node name; blank = `path_target` | Starts following that chain |
| `MoveToPathNode` | node name; blank = `path_target` | Goes to that node and stops there |
| `StopPath` | — | Stops path following and holds position |
| `SetPathTarget` | node name | Changes `path_target` |
| `GlowOn` / `GlowOff` / `ToggleGlow` | — | See [Glow](#glow) |
| `Hide` / `Show` / `ToggleVisibility`, `SetTint` / `ClearTint` | | As any brush |

### Mover outputs

| Output | Fired when |
| :--- | :--- |
| `OnFullyOpen` | It reaches its end position, or a PathNode on a chain |
| `OnFullyClosed` | It reaches its start position, or the end of a chain |
| `OnPathNodeReached` | It arrives at a PathNode (value: the node's name), including after `MoveToPathNode` |

## Glow

A door or mover can also have the **Glow** shader (a lit sign, a lift button, a lamp). `GlowOff` stops it glowing: it is drawn as an ordinary brush and gives no light. `GlowOn` starts it again and `ToggleGlow` switches. The state is the brush's `glow_off` key, absent while it glows. Plain brushes take the same three inputs. On a brush without the Glow shader they do nothing visible.

## What rides a mover or door

* **The player** standing on a mover or door is carried with it.
* **Grouped brushes.** Brushes that share a `brush_group` name with a mover or door ride it: the moving member leads, and the others keep their offset from it, turned with its spin. A door and the glass set into it, a lift car and its walls, railings, lamps and buttons. A player standing on a carried brush is carried too. See [Brush Groups](https://github.com/ViciousSquid/Fio/wiki/Brush-Groups).
* **Grouped entities** (`brush_group` in their properties) are carried by position only; their facing is their own. A solid model Prop takes its collision with it.
* **Parented entities.** A [Light](https://github.com/ViciousSquid/Fio/wiki/Light), [Portal](https://github.com/ViciousSquid/Fio/wiki/Portal) or [Decal](https://github.com/ViciousSquid/Fio/wiki/Decals) with **Attach to Mover** (`parent_mover`) follows the named mover. A light follows its position; a portal and a decal also turn with its spin.

Everything carried is put back where it was authored when Play stops.

## Worked example: Elevator_Test

`maps/Elevator_Test.json` is a three-floor lift built from these parts. Its logic is two relays: everything else is a button, a door or a PathNode wired straight to what it does.

| Part | What it is |
| :--- | :--- |
| `Lift` | The car floor of a cargo lift, about 432 × 344 inside behind a 256-wide shaft door: a mover with `distance` 0, `speed` 110, `start_on` off and `brush_group` `LiftCar`. Its walls, rails, Glow lamps and tablet share the group and ride it |
| `Floor1`, `Floor2`, `Floor3` | PathNodes at each floor's height, with no `next_node`. Each fires `OnMoverArrived` when the lift gets there |
| `Door_F1_W`, `Door_F1_E` … `Door_F3_W`, `Door_F3_E` | Shaft doors, two leaves per floor that part from the middle: `door_direction` west and east, `door_link` `Doors_FN` (they give way together), `door_locked`, `door_distance` 128, `door_lip` 8, `door_speed` 160, `open_time` 5. Brushed steel (`elevator_door_steel.png`, with a metal material for HD_High): each leaf's faces show half the texture (`uv_scale` 0.5 × 1, the east leaf's `uv_shift` 0.5), so the seam falls where the leaves meet |
| `Floor1_Panel` … `Floor3_Panel` | A small GUI face beside each door: one **CALL** button (`OnCall`) |
| `Lift_Tablet` | A GUI face on the car's west wall, in the `LiftCar` group so it rides with it and is used where it is: buttons 1/2/3 (`OnFloorN`), the floor it is at (IN MOTION on the way) and "Waiting for doors to close" from a press until it moves off. Also saved as `assets/gui/lift_tablet.fiogui` |
| `Lift_Go` | Relay: closes all three doors, enables `Lift_Ride`, puts "Waiting for doors to close" on the tablet and triggers `Lift_Ride` after 1 s |
| `Lift_Ride` | Relay, disabled except during a ride: `Lift.MoveToPathNode` with no parameter (to the lift's `path_target`), and IN MOTION on the tablet |
| `Lift_Light`, `Lift_Tablet_Glow` | Lights parented to `Lift`; each call panel has its own `FloorN_Panel_Glow` |

The sequence:

1. **A button** (a CALL, or the tablet's 1/2/3) sends `Lift.SetPathTarget FloorN` and triggers `Lift_Go`. There is no other control: the GUIs are the only way to work the lift.
2. **`Lift_Go`** closes the doors and enables `Lift_Ride`. Each leaf's `OnFullyClosed` triggers `Lift_Ride`, so the lift leaves as soon as the open doors are shut; `Lift_Go` also triggers it after 1 s, for when the doors were already shut.
3. **`Lift_Ride`** sends `MoveToPathNode` to the lift's path target.
4. **The PathNode** `FloorN` fires `OnMoverArrived`: it opens that floor's two leaves, rings, sets the indicators and the tablet to N, and disables `Lift_Ride`.

Every button's **Enabled if** is `!Lift_Ride.enabled`: a GUI reads the relay's state itself, so the buttons grey out during a ride with no wiring. A CALL on the floor where the lift already waits is a ride of no distance: it opens that floor's door.

A leaf's `OnOpen` sends `CancelPending` to `Lift_Go`, so its delayed trigger does not drive the car away from doors that opened again. Because the doors give way, a player standing in a doorway when they start to close reopens them, and the ride waits for `OnFullyClosed`. A player in front of only one leaf reopens both, because the leaves are linked: otherwise the other leaf would shut and send the lift away from an open doorway.

## See also

[Triggers & The I/O Logic System](https://github.com/ViciousSquid/Fio/wiki/Triggers-&-The-I-O-Logic-System) · [PathNodes](https://github.com/ViciousSquid/Fio/wiki/PathNodes) · [Brush Groups](https://github.com/ViciousSquid/Fio/wiki/Brush-Groups) · [Basic concept: Brushes](https://github.com/ViciousSquid/Fio/wiki/Basic-concept:--Brushes) · [Logic Entities](https://github.com/ViciousSquid/Fio/wiki/Logic-Entities) · [Save Games](https://github.com/ViciousSquid/Fio/wiki/Save-Games)
