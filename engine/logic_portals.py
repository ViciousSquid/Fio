"""Portal runtime delegated from LogicThread.

Owns portal topology caching, portal fade/transit state, player transit and
projectile transit. LogicThread remains the tick-order orchestrator.

Transit follows Portal 2's linked portals (``prop_linked_portal_door``):
the player goes through when the middle of the hull crosses an active,
linked aperture from its front to its back -- moving into it. There is no
cooldown. The player comes out in front of the other portal, as far in front
of it as they had gone past the first, moving away from it, so the same rule
cannot take them straight back; walking back into it does, at once. (A 0.5 s
cooldown on both portals used to stop the bounce instead, and with it any
real transit in that time: turn round inside half a second and the portal
you had just come out of was a wall.)

Active, linked portals also cut a hole in the wall they stand on for the
player (:meth:`LogicPortals.player_holes`, :mod:`engine.portal_holes`), so a
portal set on a wall can be walked into. When a hole the player is standing
in goes -- its portal closes or loses its partner, or a mover carries it off,
turns it (a turned portal cuts no hole) or it is resized -- and leaves the
player inside the wall, they are pushed back out in front of the plane that
cut it (:meth:`LogicPortals.release_player_from_closed_holes`). A player the
portal's new hole still holds, or who is clear of the old one, stays put.

Around a transit (Prey's portals, clean-room):

* **Safe exit.** Where the player would come out, the hull is tested against
  the walls the player collides with (with the portals' holes cut out); if it
  does not fit, they come out just in front of the exit portal instead, then
  shifted along its up axis either way. If nothing fits they come out where
  the transit put them and a developer warning is printed. A body is placed
  the same way.
* **Gravity.** In a world with gravity volumes the player takes the gravity
  of the volume at the exit at once (``GravityVolumes.take_player``).
* **Bodies.** Physics props and physics brushes go through an open portal
  too: a body whose leading face crosses the aperture from the front comes
  out of the partner, wholly in front of it, with its turn, velocity and
  spin carried through the pair (and the portals' own motion). Only bodies
  near an open aperture are looked at; a body that does not fit in the
  aperture where its face crosses the plane does not go through.
* **Noise.** A player's transit is heard at both ends by monsters that can
  hear (``LogicCombat._emit_noise_event``).
* **Transit sound.** A pair may play a sound at both ends on each transit
  (``transit_sound`` on either portal): none by default.
* **Exit push.** A body in the player's way at the exit is pushed out of it,
  gently; a monster in the way is queued for the monster code
  (:meth:`LogicPortals.drain_monster_exit_pushes`, plugin event
  ``portal_exit_push``).
* **Auto-open.** A portal with ``auto_open`` opens its group while the
  player is within ``auto_open_distance`` of any of its portals and closes it
  beyond, firing OnEnabled / OnDisabled. Off by default.

None of it costs anything on a map whose portals do not use it: no open pair
or no body, no body test; no ``auto_open``, no distance test; no sound,
nothing queued.
"""

from __future__ import annotations

import math
from collections import deque

import glm
import numpy as np

from .portal_transform import (
    map_point as portal_map_point,
    map_direction as portal_map_direction,
    to_local as portal_to_local,
    from_local as portal_from_local,
)
from .portal_holes import PortalHole, carve_gathered, hole_box
from .portal_sight import PortalSight

try:
    from editor.debug_console import debug_log
except ImportError:
    def debug_log(category, message):
        print(f"[{category}] {message}")

try:
    from editor.portal_links import portal_group, set_group_active
except ImportError:  # pragma: no cover - the editor package ships with the engine
    portal_group = set_group_active = None


_PORTAL_PLAYER_EXIT_EPSILON = 0.05
#: How far in front of the plane a player pushed out of a hole that has
#: gone is left, past the hull's own depth.
_PORTAL_RELEASE_CLEARANCE = 0.5

#: Safe exit: how far in front of the exit portal, past the hull's own depth,
#: a player who does not fit where the transit put them is tried; the step
#: along the portal's up axis between later tries, and how many each way.
_SAFE_EXIT_CLEARANCE = 1.0
_SAFE_EXIT_STEP = 16.0
_SAFE_EXIT_STEPS = 8
#: Overlap with a wall the fit test lets pass (resting contact, rounding).
_SAFE_EXIT_SKIN = 0.5

#: How far a transit is heard, as a share of a monster's hearing range
#: (gunfire is 1.0, a splash 0.7).
_TRANSIT_LOUDNESS = 0.6
#: A transit sound's reach (units), as a Speaker's radius.
_TRANSIT_SOUND_RADIUS = 512.0

#: Exit push: the speed a body in the player's way at the exit is given out
#: of it (units a second, along the exit's normal), and the push queued for a
#: monster in the way.
_EXIT_PUSH_BODY_SPEED = 150.0
_EXIT_PUSH_MONSTER_SPEED = 200.0

#: Bodies: how far in front of and behind an open aperture a body is looked
#: at (one moving further than this in a tick is not seen to cross), how far
#: its leading face may sit in a wall the portal is flush with and still
#: count as in front, and how far clear of the exit plane it comes out.
_BODY_NEAR = 256.0
_BODY_FACE_TOLERANCE = 1.0
_BODY_EXIT_CLEARANCE = 1.0
#: How far past the aperture's edge a body's box may reach where it crosses
#: and still go through (resting contact with a floor level with the edge).
_BODY_EDGE_TOLERANCE = 1.0
#: Candidates near one aperture from which the crossing test runs on NumPy;
#: below it, a Python loop (a few bodies cost less that way).
_BODY_VECTOR_FROM = 16

#: Auto-open: an open group closes only this far past its distance, so a
#: player standing on the line does not flicker it.
_AUTO_OPEN_HYSTERESIS = 16.0
_AUTO_OPEN_DEFAULT_DISTANCE = 512.0


def _portal_turn(a_basis, b_basis):
    """The 3x3 rotation (rows) a direction goes through portal A to B by:
    :func:`engine.portal_transform.map_direction` as a matrix -- right and
    normal negated between the frames."""
    (r1, u1, n1), (r2, u2, n2) = a_basis, b_basis
    return tuple(
        tuple(-r2[i] * r1[j] + u2[i] * u1[j] - n2[i] * n1[j] for j in range(3))
        for i in range(3))


def _quat_from_matrix(m):
    """The unit quaternion ``(w, x, y, z)`` of a rotation matrix (rows), in
    :func:`engine.physics.rigid.qmat`'s convention."""
    (m00, m01, m02), (m10, m11, m12), (m20, m21, m22) = m
    trace = m00 + m11 + m22
    if trace > 0.0:
        s = math.sqrt(trace + 1.0) * 2.0
        q = (0.25 * s, (m21 - m12) / s, (m02 - m20) / s, (m10 - m01) / s)
    elif m00 > m11 and m00 > m22:
        s = math.sqrt(max(1e-12, 1.0 + m00 - m11 - m22)) * 2.0
        q = ((m21 - m12) / s, 0.25 * s, (m01 + m10) / s, (m02 + m20) / s)
    elif m11 > m22:
        s = math.sqrt(max(1e-12, 1.0 + m11 - m00 - m22)) * 2.0
        q = ((m02 - m20) / s, (m01 + m10) / s, 0.25 * s, (m12 + m21) / s)
    else:
        s = math.sqrt(max(1e-12, 1.0 + m22 - m00 - m11)) * 2.0
        q = ((m10 - m01) / s, (m02 + m20) / s, (m12 + m21) / s, 0.25 * s)
    length = math.sqrt(q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]) or 1.0
    return (q[0] / length, q[1] / length, q[2] / length, q[3] / length)


