"""Runtime change notification for every table that copies the scene.

The rule, for anything that holds entity state in rows of its own -- the
render projections below, and the physics engine's bodies: **a table hears of
a change through this journal and nowhere else.** It never re-reads an
entity to find out whether something changed. So whoever changes a value a
table is resolved from says so, here; a value written without saying so is
not seen by any of them. For ``hidden`` and ``disabled`` the one way to write
is :func:`engine.spatial.set_live_flag` (or ``set_authored_flag``), which
does both, and ``tests/regression/test_flags_are_journalled.py`` holds the
engine, the editor and the shipped plugins to it.


The render tables (:class:`engine.render_table.RenderTable`,
:class:`engine.entity_table.EntityTable`) are a numeric copy of the scene.
Copying is only cheap if it happens when something changes, not every frame
for everything that *might* have: a frame that re-reads every entity's
position, sprite state and light settings to find the handful that moved
spends almost all of its time confirming that nothing happened.

So the objects say when they change. There are two kinds of change:

* :data:`MOVED` -- only the transform. ``Thing.pos`` records this itself on
  assignment (see :class:`TrackedPosition`), so the AI, physics, movers and
  plugins that move entities by assigning ``pos`` need do nothing more.
* :data:`STATE` -- anything else a row is resolved from: a property the
  renderer reads (``hidden``, ``dead``, a light's ``state``, a brush's tint),
  runtime render state (a carried prop's yaw, a respawn fade, an effect
  being triggered), or gameplay state another table keeps -- ``disabled``
  and the simulation tier, which the physics engine's rows are resolved
  from. Whoever writes such a value calls :func:`touch`.
* :data:`VISIBILITY` -- only the live ``hidden`` flag, written by a streaming
  layer that parks the object; ``touch(obj, VISIBILITY)``.
* :data:`FACING` -- only the entity's heading (``properties['angle']``);
  ``touch(obj, FACING)``.
* :data:`TURNED` -- only a model's turn (``properties['rotation']``), with
  the new angles as a payload as :data:`MOVED` carries its position:
  :func:`set_turns`. What the physics engine writes for a body that turned.

Editor transactions still go through
:meth:`editor.editor_state.EditorState.mark_world_changed`; this journal is
for what changes while the world is running, where there is no undo
checkpoint to hang a notification on.

Each table subscribes itself when built and :meth:`ChangeJournal.drain`\\ s its
own pending set once per frame, so the two double-buffered tables each see every
change, whichever of them the next frame is built in. A subscriber that stops
draining (a table no frame uses any more) is capped at
:data:`PENDING_LIMIT` entries and then told to refresh everything, so it
cannot grow without bound.
"""

from __future__ import annotations

import contextlib
import threading
import weakref
import numpy as np

#: The object's transform changed.
MOVED = 1
#: Something other than the transform that a row is resolved from changed.
STATE = 2
#: Only the live ``hidden`` flag changed -- a streaming layer parking or
#: unparking the object, which leaves everything *authored* about it alone.
#: Tables re-read that one warm value instead of re-resolving the row: a Big
#: World cell crossing parks thousands of rows at once, and resolving each
#: row's textures, class and materials again cost ~180 ms per 10 000 rows, per
#: render buffer.
VISIBILITY = 4
#: Only the entity's heading (``properties['angle']``) changed: a monster
#: turning to face where it walks or shoots, which most do most ticks. A
#: table re-reads that one value instead of re-resolving the row -- which
#: rebuilt the monster's sprite recipes, nine strings each, for a turn that
#: changes none of them -- and the physics engine, which resolves nothing
#: from a heading, is not told at all.
FACING = 8
#: Only a model's turn (``properties['rotation']``) changed: a physics body
#: tumbling, every step it moves. Written with its angles (:func:`set_turns`),
#: so a table builds the model's matrix from them as a table, without the
#: entity -- where a full re-resolve re-read every column of the row, and
#: the physics engine, which hears of the turn from itself, is not told.
TURNED = 16

#: Pending entries a subscriber may accumulate before it is told to refresh
#: every row instead. This only bounds the memory of a subscriber that stopped
#: draining: a pending set holds at most one entry per distinct object, and
#: refreshing every row costs far more than applying even a large precise set
#: (at 10 000 moving monsters, 120 ms a frame against 7 ms). A low limit made
#: a large battle -- or a slow paint holding one buffer's table undrained for
#: several logic frames -- fall off that cliff every frame.
PENDING_LIMIT = 1 << 17


