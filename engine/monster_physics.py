"""Monsters and physics bodies: they meet by momentum, as the player does.

Run by the logic thread right after Soma steps (:meth:`MonsterPhysics.
after_step`), with the monster lock held. A monster's mass comes from its
type (:func:`engine.monster_constants.monster_mass`: a walker 85 kg, a flyer
45 kg), kept per row by the monster table.

* A body that runs into a monster hurts it by its momentum -- its mass times
  how fast it closes (:func:`engine.physics.rules.impact_damage`), nothing
  under :data:`~engine.physics.rules.IMPACT_SAFE_MOMENTUM` -- once, as it
  comes into contact.
* A heavy body (:data:`~engine.physics.rules.HEAVY_MASS` or more) closing on
  a monster faster than ``Soma.CRUSH_SPEED`` while the monster has a wall,
  floor or ceiling (or another heavy body) behind it crushes it
  (:data:`~engine.physics.rules.CRUSH_DAMAGE`), as Soma crushes the player.
* Otherwise they push each other: a light body and a monster share momentum
  (the monster is shoved, the body slows), a monster walking into a light
  body pushes it at :func:`~engine.physics.rules.push_speed` with the
  monster's mass, and a heavy body shoves the monster out of its way.

Every hurt goes through the monster damage path
(:meth:`engine.monster_ai.MonsterAI._apply_monster_damage`: OnDamaged,
OnDeath, the dead flag, what the monster perceived). The player is to blame
if they carried, threw, dropped or pushed the body (Soma's ``_blame``);
otherwise nobody is, and a monster that lives goes to look where it came
from.

Cost: nothing at all without monsters or without bodies. Otherwise each pass
(one per physics step) takes the bodies that are moving and the monsters
that walked since the last pass, and meets them against each other's boxes:
the monster boxes from the monster table's columns (already gathered by the
AI), the body boxes Soma keeps -- two array tests. Only the pairs whose
boxes overlap are looked at one by one.
"""

import math

import numpy as np

from .monster_constants import MONSTER_WALL_MARGIN, monster_mass
from .physics.rules import CRUSH_DAMAGE, impact_damage, push_speed


