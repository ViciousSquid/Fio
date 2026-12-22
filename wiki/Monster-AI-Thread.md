> This page describes Fio 3.6 (Python). For 4.0 (Rust), read **In Fio 4.0** first.

## In Fio 4.0

Monsters behave as described here, and think 30 times a second, but there is no AI thread and no monster lock: their update is part of the Play tick. Large groups are shared out over the machine's cores with the same result.

Code: `fio-rs/crates/fio-ai/src` (`ai.rs`, `alert.rs`, `patrol.rs`, `gravity.rs`, `doors.rs`), `monsters.rs` and `monster_physics.rs` in `fio-sim/src`. What a map maker can set is on the [Monster](https://github.com/ViciousSquid/Fio/wiki/Monster) page.

---

# Monster AI Thread

Monster behaviour — waking, target selection, chasing, attacking, patrol, alerts and investigation, falling — is implemented by `engine/monster_ai.py: MonsterAI` (with `engine/monster_alert.py` for perception, `engine/monster_gravity.py` for gravity volumes and `engine/monster_physics.py` for physics bodies) and driven by its own thread, `MonsterAIThread`, at 30 Hz while a play session is running. The logic thread never calls `MonsterAI.update`; the two meet only through `LogicSession.monster_lock`, the spatial grid, and the I/O manager's deferred-output queue. This page is the reference for the AI: scheduling, the per-tick state machine, perception and investigation, patrol, attacks, gravity volumes, physics bodies, portals and the dense table it computes over. The authoring side is on [Monster](https://github.com/ViciousSquid/Fio/wiki/Monster) and [PathNodes](https://github.com/ViciousSquid/Fio/wiki/PathNodes).

## Thread and scheduling

| | |
| --- | --- |
| Class | `MonsterAIThread(threading.Thread)`, `daemon=True`, `name="MonsterAIThread"` |
| Created by | `LogicSession.start_monster_ai()` — the last step of entering Play (after spawn I/O and timers). Any previous thread is stopped first. |
| Stopped by | `LogicSession.stop_monster_ai()` — the first step of leaving Play, and `LogicThread.stop()`. `stop()` sets `running = False` and an `Event` that wakes a sleeping thread; the caller joins with a 2 s timeout. |
| Rate | `tick_rate=30` → `tick_duration = 1/30` s |
| Lock | `LogicSession.monster_lock` (an `RLock`), held for the whole of each `MonsterAI.update(tick_duration)` |

The loop is a fixed-step accumulator like the logic thread's: elapsed time is clamped to 0.25 s per iteration, `update` runs once per whole `tick_duration`, and the thread then waits on its stop event for 90 % of the remaining tick. Each `update` receives exactly `tick_duration` as `delta`.

* **World pause.** While `session_runtime.world_paused` the accumulator is zeroed every iteration: monsters stand still and the paused time is dropped, not caught up.
* **Faults.** An exception in `update` is logged in full under `MonsterAI` and the thread carries on with the next tick.
* **Instrumentation.** `update_ms` (last update including lock wait) and `lock_wait_ms`, shown by Debug Tables.

`update` returns immediately when there is no player, or when `player_runtime.player_dead` — monsters freeze once the player is dead.

### Relationship to the logic tick

The AI runs at half the logic rate and is not phase-locked to it. Consequences that are part of the contract:

* **Positions** are written to the `Monster` objects by the AI thread (`set_positions` / `thing.pos = [...]`, both journalled) and read by the logic thread's render projection on its next frame.
* **Outputs** the AI fires (`OnSeePlayer`, `OnLostPlayer`, `OnAttack`, `OnDamaged`, `OnDeath`, `OnPlayerDeath`, PathNode outputs) are not dispatched on the AI thread: `IOManager.fire_output` queues outputs from any thread other than the tick thread and delivers them, in order, at the start of the logic thread's next `io_manager.update`.
* **Player damage** goes through `LogicTriggers._apply_player_damage`, which serialises on `LogicPlayer.damage_lock`.
* **The logic thread takes `monster_lock`** for the player's hitscan against monsters, for adding and advancing monster projectiles, for meeting monsters with physics bodies after each physics step (`MonsterPhysics.after_step`), for the player's tick inside a gravity volume, and when rebuilding entity caches or collision. While it holds the lock the AI waits; the wait is `lock_wait_ms`.
* **Projectiles** are spawned by the AI (`combat_runtime._add_monster_projectile`) but flown by the logic thread at 60 Hz.

## State owned by the AI

| State | Where | Notes |
| --- | --- | --- |
| `MonsterAI.monster_states` | dict `id(monster) -> dict` | Created on a monster's first awake tick. Keys: `shoot_timer` (starts at `MONSTER_SHOOT_INTERVAL`), `anim_timer`, `in_sight`, `vel_y`, the alert keys (`home`, `home_angle`, `heard_noise`, `chasing`, `seen_icon`, `alertness`, `awareness`, `bodies_seen`, `body_t`, `investigation`; see [Alerts and investigation](#alerts-and-investigation)), plus patrol keys (below). Plain data, saved in save games keyed by UUID; a monster falling in a gravity volume also saves its velocity (`gravity_vel`). |
| `MonsterAI.alerts` | `engine/monster_alert.py: MonsterAlerts` | What each monster perceived and what it does about it. |
| `MonsterAI.gravity` | `engine/monster_gravity.py: MonsterGravity` | Monsters under a gravity volume. |
| `MonsterAI.physics` | `engine/monster_physics.py: MonsterPhysics` | Monsters meeting physics bodies (run by the logic thread). |
| `MonsterAI._knockback` | dict | Monsters being shoved (explosions, portal exits, bodies). |
| `MonsterAI.table` | `engine/monster_table.py: MonsterTable` | The dense projection of one tick. |
| Monster properties | on the `Monster` object | `awake`, `dead`, `is_shooting`, `alert_icon`, `angle`, `health`, `_aggro_target`, `_kill`, `_vel_y`, `target_name`, `_sprite_up` (gravity volumes) — see [Monster](https://github.com/ViciousSquid/Fio/wiki/Monster). |
| `_debug_rays`, `monster_debug_active` | on `MonsterAI` | The F7 debug view. |

`MonsterAI.forget_monsters()` (called under the lock at every session start and stop) drops every reference to the previous session's monsters.

## Constants

All in `engine/monster_constants.py`; distances in world units, times in seconds.

| Constant | Value | Meaning |
| --- | --- | --- |
| `MONSTER_SIGHT_RANGE` | `1024` | Range within which a target is "in sight" (wake, chase, attack). Applies to every monster. |
| `MONSTER_SHOOT_INTERVAL` | `1.5` | Cooldown between attacks, and the initial delay before the first. |
| `MONSTER_SHOOT_ANIM_TIME` | `0.35` | How long `is_shooting` stays set after an attack. |
| `MONSTER_MOVE_SPEED` | `90.0` | Units per second while chasing, investigating and patrolling (patrol multiplies by the node's `speed`). |
| `MONSTER_STOP_DISTANCE` | `85.0` | A chasing monster stops closing at this distance. |
| `MONSTER_TERMINAL_VEL` | `-500.0` | Fastest fall. |
| `MONSTER_MIN_WIDTH` / `MONSTER_WALL_MARGIN` | `200.0` / `100.0` | Collision half-width used against walls. |
| `MONSTER_EYE_RISE` | `human: 0.35`, `flying: 0.0` (default `0.35`) | Eyes and muzzle above the monster's origin (the centre of its billboard), as a share of `sprite_height`. |
| `MONSTER_BODY_RISE` | `-0.05` | The middle of the body (what shots aim at and crossfire tests against), as a share of `sprite_height`: feet + 0.45 of the height. |
| `MONSTER_MASSES` | `human: 85`, `flying: 45` (kg) | Mass by type, for meeting physics bodies. Not a property; the editor does not show it. |
| `MONSTER_STUCK_THRESHOLD` | `30` | Consecutive blocked patrol ticks before a detour is sought (1 s at the AI's 30 Hz). |
| `MONSTER_STUCK_PROGRESS` | `0.25` | A step progresses when it carries the monster at least this share of the step along the way it wanted. |
| `MONSTER_SIDESTEP_AFTER` | `5` | Ticks in a row without progress before the monster sidesteps. |
| `MONSTER_SIDESTEP_TICKS` | `20` | Ticks a sidestep lasts. |
| `MONSTER_STUCK_CLEAR` | `32.0` | A spell of being stuck ends once the monster is this much nearer its goal than when the spell began. |
| `MONSTER_DETOUR_RANGE` | `1024.0` | Search radius for a detour node. |
| `MONSTER_BITE_DISTANCE` | `80.0` | A flying monster this close to the player bites instead of shooting. |
| `MONSTER_BITE_DAMAGE_MULT` | `2.0` | Bite damage multiplier. |
| `MONSTER_PROJECTILE_SPEED` | `512.0` | Flying-monster projectile speed. |
| `MONSTER_PROJECTILE_MAX_DIST` | `2048` | Projectile range; lifetime is `2048 / 512 = 4` s. |
| `MONSTER_PROJECTILE_SPRITE_SIZE` | `(40.0, 40.0)` | Projectile billboard size. |
| `MONSTER_SHOOT_SOUNDS` | `human: shoot.wav`, `flying: shoot_flying.wav` (default `shoot.wav`) | Attack sound, queued at volume 0.6. |
| `MONSTER_TYPES` | `('human', 'flying')` | The complete type vocabulary. |

Gravity is not a monster constant: monsters fall by `engine.physics.world_gravity(session.physics_world)` — the live physics world's `gravity`, −800 by default and changed by `phys_gravity` ([Physics](https://github.com/ViciousSquid/Fio/wiki/Physics)) — or, inside a [gravity volume](https://github.com/ViciousSquid/Fio/wiki/Gravity-Volumes), by that volume's direction and share of it. The alert and investigation constants are listed under [Alerts and investigation](#alerts-and-investigation).

## One update

`MonsterAI.update(delta)`:

1. Clear debug rays; `alerts.tick(delta)` counts down spells of alertness and notices a player's projectile in flight.
2. Monsters that stood in the player's way at a portal exit are shoved (`portal_runtime.drain_monster_exit_pushes()` → `knock_back`); every shoved monster slides on (see [Knockback](#knockback)). Invalidate the nearest-enemy batch.
3. Take the monster list from `world_runtime.monster_things`. With a Big World session fitted to an overhead camera (`_view_rect()` returns the session's `tiers.near_rect`), monsters whose simulation tier is `TIER_DORMANT` are left out of the tick altogether.
4. Choose the path with `_fallback_reason()` and record it in `table.path`.
5. Compute off-screen throttling (`_offscreen_rows`, Big World overhead only).
6. If any gravity volume could hold a monster (`gravity.wanted()`), gather the table and select the rows under a volume (`gravity.select`). With such rows, `_update_with_gravity` runs every other monster as usual and then each gravity row on its own (`gravity.update_row`). Otherwise run `_update_dense(...)`, or `_update_monster(...)` per monster on the fallback path.
7. With an open portal pair, `_portal_transit` carries each monster that walked into an entrance through it.
8. If `player_health <= 0` and the player is not yet marked dead: set `player_runtime.player_dead = True` and fire `OnPlayerDeath` on the Player Start the session spawned at (`session_runtime.spawn_start`).

### Dense path and per-monster path

There are two implementations of the same decisions. `_update_monster` is the per-object reference; `_update_dense` makes the same decisions for every row at once over `MonsterTable`, and sends irregular rows to `_update_monster`. `table.path` is `'dense'` or the reason the whole tick fell back:

| `table.path` | When |
| --- | --- |
| `dense` | Normal play. |
| `per-monster (DENSE_UPDATE off)` | `MonsterAI.DENSE_UPDATE = False` (the switch tests use to run the reference). |
| `per-monster (no spatial grid)` | No `SpatialGrid` set (`set_spatial_grid(None)`). |
| `per-monster (notarget)` | The `notarget` cheat is on. |
| `per-monster (F7 debug view)` | `monster_debug_active` — every monster's sight ray is drawn. |

Within a dense tick a row runs `_update_monster` (mode `scalar`) when: it is asleep with `wake_on_sight` false; it wakes this tick; it has a pending `_kill`; it has a `target_name`; or its `_aggro_target` no longer resolves to a living monster.

One ordering difference is deliberate: in the dense pass every monster's step is applied before any shot, so a monster killed by another monster's shot this tick has already taken that tick's step.

### Row modes

`MonsterTable.mode` records what each row did (`MODE_NAMES`):

| Code | Name | Meaning |
| --- | --- | --- |
| 0 | `skipped` | `hidden` or `disabled` (or sitting the tick out off screen). |
| 1 | `dead` | Dead: falls to the ground. |
| 2 | `asleep` | Not awake and nothing woke it. |
| 3 | `chase` | Target within sight range: faces it, may move, may attack. |
| 4 | `search` | Target out of range: investigate a noise or patrol. |
| 5 | `scalar` | Irregular row, run through `_update_monster`. |
| 6 | `waiting` | Asleep with `triggered` set: waits for its `Wake` input. |

## State machine

Evaluated top to bottom each tick for each monster.

**1. Hidden / disabled.** `hidden` → `is_shooting` removed, nothing else. `disabled` → nothing.

**2. Dead.** `is_shooting` removed. The corpse drops: with ground below (`raycast_down` from its position), target height is `ground + sprite_height / 2`; above it by more than 1 unit it accelerates by gravity (clamped to `MONSTER_TERMINAL_VEL`) using `_vel_y`, otherwise it snaps to the target height.

**3. Asleep** (`awake` false):

| Condition | Result |
| --- | --- |
| `triggered` true | Stays asleep; ignores sight and sound. Only the `Wake` input wakes it. |
| `wake_on_sight` false | Wakes immediately. |
| Player within `MONSTER_SIGHT_RANGE` (straight-line distance; no line-of-sight test), unless its team is `player` (*new in 4.0*) | Wakes. |
| It has a `team` and a living, visible enemy monster (see [Teams](#teams)) is within `MONSTER_SIGHT_RANGE` | Wakes. |
| `can_hear` and it hears a player noise (`alerts.hear`: from the last 2 s, within hearing range, along a clear line) | Wakes, already alerted toward the noise (yellow "!"). |
| Otherwise | Stays asleep. |

Being hurt also wakes it (`_apply_monster_damage` sets `awake`; a hurt from an attacker it cannot see starts a `hurt` investigation).

**4. Kill input.** `_kill` (set by the `Kill` input) → `dead = True` (monsters that see it die react), tick ends.

**5. Gravity** (ground monsters only; `monster_type != 'flying'`; a monster under a gravity volume has already fallen, in `MonsterGravity.update_row`). Ground is sampled 10 units above the monster's centre. Feet are `pos.y - sprite_height / 2`. More than 1 unit above ground → fall with `vel_y`; otherwise snap the centre to `ground + sprite_height / 2` if it is off by more than 1 unit and zero `vel_y`. The rest of the tick starts from the post-gravity position.

**6. Notarget.** With the cheat on: `is_shooting` false, any chase is dropped; a `can_hear` monster still hears and investigates, any other patrols; nothing chases or attacks.

**7. Target.** In priority order:

1. `target_name` (set by the `SetTarget` input): the named entity's position. An empty string or an unresolved name removes the override.
2. `_aggro_target`: the monster that last damaged this one, while it is alive.
3. Team targeting: with a non-empty `team`, the nearest living, non-hidden enemy monster (see [Teams](#teams)) within `MONSTER_SIGHT_RANGE`.
4. The player. *New in 4.0:* for a monster of team `player`, nobody: it goes on to step 9.

*New in 4.0:* a monster of team `player` fights a monster that `SetTarget` names until it is dead, whoever it is, and only walks to anything else named.

**8. In sight** (squared distance to the target ≤ `MONSTER_SIGHT_RANGE²`) → *chase*:

* Face the target (`monster_facing.face_direction` writes `angle`).
* On the tick sight is gained: `in_sight = True`; if the target is the player, fire `OnSeePlayer`, show the red "!" and shout to nearby monsters (see [Alerts and investigation](#alerts-and-investigation)).
* If farther than `MONSTER_STOP_DISTANCE`: step `MONSTER_MOVE_SPEED * delta` toward the target (ground monsters move in XZ only; a target directly above or below gives no step). If the full step would overlap a wall, try the X-only step, then the Z-only step; if all three are blocked, do not move. A monster that makes no progress sidesteps (see [Sidestepping](#sidestepping)). A flyer moving down is kept with its sprite above the floor under it.
* `shoot_timer -= delta`. When it reaches zero a line-of-sight ray is cast from the monster's eye (`MONSTER_EYE_RISE × sprite_height` above its origin) to the target's eye (the same rise for a target monster; `camera_height` above the player's position). Clear → attack, `shoot_timer = MONSTER_SHOOT_INTERVAL`, `anim_timer = MONSTER_SHOOT_ANIM_TIME`. Blocked → `shoot_timer = 0.1` (re-check soon). Through an open portal pair the target may be seen, shot and chased through the portals (see [Portals](#portals)).
* `is_shooting` is true while `anim_timer > 0`.

Line of sight is needed only to attack. A monster chases and wakes on distance alone, through walls.

**9. Out of sight** → *search*:

* On the tick sight is lost: `in_sight = False`; if the target was the player, fire `OnLostPlayer` and start a `lost` search where it was last seen.
* `is_shooting` false, `anim_timer = 0`, `_aggro_target` dropped.
* `_search`: `alerts.search(...)` runs any investigation (hearing a new noise first, for a `can_hear` monster); if there is none, `_update_monster_patrol`. A walker adrift in zero-g still hears but walks nowhere.

## Alerts and investigation

`engine/monster_alert.py: MonsterAlerts` is the one place that decides a monster perceived something (`perceived`). Every hearing path, the sight transitions, a spotting monster's shout, and the reactions to a death, a hurt and a player's shot go through it; nothing else starts an investigation.

### What a monster notices

An investigation has a **kind**: what was noticed.

| Kind | Noticed when | Goes toward |
| --- | --- | --- |
| `heard` | A `can_hear` monster hears a player noise | The noise |
| `shout` | A monster that spotted the player shouted, and this one is awake, within its own hearing range of the shouter, and does not see the player itself. Shouts do not chain | The shouter |
| `body` | An awake monster, patrolling or investigating, sees a dead monster within `MONSTER_SIGHT_RANGE` in clear line of sight (each body once) | The body |
| `death` | It is awake and sees another monster die (within `MONSTER_SIGHT_RANGE`, in clear line of sight) | The spot |
| `hurt` | It is hurt by an attacker it does not hold as its target, while it does not see the player. Wakes the hurt monster | Where the shot came from |
| `shot` | A player's bullet strikes, or projectile passes, within `SHOT_NOTICE_RADIUS` of an awake monster | Where the shot came from |
| `lost` | It lost sight of the player it was chasing | Where it last saw the player |

A sleeping (or Big World parked) monster notices only a noise, which wakes it, and a hurt. A monster that is certain (chasing, red "!") notices nothing else.

### Phases

| Phase | What the monster does | Icon |
| --- | --- | --- |
| `alert` | Stops and faces what it noticed for `ALERT_SECONDS` (`ALERTED_ALERT_SECONDS` while more alert, `DEATH_ALERT_SECONDS` for a death it saw) | yellow "!" |
| `investigate` | Walks to the spot at `MONSTER_MOVE_SPEED` | yellow "?" (red "?" for `lost`) |
| `look` | Turns through a full circle there: `LOOK_AROUND_TURNS` quarter turns of `LOOK_AROUND_TURN_SECONDS` plus `LOOK_AROUND_PAUSE_SECONDS` each (longer around a body) | yellow "?" (red "?" for `lost`) |
| `hunt` | Walks at the player it glanced beyond sight range | red "!" for its first `SEEN_ICON_SECONDS`, then none |
| `return` | Walks home (where it stood when its AI state was made) and faces the way it faced | none |

It arrives when within `INVESTIGATE_ARRIVE_DISTANCE`; making no progress for `INVESTIGATE_STUCK_SECONDS` it looks around where it is; an investigation never lasts longer than `INVESTIGATE_MAX_SECONDS`. Then it gives up: a patrolling monster resumes its route, any other returns home (and stays where it is if it makes no progress for `RETURN_STUCK_SECONDS`). Something new noticed at any point starts a new `alert` phase toward it; the home never moves. The same noise heard on later ticks starts nothing.

While investigating, a monster also glances along its facing: the player within `INVESTIGATE_LOOK_RANGE`, inside `INVESTIGATE_LOOK_HALF_ANGLE` of where it faces and in clear line of sight is spotted even beyond `MONSTER_SIGHT_RANGE` (phase `hunt`).

After giving up, a monster stays more alert for `ALERTED_SECONDS`: it hears `ALERTED_HEARING_MULT` times further and its `alert` phase is shorter. Awareness is kept as `calm`, `suspicious` or `certain`.

### The icon

The icon over a monster's head is its `alert_icon` property, a pure readout of the AI's state (`monster_alert.icon_of`), republished only when it changes:

| `alert_icon` | Shows | Meaning |
| --- | --- | --- |
| `0` | none | Calm, patrolling, chasing (after the first second), returning home, asleep, dead |
| `1` | yellow "!" | Phase `alert`: noticed something |
| `2` | red "!" | Has just spotted its target, in sight range or by a glance (`hunt`); shown for at most `SEEN_ICON_SECONDS`, and again each time it spots the target anew |
| `3` | yellow "?" | Phases `investigate` and `look` |
| `4` | red "?" | Searching where it last saw the player |

The icons are billboards of `ALERT_ICON_SIZE` drawn `ALERT_ICON_GAP` above the sprite, bobbing by `ALERT_ICON_BOB` at `ALERT_ICON_BOB_HZ`, from `assets/sprites/alert_heard.png`, `alert_seen.png`, `alert_investigating.png` and `alert_lost.png`.

### Hearing

Noise events are recorded by the logic thread in `LogicCombat._emit_noise_event(pos, source, loudness)` and kept for 3 s (`prune_noise_events(3.0)`):

| Source tag | Emitted by | Loudness |
| --- | --- | --- |
| `gunfire` | A hitscan shot by the player that hit nothing, and each projectile the player fires, at the shot's origin | The weapon's `noise` |
| `water_enter`, `water_exit` | The player entering or leaving water | `0.7` |
| `explosion` | An explosion, at its centre | `2.0` |
| `portal` | The player passing through a portal, at both ends | `0.6` |

Only monsters with `can_hear` true hear. A monster's hearing range is its **`sight` property** (default `MONSTER_SIGHT_RANGE`), times `ALERTED_HEARING_MULT` while it is more alert, times the event's loudness. It hears the nearest event within that reach, no older than `NOISE_HEARD_SECONDS`, that reaches it along a clear line: sound does not travel through walls. The line runs from `SOUND_RISE` above where the sound was made to the listener (`sound_reaches`, the same wall test monster sight uses), so an open doorway lets a sound through and a closed door blocks it. The console command `debugsounds [on|off]` draws each noise's reach on the floor in Play, cut by walls.

### Alert constants

All in `engine/monster_constants.py`.

| Constant | Value |
| --- | --- |
| `ALERT_SECONDS` | `2.0` |
| `ALERTED_ALERT_SECONDS` | `1.0` |
| `DEATH_ALERT_SECONDS` | `0.5` |
| `SEEN_ICON_SECONDS` | `1.0` |
| `NOISE_HEARD_SECONDS` | `2.0` |
| `INVESTIGATE_ARRIVE_DISTANCE` | `64.0` |
| `INVESTIGATE_STUCK_SECONDS` | `1.5` |
| `INVESTIGATE_MAX_SECONDS` | `20.0` |
| `LOOK_AROUND_TURNS` / `LOOK_AROUND_TURN_SECONDS` / `LOOK_AROUND_PAUSE_SECONDS` | `4` / `0.4` / `0.6` |
| `INVESTIGATE_LOOK_RANGE` / `INVESTIGATE_LOOK_HALF_ANGLE` | `2048.0` / `50.0`° |
| `HOME_ARRIVE_DISTANCE` | `24.0` |
| `RETURN_STUCK_SECONDS` | `6.0` |
| `ALERTED_SECONDS` / `ALERTED_HEARING_MULT` | `30.0` / `1.5` |
| `BODY_LOOK_EXTRA_TURNS` / `BODY_CAP_EXTRA_SECONDS` / `BODY_CHECK_SECONDS` | `4` / `10.0` / `0.25` |
| `SHOT_NOTICE_RADIUS` | `192.0` |
| `SOUND_RISE` | `16.0` |
| `ALERT_ICON_SIZE` / `ALERT_ICON_GAP` / `ALERT_ICON_BOB` / `ALERT_ICON_BOB_HZ` | `(36.0, 48.0)` / `10.0` / `4.0` / `1.2` |

## Patrol

`_update_monster_patrol` runs only when the target is out of sight (or under `notarget`) and only when the monster has `patrol` true and a non-empty `patrol_target`.

**Chain.** `_build_patrol_chain(patrol_target, monster_type)` follows `next_node` links from the named PathNode, stopping at a missing node, a node that does not accept this `monster_type`, or a node already visited. The chain is rebuilt when `patrol_target` changes. An empty chain logs once per target under `Pathfinding` (target not found, or rejected by `affects_type`).

**Per-monster patrol state** (in `monster_states[id]`): `patrol_chain`, `patrol_chain_built_from`, `patrol_chain_idx`, `patrol_chain_dir`, `patrol_at_target`, `patrol_waiting`, `patrol_wait_remaining`, `patrol_finished`, `patrol_walking_to`, `patrol_blocked_count`, `detour_node`, `patrol_warn_missing`.

**Each tick:**

1. If waiting at a node: count `patrol_wait_remaining` down; when it expires fire the node's `OnWaitEnd` and advance.
2. Distance to the current node — full 3D for flying monsters, XZ only for ground monsters.
3. Within the node's `radius`: on first arrival fire `OnMonsterArrived`; if the node's `wait_time > 0` start waiting and fire `OnWaitStart`; otherwise advance to the next index.
4. Having left a node's radius: fire that node's `OnMonsterLeft`.
5. Step toward the current node (or the detour node) at `MONSTER_MOVE_SPEED * node.speed * delta`, facing the direction of travel, with the same full / X / Z wall-slide fallback, sidestepping when it makes no progress. With an open portal pair, a monster that does not see its node straight but sees it through the pair walks there through the portals.
6. If all three steps are blocked, `patrol_blocked_count` increments. A sidestep comes first (`MONSTER_SIDESTEP_AFTER + MONSTER_SIDESTEP_TICKS` is under the threshold). At `MONSTER_STUCK_THRESHOLD` with no detour in progress, `_find_nearby_detour_node` picks the nearest PathNode that is named, not the blocked node, not `disabled`, accepts the monster type, lies between 1 and `MONSTER_DETOUR_RANGE` units away, and toward which a first small step is not blocked. The monster walks to it; on reaching its radius the detour is cleared and patrol resumes toward the original node. A detour node that disappears or becomes `disabled` is abandoned.

**Advancing** (`_advance_patrol_index`), by the monster's `patrol_mode`:

| Mode | At the end of the chain |
| --- | --- |
| `loop` (default; also any unrecognised value) | Wraps to the first node. |
| `ping_pong` | Reverses direction. |
| `once` | Sets `patrol_finished` and holds at the last node. |

`OnMonsterLeft` is fired on the node left behind only when the index actually changes, so a one-node chain or a finished `once` patrol does not emit a leave/arrive pair every tick.

Patrol is suspended, not reset, by a chase: when the target goes out of range again the monster continues toward the same chain index.

## Attacks

`_monster_attack` is what one shot does; the caller owns the timers. `damage` is the monster's `damage` property (read with a default of 20 when absent).

| Monster type | Target | Effect |
| --- | --- | --- |
| `human` | An aggro or enemy-team monster | Instant hit: `_apply_monster_damage(target, damage, attacker)`. |
| `human` | The player | Instant hit, unless something stands in the line of fire: an explosive barrel standing on the line takes the shot (and the shooter the blame for its blast); otherwise the ray from eye to player eye is tested against every other living, visible monster not on the shooter's team (a sphere of radius 80 on the middle of its body, `MONSTER_BODY_RISE`); the nearest one hit takes the damage instead (crossfire). Otherwise the player takes `damage`. |
| `flying` | The player, within `MONSTER_BITE_DISTANCE` | Bite: instant `damage × MONSTER_BITE_DAMAGE_MULT`. |
| `flying` | Anything else | A projectile from the monster's muzzle (its middle, `MONSTER_EYE_RISE` 0) toward the target **position at the moment of firing**, at `MONSTER_PROJECTILE_SPEED`. It can be dodged. |

After any attack: the type's shoot sound is queued and `OnAttack` fires. Before damaging the player the AI sets `player_runtime.damage_source` to the attacker's position, which becomes a directional damage mark on the HUD.

**Monster damage** (`_apply_monster_damage(victim, damage, attacker)`): subtracts from `health`, fires `OnDamaged`; at `health <= 0` sets `dead`, clears `is_shooting` and `_aggro_target`, fires `OnDeath`, and monsters that see it die react. Shots, projectiles, explosions and physics bodies all hurt monsters through this path. A surviving victim with a known attacker sets `_aggro_target = id(attacker)` and `awake = True` — it retaliates.

**Projectiles** are rows of `LogicCombat._monster_projectiles`, advanced by the logic thread (`_update_monster_projectiles`, a scalar path below `PROJECTILE_DENSE_THRESHOLD = 100` projectiles and a batched path above). Each tick a projectile moves, may transit a portal, and is removed when it has travelled `MONSTER_PROJECTILE_MAX_DIST`, its lifetime runs out, or it hits:

* the player — within `PROJECTILE_PLAYER_RADIUS = 32.0` of the player's position, unless `god_mode` or dead: player damage, with the projectile's position as the damage source;
* a monster — within `PROJECTILE_MONSTER_RADIUS = 64.0` of its origin (the middle of its billboard; `PROJECTILE_MONSTER_LIFT = 0.0`); never its owner, never a monster on the owner's team, never a dead or hidden one. The victim takes damage with no attacker, so it does not acquire an aggro target;
* a solid world brush — the projectile's point is inside the brush's bounds.

## Teams

`team` is a free string. An empty team takes no side: such a monster never team-targets, and only team `player` team-targets it. Monsters with different non-empty teams are enemies and are preferred over the player; same-team monsters never hit each other by crossfire or projectile. The nearest-enemy search is answered for all monsters at once per tick (`_enemy_batch` → `_nearest_enemy_rows`): a single N×N distance matrix for small or many-team populations (up to 1024 monsters), per-team blocks otherwise.

### The player's team

*New in 4.0.* Team `player` is the player's own side; in 3.x it is a team like any other. Who goes for whom of its own accord (`fio-ai`, `props::hostile`):

| Monster | The player | Team (none) | Another team | Team `player` |
| --- | --- | --- | --- | --- |
| Team (none) | yes | no | no | no |
| Team `1`, `2`, `3` or any other name | when no enemy monster is near | no | yes | yes |
| Team `player` | no | yes, unless `non_hostile` | yes, unless `non_hostile` | no |
| `non_hostile`, any team | no | no | no | no |

* An ally never chases, shoots or shouts about the player, and never fires `OnSeePlayer` or `OnLostPlayer`; `OnAttack` fires for its shots at monsters. The red "!" shows over it when it meets an enemy monster.
* The player's shots and projectiles pass an ally by, and its projectiles pass the player by, as between monsters of one team. Explosions hurt everybody.
* With nobody to fight it patrols; without a patrol it returns to its post, where it first stood. It investigates noises, but not the player's own shots, splashes and steps through portals.
* A monster of another team, or of none, whose shot at the player strikes an ally in the way is fought like any that hurts a monster.

A monster that is `non_hostile` and has no team is a neutral NPC: no monster of any team goes for it, and it does not fight back.

## MonsterTable

`engine/monster_table.py: MonsterTable` is the dense projection. Rows are monsters in `LogicWorld.monster_things` order. The monster objects stay authoritative: columns are gathered from them at the start of a tick and results scattered back at the end. Arrays grow by doubling (minimum capacity 16) and are valid for `[:count]`.

| Column | Shape / dtype | Fill | Source or meaning |
| --- | --- | --- | --- |
| `pos` | `(3,)` float64 | 0 | `monster.pos` |
| `team` | int32 | −1 | Per-tick code for the `team` string; −1 = no team |
| `hidden`, `disabled`, `dead`, `awake`, `triggered` | bool | False | Same-named properties |
| `wake_on_sight` | bool | True | Property |
| `can_hear` | bool | False | Property |
| `flying` | bool | False | `monster_type == 'flying'` |
| `sprite_height` | float64 | 128.0 | Property |
| `shoot_timer`, `anim_timer` | float64 | 0 | From `monster_states` |
| `in_sight` | bool | False | From `monster_states` |
| `vel_y` | float64 | 0 | From `monster_states` |
| `target` | int32 | −2 | `TARGET_NONE = -2`, `TARGET_PLAYER = -1`, or a monster row |
| `target_pos` | `(3,)` float32 | 0 | Resolved target position |
| `dist_sq` | float32 | 0 | Squared distance to the target |
| `ground_y` | float64 | NaN | Ground height found this tick |
| `mode` | uint8 | 0 | Row mode (table above) |
| `ray_cast` | bool | False | A line-of-sight ray was cast for the row this tick |
| `fired` | bool | False | The row attacked this tick |

Other fields: `count`, `generation` (bumped when the row set changes), `monsters`, `props` (each monster's property dict), `row_of` (`id(monster) -> row`), `slot_of_id` (`properties['id'] -> row`), `team_names`, `rows_read`, `rays_cast`, `python_rows`, `phase_ms` (milliseconds for `gather`, `fall`, `wake`, `classify`, `chase`, `events`), `path`.

The row set is reconciled by comparing the monster list element by element by identity — not by list identity or length — so a rebuilt list of the same length is noticed.

`MonsterTable.crossfire(shooter_row, ray_start, ray_end, radius=80.0)` answers the crossfire query from the tick's columns: a scalar walk below `CROSSFIRE_NUMPY_MIN = 32` rows, a NumPy query above. Who is alive is read once per tick and re-checked for the row a shot would hit.

## Spatial queries

With a `SpatialGrid` set (always, in Play), the AI's world queries are grid queries (`engine/spatial_grid.py: SpatialGrid`):

| AI call | Grid method | Used for |
| --- | --- | --- |
| `_monster_raycast_down` | `raycast_down`, `raycast_down_batch` | Ground height under a monster |
| `_monster_overlaps_wall` | `overlaps_wall`, `overlaps_wall_batch` | A box of half-width `MONSTER_WALL_MARGIN` and height 128 against solid brushes that block monsters (a clip brush whose filter lets monsters through does not); an open portal's mouth counts as a way through |
| `_has_line_of_sight` | `has_line_of_sight` | The shot ray |

The dense pass issues one batched ground query and one batched wall query (three candidate positions per moving monster) per tick, and casts a ray only for rows whose shot is due. Without a grid each falls back to a scan of every solid world brush.

## Sidestepping

A chasing, investigating or patrolling monster whose step makes no progress — it carries the monster less than `MONSTER_STUCK_PROGRESS` of the step along the way it wanted, whether it slid along a wall or did not move — starts a spell of being stuck (`MonsterAI._stuck_step`; the dense chase applies the same rule). After `MONSTER_SIDESTEP_AFTER` ticks without progress it steps to one side, perpendicular to the way it wanted (left or right; a flyer tries up, then down, then left, then right), for `MONSTER_SIDESTEP_TICKS` ticks, then tries its own way again. A sidestep that is itself blocked turns to the next side. The spell ends when the monster progresses with `MONSTER_STUCK_CLEAR` units less to go than when it began, so sliding back into the corner it was stuck in does not count. A monster held at a portal mouth too small for it waits there instead of sidestepping. A monster that is not stuck pays nothing extra.

## Knockback

`MonsterAI.knock_back(monster, dx, dz, speed)` shoves a monster across the floor: an explosion's blast, a physics body sharing its momentum, or the player coming out of a portal into it (the portal runtime queues those pushes for the AI). Shoves add up. Each AI tick the shoved monster slides through the same wall test as walking, so it stops at walls; the shove dies away at `KNOCKBACK_DRAG = 6.0` per second (a monster pushed at speed v slides about v / 6 units) and ends below `KNOCKBACK_MIN_SPEED = 8.0`.

## Physics bodies

Monsters and [physics](https://github.com/ViciousSquid/Fio/wiki/Physics) bodies meet by momentum, as the player does (`engine/monster_physics.py: MonsterPhysics.after_step`, run by the logic thread right after each physics step with `monster_lock` held). A monster's mass comes from its type: `MONSTER_MASSES`, 85 kg for a walker and 45 kg for a flyer.

* A body that runs into a monster hurts it by its momentum (`engine.physics.rules.impact_damage`; nothing under `IMPACT_SAFE_MOMENTUM`), once, as it comes into contact.
* A heavy body (`HEAVY_MASS` or more) closing on a monster faster than Soma's crush speed while the monster has a wall, floor, ceiling or another heavy body behind it crushes it (`CRUSH_DAMAGE`).
* Otherwise they push each other: a light body and a monster share momentum (the monster is shoved, the body slows), a monster walking into a light body pushes it, and a heavy body shoves the monster out of its way.

The player is to blame if they carried, threw, dropped or pushed the body; otherwise nobody is, and a monster that lives goes to look where the body came from. It costs nothing on a map without monsters or without bodies.

## Gravity volumes

A monster inside a [gravity volume](https://github.com/ViciousSquid/Fio/wiki/Gravity-Volumes) that affects monsters (`gravity_affects_monsters`) is handled by `engine/monster_gravity.py: MonsterGravity`. Its rows sit the dense pass out (they stay in the table, so other monsters still see them as targets) and run the per-monster tick with `gravity.current` naming the row, so every question whose answer depends on which way is down is answered along the volume's down:

* a walker falls along its down at the volume's strength onto whatever is floor for it (the ceiling under `up`, a wall under `east`), walks in that floor plane, and holds off a target it cannot reach;
* in zero-g a walker drifts (losing `DRIFT_DRAG = 0.4` of its speed a second); it still hears, but walks nowhere;
* a flyer never falls, and hovers `FLYER_HOVER = 96` units above its target along its up;
* eyes, shots and the meeting with physics bodies are taken along the monster's own up;
* the sprite stands along its up: the renderer reads it from `_sprite_up`, written only when it changes.

Leaving a volume keeps its gravity for the volume grace time, as for the player. Nothing is looked up again that has not changed, and with no volume, and no row still under one, `gravity.wanted()` is one attribute test and the AI takes its usual path.

## Portals

With an open linked [portal](https://github.com/ViciousSquid/Fio/wiki/Portal) pair (`engine/portal_sight.py: PortalSight`, handed to the AI by the portal runtime), a target in front of the exit has an image behind the entrance. A monster whose line to that image passes through the entrance's aperture sees the target through the pair, and the image is used only where the way through is shorter than the way to the target itself:

* **Seeing and shooting.** The sight line is tested in two legs (to the entrance, and on from the exit). A human's hitscan is tested leg by leg; a flyer's projectile flies into the entrance and comes out of the exit (projectiles transit portals). If the way through is blocked but the target is in plain sight, the shot goes straight.
* **Chasing and patrolling.** A monster walks toward the image, into the entrance and through it (`_portal_transit` carries a monster whose middle crossed the aperture), and a patrolling monster that sees its next PathNode only through a pair walks there through it. An entrance too small for a monster refuses it, and it waits at the mouth.
* **Exit pushes.** A monster standing in the player's way at a portal exit is shoved aside ([Knockback](#knockback)).
* Portal transits are heard: see [Hearing](#hearing).

With no pair open none of this costs anything. In the F7 debug view a sight line through a pair is drawn in its two legs, orange when clear.

## Simulation tiers and off-screen throttling

`engine/spatial.py` defines `TIER_NEAR = 0`, `TIER_ACTIVE = 1`, `TIER_DISTANT = 2`, `TIER_DORMANT = 3`, stamped on an object under the property key `_sim_tier` by the Big World plugin's classifier and read with `tier_of(obj)`, which defaults to `TIER_NEAR`. An ordinary map never stamps tiers, so every monster is fully simulated.

The AI uses tiers only when a Big World session exposes an overhead simulation rectangle (`tiers.near_rect`, fitted overhead camera):

* `TIER_DORMANT` monsters are excluded from the tick and from enemy and crossfire searches.
* Monsters outside the rectangle (off screen) run once every `MonsterAI.OFFSCREEN_INTERVAL = 0.2` s instead of every tick. A row that sits out accumulates the time it is owed and receives it as its `delta` when it next runs, so no simulation time is lost.

In first person `_view_rect()` returns `None` and every monster ticks at 30 Hz.

## Debug view

`F7` in Play toggles `monster_ai.monster_debug_active` (reset to off when Play stops). While on, the tick uses the per-monster path, each awake monster's eye-to-target ray is published in `RenderState.monster_debug_rays` (`green` = clear, `red` = blocked, `orange` = a clear line through a portal pair), and wake, engage, attack, crossfire, infighting and death lines are logged under `MonsterAI`. Patrol events are always logged under `Pathfinding`.

Console commands that act on monsters: `monster_kill <name>` (alias `kill_monster`), `monster_revive <name>`, `monster_revive_all`, `notarget`; `debugsounds [on|off]` draws how far each player noise can be heard.

## Tests

`tests/monster_ai/`: `test_ai_thread.py` (thread lifecycle, fixed delta, lock, fault policy), `test_monster_behaviour.py`, `test_dense_update.py` and `test_dense_delta.py` (dense pass against the per-monster reference), `test_patrol.py`, `test_nearest_enemy.py`, `test_crossfire_queries.py`, `test_projectile_batch.py`, `test_alerts.py`, `test_alert_reactions.py`, `test_monster_physics.py`, `test_portal_monsters.py`, `test_sidestep.py`, `test_flyer_floor.py`, `test_stuck_and_knockback.py`, `test_chase_crossover.py`, `test_monster_eye_height.py`. Also `tests/engine/test_monster_gravity.py`, `tests/persistence/test_monster_gravity_save.py`, `tests/engine/test_monster_ai_kernel.py`, `tests/engine/test_monster_facing.py`, `tests/physics/test_line_of_sight.py`, and the pause behaviour in `tests/engine/test_world_pause.py`.

### Source

`engine/monster_ai.py`, `engine/monster_table.py`, `engine/monster_constants.py`, `engine/monster_alert.py`, `engine/monster_gravity.py`, `engine/monster_physics.py`, `engine/portal_sight.py`, `engine/monster_facing.py`, `engine/logic_combat.py` (projectiles, noise), `engine/logic_session.py` (thread lifetime).
