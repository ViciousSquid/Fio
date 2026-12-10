> Applies to Fio 3.6.0.0.

<img width="50" height="50" src="https://github.com/user-attachments/assets/e3c10063-cbcf-4e7d-9531-7fb1a22864fb" />

# Monster

A **Monster** (`type: "monster"`, class `editor.things.Monster`) is a hostile actor simulated by the [Monster AI Thread](https://github.com/ViciousSquid/Fio/wiki/Monster-AI-Thread). It is drawn as a billboard sprite with idle, shoot and dead states.

## Properties

| Key | Editor | Type | Default | Meaning |
| --- | --- | --- | --- | --- |
| `monster_type` | **Monster Type** | `human` / `flying` | `human` | Sprite family and behaviour (`MONSTER_TYPES`). Changing it resets the sprite size and variant. |
| `variant` | **Variant** | string | `<None>` | Sprite variant folder (`assets/sprites/monsters/<type>/<variant>/`). |
| `monster_id` | | int | `0` | Stored number shown among the main properties. |
| `angle` | | float (degrees) | `0.0` | Authored facing. |
| `health` | | int | `100` | Hit points. |
| `damage` | | int | `10` | Damage per attack. |
| `sprite_width`, `sprite_height` | | int | `128`, `192` (human); `160`, `160` (flying) | Sprite size in world units. |
| `sight` | **Hearing range** | int | `512` (set when the AI group is first shown) | How far the monster hears noises (further while it is alerted). Sight is the fixed `MONSTER_SIGHT_RANGE`, below. The eye button previews the radius in the viewports. |
| `can_hear` | **Can hear gunfire** | bool | `false` | Lets the monster hear player noises (see below). |
| `team` | **Team** | string | empty | Monsters on different teams are enemies and fight each other. A monster with no team takes no side. |
| `wake_on_sight` | **Wake when sees player** | bool | `true` | Wakes when the player comes within sight range. |
| `awake` | | bool | `false` | Starts awake. |
| `triggered` | **Trigger** | bool | `false` | Starts dormant and waits for a `Wake` input. |
| `dead` | **Dead** | bool | `false` | Placed dead at level start. |
| `patrol` | **Patrol** | bool | `false` | Walks a [PathNode](https://github.com/ViciousSquid/Fio/wiki/PathNodes) chain while the player is not in sight. |
| `patrol_target` | **Target Node** | string | `""` | First PathNode of the patrol. Nodes that do not accept this monster type are listed but greyed out. |
| `patrol_mode` | **Patrol Mode** | `loop` / `ping_pong` / `once` | `loop` | `loop` wraps back to the first node, `ping_pong` reverses at each end, `once` holds at the last node. |
| `portal_aware` | **Portal awareness** | bool | `false` | A PathNode the monster sees only through an open [Portal](https://github.com/ViciousSquid/Fio/wiki/Portal) pair is walked to through that pair. |

**Hearing range**, **Can hear gunfire**, **Team**, **Projectile Sprite** (flying monsters), **Patrol** and its rows are in the **AI** group. **Trigger**, **Wake when sees player**, **Dead**, **Non-hostile** and **Portal awareness** are in the **Behaviour Flags** group.

| Key | Label | Type | Default | Meaning |
| :--- | :--- | :--- | :--- | :--- |
| `non_hostile` | **Non-hostile** | bool | `false` | Never chases or attacks the player. It still falls, patrols, wakes and investigates noises, as every monster does under the `notarget` cheat. |
| `projectile_sprite` | **Projectile Sprite** | string (path) | empty | A flying monster's shots are drawn with this image (a path under `assets/`) instead of the default `assets/sprites/projectile.png`, at the same size. **✕** clears it. |

**Customise Sprites…** opens the Customise dialog (`editor/monster_customise_dialog.py`), which sets custom sprites (`custom_idle`, `custom_shoot`, `custom_dead`) as paths relative to the project folder.

## Sprites and facing

Each state has one image (`idle.png`, `shoot.png`, `dead.png`) and, optionally, eight directional images `idle_1.png` ... `idle_8.png` (and likewise `shoot_N`). With directional images the monster shows the one that matches the angle between its facing and the viewer. Facing is persistent: `engine/monster_facing.py: face_direction` turns the monster towards what it is chasing, hearing or walking to, and it keeps that facing until it turns again. A wounded monster shows blood on its sprite unless gore is off (`EntityTable.sprite_wound`).

## Alerts and investigation

An awake monster reacts to what it notices, and an icon over its head shows what it is doing (`engine/monster_alert.py`). The icons are `alert_heard.png`, `alert_seen.png`, `alert_investigating.png` and `alert_lost.png` in `assets/sprites/`.

| Icon | Meaning |
| --- | --- |
| Yellow "!" | It noticed something, stopped and faces it for 2 s (1 s while more alert, 0.5 s after seeing another monster die). |
| Yellow "?" | It walks to the spot and looks around through a full circle (four quarter turns, about 4 s), then gives up. |
| Red "!" | It has just spotted its target. Shown for up to 1 s; then no icon while it chases. |
| Red "?" | It lost sight of the player it was chasing and searches where it last saw them. |
| None | Calm, patrolling, chasing, or walking home. |

Things that start an investigation:

- a player noise (gunfire, a splash, a portal transit, an explosion), if **Can hear gunfire** is ticked and the noise is within its hearing range (the **Hearing range** value, scaled by how loud the noise is) along a line through no wall (doors, open or shut, let sound through);
- a shout from a monster that has just spotted the player (shouts do not chain);
- a dead monster seen while patrolling or investigating (once per body; the look-around lasts longer);
- another monster dying in view;
- being hurt by an attacker it cannot see;
- a player's bullet striking, or projectile passing, within 192 units of it.

While it investigates, a monster also glances along its facing: the player within 2048 units, within 50° of its facing and in clear line of sight, is spotted even beyond sight range. An investigation never lasts longer than 20 s. Afterwards a patrolling monster resumes its route; any other walks back to where it started and faces the way it faced. For 30 s after giving up it is more alert: it hears 1.5 times as far and its yellow "!" phase is shorter.

## Doors

A human type monster (`monster_type` `human`; a flyer is not one) opens doors (`engine/monster_doors.py`):

- **Opening.** Walking (investigating, hunting, going home or patrolling), it looks for a door just ahead of it: within 64 units of its box, found through the spatial grid among the doors near it. A shut door that is neither locked nor needs a key is opened (a swinging door opens away from the monster); the monster stops facing it and waits until it is fully open, then walks through. While it is in the doorway the door is kept open a little longer, so it does not shut on it. A locked door is a wall to it, and a door that does not open within 6 s is given up on: the monster carries on as it would without doors. Waiting at a door does not count as being stuck.
- **The way back.** A monster that goes through a door while investigating remembers it (up to 8 doors). When it gives up, it first goes back through those doors in reverse order, opening any that have shut, and only then walks home or resumes its patrol route. Going back through a door during a new investigation forgets it.
- **Hearing.** Sound travels through doors, so a monster may hear the player behind a shut door, open it and come to look.
- **Cost.** Only a walking monster looks for doors, and only at the doors near it. There is no path-finding: each stretch is the same straight walk monsters always take, so a doorway has to be in line with where the monster is going and wide enough for its 200-unit box.

The AI thread never changes a door itself. It asks the logic thread, which opens the door at its next door tick, as if the door had been used (`OnOpen` fires).

## Movement and physics

- A monster chasing something that makes no progress for 5 ticks sidesteps for 20 ticks, trying another side if that gets nowhere. A monster too big for an open portal's mouth waits at the portal instead.
- Monsters and [physics](https://github.com/ViciousSquid/Fio/wiki/Physics) bodies meet by momentum (`engine/monster_physics.py`). A walker weighs 85 kg and a flyer 45 kg. A body that runs into a monster hurts it by its momentum. A heavy body (200 kg or more) that closes fast on a monster with a wall, floor or ceiling behind it crushes it. Otherwise they push each other. The player is blamed if they carried, threw, dropped or pushed the body.
- Inside a [Gravity Volume](https://github.com/ViciousSquid/Fio/wiki/Gravity-Volumes) a walker falls along the volume's down onto whatever is floor for it (a ceiling or a wall), walks in that plane and drifts in zero gravity; a flyer never falls and hovers above its target along its own up (`engine/monster_gravity.py`).
- Monsters hear portal transits and see, shoot and chase through open portal pairs. See [Portal](https://github.com/ViciousSquid/Fio/wiki/Portal).

## Constants (`engine/monster_constants.py`)

| Constant | Value |
| --- | --- |
| `MONSTER_SIGHT_RANGE` | 1024 |
| `MONSTER_MOVE_SPEED` | 90 units/s |
| `MONSTER_STOP_DISTANCE` | 85 |
| `MONSTER_BITE_DISTANCE`, `MONSTER_BITE_DAMAGE_MULT` | 80, 2.0 (flying monsters bite at close range) |
| `MONSTER_SHOOT_INTERVAL`, `MONSTER_SHOOT_ANIM_TIME` | 1.5 s, 0.35 s |
| `MONSTER_PROJECTILE_SPEED`, `MONSTER_PROJECTILE_MAX_DIST` | 512 units/s, 2048 |
| `MONSTER_DETOUR_RANGE` | 1024 |
| `MONSTER_SIDESTEP_AFTER`, `MONSTER_SIDESTEP_TICKS` | 5, 20 |
| `ALERT_SECONDS`, `SEEN_ICON_SECONDS` | 2.0, 1.0 |
| `INVESTIGATE_MAX_SECONDS` | 20.0 |
| `INVESTIGATE_LOOK_RANGE`, `INVESTIGATE_LOOK_HALF_ANGLE` | 2048, 50° |
| `ALERTED_SECONDS`, `ALERTED_HEARING_MULT` | 30.0, 1.5 |
| `SHOT_NOTICE_RADIUS` | 192 |
| `MONSTER_OPENS_DOORS` | `human`: yes, `flying`: no |
| `DOOR_REACH`, `DOOR_WAIT_SECONDS`, `DOOR_HOLD_SECONDS` | 64, 6.0 s, 1.0 s |
| `DOOR_TRAIL_MAX`, `DOOR_TRAIL_CLEAR`, `DOOR_TRAIL_ARRIVE` | 8, 32, 32 |

## Inputs

| Input | Parameter | Effect |
| --- | --- | --- |
| `Enable` / `Disable` | | Turn the AI on or off. |
| `Kill` | | Kill this monster. |
| `SetTarget` | string | Set the pursuit target by entity name; blank means the player. |
| `Wake` / `Sleep` | | Wake from, or return to, the dormant state. |
| `SetHealth` | int | Set current health. |
| `Respawn` | int | Revive at full health; the parameter overrides the health. |
| `Hide` / `Show` / `ToggleVisibility` | | Visibility. |

## Outputs

| Output | Fires |
| --- | --- |
| `OnDeath` | When killed. |
| `OnDamaged` | When taking damage. |
| `OnSeePlayer` | On first sight of the player. |
| `OnLostPlayer` | When the player leaves sight range. |
| `OnAttack` | Each time the monster attacks. |
| `OnRespawn` | When revived by the `Respawn` input. |

Console: `monster_kill <name>`, `monster_revive <name>`, `monster_revive_all`. Tests: `tests/monster_ai/`. Example: `maps/MonsterTest.json`.
