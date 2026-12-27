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

## The two ticks

- **Give inside faces a texture back** (on). A face that has nodraw already but looks at the inside gets the texture most of its brush has. Example: a floor somebody hid by mistake. A brush with nodraw all over stays as it is, and so does a face that looks out into the void.
- **Add collision clip brushes** (off). Small brushes that stand close together get one plain clip brush over them and no longer have a collision of their own. Example: five pipes along a wall become one box to walk into. The clip brushes are drawn in see-through blue over the shape, one by one, before you apply anything.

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
- Without the window: `fio-app --autocaulk in.json out.json` does the same to a map file and prints what it did. Add `--clip` for the clip brushes. It also tells you whether the map is closed, and where a gap is.