class MonsterPhysics:
    """Where physics bodies and monsters meet (see the module)."""

    #: A monster's box across, as half widths: the wall margin it keeps from
    #: walls, so it is pinned by a body exactly where a wall stops it.
    HALF_WIDTH = MONSTER_WALL_MARGIN
    #: A monster that moved less than this since the last pass (units) did
    #: not walk into anything.
    WALK_MIN = 0.5
    #: The fastest a monster is taken to walk into a body (units a second):
    #: a teleport or a portal's carry is not a walk.
    WALK_MAX_SPEED = 2000.0
    #: How far into its box a pinned monster is tested for what is behind it
    #: (units): its floor is not behind a monster pushed along it.
    PIN_INSET = 8.0

    def __init__(self, ai):
        self.ai = ai
        self.forget()

    def forget(self):
        """Drop what a finished session left."""
        #: Soma's step count at the last pass (a pass runs once a step).
        self._steps = None
        #: (table generation, positions) at the last pass: how far each
        #: monster walked since.
        self._seen = None
        #: (body row, id(monster)) pairs in contact at the last pass: a body
        #: hurts a monster as it comes into contact, not every pass after.
        self._touching = set()
        #: Passes that did any work (a spy for tests: a map with no monsters
        #: or no bodies does none).
        self.passes = 0
        #: Pairs looked at one by one, in all.
        self.pairs_met = 0

    # -- the pass ----------------------------------------------------------------

    def after_step(self, soma):
        """After Soma stepped: bodies and monsters meet. Called with the
        monster lock held."""
        steps = soma.physics_steps
        if steps == self._steps:
            return
        last, self._steps = self._steps, steps
        elapsed = soma.FIXED_DT * (1 if last is None else max(1, steps - last))
        monsters = self.ai.lt.world_runtime.monster_things
        if not monsters or not soma.has_bodies():
            self._seen = None
            self._touching = set()
            return
        t = table = self.ai.table
        if t.count != len(monsters) or t.monsters != monsters:
            t.gather(monsters)
        elif not t.rows_read:
            # The per-monster path ran last: the columns' positions are not
            # this tick's.
            table.pos[:t.count] = [m.pos for m in t.monsters]
        n = t.count
        pos = t.pos[:n]
        seen = self._seen
        if seen is not None and seen[0] == t.generation:
            step = pos - seen[1]
        else:
            step = np.zeros((n, 3))
        self._seen = (t.generation, pos.copy())
        live = ~(t.dead[:n] | t.hidden[:n] | t.disabled[:n])
        walked_by = np.hypot(step[:, 0], step[:, 2])
        walked = live & (walked_by > self.WALK_MIN) & (walked_by < self.WALK_MAX_SPEED * elapsed)
        moving = soma.moving_rows()
        if not moving.size and not walked.any():
            self._touching = set()
            return
        self.passes += 1
        half_h = t.sprite_height[:n] * 0.5
        extent = np.stack((np.full(n, self.HALF_WIDTH), half_h, np.full(n, self.HALF_WIDTH)), 1)
        mlo, mhi = pos - extent, pos + extent
        pairs = set()
        if moving.size:
            blo, bhi = soma.row_boxes(moving)
            a, b = _overlapping(blo, bhi, mlo, mhi, live)
            pairs.update(zip(moving[a].tolist(), b.tolist()))
        if walked.any():
            solid = soma.solid_rows()
            if solid.size:
                blo, bhi = soma.row_boxes(solid)
                a, b = _overlapping(blo, bhi, mlo, mhi, walked)
                pairs.update(zip(solid[a].tolist(), b.tolist()))
        touching = set()
        if pairs:
            self.pairs_met += len(pairs)
            velocity = step / elapsed
            for body, row in sorted(pairs):
                monster = t.monsters[row]
                if monster.properties.get('dead'):
                    continue
                if self._meet(soma, body, row, monster, extent[row], velocity[row]):
                    touching.add((body, id(monster)))
        self._touching = touching

    def _meet(self, soma, body, row, monster, extent, mvel):
        """The body in *body* and the monster in table row *row*; True if
        they are in contact."""
        centre = np.array([float(v) for v in monster.pos])
        rows = np.array([body])
        normal, depth = soma.meet_box(rows, centre, extent)
        n, depth = normal[0], float(depth[0])
        if not depth > 0.0:
            return False
        vel, mass, heavy, blame = soma.row_state(rows)
        vel, mass, heavy, blame = vel[0], float(mass[0]), bool(heavy[0]), bool(blame[0])
        mmass = float(self.ai.table.mass[row])
        closing = float((vel - mvel) @ n)
        flying = bool(self.ai.table.flying[row])
        first = (body, id(monster)) not in self._touching
        source = self._source(soma, body, blame)
        if first and closing > 0.0:
            damage = impact_damage(mass, closing)
            if damage > 0 and self._hurt(monster, damage, blame, source):
                return True
        speed = float(vel @ n)
        if heavy and speed > soma.CRUSH_SPEED and self._pinned(soma, body, centre, extent, n, depth):
            self._hurt(monster, CRUSH_DAMAGE, blame, source)
            return True
        if heavy:
            if speed > 0.0 or float(mvel @ n) < 0.0:
                # It shoves the monster out of its way -- held off it
                # instead where the monster has nowhere to go.
                if not self._shove(monster, row, n, depth, flying):
                    soma.meet_monster(body, n, 0.0, depth)
            return True
        pinned = self._pinned(soma, body, centre, extent, n, depth)
        if closing > 0.0:
            # Momentum shared: the two go on together at the speed it gives.
            shared = 0.0 if pinned else closing * mass / (mass + mmass)
            if shared > 0.0:
                if abs(float(n[1])) > 0.7:
                    # From above or below: a flyer gives way (a shove is
                    # across the floor); a walker stands on its floor.
                    if not (flying and self._shove(monster, row, n, depth, True)):
                        shared = 0.0
                else:
                    self.ai.knock_back(monster, float(n[0]), float(n[2]), shared)
            soma.meet_monster(body, n, float(mvel @ n) + shared, depth)
        else:
            # The monster walked into it: pushed by momentum, out of its way.
            away = -float(mvel @ n)
            flat = np.array([-n[0], 0.0, -n[2]])
            length = float(np.linalg.norm(flat))
            if length > 1e-6 and away > 0.0:
                flat /= length
                soma.pushed_by_monster(body, flat, push_speed(away, mass, mmass), depth)
            else:
                soma.meet_monster(body, n, 0.0, depth)
        return True

    def _pinned(self, soma, body, centre, extent, n, depth):
        """Whether the monster at *centre* has nothing to give along *n*
        (from the body toward it): a wall, floor or ceiling, or another heavy
        body, *depth* further on."""
        shift = n * (depth + 1.0)
        inset = np.full(3, self.PIN_INSET)
        inset[int(np.argmax(np.abs(n)))] = 0.0
        lo = centre - extent + inset + shift
        hi = centre + extent - inset + shift
        return soma.box_in_world(lo, hi) or soma.heavy_in_box(lo, hi, exclude=body)

    def _shove(self, monster, row, n, depth, flying):
        """Put *monster* out of a heavy body along *n*, by *depth*: across
        the floor for a walker, any way for a flyer. False if a wall is in
        the way."""
        ai = self.ai
        x, y, z = (float(v) for v in monster.pos)
        dx, dy, dz = (float(v) * (depth + 1.0) for v in n)
        if not flying:
            flat = math.hypot(dx, dz)
            if flat < 1e-6:
                return False
            dy = 0.0
        nx, ny, nz = x + dx, y + dy, z + dz
        if ai._monster_overlaps_wall(nx, ny, nz, MONSTER_WALL_MARGIN):
            return False
        if flying:
            import glm
            at = ai._floor_clamp(monster, glm.vec3(nx, ny, nz))
            if dy < 0.0 and float(at.y) > ny + 0.5:
                return False                    # the floor is in the way
            nx, ny, nz = float(at.x), float(at.y), float(at.z)
        monster.pos = [nx, ny, nz]
        ai.table.pos[row] = (nx, ny, nz)
        return True

    @staticmethod
    def _source(soma, body, blame):
        return None if blame else soma.row_centre(body)

    def _hurt(self, monster, damage, blame, source):
        """*damage* to *monster* from a body; True if it died of it."""
        ai = self.ai
        if blame:
            player = ai.lt.player_runtime.player
            source = None if player is None else tuple(float(v) for v in player.pos)
        ai._apply_monster_damage(monster, int(damage), attacker=None, source=source)
        props = monster.properties
        if props.get('dead'):
            return True
        if blame:
            # The player's doing, as a blast the player set off: it turns on
            # the player.
            props.pop('_aggro_target', None)
            props['awake'] = True
        return False


def _overlapping(blo, bhi, mlo, mhi, mask):
    """``(a, b)``: the body boxes ``blo[a]..bhi[a]`` that overlap the monster
    boxes ``mlo[b]..mhi[b]`` with ``mask[b]`` set."""
    cand = np.flatnonzero(mask)
    if not cand.size or not len(blo):
        empty = np.empty(0, dtype=np.int64)
        return empty, empty
    lo, hi = mlo[cand], mhi[cand]
    hit = np.all((blo[:, None, :] <= hi[None, :, :]) & (bhi[:, None, :] >= lo[None, :, :]),
                 axis=2)
    a, b = np.nonzero(hit)
    return a, cand[b]


def mass_of(table, monster):
    """*monster*'s mass (kg): its table row's, else from its type."""
    row = table.row_of.get(id(monster))
    if row is not None and row < table.count and table.monsters[row] is monster:
        return float(table.mass[row])
    return monster_mass(monster.properties)
