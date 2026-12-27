# Engine changes on 2026-12-25, for the performance audit

What changed in the engine after `fc1c30a5` (the state `agent/audit-everything` was handed over in). All of it is on
`4.0-RUST-REWRITE` and on `agent/audit-everything`. No timing was taken of any of it: figures measured at `fc1c30a5` or
earlier are to be taken again where the table says so.

| Change | Where | What it does to a measurement |
|---|---|---|
| `no_collision` counts on a brush | `fio-physics/src/classify.rs` (`is_only_seen`), `grid.rs` | Such a brush is not filed in the spatial grid, for the player, monsters, bots, bodies or shots. The office has 5,417 of them (leaves, signs, trim), which were solid until now. **Grid, player, Soma and Play start figures for the office are to be taken again.** Every other shipped map: no change, none uses the key |
| What an open portal shows is live | `fio-sim/src/portals.rs` (`far_sides`), `streaming/play.rs` | A Big World is live round up to 5 places for each player, where it was 1: where they are, and where they would stand behind each of the 4 nearest open portals within the activation radius. Each tick goes over the open pairs (not the brushes) to find the nearest; what is live changes when one of the places changes cell. **More is live near a portal; streaming figures are to be taken again.** The office has 3 pairs |
| A view's lamps, seen through portals | `fio-app/src/light_table.rs`, `scene.rs` | The choice of the nearest lamps looks at the far side's too; the number chosen is the same. It chooses again when one of these places crosses a step |
| The eye between ticks, through a pair | `fio-sim/src/session.rs`, `players.rs` | A few sums in the tick that passes through a portal, nothing otherwise |
| Portals that give light ("Rim gives light", "Light comes through") | `fio-app/src/portal_lights.rs`, `portal_views.rs` | Off unless a portal says so. On: a lamp for each |
| A sun that moves | `fio-sim/src/sky_cycle.rs`, `streaming/paging.rs` | Off unless the sky cycle has a sun's path. On: the sun's shadow map is drawn anew as it goes, in steps of at most 0.1 degrees (`SUN_STEP`). The office has it on, a 5-minute cycle: **shadow pass figures for the office are to be taken again** |
| A sun that moves, by the picture (2026-12-26) | `fio-app/src/passes/sun_map.rs`, `passes/shadows.rs` | The sun's map is drawn again for one picture in 6 at most, however slow the pictures or fast the day; a lamp that follows the sun 2 faces a picture and once in 6 at most (over 2048 wide: all its faces at once). A lamp's shadow lookup adds one vector. One slot more of the lamps' maps where a lamp follows the sun; one sun map more in split screen in a world over 18,000 wide. **Shadow pass figures for the office are to be taken again** |
| One sun in Advanced (2026-12-26) | `fio-app/src/gfx.rs` (`own_sun`), `passes/shadows.rs` | A lamp that follows the sun has no light and no shadow maps in an Advanced view that has a sun of its own. **The office's Advanced figures, and its brightness, are to be taken again** |
| A sun in Classic (2026-12-26) | `fio-app/src/gfx.rs` (`SUN_WGSL`), `passes/sun_map.rs`, `fio-sim/src/hd_sky.rs` | Off unless the Player Start's `hd_sun_classic` is above 0: one test a pixel. On: the sun's map (16 MB) and 9 reads a pixel that faces the sun; the lamps that follow the sun no light and no maps |
| The sun's map draws models as simple as its texels (2026-12-26) | `fio-app/src/passes/models.rs` (`draw_sun_casters`, `COARSE`) | A seventh of the triangles for the office, in Advanced and Classic. One small shape more a model in memory. **Sun pass figures are to be taken again** |
| A flyer under a ceiling (2026-12-26) | `fio-ai/src/terrain.rs` (`floor_under`), `ai.rs`, `gravity.rs` | A second look down the grid, only for a flyer whose first floor is above its middle. No route or order changes otherwise |
| Heat by who asks (2026-12-26) | `fio-nav/src/heat.rs` (`of_kind`), `fio-sim/src/live_values.rs` | `heat` and `busiest` look only at the meshes for those who fly, or walk. Players who fly are counted as they walk |
| Lamp shadow maps fit in one texture | `fio-app/src/passes/shadows.rs` (`fitting`, `MOST`) | At most 2 GB for all of a view's lamp shadow maps. The office's asked for more, and a view with them came out black. Maps below that: no change |
| Relays, logic gates and timers are never drawn in Play | `fio-sim/src/entity_rows.rs` (`class_bits`) | Fewer sprites: the office has 34 relays and 24 timers, which hung their editor pictures in the played map. No other work changes |
| Decals no longer glow in Advanced | `fio-app/src/passes/placed_decals.rs` (`stain_fs_hd`) | A decal's colour now multiplies the light of the wall it is on and adds none. One tone curve less a pixel; same passes and draws |
| Fio draws without a window | `fio-app/src/no_window.rs` (`run_unseen`), `gfx_start.rs` (`finish_unseen`) | `--no-window --shot x,y,z,yaw,pitch=FILE ...`: the 3D view drawn into pictures with no window, display, Dock icon or sound; one load of the map for any number of them. A new place's exposure is measured there, not eased to |
| Flyers bend the air behind them (2026-12-27) | `fio-app/src/trails.rs`, `passes/effects.rs`, `scene.rs` | With Heat haze on and a flyer in view: one copy of the picture and one draw call for all of them. Those further than 16 times their size away have none. **Figures of maps with flying monsters are to be taken again** |
| The trigger list is never walked | `fio-logic/src/trigger_table.rs` (`lanes`, `advance`, `find_near`), `triggers.rs` (`poll_rows`) | The poll times are as they were (0.25, 0.5, 1.0 s). Every trigger lies in the lane of the scheduler's steps it is due in, and a step takes only the lanes whose turn it is; the change journal moves the one trigger it names to another lane. Who went in or out is told from the contacts alone; the use key is looked at only in the second after a press; of the props and monsters only those inside a trigger that is due are looked up; the "[E]" line asks only the use triggers within 256 units of its reach. What happens is the same, event for event (`tests/trigger_rows.rs`: one digest before and after; `trigger_scale` too). A tick's triggers, median: 400 with 800 monsters 0.71 to 0.21 us, the office's 0.32 to 0.24 us |

## The map the audit measures

`maps/Office_1970s_unfinished.json` on `agent/audit-everything` was replaced on the same day: 24,702 brushes, 5,233
things. **Figures of the earlier file are not comparable with it.** Its sections switch the basement and the upstairs
off for whoever is on the other; on either flight of the hall's stairs both are on.

## Tools

`--path "x,z;x,z,r;..."` with `--play --ticks N` (900 for the route below) walks a player from place to place without a window, the same way each
time; `--path-log FILE` writes where they are each tick. A route for timing: down the hall's east stairs, through the
hidden portal and along the basement, `--path "48,1187;105,1129;203,1042;165,935;223,857;447,1177;661,1034;882,879;1640,5880;1300,5870"`.
