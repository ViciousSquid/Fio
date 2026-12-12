"""Human type monsters and doors: they open them, and find their way back.

A monster of a human type (engine.monster_constants.monster_opens_doors; a
flyer is not one) knows the doors near it and uses them. Sound goes through
doors (engine.monster_alert: SpatialGrid.has_line_of_sound), so a monster may
hear something behind a shut door, and go and look.

**In its way.** Each tick a human type monster walks -- investigating, going
home, hunting, patrolling -- it asks the spatial grid for the doors filed in
the cells about the stretch of its walk just ahead (SpatialGrid.doors_near:
its own box's reach plus DOOR_REACH, never further than where it is going).
A door is in its way when that stretch of the walk takes its box into the
doorway (the door's shut leaf, its authored box, widened by the monster's
wall margin) and across the door's plane, or when its box is in the doorway
already. A door locked, or needing a key, is a wall to it. Otherwise:

* shut or shutting: it asks for the door to be opened (away from itself, for
  a swinging door), stops, and waits facing it until the door is open; a
  door still opening (or held by the player in its way) is waited for too;
* open: it walks on, and asks for the door to be kept open a little longer
  (DOOR_HOLD_SECONDS) while it is in the doorway or about to be, so the door
  does not shut on it;
* a door it has waited DOOR_WAIT_SECONDS for without it opening it stops
  waiting for (it walks on as before there were doors: into it, and an
  investigation that gets nowhere looks around and gives up).

Waiting is not being stuck: the investigation's and the walk home's stuck
timers do not run while it waits.

**Who opens doors.** The monster AI runs on its own thread and door state
belongs to the logic thread: the AI only reads a door's published state (its
row in the door table, engine.mover_table.Doors) and asks, through
LogicMovers.request_monster_open, a thread-safe queue the logic thread drains
at the start of its door tick (LogicMovers._open_for_monsters). A request for
a door that is locked by then, or no longer the brush asked about, is dropped.

**The way back.** While investigating (not while walking home) a monster that
crosses a door's plane within its doorway (the side of the plane its middle
is on changes between two of its steps, tested only for the doors the walk
already looked at) pushes a record on ``state['door_trail']``: the door, the
side it came from, and a point just back on that side and one just past the
door, each DOOR_TRAIL_CLEAR beyond its box's reach of the plane. Crossing
back through the door on top of the trail pops it (walking home, once it
has reached the point beyond, clear of the doorway); the trail holds at most
DOOR_TRAIL_MAX records (the oldest go). When the monster gives up and goes
home -- or back to its patrol route -- it first unwinds the trail: it walks
to the top record's point past the door, then through the door (opened
again if it has shut) to the point back on the side it came from, pops it,
and so on; then home, or on with its patrol, as before. Walking from one of
those points makes no progress for RETURN_STUCK_SECONDS and that record is
dropped. No path is searched: each leg is the same straight walk the
monster always takes.

**Cost.** A monster that is not walking does nothing here. A walking one
makes one grid query a tick (a dict read or a few: the cells about the
stretch ahead) and tests only the doors that query finds; on a map without
doors not even that. Nothing loops over the map's doors.

State, in ``MonsterAI.monster_states[id(monster)]``: ``door_trail`` (plain
lists and dicts, so a savegame keeps it) and ``_door_wait`` (the wait at a
door; runtime only, which a savegame drops: the monster just meets the door
again).
"""

from __future__ import annotations

import math

import glm

from .monster_constants import (DOOR_HOLD_SECONDS, DOOR_REACH, DOOR_TRAIL_ARRIVE,
                                DOOR_TRAIL_CLEAR, DOOR_TRAIL_MAX, DOOR_WAIT_SECONDS,
                                MONSTER_WALL_MARGIN, monster_opens_doors)
from .mover_table import CLOSED, CLOSING, OPEN

