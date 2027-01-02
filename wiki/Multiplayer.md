> Applies to Fio 4.0.

# Multiplayer

Fio's first official extension: five kinds of match on eight arenas, or on maps of your own, with up to 12 bots, with friends, or both. This page has how to play and all the rules, with the numbers.

| | |
| :--- | :--- |
| [Multiplayer Maps](https://github.com/ViciousSquid/Fio/wiki/Multiplayer-Maps) | What each map is like to play, with pictures and tips |
| [Bots](https://github.com/ViciousSquid/Fio/wiki/Bots) | How they think, and what they learn |
| [Networking](https://github.com/ViciousSquid/Fio/wiki/Networking) | Playing with friends, step by step |
| [Split‐Screen](https://github.com/ViciousSquid/Fio/wiki/Split%E2%80%90Screen) | Two at one computer |

## Start

**To play it:** start Fio, then **More options > Start Multiplayer**. It fills the screen, and Fio closes when you leave. Or double-click `packages/Multiplayer.fiopak`, in its folder or in the Asset Browser.

**START**, choose the match, **NEXT**, choose your character, **PLAY**. In a hurry: the **PLAY** under the arena's picture begins at once.

**To play a map of your own:** open it in the editor and press **Play**. That is all, when its name begins with `DM_` (Deathmatch) or `CTF_` (Capture the Flag): the match begins at once, with 7 bots. So it is with the maps that come with Fio. Example: open `DM_Space` and press **Play**. For any other map, or another kind of match, set **Play with** on its [Player Start](https://github.com/ViciousSquid/Fio/wiki/Player-Start#play-with). See [An arena of your own](#an-arena-of-your-own).

**To play with a friend on the same Wi-Fi:** the host presses **START** and puts **GAME** on **LOCAL**; the friend presses **JOIN** and clicks the game under **Games on this network**. Then the host begins a match, with bots if you like. Step by step, over the Internet too, and what to do when it does not show up: [Networking](https://github.com/ViciousSquid/Fio/wiki/Networking#a-match-with-a-friend-on-the-same-wi-fi).

**To play two at one computer:** put **GAME** on **LOCAL** and **PLAYERS HERE** on **2, SPLIT SCREEN**. Or press **F9** in a match. The second player has the arrow keys or a gamepad: [Split‐Screen](https://github.com/ViciousSquid/Fio/wiki/Split%E2%80%90Screen).

## The match page

| Row | What to choose |
| :--- | :--- |
| **GAME** | **Single Player**, **Local** or **Internet** |
| **PLAYERS HERE** | 1, or 2 in split screen. Only with **Local** |
| **ARENA** | A list with a picture of each. Scroll it with the mouse wheel or the arrows beside it. An arena brings the number of bots that suits it; the mode stays as you have it |
| **MODE** | One of the five [below](#how-it-begins-and-ends) |
| **YOUR TEAM** | **Orange** or **Avocado**. Only with teams |
| **FRIENDLY FIRE** | Whether you can hurt your friends. Only with teams |
| **BOTS** | 0 to 12 |
| **BOTS ARE** | **Mixed**: half of them fly. Or all **On foot** |
| **BOT SKILL** | **Easy**, **Normal** or **Hard** |
| **SCORE TO WIN** | How many frags or captures, or no limit |
| **TIME LIMIT** | How long, or no limit |

**SPECTATE** beside **NEXT** shows you the match from the air, without you in it.

## Arenas

| Arena | Made for | Bots | |
| :--- | :--- | :--- | :--- |
| [**DM Space**](https://github.com/ViciousSquid/Fio/wiki/Multiplayer-Maps#dm-space) | Deathmatch | 7 | Two decks of a space station where plants are grown |
| [**DM Overgrown**](https://github.com/ViciousSquid/Fio/wiki/Multiplayer-Maps#dm-overgrown) | Deathmatch | 7 | An old canal works that the plants have taken back |
| [**DM Retro**](https://github.com/ViciousSquid/Fio/wiki/Multiplayer-Maps#dm-retro) | Deathmatch | 7 | An office tower of 1976, two floors |
| [**DM Fan**](https://github.com/ViciousSquid/Fio/wiki/Multiplayer-Maps#dm-fan) | Deathmatch | 7 | A building site over a bottomless pit, before a giant fan |
| [**CTF Hexagon**](https://github.com/ViciousSquid/Fio/wiki/Multiplayer-Maps#ctf-hexagon) | Capture the Flag | 10 | Three routes, most of them through a crystal cave |
| [**CTF Tunnel**](https://github.com/ViciousSquid/Fio/wiki/Multiplayer-Maps#ctf-tunnel) | Capture the Flag | 7 | A boring machine broke into a cave |
| **Crossfire** | Capture the Flag | 5 | Small, a flag at each end |
| **CTF Fortress** | Flying Capture the Flag | 7 | Two nests in orbit round a black hole, a flag in each, and a ring planet that turns between them |

- The number is how many bots suit it.
- **DM Space** and **DM Overgrown** come with Fio as maps: open them in the editor and press **Play**. The others are in the package.
- **Which are in the menu's list?** Only maps whose names begin with `DM_` or `CTF_`, your own too. The deathmatches have all of them, Capture the Flag only those with `CTF_`. So **Crossfire** is not in it: type `map crossfire` in the console during a match.
- **CTF Fortress** is for flyers alone: it is in the list when the **MODE** is Flying Deathmatch or Flying CTF. Its ring turns once in 30 seconds and takes the health, ammo and rocket launcher on it round. What falls out of the bottom of the sky is caught: a flag is home again at once, a body is gone.
- Every other CTF arena can be played in every mode, and every DM arena in those without flags.

## Keys

| Key | Does |
| :--- | :--- |
| **Left click** | Shoots. When you are dead: brings you back |
| **1**, **2**, **3** | Pistol or mouth, shotgun, rocket launcher |
| **Shift** | Walk (you run otherwise) |
| **Space**, **C** | Jump and crouch; up and down for a flyer |
| **Tab** | The scores, while held |
| **R** | Begin the match again |
| **V** | Spectate, and come back |
| **Escape** | Fio's pause menu. Its **Multiplayer** button opens the match's menu: **Add bot** and **Remove bot** at once, **Spectate**, **Settings** with the tabs Video, Sound, Game and Character, a new match, restart, and **Exit** back to the first screen |
| **M** | The match page, to change the match |

Over a network **R** and **M** are the host's, and nobody spectates.

### Spectating

| Key | Does |
| :--- | :--- |
| **Left click**, **right click** | The next player, the one before |
| **Space** | From their eyes to behind them, then to free flight |
| **Space**, **C**, **W** in free flight | Up, down, where you look |

Through somebody's eyes you see the HUD they have. When you die, the camera goes round your killer with your mouse.

## Characters

| | With teams | Colour |
| :--- | :--- | :--- |
| **Marine** | Yes | Yours, or the team's |
| **Brute** | No | As he is |
| **Hazmat** | Yes | Yours, or the team's |
| **Flyer** | Yes | Yours, or the team's |
| **Angel** | Yes | Yours, or the team's |

- The colours are charcoal, white, red, orange, yellow, green, blue and purple. With teams everybody wears their team's.
- The **Flyer** and the **Angel** [fly](#on-foot-or-flying). An Angel is wider and lower than a Flyer, and plays by the same rules. About one in twelve flying bots is an Angel.
- A man is 73 wide and 110 tall, a Flyer 160 by 160: easier to hit, harder to reach.
- Change yours during a match: **Escape > Multiplayer > SETTINGS > Character**.

## The match

| | As it comes | You can choose |
| :--- | :--- | :--- |
| Mode | Deathmatch | Any of the five below |
| Length | 15 minutes | 2, 5, 10, 15 or 30 minutes, or no limit |
| Score to win, Deathmatch and Team Deathmatch | No limit | 5, 10, 15, 30, 50, or no limit |
| Score to win, Capture the Flag | 10 captures | 1, 3, 5, 10, 15, or no limit |
| Bots | 4, or what suits the arena you choose | 0 to 12 |
| Bots are | Mixed: half on foot, half flying | Mixed, or all on foot |
| The announcer counts | 4 seconds | |
| Between two matches | 12 seconds | |

Nothing hurts anybody before a match begins or after it ends.

### How it begins and ends

The announcer counts 3, 2, 1, and nobody can move. A klaxon begins the match, and the music with it. They count the last three seconds of a match as well, and when the time is up there is a buzzer.
The music comes to its end as the match does, whether that is by time or by score.

Each match has a song of its own, picked at random. Its volume is **Music** in Settings. The announcer is a man or a woman, as you choose in
Settings. In a match for teams they also call out the flags, the points and the winner. They say when 10 minutes, 5 minutes and 1 minute are left.

| Mode | Teams | Who plays | A point for |
| :--- | :--- | :--- | :--- |
| **Deathmatch** | No | On foot and flying | Each kill |
| **Team Deathmatch** | Orange and Avocado | On foot and flying | Each kill, for the team |
| **Capture the Flag** | Orange and Avocado | On foot and flying | Each flag brought home |
| **Flying Deathmatch** | No | Only flyers | Each kill |
| **Flying CTF** | Orange and Avocado | Only flyers | Each flag brought home |

## The score

- **Killing an enemy:** 1 up.
- **Killing yourself**, or dying with nobody to blame: 1 down.
- **Killing a friend:** 1 down. Friends cannot hurt each other unless **FRIENDLY FIRE** is on.
- **Level at the end:** it is a draw.

## Health, dying and coming back

- Everybody has **100 health**. Only Sml health takes you over it, up to 120. Then you lose 1 a second until you are back at 100, from 1 second after the last one you took.
- You begin with a **pistol**, or with your **mouth** if you are a flyer. What you had picked up is gone when you die.
- **You come back** when you click, or by yourself after 30 seconds. Until then the camera follows your killer.
- **Bots come back** after 3 seconds.
- Whoever comes back **cannot be hurt for 1.5 seconds**.

## On foot or flying

| | On foot | Flyer or Angel |
| :--- | :--- | :--- |
| Begins with | Pistol | Mouth |
| Moves | Runs, walks with **Shift**, jumps | Flies where it looks, **Space** up, **C** down |
| Bites | **Never** | **By itself**, whoever it touches |
| Can use the shotgun and the rocket launcher | Yes | Yes, and its HUD shows the one it has |

You are a flyer when you choose a flying character, or play one of the two flying modes. Those offer only the Flyer and the Angel to choose from, and every bot flies there too, whatever **Bots are** says. A flyer and an Angel follow the same rules. The mouth can be dodged and the pistol cannot; being in the air makes up for it.

## Weapons

| Weapon | Damage | Between two shots | Ammunition | How it hits |
| :--- | :--- | :--- | :--- | :--- |
| **Pistol** | 17: six shots for somebody with 100 health | As fast as you click | Never runs out | At once |
| **Mouth** (flyers) | 17, as the pistol | As fast as you click | Never runs out | A slow ball, which can be dodged |
| **Shotgun** | 77: 7 pellets of 11 | 0.4 seconds | Shells | At once. The pellets spread, so fewer hit from afar |
| **Rocket launcher** | 50 for the rocket, and up to 100 for the blast | 0.4 seconds | Rockets | A rocket. The blast reaches 300 units, and pushes |
| **Bite** (flyers) | 15 | 1 second | None | By itself, on touching. It works with any weapon in use |

- **Your own blast hurts you** and throws you: that is how to rocket jump.
- **A weapon you take comes to hand at once.** The number keys change it: **1** pistol or mouth, **2** shotgun, **3** rocket launcher.
- **A weapon you have already gives no ammunition.** Take the boxes for that.

## What lies about

| Pickup | Gives | Back after |
| :--- | :--- | :--- |
| **Med health** | 50 health, up to 100. What is too much for you is lost. Left lying while you have 100 or more | 20 seconds |
| **Sml health** | 5 health, up to 120. DM Space has a row of seven, CTF Hexagon has nine | 20 seconds |
| **Shells** | 8 | 20 seconds |
| **Rockets** | 3 | 20 seconds |
| **Shotgun** | The shotgun and 8 shells | 8 seconds |
| **Rocket launcher** | The launcher and 10 rockets | 8 seconds |
| **Haste** | See below | 60 seconds |
| **Rage** | See below | 90 seconds |

CTF Tunnel's two pickups high under the roof take 60 seconds.

There is a number over the place of whatever was taken: the seconds until it is back.

**Whoever takes something can be heard**, up to 768 units away, through walls too. A weapon sounds different from the rest, and so does Haste. Bots listen for it as you can. What comes back is heard as well.

## Haste

- **All the arenas on the [maps page](https://github.com/ViciousSquid/Fio/wiki/Multiplayer-Maps) but DM Fan have one.** It lasts **10 seconds**, and ends when you die.
- **Twice as fast:** running, flying and every attack, the bite too.
- **Everybody can see it:** a trail behind you and the seconds left above your head. Its icon is on your HUD. Those near you hear you take it.

Example: with Haste the shotgun and the rocket launcher take 0.2 seconds from shot to shot, and a flyer bites twice a second.

## Rage

A red power-up that shines red. DM Fan has two of them, DM Space and DM Retro one each. Its place counts down from 90.

- **It lasts 8 seconds**, and ends when you die. You can have it together with Haste.
- **Three times the damage** to others, with every weapon and the bite. Your own rockets hurt you as much as ever.
- **Whoever has it screams the whole time**, glows red and lights up what is near. Embers writhe round the edges of their screen until it is over. The seconds left are above their head in red. Flyers roar like a dragon. Players have different screams.
- **Whoever you give more damage than they have health left is blown to pieces.** No body is left, and the view shakes.

Example: with Rage a pistol shot takes 51, so two of them kill somebody with full health.

## Smoke

Somebody with a [cigarette](https://github.com/ViciousSquid/Fio/wiki/Items#the-cigarette) can make a smoke screen: hold attack, let go, and do it again on the same spot until the cloud is thick. Through thin smoke everybody can see. Through thick smoke nobody can, and the bots cannot either: they lose sight of you and go to look where you were. It clears in about a minute.

**No arena has a cigarette in it yet.** To try it, type `give !player custom1` in the console, and press **4**. Or put one in an arena of your own: a Prop, **Collect as** the item `custom1`.

## Blown to pieces

It happens without Rage too, as in Quake: a hit that leaves somebody at **40 below zero** or lower leaves no body. Example: a rocket's direct hit takes 150, so it blows up even somebody with full health. With **Gore** off there are only bodies.

## The flags

- **Take** the enemy's flag by touching it. Everybody sees it on you. An alarm sounds for everybody when it leaves its own place, not when a dropped one is picked up.
- **Capture:** bring it to your own flag. It counts only while **your own flag is at home**. Everybody hears it and reads who did it, for example "Orange team captured the flag!"
- **Whoever dies drops it.** It falls to the floor, also from the air.
- **Bring your own back** by touching it. Left alone, it goes home after **40 seconds**.

## What else can hurt you

- **Explosive barrels** are always red, and only they are. They burst after 20 damage and do up to 70 to everybody within 300 units. One sets off the next. In Multiplayer's arenas they are back after 30 seconds. DM Overgrown and CTF Hexagon have none.
- **The spikes on CTF Tunnel's roof** do 15.
- **The pit in DM Fan** has no bottom. Whoever falls in is dead.
- **Heavy things** that are thrown at you.

## The bots

Bots play by the same rules: the same health, weapons, damage, bite, pickups and Haste. They see and hear only what is near and not behind a wall. With 20 health or less they get away and look for health. What differs:

| | Easy | Normal | Hard |
| :--- | :--- | :--- | :--- |
| Shots that hit, once they have practised | 80 % | 92 % | 100 % |
| Rocket jumps they take | None | 40 % | 80 % |
| Jumps in a fight | Few | Some | Many |
| Shots a second with the pistol or the mouth | 2 | 4 | 6 |

- **They click as fast as a quick person**, and never quite the same twice. A shotgun or a rocket launcher takes them 0.4 seconds from shot to shot, as it does you.
- **They run as fast as you**, 300 units a second, and do the same damage, whatever their skill.
- **They jump as you do**, just as high, and always on the run: in a fight, now and then on their way, and when they are stuck.
- **They fight on where nobody is near**, on a map with a **BigWorld** entity too, whether you play alone or with others.

More about how they think and learn: [Bots](https://github.com/ViciousSquid/Fio/wiki/Bots).

## An arena of your own

1. **Build it**, and give it a primary Player Start. Save it as `DM_Something` or `CTF_Something`.
2. **Press Play.** The match begins with 7 bots. Everything else here makes it better.
3. **Places to come back at.** Put in as many Player Starts as you like, 8 or more are good. With fewer than 6, the game finds places of its own. For teams set **Team** on them, or use **Multiplayer › Orange spawn** and **Green spawn** in the right-click menu of a 2D view.
4. **Pickups.** Right-click empty space, **Pickup ›**. For the power-ups, a collectible Prop called `Haste` or `Rage`, **Collect as** **Event only**, which comes back after 60 or 90 seconds.
5. **Flags.** Right-click, **Multiplayer › Orange Flag** and **Green Flag**. Without both, the map has no Capture the Flag.
6. **Ways for the bots.** **Tools > Navigation**: one mesh for walkers and one for flyers ([Navigation](https://github.com/ViciousSquid/Fio/wiki/Navigation)). An arena that is open to the sky needs a lid of clip brushes, or the flyers leave. More tips: [Bots](https://github.com/ViciousSquid/Fio/wiki/Bots#to-make-them-good-in-an-arena-of-your-own).
7. **A view for the end.** A [LogicCamera](https://github.com/ViciousSquid/Fio/wiki/Camera) with **Show to spectators** and **Show when it ends** ticked: whoever watches begins there, and it is behind the scores when the match is over.
8. **A picture** for the menu: `maps/DM_Something.png`, 1600 by 900.

- **Play with** on the primary Player Start sets the kind of match and the number of bots. **Play without Multiplayer**, beside **Play** (Shift+F5), plays just the map.
- **Some things only for the flags:** two LogicRelays called `Flags on` and `Flags off`. One of them is set off as each match begins. Example: `Flags on` shows a fence.
- In the menu your map is in the **ARENA** list, when it is in your `maps` folder and its name begins with `DM_` or `CTF_`.
- To roll an arena instead of building one: the **Multiplayer** tab of **Tools > Procedural Map Generator** ([Procedural level generator](https://github.com/ViciousSquid/Fio/wiki/Procedural-level-generator)).
- From the console: `map DM_Something with kit` begins a match on it.

Everything about it, and how to change the game itself: [the Multiplayer example](https://github.com/ViciousSquid/Fio/blob/4.0-RUST-REWRITE/sdk/examples/multiplayer/README.md).

## Change the rules

The menu has the usual ones. The others are in `game/data/match.txt`, in `sdk/examples/multiplayer`:

| Line | As it comes | What it is |
| :--- | :--- | :--- |
| `respawn` | `3` | Seconds until a bot is back |
| `protection` | `1.5` | Seconds nobody can hurt who has just come back |
| `flag_return` | `40` | Seconds until a dropped flag goes home |
| `intermission` | `12` | Seconds between two matches |
| `countdown` | `4` | Seconds the announcer counts before a match. 0: it begins at once |
| `friendly_fire` | `no` | Whether friends can hurt each other |

Example: `respawn 10` gives you a longer rest from each bot you kill.
