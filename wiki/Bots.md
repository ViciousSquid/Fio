> Applies to Fio 4.0.

# Bots

How the bots of **Multiplayer** think, and what they learn. A bot is an ordinary [Monster](https://github.com/ViciousSquid/Fio/wiki/Monster) on an ordinary [navigation mesh](https://github.com/ViciousSquid/Fio/wiki/Navigation). The game's own code only tells it where to go. The code is in `sdk/examples/multiplayer/src`, and you may use it in your own game.

## Who does what

| | Does | Where |
| :--- | :--- | :--- |
| **The brain** | Chooses what the bot wants: fight, fetch something, do its job for the flag, look around | `brain.rs` |
| **The lessons** | Keep what was learned while playing, for the next play too | `lessons.rs` |
| **Fio's Monster AI** | Sees, hears, aims, shoots, picks the weapon for each shot, walks | Fio |
| **Fio's navigation** | Finds the way there, by the routes you made or recorded | **Tools > Navigation** |

Example: the brain says "the health in the west". The navigation finds the way round the walls, the Monster AI walks it, and the bot picks up the health by walking over it.

## How a bot decides

Four times a second each bot gives everything it could do a score. It does what has the highest one.

| It could | The score goes up with | and down with |
| :--- | :--- | :--- |
| **Fight** the nearest enemy | a near enemy, good health, a weapon that is good at that distance | being hurt, being outnumbered |
| Fetch **health** | how hurt it is | distance, another bot being nearer, a busy place |
| Fetch **ammo** | how little it has left | distance, another bot being nearer. With only the pistol it hardly matters |
| Fetch a **weapon** | having only the pistol; less so with one better weapon | distance, another bot being nearer |
| Do its **job for the flag** | how close it is to doing it | |
| **Visit a busy place** | how busy it is, how fights went there | distance, being hurt, a bot that is there already |

- **Nothing is a sharp line.** This is fuzzy logic: "hurt" is not yes or no but anything from 0 to 1. So a bot does not turn round at exactly 50 health.
- **It sticks to its choice.** What it is doing already counts for a fifth more, so it does not dither between two things that are worth the same.
- **Carrying the flag** beats everything else.

### The jobs in Capture the Flag

| Job | When |
| :--- | :--- |
| Take | The enemy's flag is at home, or lies somewhere |
| Carry | It has the flag: home with it |
| Guard | It is one of the team's guards (every third bot), or a friend carries the flag |
| Recover | Its own flag lies somewhere |
| Chase | An enemy has its flag, and it is a guard |
| Break | Both flags are carried. Nobody can win until one of the two falls, so the whole team goes after the thief |

### Skill

| | Easy | Normal | Hard |
| :--- | :--- | :--- | :--- |
| Its shots do | 60 % | 100 % | 140 % |
| Begins to mind being hurt at | 80 health | 65 health | 45 health |

Hard bots are also the ones that go to the busiest places. Skill does not change what they see or how much they learn.

## What they know from the start

These are rules, not learned:

- **The pistol** (`gun1`) never runs out, but is weak.
- **The shotgun** (`gun2`) is best from near. Its pellets spread, so from afar it is a waste.
- **The rocket launcher** (`gun3`) is the strongest from a distance. They never fire it from so near that the blast would hurt them.
- What health, ammo and weapons are for.
- The rules of the mode, and which side they are on.

## What they learn from playing

They begin knowing nothing about an arena. Everything here is counted while they play:

| | How it is learned | What it changes |
| :--- | :--- | :--- |
| **Where it is busy** | Fio counts each trip along each link of the navigation, by bots and players alike. This is the **Heat map** | A bot that sees nobody goes to a busy place |
| **Where fights go well** | Each kill and each death is noted at the busy place it was near | Places that were won at are gone to more often |
| **Where the pickups are** | A bot has to come within 800 units of one and see it | Only then is it something to fetch |

- **Busy is not best.** Heat is one of several things in a score. A hurt bot keeps away from busy places.
- **They keep trying.** A place where they lost once is not given up. Each place gets a chance by its record: one with 8 wins and no losses gets a good chance nearly every time, one that was hardly tried gets anything from bad to good. This is called Thompson sampling.
- **What one learns, all know.** No bot gains on another.
- **Learning does not make them aim better.** It is about the arena, not about shooting.

It is counting, not a neural network. So you can read what they know, it is the same on every computer, and it costs next to nothing.

### They remember

What they learned is kept when you leave, for each arena, so they know it better the longer it is played. It is in Fio's saves, in `game-Multiplayer-...-memory.json`. To have them forget, delete that file. Loading an older saved game takes nothing away.

## To make them good in an arena of your own

1. Make a navigation mesh for **People** and tick **Heat map**. [Navigation](https://github.com/ViciousSquid/Fio/wiki/Navigation)
2. Walk the routes you want them to use and record them, or let Fio suggest some. Bots use what you recorded.
3. Put the pickups where somebody passes. One that no bot ever sees is never fetched.
4. Play. The busy links turn yellow, then red.

## What they cannot do yet

- Keep the distance that suits their weapon. A Monster closes in on its enemy.
- Find ways over a floor that a [gravity volume](https://github.com/ViciousSquid/Fio/wiki/Gravity-Volumes) turns over: navigation is not used there.
- Fly.
