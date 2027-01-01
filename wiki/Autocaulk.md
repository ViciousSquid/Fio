> Applies to Fio 4.0.

# Autocaulk

**Tools > Autocaulk...** finds every face nobody can ever see and stops drawing it. A map then draws faster and looks the same.

Example: a room is made of six slabs, with 36 faces. A player in it sees six of them. The other 30 look out into the void around the map or lie against another slab. Autocaulk gives those 30 `tools/nodraw.jpg`.

## Using it

1. Open **Tools > Autocaulk...** To work on a few brushes only, select them first.
2. The window has an empty place in the proportions of your map. Tick what it is to do, see [below](#what-there-is-to-choose), and press **Analyse map**.
3. The shape of the map grows there while Fio works it out: **green** is the inside, **orange** is everything else, the void and the walls alike, with a black line between them. You see the map from above. A map much higher than wide, for example a tower, is seen from the side.
4. Fio says what it found: how many faces look out into the void, how many are covered by other brushes, and how many have nodraw or caulk already. Nothing in the map is changed yet. Look at the picture: if a room is orange, press **Cancel**.
5. Press **Apply nodraw**. If you asked for more than one thing, the button says **Apply all 2** or **3**.
6. Fio then checks its own work. It looks for the hidden faces from thousands of places all over the inside. A face that can be seen gets its texture back.

The hidden faces are one undo step, the clip brushes another and the lamps a third. **Undo** in the window takes all of it back at once, Ctrl+Z one after the other.

## What there is to choose

All of it is on the window's first page, before **Analyse map**. Each can be done without the others: untick **Hide faces nobody can see** and tick **Add collision clip brushes**, and Autocaulk only adds clip brushes. With nothing ticked there is nothing to analyse.

- **Hide faces nobody can see** (on). Puts `tools/nodraw.jpg` on them.
- **Give inside faces a texture back** (on). Part of hiding faces, and greyed out without it. A face that has nodraw already but looks at the inside gets the texture most of its brush has. Example: a floor somebody hid by mistake. A brush with nodraw all over stays as it is, and so does a face that looks out into the void.
- **Add collision clip brushes** (off). Small brushes that stand close together get one plain clip brush over them and no longer have a collision of their own. Example: five pipes along a wall become one box to walk into. The clip brushes are drawn in see-through blue over the shape, one by one, before you apply anything.
- **Same light with less overlap** (off). Lamps get a smaller Radius and, where that takes light away, a higher Intensity, so that fewer of them reach one place and every surface stays as bright as it was. Example: 72 lamps in an overgrown factory, of which 5.6 reached a place on average, and 4.5 after. It is an undo step of its own.
- **Only the selected brushes** (on, and greyed out with nothing selected). Other brushes stay as they are. Example: you built one more room and do only that. Untick it to do the whole map without clearing the selection. Clip brushes and lamps are for the whole map, so those two are greyed out as long as this is ticked.

Why it helps: each place works out every lamp that reaches it, also one that gives it next to nothing. The outer half of a lamp's Radius gets only a hundredth of its light. The light differs by 2% on average at the most, which is hard to see even side by side. No lamp is taken away and no Radius grows. Lamps that cast shadows, stand in for the sun, move, have a cookie, are off or are switched by something stay as they are. A lamp remembers what it had, so a second time finds nothing more to do.

With clip brushes, players and monsters are stopped as before. Fio walks through the whole map again and says how many places it checked and how many changed. A clip brush that would shut a way is not made. Shots go through clip brushes, so walls and big blocks keep their own collision. Curved patches and models are left alone. The clip brushes are an undo step of their own; **Undo** in the window takes back both.

## How it tells inside from outside

Autocaulk does not learn by itself from the maps you run it on. It follows fixed rules, and each rule was added because a map came out wrong without it. Each has a small test map in Fio's own tests, which are run again whenever Autocaulk is changed.

- **The inside begins with the players.** It spreads out from the Player Starts, both ends of every portal, the cameras and the navigation nodes. Other things, for example a lamp, count too, unless they stand out in the void. With nobody in the map, its rooms are inside.
- **The outside begins where a big ball gets to.** Fio rolls a ball about 220 units wide round the map. It does not fit through a gap or a missing brush, so a room with a hole is still a room. The map does not have to be closed.
- **The two meet where it is narrowest.** Example: a ceiling lies 10 units too high. The inside ends in that slit.
- **Clip is no wall.** Neither are glass, water, fog, a texture with holes (a fence), doors, movers, physics brushes, hidden brushes, and brushes a wire or a VisGroup can hide. You see past them, or they go away. They keep their own faces.
- **Wherever a player can stand is inside.** Example: stairs lead onto a roof, and from there a player can drop down outside the walls. Then the outer sides of those walls stay drawn.
- **A place is green when anything over or under it is inside.** Rooms above each other do not hide each other in the picture.
- **What is seen through a gap stays drawn.**
- **A yard without a roof is inside.** There a face to the void goes only if all of the inside is behind it.
- **The picture helps to decide.** A face with no green over it, under it or before it is hidden by the picture alone. Where the picture and the rooms disagree, Fio looks from more places, and the window says how many faces that was.

Where Fio is not sure, a face stays as it is.

## Maps without walls

Example: a platform in the middle of nothing. All over the platform is inside, the rest is outside. Its top, its sides and everything standing on it stay drawn. Its underside may be hidden, because nobody on the platform can see it. Somebody who falls off could.

## Light and shadows

Nothing changes. A brush casts the shadow of its whole shape, whatever textures its faces have.

If you turn on the console option `radiosity`, a nodraw face reflects no light. It is off by default.

## Good to know

- Faces with another tool texture (clip, trigger and so on) are left as they are.
- Run it twice and the second run finds nothing more to do.
- In a very large map with thin slits in its walls, a hidden face may be in view along a line so thin that Fio does not find it. Close such slits if you can.
- Run it when the map is finished. If you move a wall afterwards, a hidden face may come into view: in the editor it shows the nodraw picture, in Play it is missing. Give it a texture again.
- It also works without the window, see [below](#from-the-command-line).

## From the command line

Fio can do the same to a map file with no window:

```bash
fio-app --autocaulk maps/office.json maps/office_done.json --clip
```

| Part | What it is |
| :--- | :--- |
| `--autocaulk` | Do Autocaulk and end |
| first file | The map to read. It is not changed |
| second file | Where to save the result. A file that is there already is written over |
| `--clip` | Optional. Adds collision clip brushes first |
| `--lamps` | Optional. Same light with less overlap |

Both files are needed, right after `--autocaulk` and in that order. Give the same name twice to work on the map itself, and keep a copy: there is no undo here.

What the program is called:

| Where | Command |
| :--- | :--- |
| Windows | `Fio.exe --autocaulk in.json out.json` |
| Mac | `Fio.app/Contents/MacOS/Fio --autocaulk in.json out.json` |
| Linux | `./fio --autocaulk in.json out.json`, in the folder Fio was unpacked to |
| From the source | `cargo run --release -p fio-app -- --autocaulk in.json out.json` |

On Windows the finished program does not write to the console by itself. Add `| more` to read what it says: `Fio.exe --autocaulk in.json out.json | more`.

**Give inside faces a texture back** is always on here. There is no command for a few brushes only, and none that only analyses: to look before you save, give another name for the result and open it.

### What it prints

This is Multiplayer's Crossfire:

```
Autocaulk: 26 faces no longer drawn: 17 to the void, 9 covered. 4 faces could be seen and were put back. Checked from 6,668 places: no nodraw face can be seen. The map is open to the sky: a face to the void went only if all of the inside is behind it.
Before: 0 faces with nodraw or caulk, 120 triangles drawn. After: 26 faces, 68 triangles.
Clipping: nothing to simplify.
crossfire_done.json written, 3.7 s
```

- **can still be seen, one at 120, 64, -300 on 'Wall 4'** means: go there and look, that face shows as missing in Play.
- **The map is not closed: 2 gaps, up to 6 units wide. One is at ...** says where a gap is. The map need not be closed, but a gap keeps faces drawn that could go.
- **Lamps: 67 of 72 changed; 4.5 reach a place, 5.6 before** is what `--lamps` did.
- **Ways checked: 5,210, changed: 0** is about the clip brushes: how many places Fio walked to, and how many it can no longer walk to. It should be 0.

If something is wrong, for example a map that is not there, Fio says so, saves nothing and ends with exit code 2. Otherwise the exit code is 0. That makes it easy to use in a script:

```bash
for m in maps/DM_*.json; do fio-app --autocaulk "$m" "done/$(basename "$m")" --clip; done
```

A large map can take some minutes.

### For those who build Fio themselves

A second, smaller program has a few more choices. It needs no graphics at all:

```bash
CLIP=1 cargo run --release -p fio-editor --example autocaulk -- in.json out.json
```

| Put before it | What it does |
| :--- | :--- |
| `LAMPS=1` | Same light with less overlap |
| `LAMPS=only` | Same light with less overlap, and hides no faces |
| `CLIP=1` | Adds clip brushes first |
| `CLIP=only` | Adds clip brushes and hides no faces |
| `GIVE_BACK=0` | Leaves faces that have nodraw already as they are |
| `PICTURE=shape.ppm` | Saves the picture of the map's shape |
| `ONLY=1` | Works it out and saves no map. With `PICTURE` it only analyses |
| `AT="0,64,0 200,64,0"` | Says of each place whether it is inside |

It does not find textures with holes by itself, for example a fence. Name them after the two files, or what is behind them may be hidden: `... in.json out.json fence.png`.
