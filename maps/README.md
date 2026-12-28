
### `dLight_Test.json`

Demonstrates how to attach a light entity to a moving brush to create a moving light

`Office_1970s`, `Office_Floor`, `Lift_1970s_Test`, `Email_Terminals_Test`, `Projector_Test` and `Reel_To_Reel_Test` are in `assets/theme_1970s.fiopak`, with all they use; Fio lists them with these.

### `Key_Test.json`

The player must pick up the blue key to open the blue door - _demonstrates a collectible **Prop** and a **door brush**_

### `Office_Floor.json`

Hub map with doors, one of them leads to `map_test_Extended` - _demonstrates the **levelchanger** entity_

### `Simple_Map_Test_Extended.json`

Playable level with two rooms, pickups, a moving platform and a light that can be triggered on/off

### `_SHOWCASE.json`

Demonstrates LogicCamera, Effects, Triggers, Messages and engine capabilities

### `MonsterTest.json`

Demonstrates how a monster can follow a path

### `Portal_Test_X.json`

Demonstrates dynamic World Portal features

### `portal_test_moving.json`

A portal parented to a rotating turntable (`parent_mover`), linked to a portal on the wall that never moves. Walk into the orange front of the moving portal as it comes round, or into the blue fixed one - _demonstrates a **Portal** riding a **rotating mover**_

### `Spawner_Test.json`

Stand in the blue area to spawn an enemy  - _demonstrates the **Spawner** entity_

### `topdown_example.json`

Example game: Top down shooter

### `Office_1970s_unfinished.json`

The 1970s office with all its floors, not finished yet. It is a large map (28,900 brushes) and takes a while to load

### `Atrium.json`

The office's atrium alone: the ground floor, the galleries, the four lifts, and the lifts and stairs up to floor 2

### `library.json`

The office's round library as a map of its own

### `Receptacle_Test.json`

Books lie on the floor of a room, with a shelf on its wall. Pick one up (right mouse button), look at the shelf and put it away; all of them there is an achievement - _demonstrates a **Goal** that counts what is put away, a **Receptacle** and a Prop's **Category**_

### `Reel_To_Reel_Test.json`

Two tape mainframes from the 1970s theme pack (`assets/theme_1970s.fiopak`). The right one's reels run from the start; use the red button to start and stop the left one's, and the blue button to reverse the right one's - _demonstrates a model Prop's **Rotate** animation (the Animation tab) and its **StartRotate/StopRotate/ToggleRotate/ReverseRotate** inputs_


### `gravity_test.json`

A normal-gravity hall opens into a cube chamber filled by one gravity volume, `GravityChamber`, which starts with gravity UP, so its crates and drums rest on the ceiling. The hall console sets DOWN, UP, ZERO-G and ON/OFF. Inside, the button on each wall makes that wall the floor, and floor and ceiling buttons set DOWN and UP. The hall portal comes out upside down by the chamber's ceiling - _demonstrates a **Gravity Volume** (its `SetGravity` and Enable/Disable inputs), physics props and monsters under it, and a rolled **Portal**_

### `Elevator_Test.json`

A three-floor building with a working cargo lift (a car about 432 x 344 inside, behind 256-wide brushed-steel shaft doors that part from the middle), worked only by GUIs. Press CALL on the small panel beside the shaft door on any floor to bring the lift there; inside the car, the tablet on its right-hand wall as you step in, a glowing GUI that rides the lift, sends it to a floor, shows its floor (IN MOTION on the way, "Waiting for doors to close" until it moves off) and greys out its buttons during a ride, as do the call panels. CALL on the floor where the lift waits opens that floor's door (so from the start, CALL on floor 1 lets you in). The shaft doors open when it arrives (with a ding), close on their own a few seconds later, and the indicators above them show its floor. A door closing on someone in the doorway opens again, and the lift waits until every door is shut - _demonstrates a **mover** sent to a **PathNode** with `MoveToPathNode` (nodes `Floor1`-`Floor3`), a brush group riding the mover (the car's walls and the tablet), a **GUI face riding a mover** (the tablet: its buttons' `OnFloorN` outputs and `SetGuiText`), GUI call panels (`OnCall`), buttons greyed out by **Enabled if** `!Lift_Ride.enabled` (a GUI reading a relay's state, with no wiring), **locked doors** opened by I/O that give way to a player, `SetPathTarget` and `MoveToPathNode` with no parameter, each floor's PathNode opening its own door with `OnMoverArrived`, `OnFullyClosed`, and just two **LogicRelays** (`Lift_Go` and `Lift_Ride`), with `CancelPending` holding a departure while a door is open_. The tablet is also saved as `assets/gui/lift_tablet.fiogui`

### `gui_control_test.json`

A control room worked from one GUI panel on the pillar. PORTALS opens and closes the portal pair on the side walls, SPAWN drops a prop from the spawner (up to three, then the button greys out), GRAVITY flips the room's gravity volume and DOOR opens the door in the divider. The panel shows what each has done: OPEN or CLOSED, `n / 3`, `PULL down` or `PULL up` and the door's state - _demonstrates **GUIs driving the world with plain I/O** (button outputs wired to `Toggle`, `Spawn`, `FlipGravity` and the door's `Toggle`) and **reading it back with no LogicState** (`{Portal_A.active}`, `{Spawner.spawned}`, `Enabled if !Spawner.full`, `{Gravity_Zone.gravity_direction}`, `{door.state}`)_.

### `gui_screens_test.json`

Four screen models in a row: a beige CRT terminal on a desk showing `assets/gui/terminal_mail.fiogui` (choose a message to read it), a flat panel showing the player's health, armour and position with LIGHTS (toggles the warm lamp) and KIOSK (switches the kiosk's screen off and on), a second flat panel with no GUI, dark in Play, and a standing information kiosk the player's height whose portrait screen goes between WELCOME, OPENING HOURS and SITE MAP - _demonstrates **GUIs on models** (a Prop whose model has a `tools/gui` material; its layout in the Prop's `gui_faces`), button outputs fired on the Prop (`Status_Panel.OnLights -> Lamp.Toggle`), a GUI input sent to a model screen (`Info_Kiosk.ToggleGui`), one GUI reading another (`Info_Kiosk.gui_on`), pages with `goto`, and a screen without a GUI drawn dark_.

### `button_test.json`

A locked door with a keypad beside it. Type 1234 on the keypad and press OK: the door opens and the lock screen right of the door turns from LOCKED to UNLOCKED. A wrong code shows WRONG CODE and the door stays shut - _demonstrates a **keypad GUI** (the example `assets/gui/keypad.fiogui`: its keys' `type`/`clear`/`enter` actions and the screen's `code` parameter), wired with one output, `OnCodeCorrect`, to a **locked door**'s `Open` and the **lock screen** (`assets/gui/lock_screen.fiogui`)'s `HideElement Locked` / `ShowElement Unlocked`_
