# SPDX-License-Identifier: GPL-2.0-or-later
"""3D routes and steering for flying bots (Flying Capture the Flag).

Built only when a mode with flying bots starts (zero cost otherwise).

**Graph.** Every ``deathmatchnode`` is a flight point: an *air* node
(``air=True``, flyers only -- walkers never see it, see
``Navigation(..., air=False)``) at its marker, and a ground node
``HOVER`` units above the surface its marker projects to. Authored links
(the same ``links`` property walkers use, both directions) become edges
when the bot's hull fits along them through the static world, tested once
here at session start and kept as a dense cost matrix: nothing is looked
up again per route. Static geometry only -- moving brushes are left to
the controller's sidestep.

**Routes.** A* over that matrix, with virtual start/goal edges to the
nearest few points the bot can see (SpatialGrid line of sight, three rays
for the hull). The planner's numbers are NumPy over the point table; the
search itself is a heap over a few hundred nodes at most.

**Steering.** Bots move with Fio's own zero-g Player physics (the mode the
player floats in inside a zero-gravity volume): thrust along a heading,
drag, collision. The controller picks the thrust heading that turns the
current velocity into the wanted one, and keeps the aim heading for
shooting separate.
"""
from __future__ import annotations

import heapq
import math

import numpy as np

from .navigation import Waypoint

#: How far above a ground node's surface a flyer aims its feet.
HOVER = 56.0
#: Nearest points tried for the virtual start/goal edges.
LINK_CANDIDATES = 6
#: How close (3D, units) counts as reaching a flight point.
ARRIVE = 56.0
#: The fastest a flyer is steered to (Player ZERO_G_MAX_SPEED caps it).
CRUISE = 400.0


def is_air(node):
    value = node.properties.get("air", False)
    return value is True or str(value).lower() in ("1", "true", "yes")


class FlightGraph:
    def __init__(self, nodes, nav_world, grid, half_height):
        self.grid = grid
        self.half = float(half_height)
        names, points, radii, air = [], [], [], []
        static = nav_world.brushes(static=True)
        for node in nodes:
            marker = tuple(float(v) for v in node.pos)
            if is_air(node):
                feet = (marker[0], marker[1] - self.half, marker[2])
            else:
                surfaces = nav_world.surfaces(marker, static)
                if surfaces:
                    ground = min(surfaces, key=lambda p: abs(p[1] - marker[1]))
                    feet = (ground[0], ground[1] + HOVER, ground[2])
                else:
                    feet = (marker[0], marker[1] + HOVER, marker[2])
            names.append(node.name)
            points.append(feet)
            radii.append(float(node.properties.get("radius", 36.0) or 36.0))
            air.append(is_air(node))
        self.names = names
        self.index = {name: i for i, name in enumerate(names)}
        self.pos = np.array(points, dtype=np.float64).reshape(len(points), 3)
        self.radii = np.array(radii, dtype=np.float64)
        self.air = np.array(air, dtype=bool)
        n = len(names)
        self.cost = np.full((n, n), np.inf)
        self.neighbours = [[] for _ in range(n)]
        for node in nodes:
            a = self.index[node.name]
            for other in str(node.properties.get("links", "")).replace(",", " ").split():
                b = self.index.get(other)
                if b is None or b == a or np.isfinite(self.cost[a, b]):
                    continue
                if not nav_world.clear(points[a], points[b], static):
                    continue
                d = float(np.linalg.norm(self.pos[a] - self.pos[b]))
                self.cost[a, b] = self.cost[b, a] = d
                self.neighbours[a].append(b)
                self.neighbours[b].append(a)

    def __len__(self):
        return len(self.names)

    def sees(self, a, b):
        """Whether a flyer's body fits along a -> b (feet positions): three
        rays (feet, centre, head) through the SpatialGrid."""
        if self.grid is None:
            return True
        import glm
        for rise in (8.0, self.half, 2 * self.half - 8.0):
            if not self.grid.has_line_of_sight(glm.vec3(a[0], a[1] + rise, a[2]),
                                               glm.vec3(b[0], b[1] + rise, b[2])):
                return False
        return True

    def _links(self, point):
        if not len(self):
            return []
        d = np.linalg.norm(self.pos - np.asarray(point, dtype=np.float64), axis=1)
        out = []
        for i in np.argsort(d, kind="stable")[:LINK_CANDIDATES * 2].tolist():
            if self.sees(point, self.pos[i]):
                out.append((i, float(d[i])))
                if len(out) >= LINK_CANDIDATES:
                    break
        return out

    def route(self, start, goal):
        """Feet waypoints from *start* to *goal* (both feet positions), or []."""
        goal = tuple(float(v) for v in goal)
        if self.sees(start, goal):
            return [Waypoint(goal, ARRIVE)]
        starts, ends = self._links(start), dict(self._links(goal))
        if not starts or not ends:
            return []
        g = np.asarray(goal, dtype=np.float64)
        heuristic = np.linalg.norm(self.pos - g, axis=1)
        best = {}
        parent = {}
        queue = []
        for i, d in starts:
            best[i] = d
            parent[i] = None
            heapq.heappush(queue, (d + heuristic[i], i))
        closed = set()
        found, found_cost = None, math.inf
        while queue:
            estimate, i = heapq.heappop(queue)
            if estimate >= found_cost:
                break
            if i in closed:
                continue
            closed.add(i)
            if i in ends and best[i] + ends[i] < found_cost:
                found, found_cost = i, best[i] + ends[i]
            for j in self.neighbours[i]:
                cand = best[i] + self.cost[i, j]
                if cand < best.get(j, math.inf):
                    best[j] = cand
                    parent[j] = i
                    heapq.heappush(queue, (cand + heuristic[j], j))
        if found is None:
            return []
        chain = []
        cursor = found
        while cursor is not None:
            chain.append(cursor)
            cursor = parent[cursor]
        chain.reverse()
        route = [Waypoint(tuple(self.pos[i].tolist()), max(ARRIVE, self.radii[i])) for i in chain]
        route.append(Waypoint(goal, ARRIVE))
        route_names = [self.names[i] for i in chain]
        for point, name in zip(route, route_names):
            point.name = name
        return route

    def advance(self, route, feet):
        """Drop reached points while the next one is in view."""
        while len(route) > 1:
            point = route[0]
            if math.dist(feet, point) > getattr(point, "radius", ARRIVE):
                break
            if not self.sees(feet, route[1]):
                break
            route.pop(0)


def thrust_heading(velocity, wanted):
    """``(yaw, pitch, push)``: the heading that turns *velocity* into
    *wanted*, and whether to push at all (already close enough)."""
    dx, dy, dz = (wanted[i] - velocity[i] for i in range(3))
    length = math.sqrt(dx * dx + dy * dy + dz * dz)
    if length < 12.0:
        return None
    return math.atan2(dx, dz), math.atan2(dy, math.hypot(dx, dz)), True


def wanted_velocity(feet, target, speed=CRUISE, accel=260.0, stop=True):
    """Fly at *target*, slowing so the zero-g drag and thrust can stop there
    (*stop*; a point the route only passes through is flown at speed)."""
    offset = [target[i] - feet[i] for i in range(3)]
    dist = math.sqrt(sum(v * v for v in offset))
    if dist < 1e-6:
        return (0.0, 0.0, 0.0)
    cap = min(speed, math.sqrt(2.0 * accel * dist) * 0.8) if stop else speed
    return tuple(v / dist * cap for v in offset)