def _qmul(a, b):
    aw, ax, ay, az = a
    bw, bx, by, bz = b
    return (aw * bw - ax * bx - ay * by - az * bz,
            aw * bx + ax * bw + ay * bz - az * by,
            aw * by - ax * bz + ay * bw + az * bx,
            aw * bz + ax * by - ay * bx + az * bw)


def _qmat(q):
    w, x, y, z = q
    return ((1 - 2 * (y * y + z * z), 2 * (x * y - w * z), 2 * (x * z + w * y)),
            (2 * (x * y + w * z), 1 - 2 * (x * x + z * z), 2 * (y * z - w * x)),
            (2 * (x * z - w * y), 2 * (y * z + w * x), 1 - 2 * (x * x + y * y)))


def _turn(m, v):
    """*v* turned by the 3x3 *m* (rows)."""
    return (m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
            m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
            m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2])


def _reach(axis, half):
    """How far a world box of half size *half* reaches along unit *axis*."""
    return (abs(axis[0]) * half[0] + abs(axis[1]) * half[1]
            + abs(axis[2]) * half[2])


def _player_half(player):
    """The player's hull as a world half size ``(x, y, z)``, stood up in its
    gravity frame (a sideways frame lays the tall axis along the world's
    x or z), or None for a player without one."""
    half = getattr(player, '_half', None)
    if half is None:
        return None
    h = (float(half.x), float(half.y), float(half.z))
    frame = getattr(player, 'gravity_frame', None)
    if frame is not None:
        h = tuple(abs(v) for v in frame.to_world(*h))
    return h


def _auto_open_distance(portal):
    try:
        value = float(portal.properties.get('auto_open_distance',
                                            _AUTO_OPEN_DEFAULT_DISTANCE))
    except (TypeError, ValueError):
        return _AUTO_OPEN_DEFAULT_DISTANCE
    return value if math.isfinite(value) and value > 0.0 else 0.0


def _box_meets_shape(lo, hi, shape, skin):
    """Whether the world box ``lo..hi`` (shrunk by *skin*) meets the solid
    *shape* (``engine.brush_placement.collision_shape``: planes, triangles,
    bounds, frame). Separated when every corner is outside one face; a shape
    without faces (a model's mesh) is met by its bounds."""
    planes, _triangles, bounds, frame = shape
    xs = (lo[0] + skin, hi[0] - skin)
    ys = (lo[1] + skin, hi[1] - skin)
    zs = (lo[2] + skin, hi[2] - skin)
    corners = [(x, y, z) for x in xs for y in ys for z in zs]
    if frame is not None:
        corners = [frame.to_shape(*c) for c in corners]
    if not planes:
        if not bounds:
            return False
        blo, bhi = bounds
        for i in range(3):
            if (max(c[i] for c in corners) <= blo[i]
                    or min(c[i] for c in corners) >= bhi[i]):
                return False
        return True
    for nx, ny, nz, d in planes:
        if min(nx * c[0] + ny * c[1] + nz * c[2] for c in corners) - d >= 0.0:
            return False
    return True


