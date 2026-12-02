"""Soma Advanced: Soma with a contact solver, overlap recovery and a fixed
30 Hz step.

Soma (:mod:`engine.physics.soma`) is Fio's *simple* physics: each awake body
sweeps its move against the world and the other bodies, stops at the first
face it meets and shares momentum with a body it runs into. It is cheap and
it is what plays when the Physics setting is off. What it does not do is
take two bodies *out* of each other: a body inside another has no face of it
to stop at, so a pair that ends a step overlapping -- two awake bodies that
each stopped at where the other was, a Prop spawned or teleported onto
another, two placed at one origin -- stays overlapping, and passes through.

Soma Advanced is the same Soma -- the same rows, the same broad phase, the
same sweep, sleep and toppling -- with what the Physics setting turned on
adds:

* **A contact solver.** After each step the bodies that are awake (or were
  just placed) are paired, through Soma's own body index, with the solid
  bodies near them. Each pair is resolved once -- smaller row first, in row
  order -- by its minimum translation: the axis it overlaps least along,
  pushed apart by inverse mass. Carried (kinematic) bodies are immovable; so
  is a body a correction would push into a wall, and a grounded body is
  never pushed down into its floor. A pair still closing is given one
  impulse along the normal (``(1 + e)`` of the closing speed over the summed
  inverse masses, ``e`` the larger restitution) and a tangential friction
  impulse bounded by it. A fixed :data:`SOLVER_ITERATIONS` passes; Jacobi,
  averaged per body, so the whole thing is a handful of NumPy operations
  over the pairs.

* **Overlap recovery.** A body registered, synchronised (a teleport) or put
  down is remembered until the solver has found it clear. Its separation is
  position only -- no velocity is added, so nothing is launched -- and at
  most :data:`RECOVERY_SPEED` a second, and it is given up after
  :data:`RECOVERY_STEPS` steps (two bodies wedged between walls). Two bodies
  at exactly one origin part along a fixed direction: the lower row toward
  minus, the higher toward plus, along the axis their boxes overlap least.

* **A fixed 30 Hz step.** :meth:`step` is still called once per 60 Hz logic
  tick; it accumulates the time and simulates in whole :data:`FIXED_DT`
  steps, keeping the remainder, and catches up at most
  :data:`MAX_CATCHUP_STEPS` in one call. :attr:`interpolation_alpha` is how
  far the remainder is into the next step, for a renderer that blends
  (:meth:`render_position`); the entities' ``pos`` are always the simulation's
  own.

The sweep that stops a fast body at a thin wall is Soma's, unchanged, so the
longer step does not tunnel.
"""

import numpy as np

from ..spatial import TIER_DISTANT
from .soma import Soma


