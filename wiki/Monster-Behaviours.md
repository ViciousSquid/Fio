> New in Fio 4.0.

# Monster Behaviours

Five settings that make a [Monster](https://github.com/ViciousSquid/Fio/wiki/Monster) less of a machine. They are in its properties, tab **AI**, under **Behaviours**.

All of them are **off** to begin with: a monster without them plays as it always has. Any of them works alone, and they go well together.

| Setting | Property | What it does |
| :--- | :--- | :--- |
| **Fooled by the dark** | `fooled_by_dark` | It sees somebody in the dark only from near by. Players can hide in shadows |
| **Remembers** | `remembers` | It cannot see through walls. It knows where it last saw or heard its enemy, and looks there |
| **Flees when weak** | `flees` | With a third of its health left it runs, and comes back later |
| **Hunts** | `hunts` | Its enemy is not where it looked: it searches the places they may have gone to |
| **Skill** | `ai_skill` | 0 easy to 100 hard: how soon it shoots, how often it hits, how fast it turns |

**Quick start:** a guard you can sneak past. Tick **Fooled by the dark**, **Remembers** and **Hunts**, set **Skill** to 60, and leave one corner of the room without a lamp.

## Fooled by the dark

- In good light it sees as far as ever: 1024 units. In full darkness only about 200 units.
- Within 96 units it notices you however dark it is.
- **Lamps, light volumes, fires and the sun or moon count**, and walls stop their light. A lamp that is switched off or shot out leaves the place dark. Example: wire a button to a Light's `TurnOff`, and the room is safe to cross.
- **A shot gives you away.** For half a second whoever fires is seen as in daylight.
- Noise is heard in the dark as well.
- What counts is the light where the one who hides stands, not where the monster stands.

Not counted: light that bounces off walls, glowing brushes, the light of a panorama, and **Ambient strength**.

To see how light it is somewhere, ask a [LogicState](https://github.com/ViciousSquid/Fio/wiki/LogicState#live-values) for `light`: 0 is dark, 1 is well lit.

## Remembers

Without it a monster knows where its enemy is as long as they are within 1024 units, walls or not. With it:

- It must see or hear them.
- The moment they are behind a wall it no longer knows where they go. It goes to where they were last, or a little further along the way they went.
- After 10 seconds that is forgotten.
- It remembers other monsters it fights in the same way.

## Flees when weak

- It runs with a third of the health it began with, or less.
- With **Collects health** on, it runs to health it can reach. Without, or when there is none, it runs to a place where its enemy cannot see it, also round a corner.
- It runs for 8 seconds at the most, rests for 3, and fights on. It does not run again for 20 seconds.

## Hunts

- It begins when nobody is where it looked.
- It goes to up to 6 places near there, the likeliest first: ways out, and corners it could not see into.
- After half a minute it gives up and goes back to what it did before.
- With a [navigation mesh](https://github.com/ViciousSquid/Fio/wiki/Navigation) it searches other rooms too. Without one it goes only where it can walk in a straight line.

## Skill

| Skill | Before it shoots | It hits with | It turns, in a second |
| :--- | :--- | :--- | :--- |
| **0** | 0.9 seconds | 1 shot in 3 | a quarter of a circle |
| **50** | 0.45 seconds | 2 shots in 3 | a little more than one circle |
| **100** | at once | every shot aimed right | at once |

100 is how monsters have always been.

## Changing them while you play

They are ordinary properties, so wires and the console can set them. Example, after an alarm: `each monster setprop hunts true`.

## Bots

[Multiplayer's bots](https://github.com/ViciousSquid/Fio/wiki/Bots) are fooled by the dark in the same way. They have a memory, a skill and a will to flee and to search in their own code, and leave the other four settings off: two minds in one body would pull it two ways.

## What it costs

A monster with everything off costs nothing extra. 50 monsters in a hall with 40 lamps took 0.03 ms for each step of their thinking with everything off, and 0.06 ms with everything on (30 steps a second, on a Mac).
