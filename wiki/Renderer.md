# Renderer

*New in 4.0.* Fio has **one renderer**. It scales from integrated graphics to a fast card by its level of **Quality**. The two renderers of 3.6, Classic and HD_High, are gone, and so is choosing between them.

## Quality

| Level | For | What you get |
| :--- | :--- | :--- |
| **Low** | Intel HD and UHD graphics, small boards, no graphics card | As little as there is: half the pixels each way, simple lighting, hard shadows from the nearest lamp alone. No scorch marks, particles, fog brushes, mirrors or clouds. Blood and the signs of a map are always drawn. 100 dead bodies lie about at most, 250 at the other levels |
| **Medium** | Built-in graphics | Full lighting at three quarters of the pixels each way, most effects, some of them coarser |
| **High** | Most computers | The whole picture, as maps are made to be seen |
| **Ultra** | Fast cards | Finer than High. Fio never chooses it by itself |

Fio starts at the level that suits your computer. Example: Intel UHD Graphics start at Low.

Change it in one of these places:

- **View > Quality**
- **Settings > Advanced**, the slider at the top
- the console: `r_quality low`, `r_quality auto`

Monsters and whatever can be picked up are drawn at every level.

## Settings > Advanced

Every graphics setting has a slider. Further to the right is always more work for the computer.

- A slider you move is yours, and stays at every level of quality. Example: Low with **Scorch marks** switched on.
- A double click on a slider gives it back to the level.
- **Detect** sets everything to what suits your computer.
- **Reset** gives every slider back and leaves the level alone.
- Nothing needs a restart.

## Simple and full lighting

**Lighting** is one of those sliders.

| | Simple | Full |
| :--- | :--- | :--- |
| Used by | Low | Medium, High, Ultra |
| Lamps, shadows, fog, water, portals, mirrors | yes | yes |
| Shiny and rough surfaces, relief, reflections of the room | no | yes |
| HD Sky and its sun | only the **Sky image**, and the sun if the map asks for it | yes |
| Bloom, ambient occlusion, sun shafts, exposure | no | yes |

**At most two lamps cast shadows at once**, the nearest ones (Low: one), and the sun beside them. The others still give light, but it goes through walls: give a lamp that casts no shadow a **Radius** that ends at its room's walls.

**Up to 512 lamps give light at once** (Low: 32). When a map has more, the nearest shine. Some cards take only 256 or 128. **Lights at once** in Settings > Advanced sets it lower.

**Players and monsters throw no shadow of their own shape** unless you switch on **Player shadows** in Settings > Advanced, or type `playershadows`. Then the 12 nearest to you throw one, up to 1,800 units away.

A card that can't draw full lighting gets simple lighting, and the top of Settings > Advanced says so. If full lighting fails to start, Fio goes on with simple lighting.

**Sun in simple lighting** is set on the [Player Start](https://github.com/ViciousSquid/Fio/wiki/Player-Start).

## Surfaces with depth

A texture can have pictures beside it that tell Fio how its surface is made. Full lighting uses them. For `rock.webp`:

| File | What it holds |
| :--- | :--- |
| `rock_n.webp` | The bumps: a normal map, green is up |
| `rock_h.webp` | The height: white is high, black is low |
| `rock_m.webp` | Red: shade in the cracks. Green: roughness. Blue: metal |
| `rock.mat.json` | `{"parallax": 9.0}`: how deep the relief looks, in units |

A texture without them gets bumps made from its own picture.

**Surface depth** (parallax) makes a flat face look deep, and costs no triangles. Example: the mountains of the ring planet in CTF Fortress stand on a flat ring. `r_parallax 0` switches it off to compare.

## What it costs

Milliseconds a picture at 1920x1080 on an Apple M5; fewer is faster.

| Map | Low | Medium | High | Ultra |
| :--- | ---: | ---: | ---: | ---: |
| _SHOWCASE | 1.2 | 3.4 | 5.9 | 6.8 |
| CTF_Tunnel | 1.0 | 3.6 | 6.3 | 7.3 |

What is switched off costs nothing: its pictures leave the card's memory and its work is not done.

## Coming from 3.6 or an earlier 4.0

- `renderer = Classic` or `HD_High` in `settings.ini` is not read any more.
- `lowpower_mode = True` is read as Low.
- `r_renderer` only tells you that there is one renderer. Use `r_quality`.
- `--renderer Classic` and `--renderer Advanced` still work for one run: they mean `--lighting simple` and `--lighting full`.
- No map has to be changed.

## See also

- [Console commands](https://github.com/ViciousSquid/Fio/wiki/Console-commands): everything that starts with `r_`
- [Player Start](https://github.com/ViciousSquid/Fio/wiki/Player-Start): the map's sky, sun and exposure