class SomaAdvanced(Soma):
    """Soma with a contact solver, overlap recovery and a fixed 30 Hz step."""

    #: The simulation's step, in seconds.
    FIXED_DT = 1.0 / 30.0
    #: Most steps one call of :meth:`step` runs; time past them is dropped,
    #: so a long stall slows the bodies rather than freezing the game.
    MAX_CATCHUP_STEPS = 2
    #: Passes of the position solver over a step's contacts.
    SOLVER_ITERATIONS = 4
    #: Overlap left alone (units): resting contact, rounding.
    PENETRATION_SLOP = 0.05
    #: How fast an overlap a body was *placed* in is undone, units a second.
    RECOVERY_SPEED = 240.0
    #: Steps an overlap is tried before it is given up.
    RECOVERY_STEPS = 90

    def __init__(self, spatial_grid):
        super().__init__(spatial_grid)
        self._reset_advanced()

    def _reset_advanced(self):
        #: Seconds of logic time not yet simulated.
        self._accumulator = 0.0
        #: Bodies placed and not yet found clear: entity id -> steps tried.
        self._separate = {}
        #: Where every body was before the last step, for interpolation.
        self._prev_position = None
        #: How far into the next step the time not yet simulated is (0..1).
        self.interpolation_alpha = 0.0
        #: Steps simulated since the world was built.
        self.physics_steps = 0
        #: Pairs the last step's solver resolved (diagnostics, tests).
        self.last_contact_pairs = 0

    def clear(self):
        super().clear()
        self._reset_advanced()

    # -- bodies placed: remembered until found clear ------------------------------

    def register_body(self, entity, brush, rest_callback=None):
        body = super().register_body(entity, brush, rest_callback)
        self._separate[id(entity)] = 0
        return body

    def sync_entity_position(self, entity, wake=False):
        super().sync_entity_position(entity, wake)
        if id(entity) in self._indices:
            self._separate[id(entity)] = 0

    def _set_kinematic_index(self, index, value):
        super()._set_kinematic_index(index, value)
        if index is not None and not value:
            # Put down: wherever the hands left it.
            self._separate[id(self._entities[index])] = 0

    # -- the step -------------------------------------------------------------------

    def step(self, delta, player=None):
        """Accumulate *delta* and simulate in whole :data:`FIXED_DT` steps."""
        try:
            delta = float(delta)
        except (TypeError, ValueError):
            delta = 0.0
        if not delta > 0.0:                     # zero, negative or NaN
            delta = 0.0
        dt = self.FIXED_DT
        self._accumulator += delta
        steps = 0
        while self._accumulator >= dt - 1e-9:
            if steps >= self.MAX_CATCHUP_STEPS:
                # Too far behind: drop the rest, keeping less than a step.
                self._accumulator %= dt
                break
            self._physics_step(player)
            self._accumulator -= dt
            steps += 1
        if self._accumulator < 0.0:
            self._accumulator = 0.0
        self.interpolation_alpha = min(1.0, self._accumulator / dt)
        if not steps and player is not None:
            # A logic tick between steps: the player still meets the bodies
            # now, not a step from now.
            self._player_contact(player)

    def _player_contact(self, player):
        """The player against the bodies on a tick no step runs.

        Each body the player walks into is pushed as a step pushes it: out
        of the player along whichever horizontal axis overlaps least, and
        given ``PUSH_SCALE`` of the player's speed over its mass -- but only
        where it has room: a push that would put it in a wall or another body
        moves the player back out of it instead (the next step's sweep and
        solver take it from there). A heavy body pushes the player, as in a
        step. Nothing is integrated here."""
        self._pack()
        if not self._entities:
            return
        ppos = np.asarray(getattr(player, 'pos', (0.0, 0.0, 0.0)), dtype=np.float32)
        ph = getattr(player, '_half', None)
        if ph is not None:
            player_half = np.asarray([float(ph.x), float(ph.y), float(ph.z)], dtype=np.float32)
        else:
            player_half = np.asarray([
                float(getattr(player, 'width', 50.0)) * 0.5,
                float(getattr(player, 'height', 100.0)) * 0.5,
                float(getattr(player, 'depth', 50.0)) * 0.5], dtype=np.float32)
        touched = self._bodies_at(ppos - player_half, ppos + player_half)
        if touched.size:
            touched = touched[~self._inactive[touched]]
        if not touched.size:
            return
        if self._any_heavy:
            heavy = self._mass[touched] >= self.HEAVY_MASS
            if heavy.any():
                self._push_player_out(player, ppos, player_half, touched[heavy])
                touched = touched[~heavy]
                if not touched.size:
                    return
        pvel = getattr(player, 'velocity', None)
        vx = float(getattr(pvel, 'x', 0.0))
        vz = float(getattr(pvel, 'z', 0.0))
        blocked = touched
        if np.hypot(vx, vz) >= 0.01:
            centre = self._position[touched] + self._offset[touched]
            half = self._half[touched]
            dx = centre[:, 0] - ppos[0]
            dz = centre[:, 2] - ppos[2]
            over_x = player_half[0] + half[:, 0] - np.abs(dx)
            over_z = player_half[2] + half[:, 2] - np.abs(dz)
            use_x = over_x <= over_z
            shift = np.zeros((touched.size, 3), dtype=np.float32)
            for column, use, d, v, over in ((0, use_x, dx, vx, over_x),
                                            (2, ~use_x, dz, vz, over_z)):
                if not use.any():
                    continue
                group = touched[use]
                way = np.where(d[use] >= 0.0, 1.0, -1.0).astype(np.float32)
                shift[use, column] = way * (over[use] + 0.5)
                target = abs(v) / self._mass[group] * self.PUSH_SCALE
                self._velocity[group, column] = way * np.maximum(
                    target, np.abs(self._velocity[group, column]))
            room = self._has_room(touched, shift)
            moved = touched[room]
            if moved.size:
                self._position[moved] += shift[room]
                self._sync_entities(moved)
                self._bodies_dirty = True
            blocked = touched[~room]
            asleep = touched[~self._awake[touched]]
            self._awake[touched] = True
            if asleep.size:
                self._wake_dependents(asleep)
        if blocked.size:
            # Held: the player stops at it rather than walking into it.
            self._push_player_out(player, ppos, player_half, blocked, carry=False)

    def _has_room(self, rows, shift):
        """Whether each body row could be moved by *shift* without entering a
        world box or another body it was not already in."""
        skin = self.CONTACT_SKIN
        centre = (self._position[rows] + self._offset[rows]).astype(np.float64)
        size = self._half[rows].astype(np.float64) - skin
        old_lo, old_hi = centre - size, centre + size
        new_lo, new_hi = old_lo + shift, old_hi + shift
        room = np.ones(rows.size, dtype=np.bool_)
        query, row, boxes = self.spatial_grid.box_pairs(
            np.minimum(old_lo, new_lo), np.maximum(old_hi, new_hi))
        if len(query):
            now = np.all((boxes.hi[row] > new_lo[query]) & (boxes.lo[row] < new_hi[query]), axis=1)
            before = np.all((boxes.hi[row] > old_lo[query]) & (boxes.lo[row] < old_hi[query]), axis=1)
            room[query[now & ~before & ~boxes.shaped[row]]] = False
        for k in np.flatnonzero(room).tolist():
            others = self._bodies_at(new_lo[k].astype(np.float32), new_hi[k].astype(np.float32))
            others = others[(others != rows[k]) & ~self._inactive[others]]
            if not others.size:
                continue
            c = (self._position[others] + self._offset[others]).astype(np.float64)
            h = self._half[others].astype(np.float64)
            was = np.all((c + h > old_lo[k]) & (c - h < old_hi[k]), axis=1)
            if (~was).any():
                room[k] = False
        return room

    def _physics_step(self, player):
        self._pack()
        stepped = None
        if self._entities:
            self._prev_position = self._position.copy()
            # Awake as the step begins: a body the step puts to sleep is
            # still one the solver must look at.
            stepped = self._awake.copy()
        self._refresh_carried()
        Soma.step(self, self.FIXED_DT, player)
        self._solve_contacts(stepped)
        self.physics_steps += 1

    def _refresh_carried(self):
        """Carried (kinematic) bodies are where the engine has put them: their
        entities' ``pos``, read for the few there are, so the solver meets
        them where they are now rather than where they were picked up."""
        if not self._entities or not self._kinematic.any():
            return
        rows = np.flatnonzero(self._kinematic)
        entities = self._entities
        for row in rows.tolist():
            pos = getattr(entities[row], 'pos', None)
            try:
                self._position[row] = (float(pos[0]), float(pos[1]), float(pos[2]))
            except (TypeError, ValueError, IndexError):
                continue

    def _damp(self, velocity, rows, dt):
        """Damping by ``exp(-damping * dt)``: the same speed lost over a second
        however the second is cut into steps, where Soma's ``1 - damping *
        dt`` loses more in one long step than in two short ones."""
        damping = (self._damping[rows].astype(np.float64)
                   * max(0.0, float(self.damping_scale)))
        velocity *= np.exp(-damping * float(dt)).astype(np.float32)[:, None]

    # -- rolling by the distance travelled -------------------------------------------

    def _travelled(self, rows, velocity, dt):
        """*velocity* with its horizontal part replaced by how far each body
        actually went this step over *dt*: a body turns by the distance it
        travelled (angle = distance / radius), not by the speed it was left
        with after friction and walls."""
        prev = self._prev_position
        if prev is None or len(prev) != len(self._position) or not float(dt) > 0.0:
            return velocity
        out = np.array(velocity, dtype=np.float32, copy=True)
        moved = (self._position[rows] - prev[rows]) / np.float32(dt)
        out[:, 0] = moved[:, 0]
        out[:, 2] = moved[:, 2]
        return out

    def _roll(self, rows, dt):
        saved = self._velocity[rows].copy()
        self._velocity[rows] = self._travelled(rows, saved, dt)
        try:
            super()._roll(rows, dt)
        finally:
            self._velocity[rows] = saved

    def _turn_lying(self, rows, velocity, dt):
        super()._turn_lying(rows, self._travelled(rows, velocity, dt), dt)

    def render_position(self, entity):
        """Where *entity*'s body is drawn: between where the last step found
        it and where it left it, by :attr:`interpolation_alpha`. Never written
        to the entity; None for an entity without a body."""
        self._pack()
        index = self._indices.get(id(entity))
        if index is None:
            return None
        now = self._position[index]
        prev = self._prev_position
        if prev is None or len(prev) != len(self._position) or not self._awake[index]:
            return now.tolist()
        alpha = self.interpolation_alpha
        return (prev[index] + (now - prev[index]) * np.float32(alpha)).tolist()

    # -- the contact solver ---------------------------------------------------------

    def _solve_contacts(self, stepped=None):
        """Take overlapping bodies out of each other and answer the ones still
        closing; see the module's docstring. *stepped*: which bodies were
        awake as the step began (a repack since makes it stale: ignored)."""
        self.last_contact_pairs = 0
        if not self._entities:
            return
        movable = (self._physics_enabled & self._solid & ~self._kinematic
                   & ~self._inactive & (self._tier < TIER_DISTANT))
        awake = self._awake
        if stepped is not None and len(stepped) == len(awake):
            awake = awake | stepped
        rows = np.flatnonzero(movable & awake)
        pending = None
        if self._separate:
            index = self._indices
            found = [index[i] for i in self._separate if i in index]
            pending = np.asarray(found, dtype=np.int64)
            pending = pending[movable[pending]] if pending.size else pending
            # Bodies gone, or not movable now, are not waited on.
            self._separate = {id(self._entities[r]): self._separate[id(self._entities[r])]
                              for r in pending.tolist()}
            if pending.size:
                rows = np.union1d(rows, pending)
        carried = np.empty(0, dtype=np.int64)
        if self._kinematic.any():
            carried = np.flatnonzero(self._physics_enabled & self._solid
                                     & self._kinematic & ~self._inactive)
        if not rows.size and not carried.size:
            return
        if not self._index_bodies() and not carried.size:
            self._separate.clear()              # nothing to be inside
            return
        pairs = self._contact_pairs(np.concatenate((rows, carried)))
        if pairs is None:
            self._separate.clear()
            return
        a, b = pairs
        self.last_contact_pairs = int(a.size)
        moved = self._resolve(a, b, pending)
        if moved is not None and moved.size:
            self._sync_entities(moved)
            if not self._bodies_dirty and self._body_key.size:
                if (self._cell_key(moved) != self._body_key[moved]).any():
                    self._bodies_dirty = True

    def _contact_pairs(self, query_rows):
        """``(a, b)``: each pair of bodies, once (``a < b``, sorted), whose
        boxes touch or overlap, one of them among *query_rows*. None when
        there is none."""
        skin = 2.0 * self.CONTACT_SKIN
        centre = (self._position[query_rows] + self._offset[query_rows]).astype(np.float64)
        half = self._half[query_rows].astype(np.float64)
        query, other = self._bodies_near(centre - half - skin, centre + half + skin)
        if not len(query):
            return None
        a = query_rows[query]
        b = other
        keep = (a != b) & ~self._inactive[b]
        if not keep.any():
            return None
        a, b = a[keep], b[keep]
        lo, hi = np.minimum(a, b), np.maximum(a, b)
        key = np.unique(lo * len(self._entities) + hi)
        a, b = key // len(self._entities), key % len(self._entities)
        if self._any_mesh:
            # A Mesh body standing as made is met by its surface (Soma's
            # columns), not its box.
            def upright_mesh(r):
                out = self._meshed[r] & (self._lying[r] == 0)
                return out & ~self._rolls[r] if self._any_rolls else out
            keep = ~(upright_mesh(a) | upright_mesh(b))
            a, b = a[keep], b[keep]
        if not a.size:
            return None
        gap = self._overlaps(a, b)
        touching = (gap > -skin).all(axis=1)
        if not touching.any():
            return None
        return a[touching], b[touching]

    def _overlaps(self, a, b):
        """Per pair and axis, how far the two boxes overlap (negative: apart)."""
        ca = (self._position[a] + self._offset[a]).astype(np.float64)
        cb = (self._position[b] + self._offset[b]).astype(np.float64)
        return (self._half[a].astype(np.float64) + self._half[b]
                - np.abs(cb - ca))

    def _resolve(self, a, b, pending):
        """Position passes, then one velocity pass, over the pairs ``a, b``.
        Returns the rows moved."""
        involved, inverse = np.unique(np.concatenate((a, b)), return_inverse=True)
        ia, ib = inverse[:a.size], inverse[a.size:]
        count = involved.size

        inv = 1.0 / self._mass[involved].astype(np.float64)
        inv[self._kinematic[involved]] = 0.0
        inv[self._tier[involved] >= TIER_DISTANT] = 0.0
        # A grounded body is not pushed down into its floor; one a
        # correction pushes into a wall is pinned there (below).
        no_down = self._grounded[involved] | (inv == 0.0)
        pinned = inv == 0.0

        # The axis and the way of each pair, once, from where they begin:
        # the axis they overlap least along; B goes the way it is from A,
        # and where their centres are one, B goes plus.
        overlap = self._overlaps(a, b)
        axis = overlap.argmin(axis=1)
        pick = np.arange(a.size)
        ca = (self._position[a] + self._offset[a]).astype(np.float64)
        cb = (self._position[b] + self._offset[b]).astype(np.float64)
        d = (cb - ca)[pick, axis]
        sign = np.where(d < 0.0, -1.0, 1.0)
        normal = np.zeros((a.size, 3))
        normal[pick, axis] = sign

        # What a placed body may be moved this step; the rest are not held.
        budget = np.full(count, np.inf)
        if pending is not None and pending.size:
            placed = np.isin(involved, pending)
            budget[placed] = self.RECOVERY_SPEED * self.FIXED_DT

        start = self._position[involved].astype(np.float64)
        shift = np.zeros((count, 3))
        half = self._half[involved].astype(np.float64)
        offset = self._offset[involved].astype(np.float64)
        slop = self.PENETRATION_SLOP
        for _ in range(self.SOLVER_ITERATIONS):
            centre = start + shift + offset
            gap = half[ia] + half[ib] - np.abs(centre[ib] - centre[ia])
            depth = gap[pick, axis] - slop
            depth = np.where((gap > 0.0).all(axis=1) & (depth > 0.0), depth, 0.0)
            wa = np.where(pinned[ia], 0.0, inv[ia])
            wb = np.where(pinned[ib], 0.0, inv[ib])
            # Neither may go down if it may not: the other takes it all.
            down_a = normal[:, 1] > 0.0             # A is pushed down
            down_b = normal[:, 1] < 0.0
            wa = np.where(down_a & no_down[ia], 0.0, wa)
            wb = np.where(down_b & no_down[ib], 0.0, wb)
            total = wa + wb
            live = (depth > 0.0) & (total > 0.0)
            if not live.any():
                break
            share = np.where(live, depth / np.where(total > 0.0, total, 1.0), 0.0)
            push = np.zeros((count, 3))
            hits = np.zeros(count)
            np.add.at(push, ia, -normal * (share * wa)[:, None])
            np.add.at(push, ib, normal * (share * wb)[:, None])
            np.add.at(hits, ia, live & (wa > 0.0))
            np.add.at(hits, ib, live & (wb > 0.0))
            push /= np.maximum(hits, 1.0)[:, None]
            # A placed body is moved no further this step than its budget.
            length = np.sqrt((push * push).sum(axis=1))
            room = np.maximum(budget - np.sqrt(((shift) ** 2).sum(axis=1)), 0.0)
            over = length > room
            if over.any():
                push[over] *= (room[over] / length[over])[:, None]
            blocked = self._into_walls(involved, start + shift, push, half, offset)
            if blocked is not None:
                push[blocked] = 0.0
                pinned |= blocked
            shift += push

        moved_mask = np.abs(shift).max(axis=1) > 1e-6
        if moved_mask.any():
            moved = involved[moved_mask]
            self._position[moved] = (start[moved_mask] + shift[moved_mask]).astype(np.float32)
        else:
            moved = involved[:0]

        woken = self._answer_closing(a, b, ia, ib, inv, normal, pick, axis)
        stirred = moved_mask | woken
        asleep = involved[stirred & ~self._awake[involved] & ~self._kinematic[involved]]
        if asleep.size:
            self._awake[asleep] = True
            self._wake_dependents(asleep)
        if moved_mask.any():
            # Moved bodies stand somewhere else now.
            self._grounded[moved[np.abs(shift[moved_mask, 1]) > 1e-6]] = False

        if pending is not None and pending.size:
            centre = self._position[involved].astype(np.float64) + offset
            gap = half[ia] + half[ib] - np.abs(centre[ib] - centre[ia])
            still = (gap > 0.0).all(axis=1) & (gap[pick, axis] > slop * 2.0)
            inside = np.zeros(count, dtype=np.bool_)
            inside[ia[still]] = True
            inside[ib[still]] = True
            entities = self._entities
            waiting = {}
            for row in pending.tolist():
                key = id(entities[row])
                k = np.searchsorted(involved, row)
                if k < count and involved[k] == row and inside[k]:
                    tried = self._separate.get(key, 0) + 1
                    if tried < self.RECOVERY_STEPS:
                        waiting[key] = tried
            self._separate = waiting
        return moved

    def _answer_closing(self, a, b, ia, ib, inv, normal, pick, axis):
        """One impulse for each pair still closing along its normal, with
        friction across it bounded by that impulse. Returns, per involved
        body, whether its velocity changed enough to wake it."""
        count = inv.size
        va = self._velocity[a].astype(np.float64)
        vb = self._velocity[b].astype(np.float64)
        rel = vb - va
        closing = -(rel * normal).sum(axis=1)       # > 0: closing
        total = inv[ia] + inv[ib]
        live = (closing > 0.0) & (total > 0.0)
        woken = np.zeros(count, dtype=np.bool_)
        if not live.any():
            return woken
        if self._any_bounce:
            e = np.maximum(self._bounce[a], self._bounce[b]).astype(np.float64)
            e = np.where(closing * e > self.MIN_BOUNCE_SPEED, e, 0.0)
        else:
            e = 0.0
        safe = np.where(total > 0.0, total, 1.0)
        j = np.where(live, (1.0 + e) * closing / safe, 0.0)
        impulse = normal * j[:, None]
        # Friction across the normal, no more than mu times the push.
        across = rel - normal * (rel * normal).sum(axis=1)[:, None]
        mu = (np.sqrt(self._friction[a].astype(np.float64) * self._friction[b])
              * max(0.0, float(self.friction_scale)))
        slide = np.sqrt((across * across).sum(axis=1))
        stop = slide / safe
        limit = mu * j
        grip = np.where(slide > 1e-9, np.minimum(stop, limit) / np.maximum(slide, 1e-9), 0.0)
        impulse += across * (grip * live)[:, None]
        dv = np.zeros((count, 3))
        np.add.at(dv, ia, -impulse * inv[ia][:, None])
        np.add.at(dv, ib, impulse * inv[ib][:, None])
        changed = np.abs(dv).max(axis=1)
        moving = changed > 0.0
        if moving.any():
            involved = np.unique(np.concatenate((a, b)))
            rows = involved[moving]
            self._velocity[rows] = (self._velocity[rows] + dv[moving]).astype(np.float32)
            woken = changed >= float(self.REST_SPEED)
        return woken

    def _into_walls(self, involved, where, push, half, offset):
        """Which involved bodies *push* would carry into a world brush their
        box was not already in; None when none would."""
        moving = np.abs(push).max(axis=1) > 0.0
        if not moving.any():
            return None
        which = np.flatnonzero(moving)
        skin = self.CONTACT_SKIN
        centre = where[which] + offset[which]
        size = half[which] - skin
        old_lo, old_hi = centre - size, centre + size
        new_lo, new_hi = old_lo + push[which], old_hi + push[which]
        lo = np.minimum(old_lo, new_lo)
        hi = np.maximum(old_hi, new_hi)
        query, row, rows = self.spatial_grid.box_pairs(lo, hi)
        if not len(query):
            return None
        box_lo, box_hi = rows.lo[row], rows.hi[row]
        solid = ~rows.shaped[row]
        now = np.all((box_hi > new_lo[query]) & (box_lo < new_hi[query]), axis=1)
        before = np.all((box_hi > old_lo[query]) & (box_lo < old_hi[query]), axis=1)
        into = solid & now & ~before
        if not into.any():
            return None
        blocked = np.zeros(involved.size, dtype=np.bool_)
        blocked[which[query[into]]] = True
        return blocked
