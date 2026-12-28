# Variations

A map can look a little different each time it is played. An object in the map file names a die, and says what is otherwise about it on each side of that die. Fio throws the die as Play starts.

DM_Retro does this. Its bunting hangs in one of three places, the seats change colour, the letters on the terminals change desks, and about one game in six every terminal is green.

It has no panel: write it in the map file, as one more property of the object. To do the same in the editor, and to change things during Play, use a [LogicSwap](https://github.com/ViciousSquid/Fio/wiki/LogicSwap).

### Sides

```json
"variations": {"dice": "Seats", "sides": [
  {"texture": "chair_green.webp"},
  {"texture": "chair_cream.webp"},
  {"texture": "chair_orange.webp"}
]}
```

- Every object that names the same die goes by the same throw. Example: twenty chairs that name `Seats` are all green, all cream or all orange.
- A side holds the properties that change. An empty side, `{}`, leaves the object as you made it.
- `{"hidden": true}` takes the object away for that game. It then costs nothing.
- `{"gui_phosphor": "green"}` changes the colour of the object's terminal screens.
- `{"repaint": {"carpet_orange.webp": "carpet_green.webp"}}` changes a texture on the faces of a brush. Example: an office with orange carpets in one game and green ones in the next.
- The first Player Start holds the sky and the sun, so a die on it can change the time of day.

### Dealing

```json
"variations": {"dice": "Mail", "deal": ["gui_faces"]}
```

The objects that name `Mail` hand these properties round among themselves, like cards. Nothing is lost and nothing is there twice.

An object can have several: put them in a list, `[{...}, {...}]`.

### Good to know

- The editor always shows the map as you made it. Stop puts everything back.
- When you play with friends, everybody sees the same throw: the host's. It stays for as long as the host keeps hosting.
- `--seed 5` on the command line gives the same throw each time, for a picture or a test.
- A package holds the files of every side.
