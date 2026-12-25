# fio-dice

Random numbers, probability and dice. The engine, the logic of a map and a game's own code all draw from here.

One seed is chosen as Play starts, and everything random in it follows from that seed. The dice are those of Miniwind's
diceroll API, by the same author. A map uses all this with a LogicDice (`fio-logic/src/dice.rs`).

## Modules in `src/`

- `random.rs`: random numbers from a seed, and who chooses the seed.
- `probability.rs`: chances put together, how often in so many tries, and the averages and odds of dice.
- `lib.rs`: dice expressions such as `2d6+3`, rolls against a target, advantage and disadvantage, checks of a chance on a d20,
  and the last fifty rolls.
