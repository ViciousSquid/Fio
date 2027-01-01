> Applies to Fio 4.0.

<img width="50" height="50" src="https://github.com/user-attachments/assets/e3c10063-cbcf-4e7d-9531-7fb1a22864fb" />

# Monster

A **Monster** (`type: "monster"`) is a hostile actor simulated by the [Monster AI Thread](https://github.com/ViciousSquid/Fio/wiki/Monster-AI-Thread). It is drawn as a billboard sprite with idle, shoot and dead states, and *in 4.0* a soldier walks.

## Properties

| Key | Editor | Type | Default | Meaning |
| --- | --- | --- | --- | --- |
| `monster_type` | **Monster Type** | `human` / `flying` | `human` | Sprite family and behaviour (`MONSTER_TYPES`). Changing it resets the sprite size and variant. |
| `variant` | **Variant** | string | `<None>` | Sprite variant folder (`assets/sprites/monsters/<type>/<variant>/`). `variant1` for both types; The editor calls the human one **Brute**, and the human `<None>` **Marine**. *New in 4.0:* `hazmat`, in an orange hazmat suit; and the default human's suit takes any colour. |
| `helmet` | **Helmet** | `<None>` / `variant1` / `variant2` | as he comes | *New in 4.0.* Humans only: bare-headed, the soldier's helmet, or the hazmat hood in the colour of his suit. The hazmat man always wears his hood; the Brute comes bareheaded. Only how he looks: it protects from nothing. |
| `tint` | **Suit Colour** | `[r, g, b]`, 0-255 | green | *New in 4.0.* The colour of the Marine's suit. The button is there only for him. |
| `monster_id` | | int | `0` | Stored number shown among the main properties. |
| `angle` | | float (degrees) | `0.0` | Authored facing. |
| `health` | | int | `100` | Hit points. |
| `damage` | | int | `10` | Damage per attack. |
| `sprite_width`, `sprite_height` | | int | `128`, `192` (human); `160`, `160` (flying) | Sprite size in world units. |
| `sight` | **Hearing** | int | `512` (set when the AI tab is first shown) | How far the monster hears noises (further while it is alerted). Sight is the fixed `MONSTER_SIGHT_RANGE`, below. The eye button previews the radius in the viewports. |
| `can_hear` | **Hears gunfire** | bool | `false` | Lets the monster hear player noises (see below). |
| `team` | **Team** | string | empty | Whose side the monster is on. **(none)**: attacks the player, and takes no side among monsters (it turns on one that hurts it). **1**, **2**, **3**: attacks monsters of every other team, and the player when none is near. **player** (*new in 4.0*): on the player's side. It never attacks the player and fights the monsters that do: those of other teams and those of none, but not **Non-hostile** ones. The player's shots pass it by and its own do the player no harm, though an explosion hurts it. With nobody to fight it patrols, or stays at its post and comes back to it after a fight; it does not follow the player. (In 3.x **player** is a team like 1, 2 and 3, and attacks the player too.) |
| `wake_on_sight` | **Wakes on sight** | bool | `true` | Wakes when an enemy comes within sight range: the player, or a monster of an enemy team. For a monster of team **player** that is a hostile monster, not the player. (3.x calls it **Wake when sees player**.) |
| `awake` | | bool | `false` | Starts awake. |
| `triggered` | **Trigger** | bool | `false` | Starts dormant and waits for a `Wake` input. |
| `dead` | **Dead** | bool | `false` | Placed dead at world start. |
| `patrol` | **Patrol** | bool | `false` | Walks a [PathNode](https://github.com/ViciousSquid/Fio/wiki/PathNodes) chain while the player is not in sight. |
| `patrol_target` | **Target Node** | string | `""` | First PathNode of the patrol. Nodes that do not accept this monster type are listed but greyed out. |
| `patrol_mode` | **Patrol Mode** | `loop` / `ping_pong` / `once` | `loop` | `loop` wraps back to the first node, `ping_pong` reverses at each end, `once` holds at the last node. |
| `lit_by_world` | **Lit by world** | bool | `true` | *New in 4.0.* It is as bright as the place it stands in: dark in a shadow, red beside a red lamp. Off: always bright, as if it glowed. |
| `portal_aware` | **Portal awareness** | bool | `false` | A PathNode the monster sees only through an open [Portal](https://github.com/ViciousSquid/Fio/wiki/Portal) pair is walked to through that pair. |

*In 4.0* these are on the monster's **AI** tab, beside **General** in the Property Editor, in the groups **Senses**, **Side**, **Patrol**, **At Start**, **Supplies** and **Inventory**. **Projectile Sprite** (flying monsters) is on **General**, with how the monster looks.

| Key | Label | Type | Default | Meaning |
| :--- | :--- | :--- | :--- | :--- |
| `non_hostile` | **Non-hostile** | bool | `false` | A neutral NPC: never attacks anyone, even when hurt. It patrols and looks into noises. Leave **Team** at **(none)** and no monster attacks it either; one with a team is still attacked by the other teams, except by team **player**. It still falls and wakes, as every monster does under the `notarget` cheat. |
| `projectile_sprite` | **Projectile Sprite** | string (path) | empty | A flying monster's shots are drawn with this image (a path under `assets/`) instead of the default `assets/sprites/projectile.png`, at the same size. **✕** clears it. |

**Customise Sprites…** opens a window that sets your own **Idle**, **Shoot** and **Dead** pictures (`custom_idle`, `custom_shoot`, `custom_dead`: PNG files under `assets/sprites/monsters`) and the size of the billboard (16–1024 each way). **X** beside a picture goes back to the default, and **Reset to Defaults** does so for all. Its **2D View Sprite** is saved but not drawn.

## Health, ammo and pickups

*New in 4.0.* The **Supplies** group. Everything in it is off until you tick it.

| Key | Label | Type | Default | Meaning |
| :--- | :--- | :--- | :--- | :--- |
| `limited_ammo` | **Limited ammo** | bool | `false` | Off, it never runs out. On, each shot uses one. |
| `ammo` | **Ammo** | int | `20` | The shots it begins with, and the most it can carry. Shown with **Limited ammo**. |
| `takes_health` | **Collects health** | bool | `false` | Takes health pickups it walks over when it is hurt. |
| `takes_ammo` | **Collects ammo** | bool | `false` | Takes ammo pickups it walks over when it has fired some. Shown with **Limited ammo**. |
| `seeks_pickups` | **Seeks pickups** | bool | `false` | At half its health, or a quarter of its ammo, it breaks off and walks to the nearest pickup it can see and collect. |

- A monster takes only what it needs, and never ends with more than it began with. It leaves pickups taken with the use key, and keys and weapons unless its inventory is set to take them.
- It walks in a straight line to a pickup it can see. It does not find its way round walls, and gives up on one it cannot reach.
- With no shots left a walking monster backs away; a flying one closes in to bite: 15 damage, at most once a second. Bites use no ammo.
- A dead, sleeping, hidden or disabled monster takes nothing.
- The pickup is gone for everyone, and comes back if it has a respawn time. **Who can collect?** on the [pickup](https://github.com/ViciousSquid/Fio/wiki/Prop) says who may take it.
- Its ammo is kept in save games. Leaving Play puts it back.

## Inventory and weapons

*New in 4.0.* The **Inventory** group. Everything in it is off until you tick it.

| Key | Label | Type | Default | Meaning |
| :--- | :--- | :--- | :--- | :--- |
| `inventory_enabled` | **Inventory** | bool | `false` | It can carry things. |
| `inventory` | the list | object | none | What it begins with: names and how many. **Add** offers the weapons and keys; **Other...** takes any name you like (`gold`, `old map`). |
| `uses_weapons` | **Weapons** | bool | `false` | Picks up weapons it walks over, and chooses among those it carries. A flying one with none uses its mouth, which needs no ammo. |
| `careful_fire` | **Careful with rockets** | bool | `false` | It shoots with something else while a friend is where the rocket would burst, or somebody is about to walk into its way. |
| `shoots_every` | **Shoots every** | float, s | `1.5` | From one shot to the next, with any weapon; one that takes longer is waited for. Below 1.5 it is up to a third more each time, as nobody clicks like a clock. Example: 0.5, about as fast as a person. |
| `rocket_jumps` | **Rocket jumps** | int, % | `0` | On a map with navigation: how often it takes a rocket at its own feet up to a ledge. It needs the launcher, a rocket and the health for it. |
| `takes_keys` | **Collects keys** | bool | `false` | Takes keys it walks over. |
| `drops_items` | **Drops items** | bool | `false` | When it dies, its weapons, keys and ammo are left as pickups. |

- **Weapons.** For each shot it takes the best weapon for the distance and the ammo it has: the shotgun close to, rockets further off. It never fires a rocket where the blast would reach itself. The pistol needs no ammo, as for the player. With no weapon it attacks as any monster does.
- **Damage.** A pistol does the monster's own **Damage**. A shotgun does 3 times that. A rocket does twice that where it strikes, and up to 4 times that in its blast.
- With **Seeks pickups** on, a monster with no weapon goes for one it can see.
- **Keys.** A monster with a door's key opens that door, and keeps the key. A locked door stays shut to it. The names are `blue_key`, `red_key` and `yellow_key`.
- **Ammo.** With **Limited ammo** on, its shots are the item `ammo`.
- An item you named yourself has no pickup, so it stays with the body. `TakeItem` can take it from there.
- A monster placed dead drops nothing.
- What it carries is kept in save games. Leaving Play, or `Respawn`, gives it back what you put in the list.

A shopkeeper, for example: send `TakeItem` with `bread` to the shopkeeper; wire its `OnItemTaken` to what happens on a sale, and its `OnItemMissing` to a "sold out" sign.

## How it gets about and fights

*New in 4.0.* On the **AI** tab, all off or 0 to begin with. [Multiplayer's bots](https://github.com/ViciousSquid/Fio/wiki/Bots) use every one of them. Those in the first half need a [navigation mesh](https://github.com/ViciousSquid/Fio/wiki/Navigation).

| Key | Label | Meaning |
| :--- | :--- | :--- |
| `strays` | **Strays from its route** | How much it wanders off the route, in percent. 50: about half the time it goes a way of its own, and comes back when it is lost or stuck. |
| `detours` | **Longer ways** | How much longer than the shortest a way may be that it takes on a long trip. 40: where there are different ways at most 40 % longer, it takes one or another. |
| `moves_props` | **Clears its way** | It steps round what stands in its way, or picks it up and throws it aside. Example: chairs piled up in a corridor. |
| `calls_lifts` | **Calls lifts** | It presses a lift's buttons as a player does. Off, it only rides lifts that come by themselves. |
| `jumps` | **Jumps** | How often a walking one jumps, in percent: in a fight, now and then on its way, and when it is stuck. Example: 40. |
| `keeps_off` | **Keeps off** | Flying ones: how far from its enemy it stays while it shoots. 0: it comes as near as it can, and bites. 250: it hovers there and spits. |
| `leads` | **Aims ahead** | Flying ones: 0 aims at where its enemy is, 100 at where they will be when the ball gets there. |

What fools it, and how good it is: [Monster Behaviours](https://github.com/ViciousSquid/Fio/wiki/Monster-Behaviours). **Thick smoke** hides you from every monster: [The cigarette](https://github.com/ViciousSquid/Fio/wiki/Items#the-cigarette).

## Sprites and facing

Each state has one image (`idle.png`, `shoot.png`, `dead.png`) and, optionally, eight directional images `idle_1.png` ... `idle_8.png` (and likewise `shoot_N`). With directional images the monster shows the one that matches the angle between its facing and the viewer. Facing is persistent: the monster turns towards what it is chasing, hearing or walking to, and it keeps that facing until it turns again. A wounded monster shows blood on its sprite unless gore is off.

*New in 4.0:*

- A walking soldier has a walk cycle: four pictures for each of the eight directions (`walk_1_1.png` … `walk_4_8.png`), and a set for walking while it shoots (`shoot_walk_…`). A variant without them keeps its idle picture, and so does a monster with pictures of its own.
- In the overhead view a soldier is drawn from above (`top_idle.png`, `top_shoot.png`, `top_dead.png`, `top_walk_…`).

## Alerts and investigation

An awake monster reacts to what it notices, and an icon over its head shows what it is doing. The icons are `alert_heard.png`, `alert_seen.png`, `alert_investigating.png` and `alert_lost.png` in `assets/sprites/`.

| Icon | Meaning |
| --- | --- |
| Yellow "!" | It noticed something, stopped and faces it for 2 s (1 s while more alert, 0.5 s after seeing another monster die). |
| Yellow "?" | It walks to the spot and looks around through a full circle (four quarter turns, about 4 s), then gives up. |
| Red "!" | It has just spotted its target. Shown for up to 1 s; then no icon while it chases. |
| Red "?" | It lost sight of the player it was chasing and searches where it last saw them. |
| None | Calm, patrolling, chasing, or walking home. |

Things that start an investigation:

- a player noise (gunfire, a splash, a portal transit, an explosion), if **Hears gunfire** is ticked and the noise is within its hearing range (the **Hearing range** value, scaled by how loud the noise is) along a clear line;
- a shout from a monster that has just spotted the player (shouts do not chain);
- a dead monster seen while patrolling or investigating (once per body; the look-around lasts longer);
- another monster dying in view;
- being hurt by an attacker it cannot see;
- a player's bullet striking, or projectile passing, within 192 units of it.

While it investigates, a monster also glances along its facing: the player within 2048 units, within 50° of its facing and in clear line of sight, is spotted even beyond sight range. An investigation never lasts longer than 20 s. Afterwards a patrolling monster resumes its route; any other walks back to where it started and faces the way it faced. For 30 s after giving up it is more alert: it hears 1.5 times as far and its yellow "!" phase is shorter.

## Walking to a place

*New in 4.0.* The console command `walkto <monster> <place>` ([Console commands](https://github.com/ViciousSquid/Fio/wiki/Console-commands)) wakes a monster and sends it to an entity, `!player` or `x y z`. A map gives the order through a [LogicCommand](https://github.com/ViciousSquid/Fio/wiki/LogicCommand).

- It walks in a straight line, as a patrol does: it steps round small obstacles and uses doors, but does not find its way through a maze. For a longer route, send it from one PathNode to the next.
- It fights an enemy first and goes on afterwards. It comes before a patrol.
- An entity that moves is followed until it is reached.
- A PathNode it reaches fires `OnMonsterArrived`.
- The order is kept on the monster as `walk_to`, so it is in savegames, and it is removed on arrival or by `walkto <monster>` alone.

## Movement and physics

- A monster chasing something that makes no progress for 5 ticks sidesteps for 20 ticks, trying another side if that gets nowhere. A monster too big for an open portal's mouth waits at the portal instead.
- Monsters and [physics](https://github.com/ViciousSquid/Fio/wiki/Physics) bodies meet by momentum. A walker weighs 85 kg and a flyer 45 kg. A body that runs into a monster hurts it by its momentum. A heavy body (200 kg or more) that closes fast on a monster with a wall, floor or ceiling behind it crushes it. Otherwise they push each other. The player is blamed if they carried, threw, dropped or pushed the body.
- Inside a [Gravity Volume](https://github.com/ViciousSquid/Fio/wiki/Gravity-Volumes) a walker falls along the volume's down onto whatever is floor for it (a ceiling or a wall), walks in that plane and drifts in zero gravity; a flyer never falls and hovers above its target along its own up.
- Monsters hear portal transits and see, shoot and chase through open portal pairs. See [Portal](https://github.com/ViciousSquid/Fio/wiki/Portal).

## Gore

How much blood an actor throws when it is shot is one setting, **Settings > Play Modes > Gore** (`[Settings] gore`). A change applies at once.

| Level | Name | What it does |
| --- | --- | --- |
| 0 | Off | No blood at all: no marks, no wounds on the sprite. Turning it off clears the marks already there |
| 1 | Normal | One mark a hit on what is behind the monster. The default |
| 2 | Heavy | Two marks a hit, 1.3 times as big |
| 3 | Verhoeven | *New in 4.0.* Five marks a hit, 1.8 times as big, thrown every way, with pools under the body, spurts from both sides of the wound and a fountain for 3 s at a kill. A blast bursts the monsters it kills. Up to 384 marks stay, where the other levels keep 128 |

*In 4.0* a mark that lands across a corner folds round it.

## Constants (`engine/fio-ai/src/constants.rs`)

| Constant | Value |
| --- | --- |
| `MONSTER_SIGHT_RANGE` | 1024 |
| `MONSTER_MOVE_SPEED` | 90 units/s |
| `MONSTER_STOP_DISTANCE` | 85 |
| `MONSTER_BITE_DISTANCE`, `BITE_DAMAGE`, `BITE_INTERVAL` | 80, 15, 1 s (flying monsters bite at close range) |
| `MONSTER_SHOOT_INTERVAL`, `MONSTER_SHOOT_ANIM_TIME` | 1.5 s, 0.35 s |
| `MONSTER_PROJECTILE_SPEED`, `MONSTER_PROJECTILE_MAX_DIST` | 512 units/s, 2048 |
| `MONSTER_DETOUR_RANGE` | 1024 |
| `MONSTER_SIDESTEP_AFTER`, `MONSTER_SIDESTEP_TICKS` | 5, 20 |
| `ALERT_SECONDS`, `SEEN_ICON_SECONDS` | 2.0, 1.0 |
| `INVESTIGATE_MAX_SECONDS` | 20.0 |
| `INVESTIGATE_LOOK_RANGE`, `INVESTIGATE_LOOK_HALF_ANGLE` | 2048, 50° |
| `ALERTED_SECONDS`, `ALERTED_HEARING_MULT` | 30.0, 1.5 |
| `SHOT_NOTICE_RADIUS` | 192 |

## Inputs

| Input | Parameter | Effect |
| --- | --- | --- |
| `Enable` / `Disable` | | Turn the AI on or off. |
| `Kill` | | Kill this monster. |
| `SetTarget` | string | Set the pursuit target by entity name; blank means the player. |
| `Wake` / `Sleep` | | Wake from, or return to, the dormant state. |
| `SetHealth` | int | Set current health. |
| `GiveHealth` | int | Heal by this much, up to the health it began with. *New in 4.0.* |
| `GiveAmmo` | int | Give this many shots, up to the ammo it began with. Only for one with **Limited ammo**. *New in 4.0.* |
| `GiveItem` | string | Put an item in its inventory: a name, or a name and how many (`gold 5`). *New in 4.0.* |
| `TakeItem` | string | Take an item, or that many. It takes nothing if there are too few. *New in 4.0.* |
| `CheckItem` | string | Ask whether it has an item, or that many. *New in 4.0.* |
| `Respawn` | int | Revive at full health and ammo, with what it began with; the parameter overrides the health. |
| `Hide` / `Show` / `ToggleVisibility` | | Visibility. |

## Outputs

| Output | Fires |
| --- | --- |
| `OnDeath` | When killed. *New in 4.0:* `{value}` in the wire's parameter is who did it: a UUID, `!player`, or empty when nobody did. A blank parameter stays blank. |
| `OnDamaged` | When taking damage. `{value}` is who did it, as for `OnDeath`. |
| `OnSeePlayer` | On first sight of the player. |
| `OnLostPlayer` | When the player leaves sight range. |
| `OnAttack` | Each time the monster attacks. |
| `OnRespawn` | When revived by the `Respawn` input. |
| `OnPickup` | When it takes a pickup. The value is the health or ammo it has now, or the item's name. *New in 4.0.* |
| `OnLowAmmo` | When a quarter of its shots are left. *New in 4.0.* |
| `OnOutOfAmmo` | When its last shot is gone. *New in 4.0.* |
| `OnItemGiven` | When `GiveItem` gives it an item. The value of this and the next three is the item's name. *New in 4.0.* |
| `OnItemTaken` | When `TakeItem` takes one. *New in 4.0.* |
| `OnHasItem` | When `CheckItem` finds it has the item. *New in 4.0.* |
| `OnItemMissing` | When `TakeItem` or `CheckItem` finds too few. *New in 4.0.* |

Console: `monster_kill <name>`, `respawn <name>`, `each monster respawn`. Example: `maps/MonsterTest.json`.