#: The height of the box a monster walks with (MonsterAI._monster_overlaps_wall),
#: from its pos up.
BOX_HEIGHT = 128.0
#: A doorway is narrowed by this on each side: a box resting against the wall
#: beside a door is beside it, not in it.
TOUCH = 1.0


def door_key(brush, index):
    """How a door is named in a monster's trail: its id, else its name,
    else its place in the brush list (plain text, kept by a savegame)."""
    ident = brush.get('id') or brush.get('name')
    return str(ident) if ident else 'door #%d' % int(index)


class Doorway:
    """A door as a walking monster sees it: the doorway its shut leaf fills
    (the door's authored box, as the door table holds it), the axis it is
    thin along (the normal of its plane) and the one it is long along."""

    __slots__ = ('brush', 'key', 'index', 'centre', 'half', 'thin', 'long', 'walkable')

    def __init__(self, brush, index, centre, half):
        self.brush = brush
        self.index = int(index)
        self.key = door_key(brush, index)
        self.centre = centre
        self.half = half
        self.thin, self.long = (2, 0) if half[0] >= half[2] else (0, 2)
        #: A hatch (thinnest upright) is no way for a walker.
        self.walkable = half[1] > half[self.thin]

    def overlaps_y(self, y):
        """Whether a monster's box standing at height *y* meets the door's
        height."""
        cy, hy = self.centre[1], self.half[1]
        return y < cy + hy and y + BOX_HEIGHT > cy - hy

    def span(self, x, z, dx, dz, margin):
        """``(t_in, t_out)`` along the walk from (*x*, *z*) in unit direction
        (*dx*, *dz*) over which a box of half-width *margin* is in the
        doorway, or None if it never is."""
        t0, t1 = -math.inf, math.inf
        for p, d, c, h in ((x, dx, self.centre[0], self.half[0]),
                           (z, dz, self.centre[2], self.half[2])):
            lo, hi = c - h - margin + TOUCH, c + h + margin - TOUCH
            if -1e-9 < d < 1e-9:
                if p <= lo or p >= hi:
                    return None
                continue
            a, b = (lo - p) / d, (hi - p) / d
            if a > b:
                a, b = b, a
            if a > t0:
                t0 = a
            if b < t1:
                t1 = b
            if t0 >= t1:
                return None
        return t0, t1

    def side(self, point):
        """Which side of the door's plane *point* is on: +1 or -1."""
        return 1 if point[self.thin] - self.centre[self.thin] >= 0.0 else -1

    def crosses(self, x, z, dx, dz, length):
        """Whether the walk from (*x*, *z*) along (*dx*, *dz*) crosses the
        door's plane within *length*."""
        c = self.centre[self.thin]
        p, d = (x, dx) if self.thin == 0 else (z, dz)
        return (p - c >= 0.0) != (p + d * length - c >= 0.0)

    def within(self, point):
        """Whether *point* is in the doorway's width and height."""
        return (abs(point[self.long] - self.centre[self.long]) <= self.half[self.long]
                and self.overlaps_y(point[1]))

    def beside(self, side, along, y):
        """The point DOOR_TRAIL_CLEAR beyond a monster box's reach of the
        door's plane on *side*, at *along* (a coordinate on its long axis)."""
        point = [0.0, float(y), 0.0]
        lc, lh = self.centre[self.long], self.half[self.long]
        point[self.long] = float(min(max(along, lc - lh), lc + lh))
        point[self.thin] = float(self.centre[self.thin] + side * (
            self.half[self.thin] + MONSTER_WALL_MARGIN + DOOR_TRAIL_CLEAR))
        return point