class _Overflow:
    """Returned by :meth:`ChangeJournal.drain` when the precise set was lost."""

    __slots__ = ()

    def __repr__(self):
        return 'OVERFLOW'


#: Drain result meaning "refresh every row"; see :data:`PENDING_LIMIT`.
OVERFLOW = _Overflow()


class _Sink:
    """One subscriber's pending changes, held apart from the subscriber.

    ``record`` walks a plain tuple of these rather than a
    ``WeakKeyDictionary``: iterating the weak mapping costs an iteration
    guard and a removal commit per call, and ``record`` is called for every
    relay an I/O chain fires -- 24,000 times in one tick when 1000 monsters
    shoot at once, 0.35 s of it in the mapping. The subscriber is still held
    weakly: when it is collected, its finaliser marks the sink dead and the
    next subscribe or drain drops it.
    """

    __slots__ = ('pending', 'pending_positions', 'drained_positions',
                 'pending_turns', 'drained_turns',
                 'watch_flags', 'alive', 'journal', '__weakref__')

    def __init__(self, watch_flags=None):
        self.pending = {}
        self.pending_positions = {}
        self.drained_positions = {}
        self.pending_turns = {}
        self.drained_turns = {}
        # Optional subscriber-side filter; the common unfiltered path keeps
        # existing table semantics unchanged.
        self.watch_flags = watch_flags
        self.alive = True
        #: The journal to tell when this sink dies (set when it is added).
        self.journal = None

    def _die(self):
        # Runs from the garbage collector, possibly inside ``record`` on this
        # very thread, so it must not take the journal lock: one attribute
        # store, and the sink is skipped from then on.
        self.alive = False
        # One more attribute store (still no lock): the journal walks its
        # sinks for dead ones only after one has died, not on every drain.
        journal = self.journal
        if journal is not None:
            journal._sink_died = True
        # A collected subscriber cannot consume these again. The walk list is
        # pruned on a later drain/subscribe, which may never happen after Stop;
        # do not retain its pending ids or dense position views until then.
        self.pending = {}
        self.pending_positions = {}
        self.drained_positions = {}
        self.pending_turns = {}
        self.drained_turns = {}


class _FrozenPositions(tuple):
    """Internal snapshot of already-converted Python float triples."""
    __slots__ = ()


