> Applies to Fio 4.0.

# Bots

How the bots of **Multiplayer** think, and what they learn. A bot is an ordinary [Monster](https://github.com/ViciousSquid/Fio/wiki/Monster) on an ordinary [navigation mesh](https://github.com/ViciousSquid/Fio/wiki/Navigation). The game's own code only tells it where to go. The code is in `sdk/examples/multiplayer/src`, and you may use it in your own game.

**To see what they have learned:** type `botbrains` in the console ([below](#look-inside-bot-brains)). **To see what they are doing now:** **Debug > Bot Debug** ([below](#bot-debug)).

## Who does what

| | Does | Where |
| :--- | :--- | :--- |
| **The mind** | Keeps what this one bot knows: who it saw where, which pickups it has found, how good it is | `mind.rs` |
| **The brain** | Chooses what the bot wants: fight, fetch something, do its job for the flag, look round | `brain.rs` |
| **The lessons** | Keep what was learned for the next play | `lessons.rs` |
| **Fio's Monster AI** | Aims, shoots, picks the weapon for each shot, walks | Fio |
| **Fio's navigation** | Finds the way there, by the routes you made or recorded | **Tools > Navigation** |

Example: the brain says "the health in the west". The navigation finds the way round the walls, the Monster AI walks it, and the bot picks up the health by walking over it.

## What a bot can know

Only what it could see or hear itself. It is never told where you are.

| It notices | When |
| :--- | :--- |
| **Somebody it sees** | Within 1024 units, with no wall between, and no more than 60 degrees to either side of where it looks. In the dark only from nearer: in full darkness about 200 units |
| **Somebody walking near** | Within 250 units, on any side, with no wall between |
| **A shot** | Within 1024 units, on any side, with no wall between |
| **Somebody who collects something** | Within 768 units, on any side, through walls too. You hear it as far |
| **Who shot it** | Always: it was hit |
| **A pickup, or that one is gone** | Within 800 units and in sight |
| **A flag, or who has it** | One of its team sees it. That one tells the rest |

- **You can hide in shadows.** What counts is the light where you are, and a shot gives you away for a moment. Your own monsters can do the same: [Monster Behaviours](https://github.com/ViciousSquid/Fio/wiki/Monster-Behaviours).
- **You can hide behind smoke.** Thin smoke they see through, thick smoke they do not: they go and look where they saw you last. No arena has the [cigarette](https://github.com/ViciousSquid/Fio/wiki/Items#the-cigarette) that makes it yet.
- **Walls stop the sound of steps and shots.** A fight behind a wall is not heard.
- **It remembers where it last saw you**, for 10 seconds, and goes there to look. If you have left, it has lost you.
- **It does not know what you took.** Farther off than it can hear you take it, it finds the place empty, or sees you take it.

### What a team shares

Each arena has two [LogicStates](https://github.com/ViciousSquid/Fio/wiki/LogicState), `Red knows` (for Orange) and `Blue knows` (for Avocado). What one bot sees of the flags it writes there, with the place and the time, and its team reads it. Your own wires can read or write them too.

## How a bot decides

Four times a second, in two steps.

### 1. A small decision tree

Things there is nothing to weigh about. The first that is true is done:

1. It has their flag: **home with it**.
2. It is within 150 units of a flag it is after: **take it**, whoever is about.
3. Both flags are away and no enemy is near: **after the thief**.
4. It is hurt, would probably lose this fight, and knows where health is: **get out and fetch it**.

**Would it lose?** It works out the chance as with [dice](https://github.com/ViciousSquid/Fio/wiki/LogicDice): how many of its shots it takes to kill, how many it can take itself, how often each side hits, and how many are on each side. Example, for a practised bot against one enemy: with a shotgun, near, and full health, 8 in 10. With a pistol and 20 health, 1 in 10.

### 2. The rest is weighed

Everything else gets a score. It does what has the highest one.

| It could | The score goes up with | and down with |
| :--- | :--- | :--- |
| **Fight** | a near enemy, a good chance to win, a grudge | being hurt, a bad chance |
| **Look where an enemy was** | how near that is, a grudge | being hurt |
| Fetch **health** | how hurt it is | distance, somebody nearer to it, a busy place |
| Take **Sml health** | being near it, also when whole | being over 100, distance. When really hurt it goes for Med health |
| Fetch **ammo** | how little it has left | distance, somebody nearer to it |
| Fetch a **weapon** | having only the pistol | distance, somebody nearer to it |
| Fetch **Haste** | always worth a lot | having it, distance, somebody nearer to it |
| Fetch **Rage** | always worth a lot | having it, distance, somebody nearer to it |
| Do its **job for the flag** | how close it is to doing it | |
| **Visit a busy place** | how busy it is, how its fights went there | distance, being hurt, a bot that is there already |

- **Nothing here is a sharp line.** This is fuzzy logic: "hurt" is not yes or no but anything from 0 to 1. So a bot does not turn round at exactly 50 health.
- **It sticks to its choice.** What it is doing already counts for almost a third more, so it does not dither.
- **With nothing to go by** it looks round: to a place it has not been to for a while.

### The jobs in Capture the Flag

| Job | When |
| :--- | :--- |
| Take | The enemy's flag is at home, or lies somewhere |
| Carry | It has the flag: home with it |
| Guard | It is one of the team's guards (every third bot), or a friend carries the flag. A guard goes to and fro between its flag and the places near it, with a look round of a second or two at each |
| Recover | Its own flag lies somewhere |
| Chase | An enemy has its flag, and it is a guard |
| Break | Both flags are carried. Nobody can win until one of the two falls, so the whole team goes after the thief |

### It does not stand about

The match goes on without you. While you are dead, the bots fight, fetch and guard as ever, and your camera follows the one that killed you. A bot stands still only for a moment: to look round at the end of its way, or to wait for a lift, a door or a pickup that is nearly back.

### It jumps

As high as you, and always on the run: in a fight, to be harder to hit; now and then on its way; and to get free when it is stuck. It looks first, so it does not jump under a low ceiling or off into a pit. The better the bot, the more it jumps in a fight. It is the Monster setting **Jumps** ([Monster Behaviours](https://github.com/ViciousSquid/Fio/wiki/Monster-Behaviours)), and your own monsters can have it.

**Rocket jumps:** a normal bot takes 4 of 10 chances to jump up to a ledge with a rocket at its feet, a hard one 8 of 10, an easy one none.

### It does not walk on rails

The navigation's route is something to stay near. Now and then a bot goes a stretch of its own, and comes back to the route when it is lost or stuck. A bot that is new to an arena wanders more. With the flag it keeps to the route. This is the Monster setting **Strays from its route**.

## Haste

The power-up with the winged foot. Who has it walks, flies and shoots twice as fast for 10 seconds. The bots know that:

- **They want it** more than a weapon or a scratch mended.
- **They make use of it.** A bot that has it goes for fights and flags it would leave alone otherwise, because it will not last.
- **They reckon with it.** In working out who would win, one with Haste counts as shooting twice for each shot of the other. So a bot that is hurt gets out of the way of an enemy who has it.
- **They learn when it is back.** Its place counts down for all to see. A bot that has looked at the number sets out so as to be there when it comes, and defends itself while it waits. One that has not seen it does not know.

## Rage

The red power-up: three times the damage for 8 seconds. Bots want it as much as Haste and make use of it in the same way. In working out who would win they count each hit of whoever has it three times. So a bot keeps away from somebody who screams, unless it is sure of itself.

## The weapons

These are rules, not learned:

- **The pistol** (`gun1`) never runs out, but is weak.
- **The shotgun** (`gun2`) is best from near. Its pellets spread, so from afar it is a waste.
- **The rocket launcher** (`gun3`) is the strongest, but slow: seen coming, about half are dodged.

With a rocket launcher they are careful. A bot shoots with something else when

- the enemy is so near that the blast would hurt it too,
- a friend is where the rocket would burst,
- somebody of its side is about to walk into its way.

### In the flying modes

Everybody is a flying monster and begins with only the mouth. The bots think as they do on foot, with these differences:

- **The mouth is their pistol.** It does as much, shoots as fast and never runs out. Its ball is slow, so from afar it is easier to dodge.
- **They aim ahead** of who moves, the better bots more exactly. This is the Monster setting **Aims ahead**.
- **They learn how often they hit** from up close, near, the middle and far, and reckon with that when they think about who would win.
- **They learn how far to stay.** With only its mouth a flyer fights for 6 seconds from one of four distances: up close, or spitting from near (180 units), the middle (300) or far (450). Then it remembers whether it did more harm than it took, and next time prefers what went well. Against flyers and against those on foot it learns this apart. The Monster setting is **Keeps off**.
- **They bite** whom they touch, by themselves, and go on spitting: 15 damage, once a second. It draws blood.
- **They use the air.** They go by the arena's navigation mesh for flyers, look for enemies at different heights, and come down for weapons and health.
- **They do not get stuck in the floor.** They come back at a flyer's height above it. One that a fight has pressed into a crate or a ledge rises out of it.
- **They know the busy ways in the air**, apart from those on the ground.

## What they learn from playing

Each has knowledge of its own: what one learns, the others do not know. They come with an hour or so of practice, from matches they played against each other before Fio was shipped. From then on they learn from playing with you. (`practised no` in the game's `match.txt` has them begin knowing nothing.)

It is kept as **items in the bot's inventory**. So your wires can use it as they use any item: `CheckItem` asks for it, `GiveItem` teaches it, `TakeItem` makes the bot forget.

| Item | How many | What it changes |
| :--- | :--- | :--- |
| `experience` | Minutes played, in any arena | It aims better and reacts faster |
| `visited DM_Retro` | Matches begun in that arena | It knows its way: less lost |
| `knowledge DM_Retro` | Minutes played there | The same |
| `knows Health West` | How often it came across that pickup | It can go and fetch it. From 3 on it knows when it will be back. It does not wait beside health that was taken: it goes on, and comes back when that is there again |
| `won near ...`, `lost near ...` | How its fights went at that place | It goes more to places where it wins |
| `hit from ...`, `missed from ...` | What came of a flyer's spit. Example: `hit from far` | How good it thinks its chances in a fight are |
| `did well ...`, `did badly ...` | How a flyer's ways of fighting went. Example: `did well spitting from far at walkers` | It fights that way more, or less |
| `aggro Viper` | How often Viper killed it, less how often it paid them back | It goes for Viper rather than others |

Example: `Door.CheckItem` with `knows Rocket Launcher` opens only for a bot that has found it.

### Practice makes them better

As with a player: quickly at first, then ever more slowly.

| Played | Hits (of what its skill allows) | From seeing you to a shot that hits |
| :--- | :--- | :--- |
| Never | 60 % | 1.1 seconds |
| 1 hour | 80 % | 0.6 seconds |
| 10 hours | 96 % | 0.3 seconds |
| 100 hours | nearly 100 % | 0.25 seconds |

An arena it has never seen holds back even a good one: it reacts a fifth of a second later and strays more, until it knows the place.

### Busy places

Fio counts each trip along each link of the navigation, by bots and players alike. This is the **Heat map**. A bot that sees nobody may go where it is busy.

- **Busy is not best.** Heat is one of several things in a score. A hurt bot keeps away from busy places.
- **They keep trying.** A place where it lost once is not given up. Each place gets a chance by its record: one with 8 wins and no losses gets a good chance nearly every time, one that was hardly tried gets anything from bad to good. This is called Thompson sampling.

### Grudges and revenge

- **Who kills a bot gets one `aggro`** with it, up to 20. Killing them takes one away. It is carried over to the next match, and the next day.
- **Revenge.** You take the health it was running to, or kill it when it was nearly there. Then it rolls a die, and if it succeeds it goes for you above all, for 20 seconds. The console shows the roll: `Diceroll: Rook wants revenge on You: 14 (need 9+): SUCCESS`. The nearer it was and the more it needed it, the likelier.
- It has to have seen who took it.

### Skill

**BOT SKILL** in the menu:

| | The bots |
| :--- | :--- |
| **Easy** | All of them are the Easy of the table below, and have a handicap besides: they shoot only 7 times where others shoot 10 |
| **Normal** (the start) | Each has its own, from the map: some easy, some normal, some hard |
| **Hard** | All of them are hard |

A bot's skill is the most it can get to; practice brings it there. It changes how well a bot plays, never what it is: each does the same damage as you with the same weapon, and runs as fast as you.

| | Easy | Normal | Hard |
| :--- | :--- | :--- | :--- |
| Hits at most | 80 % | 92 % | 100 % |
| Seconds from shot to shot, pistol or mouth | 0.3 | 0.2 | 0.15 |
| Begins to mind being hurt at | 83 health | 68 health | 48 health |

From shot to shot it takes up to a third longer than that, as nobody clicks like a clock, and never less than its weapon needs. It is the Monster's **Shoots every**, which your own monsters have too.

Hard bots also take fights with worse chances, and go to the busiest places.

### How its numbers were found

What a bot weighs with is a table of 30 numbers, `game/data/brain.txt`: what a fight is worth, how far is too far for a health pack, and so on. They were set by hand first and then **trained**: bots with slightly different numbers played matches against each other, and the numbers moved towards the winners'. That was done before Fio was shipped, and is the same for every bot. What each bot learns while you play is the table above.

You can change the numbers with a text editor, or train your own: see the README in `sdk/examples/multiplayer`.

It is counting, not a neural network. So you can read what they know, it is the same on every computer, and it costs next to nothing.

## Look inside: Bot Brains

Type `botbrains` in the console. The window shows what they have learned, in Play or not.

- **On the left** choose **Everyone** or one bot.
- **What they know** has its experience, the pickups it has found, where it won and lost, whom it has it in for, and a map of the arena from above. A ring is a pickup it has not found yet.
- **JSON** has the same as text. **Copy JSON** and **Save JSON...** take it out of Fio.

It shows any game whose memory has this form:

```json
{
  "about": { "experience": "Minutes played, in any arena" },
  "minds": {
    "Rook": {
      "experience": 42,
      "aggro": { "Viper": 3 },
      "maps": {
        "DM_Retro": {
          "visited": 4,
          "knowledge": 38,
          "knows": { "Rocket Launcher": 12 },
          "won near": { "Rocket Launcher": 5 },
          "lost near": { "Health East": 2 }
        }
      }
    }
  }
}
```

`about` is what each number is called and means. A game's code hands this to Fio with `remember` (see `sdk/README.md`).

## Bot Debug

**Debug > Bot Debug**, or `botdebug` in the console, opens a window beside the 3D view that watches every bot while you play: what it has decided, whom it is after, its health, its route and its weapon. Click one for all there is to know about it. **Recent decision changes** lists its last forty.

**F7** in Play opens Monster Debug, the same for what Fio's Monster AI does: aims, sees, walks. Its **Sight lines** are drawn in the view.

## Where their memory is kept, and how to have them forget

What they have learned is in Fio's folder `persistence`, where [LogicStates that are persistent](https://github.com/ViciousSquid/Fio/wiki/LogicState) are kept too: in `game-Multiplayer-...`, the file `b0750000-0000-4000-8000-000000000001.json`. To have them forget everything, delete that file while the game is not being played. What an earlier Fio kept in the saves moves there by itself. Loading an older saved game takes nothing away.

The file stays small. It holds totals, not a list of what happened, so a thousand hours of play take no more room than a day. A bot remembers grudges against 16 names at most, and the bots' part of the file is never longer than 128 KB: past that (some twenty arenas) they forget the arena they have played least.

## To make them good in an arena of your own

1. Make a navigation mesh for **Walkers** and tick **Heat map**. [Navigation](https://github.com/ViciousSquid/Fio/wiki/Navigation)
2. Walk the routes you want them to use and record them, or let Fio suggest some. Bots use what you recorded.
3. Put the pickups where somebody passes, and give each a name. One that no bot ever sees is never fetched.
4. For the flags, add two LogicStates called `Red knows` and `Blue knows`: Orange and Avocado, by the names they have in maps.
5. For what should be there in some matches only, such as a fence for the flags, add two LogicRelays called `Flags on` and `Flags off`. One of them is triggered as each match begins. Example: `Flags on` shows the fence, `Flags off` hides it.
6. Play. The busy links turn yellow, then red.

**Lifts** need nothing special: bots press the buttons as you do. **Gravity volumes** need nodes for each way they pull: a scout makes them.

**For the flying modes** make a second mesh, for **Flyers**. A scout for it uses the height of the arena. Over an arena that is open to the sky put a brush with the clip texture on every face, or they fly out over the walls.

## What they cannot do yet

- Keep the distance that suits their weapon. A Monster closes in on its enemy.
