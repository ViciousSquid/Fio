> Applies to Fio 3.6.0.0.

# Algebra and Verbs

### A compositional way to build living worlds

Fio approaches gameplay from a different direction: rather than requiring developers to write a conventional gameplay codebase, it provides a vocabulary of world operations that can be connected and composed.

The underlying idea is simple:

**A world is a program, and its objects have verbs.**

## Verbs: what the world can do

In Fio, world objects have capabilities and behaviours. A door can open and close. A mover can move. A trigger can detect an event. A LogicState can store, compare and modify persistent values.

These are the verbs of the world.

An object does not need to understand the entire game to perform its job. A door doesn't need to know what a key is. A trigger doesn't need to understand a puzzle. A state store doesn't need to know what a door represents.

Each primitive has a relatively narrow responsibility.

This separation is deliberate. Fio provides the operations; the designer decides what they mean.

## Algebra: how behaviours combine

Individual verbs become much more powerful when composed.

Consider a simple locked door:

```text
Switch.OnTrigger
    → LogicState.SetValue("unlocked=true")

DoorButton.OnTrigger
    → LogicState.Compare("unlocked==true")

LogicState.OnTrue
    → Door.Open
```

`DoorButton` is a trigger brush whose activation is set to **use**, so it fires `OnTrigger` when the player presses Use at it. A button on a [GUI face](https://github.com/ViciousSquid/Fio/wiki/GUI-Editor) does the same job: its own output (`On<Name>`) goes to `LogicState.Compare`.

There is no dedicated locked-door controller, quest manager or custom gameplay script.

Instead, several independent capabilities have been combined to produce the desired behaviour.

This is the essence of Fio Algebra: constructing more complex behaviour from smaller, independently meaningful operations.

The same approach can express counters, puzzles, timed encounters, environmental interactions and persistent world changes.

For example, a door that opens after five monsters have been defeated:

```text
Monster.OnDeath
    → LogicState.Increment("kills")

LogicState.OnValueChanged
    → LogicState.Compare("kills>=5")

LogicState.OnTrue
    → Door.Open
```

The engine doesn't need to know what a kill counter is. It only needs to provide the operations that make one possible.

## Composition instead of specialisation

Traditional gameplay architectures often introduce increasingly specialised systems: quest managers, objective controllers, puzzle controllers, interaction managers and so on.

Fio favours a different approach.

Rather than adding a new entity for every gameplay requirement, existing primitives are composed through entity I/O.

A trigger, a state store, a relay and a door can produce a complete interaction without any of them becoming a specialised gameplay framework.

This also means that the same primitives can be reused in entirely different contexts.

A LogicState can represent a kill counter, a door lock, a faction reputation value or the state of a destroyed bridge. Its responsibility remains unchanged.

**The game provides the meaning. The world provides the composition.**

## The world is the program

Fio's event-driven model has an important architectural consequence: gameplay logic lives in the world itself.

Connections are authored directly between entities. Events travel through their inputs and outputs. State persists independently of individual interactions.

The resulting network is the program.

There is no separate scripting language, virtual machine or mandatory gameplay compilation stage. Fio provides the primitives and executes their connections directly within the live world.

This is consistent with the wider philosophy of Fio as a world machine: the editor, simulation and renderer operate on the same world rather than requiring a separate compiled representation.

## See also

[Triggers & The I/O Logic System](https://github.com/ViciousSquid/Fio/wiki/Triggers-&-The-I-O-Logic-System) · [LogicState](https://github.com/ViciousSquid/Fio/wiki/LogicState) · [Logic Entities](https://github.com/ViciousSquid/Fio/wiki/Logic-Entities)
