# fio-logic

What makes a map react: connections from one object's outputs to another's inputs, relays, gates, timers, counters,
triggers and stored values. It knows objects only through an interface that the simulation implements.

## Modules in `src/`

- `commands.rs`: which console commands a map or a game's code may run.
- `connection.rs`: one connection: from which output, to which object and input, with what delay.
- `due.rs`: a list of what is waiting and when its time comes, so that a tick looks only at what is due.
- `groups.rs`: connections that aim at a whole group.
- `handlers.rs`: what each input does, for each type of object.
- `index.rs`: who aims at whom, and which connections are broken.
- `lib.rs`: lists the modules.
- `manager.rs`: fires outputs, finds their targets and delivers the inputs, now or later.
- `pystr.rs`: how text is read as a number and a value written as text.
- `registry.rs`: which inputs and outputs each type of object offers.
- `store.rs`: LogicState, a store of values; objects that name the same store share it.
- `timing.rs`: timers, and lights fading in and out.
- `trigger_table.rs`: what each trigger asks, laid out in rows so that the regular check need not read every record.
- `triggers.rs`: who is in a trigger, and when it fires.
- `values.rs`: the types of stored value, with their comparison and arithmetic.