class ChangeJournal:
    """Per-subscriber sets of ``id(obj) -> MOVED|STATE`` since the last drain."""

    def __init__(self):
        self._lock = threading.Lock()
        # subscriber -> _Sink; a sink's pending is a dict, or OVERFLOW once it
        # outgrew PENDING_LIMIT.
        self._sinks = weakref.WeakKeyDictionary()
        # The live sinks, for record() to walk.
        self._live = ()
        #: Set by a sink as it dies (:meth:`_Sink._die`); :meth:`_prune`
        #: looks for dead sinks only then.
        self._sink_died = False

    def _prune(self):
        """Drop dead sinks from the walk list (caller holds the lock)."""
        if self._sink_died:
            # Cleared first: a sink that dies while the list is rebuilt sets
            # it again and is dropped by the next prune.
            self._sink_died = False
            self._live = tuple(sink for sink in self._live if sink.alive)

    def subscribe(self, subscriber, flags=None) -> None:
        """Start collecting changes for *subscriber* (idempotent).

        *flags* optionally limits which change kinds the subscriber stores.
        Tables subscribe unfiltered; sparse consumers such as physics can
        ignore position-only notifications without walking them on every tick.
        """
        with self._lock:
            if subscriber not in self._sinks:
                self._add(subscriber, flags)

    def _add(self, subscriber, flags=None):
        sink = _Sink(flags)
        sink.journal = self
        self._sinks[subscriber] = sink
        weakref.finalize(subscriber, sink._die)
        self._prune()
        self._live = self._live + (sink,)
        return sink

    def record(self, obj, flags: int, position=None) -> None:
        oid = id(obj)
        with self._lock:
            for sink in self._live:
                if not sink.alive:
                    continue
                if (sink.watch_flags is not None
                        and not (flags & sink.watch_flags)):
                    continue
                pending = sink.pending
                if pending is OVERFLOW:
                    continue
                pending[oid] = pending.get(oid, 0) | flags
                if position is not None and flags & MOVED:
                    sink.pending_positions[oid] = position
                if len(pending) > PENDING_LIMIT:
                    sink.pending = OVERFLOW

    def record_many(self, objs, flags: int, positions=None, turns=None) -> None:
        """:meth:`record` for a batch: one lock, one pass per subscriber.

        What the dense monster pass uses to journal every monster it moved in
        a tick, rather than taking the lock once per monster. *turns*, with
        :data:`TURNED`, are the objects' new ``rotation`` angles, a triple of
        floats each, aligned with *objs*.
        """
        oids = [id(obj) for obj in objs]
        if not oids:
            return
        position_values = None
        if positions is not None:
            if type(positions) is _FrozenPositions:
                position_values = positions
            else:
                position_values = tuple(
                    (float(p[0]), float(p[1]), float(p[2])) for p in positions
                )
            if len(position_values) != len(oids):
                raise ValueError("positions must align with objs")
        carries = position_values is not None and flags & MOVED
        if turns is not None and len(turns) != len(oids):
            raise ValueError("turns must align with objs")
        turning = turns is not None and flags & TURNED
        # The batch as a mapping, made once for every subscriber: where none
        # of its objects is pending yet -- the usual case, a subscriber
        # having drained since -- it is merged in one native pass.
        fresh = dict.fromkeys(oids, flags)
        with self._lock:
            for sink in self._live:
                if not sink.alive:
                    continue
                if (sink.watch_flags is not None
                        and not (flags & sink.watch_flags)):
                    continue
                pending = sink.pending
                if pending is OVERFLOW:
                    continue
                if not pending or pending.keys().isdisjoint(fresh.keys()):
                    pending.update(fresh)
                else:
                    get = pending.get
                    for oid in oids:
                        pending[oid] = get(oid, 0) | flags
                if carries:
                    sink.pending_positions.update(zip(oids, position_values))
                if turning:
                    sink.pending_turns.update(zip(oids, turns))
                if len(pending) > PENDING_LIMIT:
                    sink.pending = OVERFLOW

    def drain(self, subscriber):
        """``{id(obj): flags}`` recorded since the last drain, or OVERFLOW.

        A subscriber the journal does not know has missed everything, so it is
        told to refresh everything.
        """
        with self._lock:
            sink = self._sinks.get(subscriber)
            if sink is None:
                self._add(subscriber)
                return OVERFLOW
            pending = sink.pending
            sink.pending = {}
            sink.drained_positions = sink.pending_positions
            sink.pending_positions = {}
            sink.drained_turns = sink.pending_turns
            sink.pending_turns = {}
            if pending is OVERFLOW:
                sink.drained_positions = {}
                sink.drained_turns = {}
            self._prune()
            return pending

    def drain_positions(self, subscriber):
        with self._lock:
            sink = self._sinks.get(subscriber)
            if sink is None:
                return {}
            positions = sink.drained_positions
            sink.drained_positions = {}
            return positions

    def drain_turns(self, subscriber):
        """``{id(obj): (x, y, z)}``: the :data:`TURNED` angles of the last
        drain, for the objects that were journalled with them."""
        with self._lock:
            sink = self._sinks.get(subscriber)
            if sink is None:
                return {}
            turns = sink.drained_turns
            sink.drained_turns = {}
            return turns


#: The process-wide journal. Objects notify it; tables drain it.
JOURNAL = ChangeJournal()


#: Per thread: ``{id(obj): [obj, flags]}`` while a :func:`batched` scope is
#: open, else None.
_BATCH = threading.local()


@contextlib.contextmanager
def batched():
    """Journal every :func:`touch` inside as one :meth:`ChangeJournal.
    record_many` per set of flags, when the scope ends: one lock and one
    pass per subscriber where thousands of touches took a lock each (a Big
    World crossing parks and unparks thousands of objects). Only for code
    that does not drain the journal before the scope ends. Nests."""
    if getattr(_BATCH, 'pending', None) is not None:
        yield
        return
    _BATCH.pending = pending = {}
    try:
        yield
    finally:
        _BATCH.pending = None
        groups = {}
        for obj, flags in pending.values():
            groups.setdefault(flags, []).append(obj)
        for flags, objs in groups.items():
            JOURNAL.record_many(objs, flags)


