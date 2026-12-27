> Applies to Fio 4.0.

# Autocaulk

**Tools > Autocaulk...** finds every face nobody can ever see and stops drawing it. A map then draws faster and looks the same.

Example: a room is made of six slabs, with 36 faces. A player in it sees six of them. The other 30 look out into the void around the map or lie against another slab. Autocaulk gives those 30 `tools/nodraw.jpg`.

## Using it

1. Open **Tools > Autocaulk...** To work on a few brushes only, select them first.
2. The window has an empty place in the proportions of your map. Press **Analyse map**.
3. The shape of the map grows there while Fio works it out: **green** is the inside, **orange** is everything else, the void and the walls alike, with a black line between them. You see the map from above. A map much higher than wide, for example a tower, is seen from the side.
4. Fio says what it found: how many faces look out into the void, how many are covered by other brushes, and how many have nodraw or caulk already. Nothing in the map is changed yet. Look at the picture: if a room is orange, press **Cancel**.
5. Press **Apply nodraw**.
6. Fio then checks its own work. It looks for the hidden faces from thousands of places all over the inside. A face that can be seen gets its texture back.

All of it is one undo step. **Undo** in the window and Ctrl+Z take it back.

## How it tells inside from outside

Autocaulk does not learn by itself from the maps you run it on. It follows fixed rules, and each rule was added because a map came out wrong without it. Each has a small test map in Fio's own tests, which are run again whenever Autocaulk is changed.

- **The inside begins with the players.** It spreads out from the Player Starts, both ends of every portal, the cameras and the navigation nodes. Other things, for example a lamp, count too, unless they stand out in the void. With nobody in the map, its rooms are inside.
- **The outside begins where a big ball gets to.** Fio rolls a ball about 220 units wide round the map. It does not fit through a gap or a missing brush, so a room with a hole is still a room. The map does not have to be closed.
- **The two meet where it is narrowest.** Example: a ceiling lies 10 units too high. The inside ends in that slit.
- **Clip is no wall.** Neither are glass, water, fog, a texture with holes (a fence), doors, movers, physics brushes, hidden brushes, and brushes a wire or a VisGroup can hide. You see past them, or they go away. They keep their own faces.
- **Wherever a player can stand is inside.**
- **A place is green when anything over or under it is inside.** Rooms above each other do not hide each other in the picture.
- **What is seen through a gap stays drawn.**
- **A yard without a roof is inside.** There a face to the void goes only if all of the inside is behind it.

Where Fio is not sure, a face stays as it is.

## Light and shadows

Nothing changes. A brush casts the shadow of its whole shape, whatever textures its faces have.

If you turn on the console option `radiosity`, a nodraw face reflects no light. It is off by default.

## Good to know

- Faces with a tool texture (nodraw, clip, caulk and the others) are left as they are. If one of them can be seen, the window says how many there are and where one is.
- Run it when the map is finished. If you move a wall afterwards, a hidden face may come into view: in the editor it shows the nodraw picture, in Play it is missing. Give it a texture again.
- Without the window: `fio-app --autocaulk in.json out.json` does the same to a map file and prints what it did. It also tells you whether the map is closed, and where a gap is.