class LogicPortals:
    """Runtime mechanics for world portals."""

    def __init__(self, logic, *, portal_type=None):
        self.logic = logic
        self.portal_type = portal_type
        self.portal_things = []
        self.portal_target_things = []
        self.portal_slots = np.empty(0, dtype=np.int32)
        self.portal_target_slots = np.empty(0, dtype=np.int32)
        self._portal_prev_player_pos = None
        #: id(portal) -> (frame key, PortalHole or None, plane): each
        #: portal's hole, rebuilt only when the portal moves, turns or is
        #: resized, with the plane ``(origin, normal)`` that cut it.
        self._holes = {}
        #: The open pairs as engine.portal_sight sees through them, and which
        #: pairs it was made for (None: none yet).
        self.sight = None
        self._sight_signature = None
        #: ``(hole, plane)`` for each hole handed to the player's physics
        #: last tick, and each one a transit since then fitted the player
        #: among: one gone this tick lets the player out first if they are
        #: left in its wall (release_player_from_closed_holes).
        self._last_holes = []
        #: The portals parented to a mover (``parent_mover``), found when
        #: the links are built. Only these can move, so only these pay for
        #: the moving-portal tests: with none, a tick costs what it did
        #: before portals could move.
        self._carried = ()
        #: id(portal) -> (pos, basis) where each carried portal stood at the
        #: end of last tick's update: it is crossed relative to itself, and
        #: moves what goes through it with it.
        self._frames = {}
        #: id(portal) -> where each body near its aperture was last tick, in
        #: the portal's frame: ``(s, right, up)`` -- how far its leading face
        #: was in front of the plane, and its centre across the aperture.
        #: ``{id(entity): (s, right, up)}`` for a few, ``(sorted ids, rows)``
        #: arrays for many. Only portals open last tick with bodies near
        #: them have one.
        self._body_sides = {}
        #: Soma's ``physics_steps`` when the bodies were last looked at: they
        #: move only on a physics step (30 Hz), so a logic tick between two
        #: steps has nothing new to find (``_update_bodies``).
        self._body_step = -1
        #: ``(portal, group, distance)`` for each linked group with an
        #: ``auto_open`` portal, found when the links are built. Empty: the
        #: distance test costs nothing.
        self._auto_open = ()
        #: ``(monster, (vx, vy, vz), exit portal)`` for each monster that
        #: stood in the player's way at an exit: the monster code applies the
        #: push (:meth:`drain_monster_exit_pushes`). Bounded: unread, the
        #: oldest go.
        self.monster_exit_pushes = deque(maxlen=32)

    def rebuild_links(self):
        """Resolve portal_target names to paired portal slots."""
        logic = self.logic
        Portal = self.portal_type

        self.portal_things = []
        self.portal_target_things = []
        portal_slots = []
        portal_target_slots = []

        name_to_slot = {
            t.properties.get("name"): slot
            for slot, t in enumerate(logic.editor_state.things)
            if t.properties.get("name")
        }

        for slot, thing in enumerate(logic.editor_state.things):
            if not (Portal and isinstance(thing, Portal)):
                continue

            self.portal_things.append(thing)
            portal_slots.append(slot)

            target_name = thing.properties.get("portal_target", "")
            target_slot = name_to_slot.get(target_name, -1)
            if (
                target_slot >= 0
                and Portal
                and isinstance(logic.editor_state.things[target_slot], Portal)
            ):
                portal_target_slots.append(target_slot)
                self.portal_target_things.append(logic.editor_state.things[target_slot])
            else:
                portal_target_slots.append(-1)
                self.portal_target_things.append(None)

        self.portal_slots = np.asarray(portal_slots, dtype=np.int32)
        self._carried = tuple(
            p for p in self.portal_things if p.properties.get("parent_mover"))
        self._frames = {}
        self._set_sight(None)
        self._body_sides = {}
        self._body_step = -1
        self.portal_target_slots = np.asarray(
            portal_target_slots, dtype=np.int32
        )
        self._auto_open = self._auto_open_groups()

    def _auto_open_groups(self):
        """``(portal, group, distance)`` per linked group with an
        ``auto_open`` portal: *portal* is the first of those (it fires the
        outputs), *distance* the furthest any of them asks for."""
        auto = [p for p in self.portal_things if p.properties.get('auto_open')]
        if not auto or portal_group is None:
            return ()
        things = self.logic.editor_state.things
        groups = []
        seen = set()
        for portal in auto:
            if id(portal) in seen:
                continue
            group = tuple(portal_group(portal, things))
            seen.update(id(p) for p in group)
            asking = [p for p in group if p.properties.get('auto_open')]
            distance = max(_auto_open_distance(p) for p in asking)
            groups.append((asking[0], group, distance))
        return tuple(groups)

    def reset_session(self):
        """Reset transit state and restore portal fade state."""
        logic = self.logic
        Portal = self.portal_type

        self._portal_prev_player_pos = None
        self._last_holes = []
        self._frames = {}
        self._body_sides = {}
        self._body_step = -1
        self.monster_exit_pushes.clear()
        self._set_sight(None)

        if Portal is not None:
            for thing in logic.editor_state.things:
                if isinstance(thing, Portal):
                    active = thing.is_active()
                    thing._fade_alpha = 1.0 if active else 0.0
                    thing._fade_target = thing._fade_alpha

    def note_player_teleported(self):
        """Invalidate the previous movement segment after a non-portal teleport."""
        self._portal_prev_player_pos = None

    def _open_holes(self):
        """``(portal, hole, plane)`` for each active, linked portal with a
        hole; *plane* is ``(origin, normal)`` where the portal stood when
        the hole was cut."""
        holes = []
        if not len(self.portal_things):
            return holes
        for portal, target in zip(self.portal_things, self.portal_target_things):
            if target is None or not portal.is_active() or not target.is_active():
                continue
            pos = portal.pos
            key = (float(pos[0]), float(pos[1]), float(pos[2]),
                   tuple(portal.properties.get('rotation') or ()),
                   portal.get_width(), portal.get_height())
            kept = self._holes.get(id(portal))
            if kept is None or kept[0] != key:
                basis = portal.get_basis()
                box = hole_box(pos, basis, portal.get_width(), portal.get_height())
                plane = ((key[0], key[1], key[2]),
                         tuple(float(v) for v in basis[2]))
                kept = (key, None if box is None else PortalHole(*box), plane)
                self._holes[id(portal)] = kept
            if kept[1] is not None:
                holes.append((portal, kept[1], kept[2]))
        return holes

    def player_holes(self):
        """The holes the active, linked portals cut in their walls for the
        player this tick (engine.portal_holes): a portal the player can go
        through can be walked into, whatever wall it stands on."""
        return [hole for _portal, hole, _plane in self._open_holes()]

    def release_player_from_closed_holes(self):
        """Before the player's physics: the holes open this tick, as
        :meth:`player_holes` gives them -- after letting the player out of
        any hole handed to last tick's physics that has gone since.

        A hole goes when its portal closes or loses its partner, or is moved,
        turned (a turned portal cuts none) or resized, which cuts a new one.
        The player is pushed out only if they would be left inside a wall:
        the hull, where it stands now (after last tick's movement and any
        transit), is in the old hole and does not fit among the walls with
        this tick's holes cut out. Then it goes out in front of the plane
        that cut the old hole. A player who is clear of the old hole (gone
        through, walked out) or whom the new hole still holds (a portal
        carried with them) is not moved. Nothing is tested on a tick when
        every hole is the one handed out last tick."""
        opened = self._open_holes()
        holes = [hole for _portal, hole, _plane in opened]
        last = self._last_holes
        self._last_holes = [(hole, plane) for _portal, hole, plane in opened]
        if not last:
            return holes
        gone = [(hole, plane) for hole, plane in last
                if not any(hole is h for h in holes)]
        if not gone:
            return holes
        player = self.logic.player_runtime.player
        half = None if player is None else _player_half(player)
        if half is None:
            return holes
        for hole, (origin, normal) in gone:
            p = player.pos
            c = (float(p.x), float(p.y), float(p.z))
            lo = (c[0] - half[0], c[1] - half[1], c[2] - half[2])
            hi = (c[0] + half[0], c[1] + half[1], c[2] + half[2])
            if not hole.touches(lo + hi) or self._box_fits(lo, hi, holes):
                continue
            nx, ny, nz = normal
            ahead = ((c[0] - origin[0]) * nx + (c[1] - origin[1]) * ny
                     + (c[2] - origin[2]) * nz)
            push = _reach(normal, half) + _PORTAL_RELEASE_CLEARANCE - ahead
            if push > 0.0:
                player.pos = glm.vec3(c[0] + nx * push, c[1] + ny * push,
                                      c[2] + nz * push)
                self.note_player_teleported()
                debug_log("Portal", "Player pushed out of a portal hole "
                          "that has gone")
        return holes

    def clear_links(self):
        """Release play-session portal topology references."""
        self._holes.clear()
        self._last_holes = []
        self._carried = ()
        self._frames = {}
        self._body_sides = {}
        self._body_step = -1
        self._auto_open = ()
        self.monster_exit_pushes.clear()
        self._set_sight(None)
        self.portal_things = []
        self.portal_target_things = []
        self.portal_slots = np.empty(0, dtype=np.int32)
        self.portal_target_slots = np.empty(0, dtype=np.int32)

    def update(self, delta: float):
        """Open or close the ``auto_open`` groups, then detect and execute
        the player's transit, then the bodies', through active portal
        pairs."""
        logic = self.logic
        Portal = self.portal_type

        if Portal is None or not logic.player_runtime.player:
            return
        if not len(self.portal_things):
            return

        if self._auto_open:
            self._update_auto_open(logic.player_runtime.player.pos)

        for portal in self.portal_things:
            portal.tick_fade(delta)

        # The open pairs, as monsters (and bots) see, shoot and walk through
        # them (engine.portal_sight): made again only when which pairs are
        # open changes, or a carried portal among them may have moved.
        pairs = self._open_pairs()
        signature = tuple(id(a) for a, _b in pairs)
        if signature != self._sight_signature or (
                self._carried and any(a in self._carried or b in self._carried
                                      for a, b in pairs)):
            self._sight_signature = signature
            self._set_sight(pairs)

        cur = (
            float(logic.player_runtime.player.pos.x),
            float(logic.player_runtime.player.pos.y),
            float(logic.player_runtime.player.pos.z),
        )
        prev = self._portal_prev_player_pos
        if prev is None:
            prev = cur

        for portal_index, _portal_slot in enumerate(self.portal_slots):
            portal_a = self.portal_things[portal_index]
            if not portal_a.is_active():
                continue
            if portal_index >= len(self.portal_target_slots):
                continue

            target_slot = int(self.portal_target_slots[portal_index])
            if target_slot < 0:
                continue

            portal_b = self.portal_target_things[portal_index]
            if portal_b is None or not portal_b.is_active():
                continue

            # Front to back across the aperture: moving into it. Coming out
            # of portal_b leaves the player in front of it moving away, so
            # this cannot fire for it again until they turn back into it.
            # Relative to the portal: the player's last position against
            # where the portal stood then, this one against where it stands
            # now, so a portal a mover carries onto the player takes them.
            hit = self._crossing(portal_a, prev, cur)
            if hit is None:
                continue

            self._execute_player_transit(portal_a, portal_b, hit=hit, delta=delta)

            if logic.io_manager:
                logic.io_manager.fire_output(portal_a, "OnTeleport")
                logic.io_manager.fire_output(portal_a, "OnPlayerEnter")

            debug_log(
                "Portal",
                f"Player transited '{portal_a.properties.get('name')}' -> "
                f"'{portal_b.properties.get('name')}'",
            )
            break

        self._portal_prev_player_pos = (
            float(logic.player_runtime.player.pos.x),
            float(logic.player_runtime.player.pos.y),
            float(logic.player_runtime.player.pos.z),
        )
        # Bodies after the player, against the frames the portals stood in
        # last tick (a carried portal's motion goes into what it throws).
        self._update_bodies(delta, pairs)
        if self._carried:
            self._frames = {id(p): self._frame(p) for p in self._carried}

    # -- auto-open ---------------------------------------------------------------

    def _update_auto_open(self, player_pos):
        """Open each ``auto_open`` group while the player is within its
        distance of any of its portals; close it beyond (with a little
        slack, so standing on the line does not flicker it)."""
        logic = self.logic
        if set_group_active is None:
            return
        px, py, pz = float(player_pos[0]), float(player_pos[1]), float(player_pos[2])
        for portal, group, distance in self._auto_open:
            active = portal.is_active()
            reach = distance + (_AUTO_OPEN_HYSTERESIS if active else 0.0)
            reach_sq = reach * reach
            near = False
            for p in group:
                ox, oy, oz = p.pos
                dx, dy, dz = px - float(ox), py - float(oy), pz - float(oz)
                if dx * dx + dy * dy + dz * dz <= reach_sq:
                    near = True
                    break
            if near == active:
                continue
            set_group_active(portal, logic.editor_state.things, near)
            name = portal.properties.get('name', 'unnamed')
            debug_log("Portal", f"'{name}' auto-{'opened' if near else 'closed'}")
            if logic.io_manager:
                logic.io_manager.fire_output(
                    portal, "OnEnabled" if near else "OnDisabled")

    # -- bodies -------------------------------------------------------------------

    def _open_pairs(self):
        """``(portal, partner)`` for each active portal whose partner is
        active: the apertures something can go through this tick."""
        pairs = []
        for portal, target in zip(self.portal_things, self.portal_target_things):
            if target is not None and portal.is_active() and target.is_active():
                pairs.append((portal, target))
        return pairs

    def _set_sight(self, pairs):
        """A new sight table for *pairs* (None: none), handed to the monster
        AI by swapping one reference (it reads it on its own thread)."""
        sight = None
        if pairs:
            sight = PortalSight()
            sight.rebuild(pairs)
        if pairs is None:
            self._sight_signature = None
        self.sight = sight
        ai = getattr(self.logic, 'monster_ai', None)
        if ai is not None:
            ai._portal_sight = sight

    def _update_bodies(self, delta, pairs=None):
        """Take each physics body (prop_physics, physics brush) whose leading
        face crossed an open aperture front to back since last tick through
        to the partner. Bodies are looked for only near open apertures
        (Soma's broad phase over its rows): with no body, or no open pair,
        nothing is done."""
        session = getattr(self.logic, 'session_runtime', None)
        world = getattr(session, 'physics_world', None)
        if world is None or not world.bodies:
            if self._body_sides:
                self._body_sides = {}
            return
        # Bodies move only on a physics step: between two (Soma steps at
        # 30 Hz, this at 60) they stand where they stood -- nothing to find.
        step = getattr(world, 'physics_steps', None)
        if step is not None:
            if step == self._body_step:
                return
            self._body_step = step
        if pairs is None:
            pairs = self._open_pairs()
        if not pairs:
            if self._body_sides:
                self._body_sides = {}
            return
        sides = {}
        moved = set()
        for portal, target in pairs:
            # The player's transit may have closed the pair since the list
            # was made (an OnTeleport output wired to Disable, no delay).
            if not (portal.is_active() and target.is_active()):
                continue
            near = self._bodies_near(world, portal)
            if near is None:
                continue
            frame, w2, h2, entities, centres, reach = near
            key = id(portal)
            before = self._body_sides.get(key)
            if len(entities) < _BODY_VECTOR_FROM:
                now, crossed = self._crossings_small(
                    frame, w2, h2, entities, centres, reach, before)
            else:
                now, crossed = self._crossings_many(
                    frame, w2, h2, entities, centres, reach, before)
            for index, reach_n in crossed:
                entity = entities[index]
                if id(entity) in moved:
                    continue
                if self._transit_body(world, entity, portal, target, delta, reach_n):
                    moved.add(id(entity))
            sides[key] = now
        if moved:
            self._refresh_moved(world, pairs, sides, moved)
        self._body_sides = sides

    @staticmethod
    def _bodies_near(world, portal):
        """``(frame, w2, h2, entities, centres, reach)`` for the bodies near
        *portal*'s aperture (Soma's broad phase), or None with none."""
        pos = portal.pos
        right, up, normal = portal.get_basis()
        w2 = portal.get_width() * 0.5
        h2 = portal.get_height() * 0.5
        box = tuple(abs(right[i]) * w2 + abs(up[i]) * h2 + abs(normal[i]) * _BODY_NEAR
                    for i in range(3))
        ox, oy, oz = float(pos[0]), float(pos[1]), float(pos[2])
        entities, centres, reach = world.portal_candidates(
            (ox - box[0], oy - box[1], oz - box[2]),
            (ox + box[0], oy + box[1], oz + box[2]))
        if not entities:
            return None
        return ((ox, oy, oz), (right, up, normal)), w2, h2, entities, centres, reach

    def _refresh_moved(self, world, pairs, sides, moved):
        """After bodies went through (*moved*: their ids), what each portal
        saw of them is where they were before -- or, for a portal looked at
        after the transit, where they are now. Each portal near where one
        of them is now sees afresh from where the bodies stand (no transit
        is taken on it), so a crossing on the next step is found; any other
        portal forgets them (what it had is not where they are). Only on a
        step something went through."""
        gone = None
        for portal, target in pairs:
            key = id(portal)
            if not (portal.is_active() and target.is_active()):
                # Closed by a transit handler after it was looked at: what
                # it saw is from before the transit -- forget it, or the
                # pair reopened would take a body it never saw cross.
                sides.pop(key, None)
                continue
            near = self._bodies_near(world, portal)
            if near is not None and any(id(e) in moved for e in near[3]):
                frame, w2, h2, entities, centres, reach = near
                crossings = (self._crossings_small
                             if len(entities) < _BODY_VECTOR_FROM
                             else self._crossings_many)
                sides[key] = crossings(frame, w2, h2, entities, centres,
                                       reach, None)[0]
                continue
            now = sides.get(key)
            if now is None:
                continue
            if isinstance(now, dict):
                for entity_id in moved:
                    now.pop(entity_id, None)
            else:
                if gone is None:
                    gone = np.fromiter(moved, dtype=np.int64, count=len(moved))
                ids, rows = now
                keep = ~np.isin(ids, gone)
                sides[key] = (ids[keep], rows[keep])

    @staticmethod
    def _crossings_small(frame, w2, h2, entities, centres, reach, before):
        """:meth:`_crossings_many` as a Python loop, for a few bodies."""
        (ox, oy, oz), (r, u, n) = frame
        now = {}
        crossed = []
        if before is not None and not isinstance(before, dict):
            before = dict(zip(before[0].tolist(), map(tuple, before[1].tolist())))
        edge = _BODY_EDGE_TOLERANCE
        for k, ((cx, cy, cz), half) in enumerate(zip(centres.tolist(), reach.tolist())):
            dx, dy, dz = cx - ox, cy - oy, cz - oz
            reach_n = _reach(n, half)
            s = (dx * n[0] + dy * n[1] + dz * n[2]) - reach_n + _BODY_FACE_TOLERANCE
            lr = dx * r[0] + dy * r[1] + dz * r[2]
            lu = dx * u[0] + dy * u[1] + dz * u[2]
            entity_id = id(entities[k])
            now[entity_id] = (s, lr, lu)
            if s >= 0.0 or before is None:
                continue
            was = before.get(entity_id)
            if was is None or not was[0] >= 0.0:
                continue
            # Where the face crossed the plane, between last tick and now.
            t = was[0] / (was[0] - s)
            xr = was[1] + (lr - was[1]) * t
            xu = was[2] + (lu - was[2]) * t
            ext_r, ext_u = _reach(r, half), _reach(u, half)
            if (ext_r <= w2 and ext_u <= h2
                    and abs(xr) + ext_r <= w2 + edge
                    and abs(xu) + ext_u <= h2 + edge):
                crossed.append((k, reach_n))
        return now, crossed

    @staticmethod
    def _crossings_many(frame, w2, h2, entities, centres, reach, before):
        """``(now, crossed)``: each body's ``(s, right, up)`` -- how far its
        leading face is in front of the aperture plane, and its centre
        across the aperture -- for next tick, and ``(index, reach along the
        normal)`` for each body whose face went from in front last tick to
        behind now, with its box no bigger than the aperture and inside it
        (to within _BODY_EDGE_TOLERANCE) where the face crossed the plane.
        Vectorised over the bodies."""
        (o, (r, u, n)) = frame
        d = centres - np.asarray(o)
        basis = np.asarray((r, u, n), dtype=np.float64)
        local = d @ basis.T
        extent = reach @ np.abs(basis).T
        s = local[:, 2] - extent[:, 2] + _BODY_FACE_TOLERANCE
        rows = np.column_stack((s, local[:, 0], local[:, 1]))
        ids = np.fromiter((id(e) for e in entities), dtype=np.int64, count=len(entities))
        order = np.argsort(ids)
        now = (ids[order], rows[order])
        if before is None:
            return now, []
        if isinstance(before, dict):
            nan3 = (np.nan, np.nan, np.nan)
            was = np.array([before.get(i, nan3) for i in ids.tolist()],
                           dtype=np.float64).reshape(len(ids), 3)
        else:
            known, known_rows = before
            if len(known):
                at = np.minimum(np.searchsorted(known, ids), len(known) - 1)
                was = np.where((known[at] == ids)[:, None], known_rows[at], np.nan)
            else:
                was = np.full((len(ids), 3), np.nan)
        ws = was[:, 0]
        crossing = (ws >= 0.0) & (s < 0.0)
        # Where the face crossed the plane (only rows that crossed count).
        t = np.divide(ws, ws - s, out=np.zeros_like(s), where=crossing)
        xr = was[:, 1] + (local[:, 0] - was[:, 1]) * t
        xu = was[:, 2] + (local[:, 1] - was[:, 2]) * t
        edge = _BODY_EDGE_TOLERANCE
        hit = (crossing
               & (extent[:, 0] <= w2) & (extent[:, 1] <= h2)
               & (np.abs(xr) + extent[:, 0] <= w2 + edge)
               & (np.abs(xu) + extent[:, 1] <= h2 + edge))
        found = np.flatnonzero(hit)
        return now, [(int(k), float(extent[k, 2])) for k in found.tolist()]

    def _transit_body(self, world, entity, portal_a, portal_b, delta, reach_n):
        """Take *entity*'s body through the pair: its centre mapped through
        and set wholly in front of the exit, its turn, velocity and spin
        turned through (less the entrance's motion where it crossed, plus the
        exit's at the matching point). Returns whether it went."""
        body = world.get_body(entity)
        if body is None:
            return False
        a_basis, b_basis = portal_a.get_basis(), portal_b.get_basis()
        centre = tuple(body.centre)
        local = portal_to_local(portal_a.pos, a_basis, centre)
        hit = (local[0], local[1], 0.0)
        va = self._point_velocity(portal_a, hit, delta)
        vb = self._point_velocity(portal_b, (-hit[0], hit[1], 0.0), delta)
        turn = _portal_turn(a_basis, b_basis)
        # Out of the exit wholly in front of it: the leading face, which
        # crossed the entrance, is now the trailing one, just clear of it.
        exit_local = (-local[0], local[1], reach_n + _BODY_EXIT_CLEARANCE)
        at = portal_from_local(portal_b.pos, b_basis, exit_local)
        q = _qmul(_quat_from_matrix(turn), tuple(body.orientation))
        # Its world box as it is turned now, for the fit test.
        size = body.half_extents
        if body.shape == 'sphere':
            box = (size[0], size[0], size[0])
        else:
            rot = _qmat(q)
            box = tuple(abs(rot[i][0]) * size[0] + abs(rot[i][1]) * size[1]
                        + abs(rot[i][2]) * size[2] for i in range(3))
        at = self._safe_exit(portal_b, at, box, (), "Body "
                             f"'{getattr(entity, 'properties', {}).get('name', '?')}'")
        v = body.velocity
        mv = _turn(turn, (v[0] - va[0], v[1] - va[1], v[2] - va[2]))
        velocity = (mv[0] + vb[0], mv[1] + vb[1], mv[2] + vb[2])
        spin = _turn(turn, tuple(body.angular_velocity))
        if not world.teleport_body(entity, at, q, velocity, spin):
            return False
        # The exit's gravity at once, with no grace from the entrance's.
        moved = getattr(world, 'gravity_moved', None)
        if moved is not None:
            moved(entity)
        self.logic._plugin_emit("portal_body_transit", entity=entity,
                                portal_from=portal_a, portal_to=portal_b)
        self._play_transit_sound(portal_a, portal_b)
        debug_log("Portal", f"Body '{getattr(entity, 'properties', {}).get('name', '?')}' "
                  f"transited '{portal_a.properties.get('name')}' -> "
                  f"'{portal_b.properties.get('name')}'")
        return True

    @staticmethod
    def _frame(portal):
        pos = portal.pos
        return ((float(pos[0]), float(pos[1]), float(pos[2])),
                portal.get_basis())

    def _crossing(self, portal, prev, cur):
        """The crossing, as the point in *portal*'s frame ``(right, up,
        0)``, if the move prev -> cur goes through its aperture front to
        back relative to the portal -- prev against where it stood last
        tick, cur against where it stands now. None otherwise. A portal no
        mover carries takes the plain test against its plane."""
        then = self._frames.get(id(portal))
        if then is None:
            hit = self._segment_crosses_aperture(portal, prev, cur)
            if hit is None:
                return None
            return portal_to_local(portal.pos, portal.get_basis(), hit)
        now = self._frame(portal)
        lp = portal_to_local(then[0], then[1], prev)
        lc = portal_to_local(now[0], now[1], cur)
        if not (lp[2] >= 0.0 and lc[2] < 0.0):
            return None
        t = lp[2] / (lp[2] - lc[2])
        t = min(1.0, max(0.0, t))
        right = lp[0] + (lc[0] - lp[0]) * t
        up = lp[1] + (lc[1] - lp[1]) * t
        if (abs(right) <= portal.get_width() * 0.5
                and abs(up) <= portal.get_height() * 0.5):
            return (right, up, 0.0)
        return None

    def _point_velocity(self, portal, local, delta):
        """How fast the point *local* of *portal*'s frame moved over the
        last tick (zero for a portal that stands still)."""
        then = self._frames.get(id(portal))
        if then is None or not delta or delta <= 0.0:
            return (0.0, 0.0, 0.0)
        now = self._frame(portal)
        if then == now:
            return (0.0, 0.0, 0.0)
        a = portal_from_local(then[0], then[1], local)
        b = portal_from_local(now[0], now[1], local)
        return ((b[0] - a[0]) / delta, (b[1] - a[1]) / delta,
                (b[2] - a[2]) / delta)

    @staticmethod
    def _segment_crosses_aperture(portal, prev, cur):
        """Return the crossing point if prev->cur crosses front-to-back."""
        nx, ny, nz = portal.get_normal()
        ox, oy, oz = portal.pos
        s_prev = (
            (prev[0] - ox) * nx
            + (prev[1] - oy) * ny
            + (prev[2] - oz) * nz
        )
        s_cur = (
            (cur[0] - ox) * nx
            + (cur[1] - oy) * ny
            + (cur[2] - oz) * nz
        )

        if not (s_prev >= 0.0 and s_cur < 0.0):
            return None

        denom = s_prev - s_cur
        t = s_prev / denom if denom > 1e-9 else 0.0
        t = min(1.0, max(0.0, t))

        hit = (
            prev[0] + (cur[0] - prev[0]) * t,
            prev[1] + (cur[1] - prev[1]) * t,
            prev[2] + (cur[2] - prev[2]) * t,
        )
        if portal.contains_point(hit[0], hit[1], hit[2], margin=0.0):
            return hit
        return None

    def _execute_player_transit(self, portal_a, portal_b, hit=None, delta=None):
        """Teleport the player through a portal pair.

        The velocity goes through relative to the portals: the entrance's
        own motion at the crossing (*hit*, in its frame) is taken off before
        it is turned through the pair, and the exit's motion at the matching
        point put on after -- what comes out of a portal a mover carries
        moves with it."""
        logic = self.logic
        player = logic.player_runtime.player
        if player is None:
            return

        p = player.pos
        before = (float(p.x), float(p.y), float(p.z))
        tx, ty, tz = portal_map_point(
            portal_a.pos,
            portal_a.get_basis(),
            portal_b.pos,
            portal_b.get_basis(),
            (float(p.x), float(p.y), float(p.z)),
        )
        va = vb = (0.0, 0.0, 0.0)
        if hit is not None:
            va = self._point_velocity(portal_a, hit, delta)
            vb = self._point_velocity(portal_b, (-hit[0], hit[1], 0.0), delta)
        vx, vy, vz = portal_map_direction(
            portal_a.get_basis(),
            portal_b.get_basis(),
            (
                float(player.velocity.x) - va[0],
                float(player.velocity.y) - va[1],
                float(player.velocity.z) - va[2],
            ),
        )
        vx, vy, vz = vx + vb[0], vy + vb[1], vz + vb[2]

        bnx, bny, bnz = portal_b.get_normal()
        mapped = (
            tx + bnx * _PORTAL_PLAYER_EXIT_EPSILON,
            ty + bny * _PORTAL_PLAYER_EXIT_EPSILON,
            tz + bnz * _PORTAL_PLAYER_EXIT_EPSILON,
        )
        # The hull in the frame the player is in: the one it keeps at the
        # exit unless it is stood up in the exit's gravity, which is taken
        # only where that hull fits (engine.gravity_frame).
        half = _player_half(player)
        if half is not None:
            opened = self._open_holes()
            mapped = self._safe_exit(
                portal_b, mapped, half,
                [hole for _portal, hole, _plane in opened], "Player")
            # The hull may be left in one of these holes (the exit's, opened
            # after the physics by auto-open): kept for the next release, as
            # if handed to physics, so it lets the player out if it goes.
            last = self._last_holes
            for _portal, hole, plane in opened:
                if not any(hole is h for h, _plane in last):
                    last.append((hole, plane))
        player.pos = glm.vec3(*mapped)
        player.velocity = glm.vec3(vx, vy, vz)

        self._map_player_view(portal_a, portal_b)

        # The exit's gravity at once, with no grace from the entrance's.
        gravity = getattr(logic, 'gravity_runtime', None)
        if gravity is not None and gravity.active:
            from .gravity_volumes import AFFECTS_PLAYER
            gravity.take_player(gravity.volume_at(*mapped, who=AFFECTS_PLAYER))

        logic._plugin_emit(
            "portal_transit",
            portal_from=portal_a,
            portal_to=portal_b,
        )

        half = _player_half(player)
        if half is not None:
            self._push_from_exit(portal_b, mapped, half)
        self._carry_held_through(portal_a, portal_b, delta, before, mapped)
        self._alert_monsters(portal_a, mapped)
        self._play_transit_sound(portal_a, portal_b)

    # -- what the player carries --------------------------------------------------

    def held_box(self, entity, turn=None):
        """The world half size of *entity*'s physics body, turned by the 3x3
        *turn* when given, or None for an entity with no body."""
        session = getattr(self.logic, 'session_runtime', None)
        world = getattr(session, 'physics_world', None)
        body = world.get_body(entity) if world is not None else None
        if body is None:
            return None
        size = body.half_extents
        if body.shape == 'sphere':
            return (float(size[0]),) * 3
        q = tuple(body.orientation)
        if turn is not None:
            q = _qmul(_quat_from_matrix(turn), q)
        rot = _qmat(q)
        return tuple(abs(rot[i][0]) * size[0] + abs(rot[i][1]) * size[1]
                     + abs(rot[i][2]) * size[2] for i in range(3))

    def fits_aperture(self, portal, entity):
        """Whether *entity* (a carried Prop) goes through *portal*'s
        aperture as it is turned now: its body no wider and no taller than
        the aperture. One with no body always fits."""
        box = self.held_box(entity)
        if box is None:
            return True
        right, up, _normal = portal.get_basis()
        return (_reach(right, box) <= portal.get_width() * 0.5 + _BODY_EDGE_TOLERANCE
                and _reach(up, box) <= portal.get_height() * 0.5 + _BODY_EDGE_TOLERANCE)

    def segment_through(self, start, end):
        """The open aperture the segment *start* -> *end* goes into, front
        to back: ``(portal, partner, t)`` with *t* the fraction of the way
        where it crosses, or None. The nearest, when it crosses several."""
        best = None
        for portal, target in self._open_pairs():
            nx, ny, nz = portal.get_normal()
            ox, oy, oz = portal.pos
            s0 = ((start[0] - ox) * nx + (start[1] - oy) * ny + (start[2] - oz) * nz)
            s1 = ((end[0] - ox) * nx + (end[1] - oy) * ny + (end[2] - oz) * nz)
            if not (s0 >= 0.0 and s1 < 0.0):
                continue
            t = s0 / (s0 - s1) if s0 - s1 > 1e-9 else 0.0
            hit = tuple(start[i] + (end[i] - start[i]) * t for i in range(3))
            local = portal_to_local(portal.pos, portal.get_basis(), hit)
            if (abs(local[0]) > portal.get_width() * 0.5
                    or abs(local[1]) > portal.get_height() * 0.5):
                continue
            if best is None or t < best[2]:
                best = (portal, target, t)
        return best

    def take_held_through(self, entity, portal_a, portal_b, delta=None):
        """Take a held body (a Prop the player carries) through the pair
        once its leading face has gone into *portal_a*'s aperture, front to
        back, wholly inside it. The physics leaves held bodies out of the
        portals' own crossing test (the hands put them where they are), so
        the hands ask here. Returns whether it went."""
        session = getattr(self.logic, 'session_runtime', None)
        world = getattr(session, 'physics_world', None)
        body = world.get_body(entity) if world is not None else None
        if body is None or not (portal_a.is_active() and portal_b.is_active()):
            return False
        box = self.held_box(entity)
        right, up, normal = portal_a.get_basis()
        local = portal_to_local(portal_a.pos, (right, up, normal),
                                tuple(float(v) for v in body.centre))
        reach_n = _reach(normal, box)
        face = local[2] - reach_n + _BODY_FACE_TOLERANCE
        if local[2] < 0.0 or face >= 0.0:
            return False          # wholly behind it, or not into it yet
        w2, h2 = portal_a.get_width() * 0.5, portal_a.get_height() * 0.5
        ext_r, ext_u = _reach(right, box), _reach(up, box)
        if (abs(local[0]) + ext_r > w2 + _BODY_EDGE_TOLERANCE
                or abs(local[1]) + ext_u > h2 + _BODY_EDGE_TOLERANCE):
            return False
        return self._transit_body(world, entity, portal_a, portal_b, delta, reach_n)

    def map_through(self, portal_a, portal_b, point):
        """*point* carried through the pair."""
        return portal_map_point(portal_a.pos, portal_a.get_basis(),
                                portal_b.pos, portal_b.get_basis(), point)

    @staticmethod
    def yaw_turn(portal_a, portal_b):
        """How far a facing turns about the vertical going through the
        pair, in radians (as the player's view does)."""
        a_basis, b_basis = portal_a.get_basis(), portal_b.get_basis()
        normal = a_basis[2]
        into = (-normal[0], -normal[1], -normal[2])
        out = portal_map_direction(a_basis, b_basis, into)
        if abs(into[0]) + abs(into[2]) < 1e-6 or abs(out[0]) + abs(out[2]) < 1e-6:
            return 0.0
        return math.atan2(out[0], out[2]) - math.atan2(into[0], into[2])

    def _carry_held_through(self, portal_a, portal_b, delta, before, after):
        """The player has just gone through *portal_a*, from *before* to
        *after*: what they carry goes with them. A body still on the
        entrance side (nearer where the player was than where they are: the
        player backed in, or it had not reached the aperture yet) is taken
        through if it fits the aperture, and dropped where it is if it is
        wider or taller; one already through stays. Its hold turns no
        further for the view's turn through the pair, which its body has
        already been given."""
        props = getattr(self.logic, 'prop_runtime', None)
        prop = getattr(props, 'held', None)
        if prop is None:
            return
        session = getattr(self.logic, 'session_runtime', None)
        world = getattr(session, 'physics_world', None)
        body = world.get_body(prop) if world is not None else None
        if body is not None:
            centre = tuple(float(v) for v in body.centre)
            local = portal_to_local(portal_a.pos, portal_a.get_basis(), centre)
            near_old = sum((centre[i] - before[i]) ** 2 for i in range(3))
            near_new = sum((centre[i] - after[i]) ** 2 for i in range(3))
            if near_old < near_new and local[2] >= -_BODY_FACE_TOLERANCE:
                if not self.fits_aperture(portal_a, prop):
                    props.drop_held()
                    debug_log("Portal", "The carried prop is too big for "
                              f"'{portal_a.properties.get('name')}': dropped")
                    return
                reach_n = _reach(portal_a.get_basis()[2], self.held_box(prop))
                if not self._transit_body(world, prop, portal_a, portal_b,
                                          delta, reach_n):
                    props.drop_held()
                    return
        player = self.logic.player_runtime.player
        if getattr(prop, '_hold_yaw', None) is not None:
            try:
                prop._hold_yaw = float(player.angle)
            except (TypeError, ValueError, AttributeError):
                pass

    def _map_player_view(self, portal_a, portal_b):
        """Turn the player's view through the pair: the facing goes through
        as a direction and becomes yaw and pitch again. The hook for a full
        orientation (view roll, the gravity frame): replace this to carry
        the whole view basis.

        Where the pair turns the view over, or the player is in a gravity
        frame, or gravity volumes exist, the whole view goes through --
        its up too -- and the player is stood up in the gravity at the exit
        (engine.gravity_frame.carry_view_through), the view rolling round to
        it. Otherwise (most pairs, most worlds) the yaw/pitch mapping below,
        as it always was."""
        logic = self.logic
        player = logic.player_runtime.player
        basis_a, basis_b = portal_a.get_basis(), portal_b.get_basis()
        gravity = getattr(logic, 'gravity_runtime', None)
        active = gravity is not None and gravity.active
        if (active or getattr(player, 'gravity_frame', None) is not None
                or getattr(player, 'view_up', None) is not None
                or portal_map_direction(basis_a, basis_b, (0.0, 1.0, 0.0))[1] < 0.9999):
            from .gravity_frame import carry_view_through
            from .gravity_volumes import WORLD
            pos = player.pos
            from .gravity_volumes import AFFECTS_PLAYER
            state = (gravity.gravity_at(float(pos.x), float(pos.y), float(pos.z),
                                        AFFECTS_PLAYER)
                     if active else WORLD)
            movers = getattr(logic, 'mover_runtime', None)
            moving = ()
            if movers is not None:
                moving = tuple(movers._mover_brush_list or ()) + tuple(
                    movers._door_brush_list or ())
            session = getattr(logic, 'session_runtime', None)
            carry_view_through(
                player,
                lambda d: portal_map_direction(basis_a, basis_b, d),
                state, grid=getattr(session, 'spatial_grid', None), moving=moving)
            return
        angle = float(player.angle)
        pitch = float(getattr(player, "pitch", 0.0))
        fx = math.sin(angle) * math.cos(pitch)
        fy = math.sin(pitch)
        fz = math.cos(angle) * math.cos(pitch)
        mfx, mfy, mfz = portal_map_direction(
            portal_a.get_basis(),
            portal_b.get_basis(),
            (fx, fy, fz),
        )
        player.angle = math.atan2(mfx, mfz)
        if hasattr(player, "pitch"):
            player.pitch = math.asin(max(-1.0, min(1.0, mfy)))

    # -- safe exit -------------------------------------------------------------

    def _box_fits(self, lo, hi, holes=()):
        """Whether the world box ``lo..hi`` is clear of every wall the player
        collides with (static brushes, movers and doors; *holes* cut out of
        them as for the player). Bodies are not walls: they are pushed."""
        logic = self.logic
        session = getattr(logic, 'session_runtime', None)
        grid = getattr(session, 'spatial_grid', None)
        if grid is None:
            return True
        from .constants import brush_aabb_bounds
        from .player import _gather
        colliders = grid.get_potential_colliders(glm.vec3(*lo), glm.vec3(*hi))
        movers = getattr(logic, 'mover_runtime', None)
        moving = ()
        if movers is not None:
            moving = (list(getattr(movers, '_mover_brush_list', None) or ())
                      + list(getattr(movers, '_door_brush_list', None) or ()))
        aabb, _meshed, shapes = _gather(colliders, moving)
        if holes:
            aabb, _meshed, shapes = carve_gathered(aabb, _meshed, shapes, holes)
        skin = _SAFE_EXIT_SKIN
        for brush in aabb:
            b = brush_aabb_bounds(brush)
            if (b[3] > lo[0] + skin and b[0] < hi[0] - skin
                    and b[4] > lo[1] + skin and b[1] < hi[1] - skin
                    and b[5] > lo[2] + skin and b[2] < hi[2] - skin):
                return False
        for shape in shapes:
            if _box_meets_shape(lo, hi, shape, skin):
                return False
        return True

    def _safe_exit(self, portal, mapped, half, holes=(), what="Body"):
        """Where a box of world half size *half* comes out of *portal*: at
        *mapped*, where the transit put it, if it fits there; else just in
        front of the portal (its whole depth out along the normal, level with
        *mapped*), then shifted along the portal's up axis, a step at a time
        either way. Nothing fitting, *mapped*, with a developer warning."""
        def fits(c):
            return self._box_fits(
                (c[0] - half[0], c[1] - half[1], c[2] - half[2]),
                (c[0] + half[0], c[1] + half[1], c[2] + half[2]), holes)

        if fits(mapped):
            return mapped
        basis = portal.get_basis()
        local = portal_to_local(portal.pos, basis, mapped)
        out = _reach(basis[2], half) + _SAFE_EXIT_CLEARANCE
        tries = [(local[0], local[1], out)]
        for k in range(1, _SAFE_EXIT_STEPS + 1):
            step = k * _SAFE_EXIT_STEP
            tries.append((local[0], local[1] + step, out))
            tries.append((local[0], local[1] - step, out))
        for spot in tries:
            centre = portal_from_local(portal.pos, basis, spot)
            if fits(centre):
                return centre
        debug_log("Portal", f"WARNING: {what} does not fit at the exit of "
                  f"'{portal.properties.get('name')}'; left where the transit "
                  f"put it ({mapped[0]:.0f}, {mapped[1]:.0f}, {mapped[2]:.0f})")
        return mapped

    # -- around a player transit -----------------------------------------------

    def _push_from_exit(self, portal, centre, half):
        """Push what stands in the player's way at the exit out along the
        portal's normal: a body gently, at once; a monster by queueing the
        push for the monster code (:meth:`drain_monster_exit_pushes`)."""
        logic = self.logic
        nx, ny, nz = portal.get_normal()
        lo = (centre[0] - half[0], centre[1] - half[1], centre[2] - half[2])
        hi = (centre[0] + half[0], centre[1] + half[1], centre[2] + half[2])
        session = getattr(logic, 'session_runtime', None)
        world = getattr(session, 'physics_world', None)
        if world is not None and world.bodies:
            for entity in world.bodies_in_box(lo, hi):
                body = world.get_body(entity)
                mass = body.mass if body is not None else 1.0
                speed = _EXIT_PUSH_BODY_SPEED * mass
                world.impulse(entity, (nx * speed, ny * speed, nz * speed))
        world_runtime = getattr(logic, 'world_runtime', None)
        monsters = getattr(world_runtime, 'monster_things', None)
        if not monsters:
            return
        push = (nx * _EXIT_PUSH_MONSTER_SPEED, ny * _EXIT_PUSH_MONSTER_SPEED,
                nz * _EXIT_PUSH_MONSTER_SPEED)
        for monster in list(monsters):
            mp = monster.properties
            if mp.get('dead') or mp.get('hidden') or mp.get('disabled'):
                continue
            try:
                hw = float(mp.get('sprite_width', 64.0)) * 0.25
                hh = float(mp.get('sprite_height', 128.0)) * 0.5
            except (TypeError, ValueError):
                hw, hh = 16.0, 64.0
            mx, my, mz = (float(v) for v in monster.pos)
            if (mx + hw > lo[0] and mx - hw < hi[0] and my + hh > lo[1]
                    and my - hh < hi[1] and mz + hw > lo[2] and mz - hw < hi[2]):
                self.monster_exit_pushes.append((monster, push, portal))
                logic._plugin_emit("portal_exit_push", monster=monster,
                                   push=push, portal=portal)

    def drain_monster_exit_pushes(self):
        """The ``(monster, (vx, vy, vz), exit portal)`` pushes queued since
        the last call, oldest first: each a monster that stood in the
        player's way at an exit, to be moved out along the portal's normal."""
        # Taken one by one (deque.popleft is atomic): the monster AI drains
        # this on its own thread while the logic thread may be queueing.
        queue = self.monster_exit_pushes
        pushes = []
        while queue:
            try:
                pushes.append(queue.popleft())
            except IndexError:
                break
        return pushes

    def _alert_monsters(self, portal_a, exit_pos):
        """A transit is heard at both ends (the monsters' hearing)."""
        combat = getattr(self.logic, 'combat_runtime', None)
        emit = getattr(combat, '_emit_noise_event', None)
        if emit is None:
            return
        emit(tuple(float(v) for v in portal_a.pos), source='portal',
             loudness=_TRANSIT_LOUDNESS)
        emit(exit_pos, source='portal', loudness=_TRANSIT_LOUDNESS)

    def _play_transit_sound(self, portal_a, portal_b):
        """The pair's ``transit_sound`` (set on either portal; the
        entrance's first), played from both: none by default."""
        sound = (portal_a.properties.get('transit_sound')
                 or portal_b.properties.get('transit_sound'))
        if not sound:
            return
        game_state = getattr(self.logic, 'game_state', None)
        if game_state is None:
            return
        from .speaker_audio import speaker_sound_path
        path = speaker_sound_path(sound)
        if path is None:
            debug_log("Portal", f"transit sound '{sound}' is not in "
                      f"assets/sounds or assets/music; not played")
            return
        from .gameplay_sounds import is_water_transition_sound
        if is_water_transition_sound(sound):
            debug_log("Portal", f"transit sound '{sound}' is the water "
                      f"enter/exit sound, never a portal's; not played")
            return
        for portal in (portal_a, portal_b):
            game_state.queue_sound({
                'action': 'play',
                'file': path,
                'volume': 1.0,
                'position': [float(v) for v in portal.pos],
                'radius': _TRANSIT_SOUND_RADIUS,
            })

    def transit_projectile_through_portals(
        self, projectiles, index, prev_pos
    ):
        """Teleport one dense projectile through cached portal relations."""
        logic = self.logic
        Portal = self.portal_type

        if Portal is None or not len(self.portal_things):
            return

        cur = tuple(projectiles.pos[index])
        for portal_index, _portal_slot in enumerate(self.portal_slots):
            portal_a = self.portal_things[portal_index]
            if not portal_a.is_active():
                continue
            if portal_index >= len(self.portal_target_slots):
                continue

            target_slot = int(self.portal_target_slots[portal_index])
            if target_slot < 0:
                continue

            portal_b = self.portal_target_things[portal_index]
            if portal_b is None or not portal_b.is_active():
                continue

            if self._segment_crosses_aperture(portal_a, prev_pos, cur) is None:
                continue

            npx, npy, npz = portal_map_point(
                portal_a.pos,
                portal_a.get_basis(),
                portal_b.pos,
                portal_b.get_basis(),
                cur,
            )
            direction = portal_map_direction(
                portal_a.get_basis(),
                portal_b.get_basis(),
                tuple(projectiles.vel[index]),
            )
            bnx, bny, bnz = portal_b.get_normal()
            projectiles.pos[index] = (
                npx + bnx * Portal.EXIT_CLEARANCE,
                npy + bny * Portal.EXIT_CLEARANCE,
                npz + bnz * Portal.EXIT_CLEARANCE,
            )
            projectiles.vel[index] = direction
            break
