
### `dLight_Test.json`

Demonstrates how to attach a light entity to a moving brush to create a moving light

### `Key_Test.json`

The player must pick up the blue key to open the blue door - _demonstrates a collectible **Prop** and a **door brush**_

### `Office_Corridor.json`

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

A portal parented to a rotating turntable (`parent_mover`), linked to a portal on the wall that never moves. Walk into the orange front of the moving portal as it comes round, or into the blue fixed one - _demonstrates a **Portal** riding a **rotating mover**_. Rebuilt by `tools/make_portal_test_moving_map.py`

### `Spawner_Test.json`

Stand in the blue area to spawn an enemy  - _demonstrates the **Spawner** entity_

### `topdown_example.json`

Example game: Top down shooter

### `Reel_To_Reel_Test.json`

Two tape mainframes from the bundled reel-to-reel pack (`assets/models_reel2reel.fiopak`). The right one's reels run from the start; use the red button to start and stop the left one's, and the blue button to reverse the right one's - _demonstrates a model Prop's **Rotate** animation (the Animation tab) and its **StartRotate/StopRotate/ToggleRotate/ReverseRotate** inputs_. Rebuilt by `tools/make_reel_to_reel_test_map.py`


### `gravity_test.json`

A normal-gravity hall opens into a cube chamber filled by one gravity volume, `GravityChamber`, which starts with gravity UP, so its crates and drums rest on the ceiling. The hall console sets DOWN, UP, ZERO-G and ON/OFF. Inside, the button on each wall makes that wall the floor, and floor and ceiling buttons set DOWN and UP. The hall portal comes out upside down by the chamber's ceiling - _demonstrates a **Gravity Volume** (its `SetGravity` and Enable/Disable inputs), physics props and monsters under it, and a rolled **Portal**_. Rebuilt by `tools/make_gravity_test_map.py`

### `Elevator_Test.json`

A three-floor building with a working lift. Press the amber call button beside the shaft door on any floor to bring the lift there; inside the car, the 1/2/3 buttons on its control board send it to a floor, and so does the tablet on the car's right-hand wall as you step in, a glowing GUI that rides the lift, shows its floor (IN MOTION on the way) and greys out its buttons while it moves and for the floor it is at. The shaft doors open when it arrives (with a ding), close on their own a few seconds later, and the indicators above them show its floor. A door closing on someone in the doorway opens again, and the lift waits until every door is shut - _demonstrates a **mover** sent to a **PathNode** with `MoveToPathNode` (nodes `Floor1`-`Floor3`), a brush group riding the mover (the car's walls and its **use-trigger buttons**, used where the car has carried them), **decals attached to a mover** (the buttons' labels), a **GUI face riding a mover** (the tablet: its buttons' `OnFloorN` outputs, `SetGuiText` on arrival), **locked doors** opened by I/O that give way to a player, `OnPathNodeReached`, `OnFullyClosed` and **LogicRelays** arming the arrival and departure for the floor that was asked for, with `CancelPending` holding a departure while a door is open_. Rebuilt by `tools/make_elevator_test_map.py`