def touch(obj, flags: int = STATE) -> None:
    """Tell the render projections that *obj* changed in a way they resolve."""
    pending = getattr(_BATCH, 'pending', None)
    if pending is None:
        JOURNAL.record(obj, flags)
        return
    entry = pending.get(id(obj))
    if entry is None:
        pending[id(obj)] = [obj, flags]
    else:
        entry[1] |= flags


def moved(obj) -> None:
    """Tell the render projections that *obj*'s transform changed."""
    pos = getattr(obj, 'pos', None)
    payload = None
    if pos is not None:
        try:
            payload = (float(pos[0]), float(pos[1]), float(pos[2]))
        except (TypeError, ValueError, IndexError):
            pass
    JOURNAL.record(obj, MOVED, payload)


def set_positions(objs, positions) -> None:
    """Assign ``pos`` on many entities and journal them as one batch.

    The same result as ``obj.pos = [x, y, z]`` for each -- the stored value is
    a new list of three Python floats -- with one journal lock instead of one
    per entity. *positions* is any ``(N, 3)`` sequence aligned with *objs*.
    """
    dense = []
    if (isinstance(positions, np.ndarray) and positions.ndim == 2
            and positions.shape[1] == 3 and positions.dtype.kind in 'fiu'):
        # The dense AI already computed these positions. Convert them in one
        # native pass, rather than crossing back for three scalars per entity.
        if positions.dtype.kind == 'f' and positions.dtype.itemsize <= 8:
            values = positions.tolist()
        else:
            values = positions.astype(np.float64, copy=False).tolist()
        if isinstance(objs, (list, tuple)):
            dense = values if len(values) <= len(objs) else values[:len(objs)]
            for obj, value in zip(objs, dense):
                obj.__dict__['pos'] = value
        else:
            for obj, value in zip(objs, values):
                obj.__dict__['pos'] = value
                dense.append(value)
    else:
        for obj, (x, y, z) in zip(objs, positions):
            value = [float(x), float(y), float(z)]
            obj.__dict__['pos'] = value
            dense.append(value)
    JOURNAL.record_many(objs, MOVED, _FrozenPositions(map(tuple, dense)))


def set_turns(objs, turns) -> None:
    """Write ``properties['rotation']`` on many entities and journal them as
    one :data:`TURNED` batch, the angles carried with them. *turns* is a list
    of ``[x, y, z]`` lists of floats, aligned with *objs*; each entity stores
    its own list."""
    for obj, angles in zip(objs, turns):
        obj.properties['rotation'] = angles
    JOURNAL.record_many(objs, TURNED, turns=[tuple(a) for a in turns])


class TrackedPosition:
    """``pos`` for entity classes: an ordinary attribute, journalled on write.

    Only ``__set__`` is defined, so reads never call into Python: the value is
    stored in the instance ``__dict__`` under ``pos`` itself, and attribute
    lookup finds it there as it would any plain attribute. Writes record
    :data:`MOVED`. Mutating the list in place (``thing.pos[1] = y``) bypasses
    this, so the engine never does it; assign a new list instead.

    A position is a list of three floats wherever it came from: a ``glm``
    vector or a tuple assigned here is stored as one, so serialisers and the
    projection see one shape.
    """

    __slots__ = ()

    def __set__(self, obj, value):
        if type(value) is not list:
            value = [float(value[0]), float(value[1]), float(value[2])]
        obj.__dict__['pos'] = value
        JOURNAL.record(obj, MOVED, (value[0], value[1], value[2]))


class TrackedAttribute:
    """A runtime attribute the renderer resolves, journalled on write.

    For state that is not authored (so no editor gesture covers it) but that a
    table row is resolved from -- a respawn fade, a carried sprite's yaw, a
    portal's fade, an effect's playback clock. Unlike :class:`TrackedPosition`
    it has a getter, so an instance that never assigned it reads *default*;
    these are read rarely, and only when a row is resolved.
    """

    __slots__ = ('name', 'default', 'flags')

    def __init__(self, default=None, flags: int = STATE):
        self.name = None
        self.default = default
        self.flags = flags

    def __set_name__(self, owner, name):
        self.name = name

    def __get__(self, obj, objtype=None):
        if obj is None:
            return self
        return obj.__dict__.get(self.name, self.default)

    def __set__(self, obj, value):
        obj.__dict__[self.name] = value
        JOURNAL.record(obj, self.flags)


def is_tracked(obj) -> bool:
    """Whether *obj* journals its own position changes."""
    return isinstance(getattr(type(obj), 'pos', None), TrackedPosition)
