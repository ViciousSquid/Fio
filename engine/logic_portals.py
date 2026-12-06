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
portal set on a wall can be walked into. A portal that closes or moves with
the player in its hole pushes them back out in front of it
(:meth:`LogicPortals.release_player_from_closed_holes`).
"""

from __future__ import annotations

import math

import glm
import numpy as np

from .portal_transform import (
    map_point as portal_map_point,
    map_direction as portal_map_direction,
    to_local as portal_to_local,
    from_local as portal_from_local,
)
from .portal_holes import PortalHole, hole_box

try:
    from editor.debug_console import debug_log
except ImportError:
    def debug_log(category, message):
        print(f"[{category}] {message}")


_PORTAL_PLAYER_EXIT_EPSILON = 0.05
#: How far in front of the plane a player pushed out of a closed portal's
#: hole is left, past the hull's own depth.
_PORTAL_RELEASE_CLEARANCE = 0.5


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
        #: id(portal) -> (frame key, PortalHole or None): each portal's hole,
        #: rebuilt only when the portal moves, turns or is resized.
        self._holes = {}
        #: id(portal) of each portal open (active, partner active) this tick.
        self._open_ids = set()
        #: (portal, hole) pairs whose hole the player's hull was in last
        #: tick: a hole that is gone this tick lets the player go first.
        self._player_in_holes = []
        #: The portals parented to a mover (``parent_mover``), found when
        #: the links are built. Only these can move, so only these pay for
        #: the moving-portal tests: with none, a tick costs what it did
        #: before portals could move.
        self._carried = ()
        #: id(portal) -> (pos, basis) where each carried portal stood at the
        #: end of last tick's update: it is crossed relative to itself, and
        #: moves what goes through it with it.
        self._frames = {}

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
        self.portal_target_slots = np.asarray(
            portal_target_slots, dtype=np.int32
        )

    def reset_session(self):
        """Reset transit state and restore portal fade state."""
        logic = self.logic
        Portal = self.portal_type

        self._portal_prev_player_pos = None
        self._player_in_holes = []
        self._frames = {}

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
        """``(portal, hole)`` for each active, linked portal with a hole."""
        holes = []
        self._open_ids = set()
        if not len(self.portal_things):
            return holes
        for portal, target in zip(self.portal_things, self.portal_target_things):
            if target is None or not portal.is_active() or not target.is_active():
                continue
            self._open_ids.add(id(portal))
            pos = portal.pos
            key = (float(pos[0]), float(pos[1]), float(pos[2]),
                   tuple(portal.properties.get('rotation') or ()),
                   portal.get_width(), portal.get_height())
            kept = self._holes.get(id(portal))
            if kept is None or kept[0] != key:
                box = hole_box(pos, portal.get_basis(),
                               portal.get_width(), portal.get_height())
                kept = (key, None if box is None else PortalHole(*box))
                self._holes[id(portal)] = kept
            if kept[1] is not None:
                holes.append((portal, kept[1]))
        return holes

    def player_holes(self):
        """The holes the active, linked portals cut in their walls for the
        player this tick (engine.portal_holes): a portal the player can go
        through can be walked into, whatever wall it stands on."""
        return [hole for _portal, hole in self._open_holes()]

    def release_player_from_closed_holes(self):
        """Before the player's physics: push the player out of the hole of a
        portal that has closed or lost its partner since last tick, to just
        in front of it -- they would be standing inside its wall -- and note
        which holes the hull is in now. Returns the holes open this tick, as
        :meth:`player_holes` does. A portal that is still open but moved (a
        mover carries it) keeps its hole, cut where it stands now: the
        player is not pushed."""
        player = self.logic.player_runtime.player
        opened = self._open_holes()
        if player is None:
            self._player_in_holes = []
            return [hole for _portal, hole in opened]
        open_ids = self._open_ids
        half = getattr(player, '_half', None)
        for portal, hole in self._player_in_holes:
            if id(portal) in open_ids or half is None:
                continue
            nx, ny, nz = portal.get_normal()
            reach = abs(nx) * half.x + abs(ny) * half.y + abs(nz) * half.z
            ox, oy, oz = portal.pos
            p = player.pos
            ahead = ((float(p.x) - ox) * nx + (float(p.y) - oy) * ny
                     + (float(p.z) - oz) * nz)
            push = reach + _PORTAL_RELEASE_CLEARANCE - ahead
            if push > 0.0:
                player.pos = glm.vec3(float(p.x) + nx * push,
                                      float(p.y) + ny * push,
                                      float(p.z) + nz * push)
                self.note_player_teleported()
                debug_log("Portal", f"Player pushed out of the closed "
                          f"'{portal.properties.get('name')}'")
        self._player_in_holes = []
        if half is not None:
            p = player.pos
            lo = (float(p.x) - half.x, float(p.y) - half.y, float(p.z) - half.z)
            hi = (float(p.x) + half.x, float(p.y) + half.y, float(p.z) + half.z)
            self._player_in_holes = [
                (portal, hole) for portal, hole in opened
                if hole.touches(lo + hi)]
        return [hole for _portal, hole in opened]

    def clear_links(self):
        """Release play-session portal topology references."""
        self._holes.clear()
        self._carried = ()
        self._frames = {}
        self.portal_things = []
        self.portal_target_things = []
        self.portal_slots = np.empty(0, dtype=np.int32)
        self.portal_target_slots = np.empty(0, dtype=np.int32)

    def update(self, delta: float):
        """Detect and execute player transit through active portal pairs."""
        logic = self.logic
        Portal = self.portal_type

        if Portal is None or not logic.player_runtime.player:
            return
        if not len(self.portal_things):
            return

        for portal in self.portal_things:
            portal.tick_fade(delta)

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
        if self._carried:
            self._frames = {id(p): self._frame(p) for p in self._carried}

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
        player.pos = glm.vec3(
            tx + bnx * _PORTAL_PLAYER_EXIT_EPSILON,
            ty + bny * _PORTAL_PLAYER_EXIT_EPSILON,
            tz + bnz * _PORTAL_PLAYER_EXIT_EPSILON,
        )
        player.velocity = glm.vec3(vx, vy, vz)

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

        logic._plugin_emit(
            "portal_transit",
            portal_from=portal_a,
            portal_to=portal_b,
        )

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