class MonsterDoors:
    """The doors of one :class:`engine.monster_ai.MonsterAI`'s monsters."""

    def __init__(self, ai):
        self.ai = ai
        #: ``id(brush) -> Doorway``, for the door table version in _stamp.
        self._doorways = {}
        self._stamp = None
        #: The doors the last walk probe found, and whose walk it was
        #: (after_step tests the step against them).
        self._near = ()
        self._near_for = None
        #: Grid door queries made, the door candidates they returned, and the
        #: open requests sent (tests and diagnostics).
        self.queries = 0
        self.candidates = 0
        self.requests = 0

    def forget(self):
        self._doorways = {}
        self._stamp = None
        self._near = ()
        self._near_for = None

    # -- what a monster can see of the doors ------------------------------------

    def wanted(self, monster):
        """Whether *monster* deals with doors as it walks: a human type, on a
        map with doors, not under a gravity volume's gravity."""
        grid = self.ai._grid
        return (grid is not None and grid.has_doors and self.ai.gravity.current is None
                and monster_opens_doors(monster.properties))

    def _doors(self):
        """The door table (engine.mover_table.Doors) as it is now; the
        doorways worked out from it are kept while it is not rebuilt."""
        runtime = getattr(self.ai.lt, 'mover_runtime', None)
        if runtime is None:
            return None
        doors = runtime._movers().doors
        stamp = (id(doors), doors.version)
        if stamp != self._stamp:
            self._stamp = stamp
            self._doorways = {}
        return doors

    def _doorway(self, doors, brush):
        """``(Doorway, row, state code)`` of door *brush*, or None while the
        door table does not hold it (yet). Read only: the logic thread owns
        the table."""
        row = doors.row_of_obj.get(id(brush))
        if row is None:
            return None
        try:
            if doors.brushes[row] is not brush:
                return None
            code = int(doors.code[row])
            way = self._doorways.get(id(brush))
            if way is None:
                way = self._doorways[id(brush)] = Doorway(
                    brush, doors.index[row], doors.original[row].tolist(),
                    doors.half[row].tolist())
        except IndexError:
            return None                 # rebuilt under us: next tick
        return way, row, code

    # -- walking --------------------------------------------------------------

    def before_step(self, monster, st, here, direction, limit, delta):
        """*monster* (state *st*) is about to step from *here* along the unit
        ground *direction*, *limit* short of where it is going: open, keep
        open or wait for the doors in its way. True when it waits at a door
        this tick (and does not step)."""
        margin = MONSTER_WALL_MARGIN
        reach = min(DOOR_REACH, float(limit))
        x, z, dx, dz = float(here.x), float(here.z), float(direction.x), float(direction.z)
        ax, az = x + dx * reach, z + dz * reach
        self.queries += 1
        near = self.ai._grid.doors_near(min(x, ax) - margin, min(z, az) - margin,
                                        max(x, ax) + margin, max(z, az) + margin)
        self.candidates += len(near)
        self._near, self._near_for = near, id(monster)
        wait = st.get('_door_wait')
        blocking = None
        doors = self._doors() if near else None
        for brush in (near if doors is not None else ()):
            found = self._doorway(doors, brush)
            if found is None:
                continue
            way, row, code = found
            if (not way.walkable or brush.get('door_locked', False)
                    or brush.get('door_needs_key', False)):
                continue                    # a wall to it
            span = way.span(x, z, dx, dz, margin)
            if span is None or span[0] > reach or span[1] < 0.0:
                continue
            if not way.overlaps_y(float(here.y)):
                continue
            through = way.crosses(x, z, dx, dz, float(limit))
            if span[0] > 0.0 and not through:
                continue                    # it skirts the doorway, or stops short
            if code == OPEN:
                if float(doors.open_timer[row]) < 0.5 * DOOR_HOLD_SECONDS:
                    self._ask(way, here, DOOR_HOLD_SECONDS)
                continue
            if code in (CLOSED, CLOSING):
                self._ask(way, here, 0.0)
            if through and (blocking is None or span[0] < blocking[0]):
                blocking = (span[0], way)
        if blocking is None:
            if wait is not None:
                del st['_door_wait']
            return False
        way = blocking[1]
        if wait is None or wait.get('door') != way.key:
            wait = st['_door_wait'] = {'door': way.key, 'waited': 0.0}
        if wait.get('refused'):
            return False                    # waited long enough: a wall to it
        wait['waited'] = float(wait['waited']) + delta
        if wait['waited'] >= DOOR_WAIT_SECONDS:
            wait['refused'] = True
            return False
        return True

    def _ask(self, way, here, hold):
        """Ask the logic thread to open *way*'s door (away from *here*), or
        to keep it open *hold* seconds more."""
        self.requests += 1
        self.ai.lt.mover_runtime.request_monster_open(
            way.index, way.brush, (float(here.x), float(here.y), float(here.z)), hold)

    @staticmethod
    def waiting(st):
        """Whether the monster in *st* is waiting at a door."""
        wait = st.get('_door_wait')
        return wait is not None and not wait.get('refused')

    def after_step(self, monster, st, before, after):
        """*monster* stepped from *before* to *after*: if that took it
        through a door the walk looked at, remember it (investigating), or
        forget the door on top of its trail (back through it)."""
        near = self._near if self._near_for == id(monster) else ()
        self._near, self._near_for = (), None
        if not near:
            return
        inv = st.get('investigation')
        if inv is None and not st.get('door_trail'):
            return                          # nothing to remember, nothing to forget
        doors = self._doors()
        if doors is None:
            return
        b = (float(before[0]), float(before[1]), float(before[2]))
        a = (float(after[0]), float(after[1]), float(after[2]))
        for brush in near:
            found = self._doorway(doors, brush)
            if found is None:
                continue
            way = found[0]
            came_from = way.side(b)
            if way.walkable and came_from != way.side(a) and way.within(a):
                self._crossed(st, inv, way, came_from, a)
                return

    def _crossed(self, st, inv, way, came_from, at):
        trail = st.get('door_trail')
        top = trail[-1] if trail else None
        if top is not None and top.get('door') == way.key and top.get('side') == -came_from:
            # Back through the door it came through. Going home it walks on
            # to the point beyond, clear of the doorway (way_back forgets the
            # door there); investigating, the door is forgotten now.
            if inv is not None and inv.get('phase') == 'return':
                top['through'] = True
                return
            trail.pop()
            if not trail:
                del st['door_trail']
            return
        if inv is None or inv.get('phase') == 'return':
            return
        along = at[way.long]
        record = {'door': way.key, 'side': came_from,
                  'back': way.beside(came_from, along, at[1]),
                  'past': way.beside(-came_from, along, at[1])}
        trail = st.setdefault('door_trail', [])
        trail.append(record)
        if len(trail) > DOOR_TRAIL_MAX:
            del trail[:len(trail) - DOOR_TRAIL_MAX]

    # -- the way back -----------------------------------------------------------

    @staticmethod
    def way_back(st, here):
        """``(point, leg)``: where the monster in *st* at *here* walks next
        to go back through the doors it came through, and a name for that leg
        (it changes as the leg does); None when its trail is done."""
        trail = st.get('door_trail')
        while trail:
            top = trail[-1]
            for stage in ('past', 'back'):
                if stage == 'past' and top.get('through'):
                    continue
                p = top[stage]
                if math.hypot(p[0] - here.x, p[2] - here.z) > DOOR_TRAIL_ARRIVE:
                    return (glm.vec3(float(p[0]), float(p[1]), float(p[2])),
                            '%s %d %s' % (top.get('door'), len(trail), stage))
                if stage == 'past':
                    top['through'] = True
            trail.pop()
        st.pop('door_trail', None)
        return None

    @staticmethod
    def drop_leg(st):
        """The leg back through the door on top of the trail gets nowhere:
        that door is forgotten, and the way back goes on from the next."""
        trail = st.get('door_trail')
        if trail:
            trail.pop()
        if not trail:
            st.pop('door_trail', None)

    @staticmethod
    def clear(st):
        """Forget the doors: the trail and any wait (a death, the end of a
        way home that got nowhere)."""
        st.pop('door_trail', None)
        st.pop('_door_wait', None)
