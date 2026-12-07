"""Walkable surfaces and conditional platform transfers over live world geometry."""
import math

from plugins.api import placement

from .navigation import MoverTraversal, distance, ground_positions


def live_centre(brush):
    """Where a brush's centre is now: a mover's or door's runtime transform
    applied (API 1.8.0 -- its ``pos`` is where it was authored)."""
    return placement(brush).centre


class NavigationWorld:
    def __init__(self, logic, hull=(25, 50, 25), step_height=18):
        self.logic, self.hull, self.step_height = logic, hull, step_height
        #: The static brushes as a box table (lo/hi columns), rebuilt only
        #: when the collision list it was made from is replaced or resized.
        self._table = None
        #: Walk tests between navigation-node points over static geometry
        #: only (no mover or door near the segment): they cannot change
        #: while the static table stands, so each is made once.
        self.node_points = set()
        self._walks = {}

    def _static_table(self):
        import numpy as np
        collision = getattr(self.logic, 'collision_runtime', None)
        source = getattr(collision, '_collision_brushes_cache', self.logic.editor_state.brushes)
        key = (id(source), len(source))
        if self._table is not None and self._table[0] == key:
            return self._table
        brushes = self.brushes(static=True)
        if brushes:
            centre = np.array([b['pos'] for b in brushes], dtype=np.float64)
            half = np.array([b['size'] for b in brushes], dtype=np.float64) / 2
        else:
            centre = half = np.zeros((0, 3))
        self._table = (key, brushes, centre[:, [0, 2]] - half[:, [0, 2]], centre[:, [0, 2]] + half[:, [0, 2]])
        self._walks = {}
        return self._table

    #: From this many static brushes the walk and surface tests take only
    #: the brushes near the segment (one NumPy box test); below it they read
    #: the whole list, which is cheaper than the array call for one brush.
    #: Both give the same answer: a brush outside the segment's box widened
    #: by the hull cannot support or block it. Measured per walk test (100
    #: random 600-unit segments, best of 5): 1 brush prefilter 187 us / list
    #: 177, 2: 188/303, 4: 189/333, 8: 227/626, 24: 177/1050; the bundled
    #: arenas (10 brushes) 567/1909, Fortress (148) 2133/13314. Re-measure
    #: with tests/performance/test_deathmatch_crossovers.py --run-benchmarks.
    NEAR_VECTOR_FROM = 2

    def near(self, x0, z0, x1, z1, moving=None):
        """The brushes that can matter inside the X/Z box (widened by the
        hull): the static ones from the box table, and the live movers and
        doors."""
        table = self._static_table()
        brushes = table[1]
        if len(brushes) < self.NEAR_VECTOR_FROM:
            return self.brushes()
        pad_x, pad_z = self.hull[0] + 2, self.hull[2] + 2
        lo, hi = table[2], table[3]
        mask = ((lo[:, 0] <= max(x0, x1) + pad_x) & (hi[:, 0] >= min(x0, x1) - pad_x)
                & (lo[:, 1] <= max(z0, z1) + pad_z) & (hi[:, 1] >= min(z0, z1) - pad_z))
        from engine.player import _blocks_player
        # Hidden/disabled are runtime flags: asked again of the few found.
        found = [brushes[i] for i in mask.nonzero()[0].tolist() if _blocks_player(brushes[i])]
        dynamic = self.dynamic()
        if moving is not None:
            for b in dynamic:
                if (abs(b['pos'][0] - (x0 + x1) / 2) <= b['size'][0] / 2 + abs(x1 - x0) / 2 + pad_x
                        and abs(b['pos'][2] - (z0 + z1) / 2) <= b['size'][2] / 2 + abs(z1 - z0) / 2 + pad_z):
                    moving.append(b)
        found.extend(dynamic)
        return found

    def dynamic(self):
        """The live movers and doors (views at their live centres), read
        from the mover runtime's own short lists only."""
        from engine.player import _blocks_player
        moving = getattr(self.logic, 'mover_runtime', None)
        result, seen = [], set()
        for source in (getattr(moving, '_mover_brush_list', ()), getattr(moving, '_door_brush_list', ())):
            for brush in source or ():
                if id(brush) in seen or not _blocks_player(brush):
                    continue
                seen.add(id(brush))
                centre = list(live_centre(brush))
                result.append(dict(brush, pos=centre) if centre != list(brush['pos']) else brush)
        return result

    def brushes(self, overrides=None, omit=(), static=False):
        # Imported here: engine.player needs PyGLM, and plugin discovery must
        # stay importable in the player process without it.
        from engine.player import _blocks_player
        logic = self.logic
        collision = getattr(logic, 'collision_runtime', None)
        moving = getattr(logic, 'mover_runtime', None)
        sources = [getattr(collision, '_collision_brushes_cache', logic.editor_state.brushes),
                   getattr(moving, '_mover_brush_list', ()), getattr(moving, '_door_brush_list', ())]
        found, result = set(), []
        for source in sources:
            for brush in source:
                key = id(brush)
                if key in found or key in omit or not _blocks_player(brush):
                    continue
                found.add(key)
                dynamic = brush.get('is_mover') or brush.get('is_door')
                if static and dynamic:
                    continue
                if overrides and key in overrides:
                    brush = dict(brush, pos=overrides[key])
                elif dynamic:
                    # A view at its live centre: the box tests below read pos.
                    centre = list(live_centre(brush))
                    if centre != list(brush['pos']):
                        brush = dict(brush, pos=centre)
                result.append(brush)
        return result

    def clear(self, start, end, brushes=None):
        brushes = self.brushes() if brushes is None else brushes
        for brush in brushes:
            lo, hi = 0.0, 1.0
            for axis in range(3):
                half = brush['size'][axis]/2 + self.hull[axis] - (1 if axis == 1 else 0)
                center = brush['pos'][axis]
                origin = start[axis] + (self.hull[1] if axis == 1 else 0)
                delta = end[axis] - start[axis]
                if abs(delta) < 1e-9:
                    if origin < center-half or origin > center+half:
                        break
                else:
                    a, b = (center-half-origin)/delta, (center+half-origin)/delta
                    lo, hi = max(lo, min(a, b)), min(hi, max(a, b))
                    if lo > hi:
                        break
            else:
                return False
        return True

    def surfaces(self, marker, brushes=None, footprint=False):
        if brushes is None:
            brushes = self.near(marker[0], marker[2], marker[0], marker[2])
        terrain = getattr(getattr(self.logic, 'world_runtime', None), 'terrain', None)
        # Match collision support overlap exactly. A narrower footprint leaves
        # an artificial unsupported strip when stepping off a raised platform.
        margin = (self.hull[0], self.hull[2]) if footprint else (0, 0)
        return ground_positions(marker, brushes, terrain,
                                lambda a, b: self.clear(a, b, brushes), margin)

    def project(self, marker, reference):
        points = self.surfaces(marker)
        return min(points, key=lambda p: abs(p[1]-reference[1])) if points else None

    def walkable(self, start, end, brushes=None):
        """Body clearance plus supported steps; a clear line over a pit is not a walk."""
        if brushes is None:
            moving = []
            brushes = self.near(start[0], start[2], end[0], end[2], moving)
            if (not moving and len(self._table[1]) >= self.NEAR_VECTOR_FROM
                    and start in self.node_points and end in self.node_points):
                key = (tuple(start), tuple(end))
                known = self._walks.get(key)
                if known is None:
                    known = self._walks[key] = self.walkable(start, end, brushes)
                return known
        steps = max(1, math.ceil(math.hypot(end[0]-start[0], end[2]-start[2])/8))
        # Bound accidental searches across enormous worlds.
        if steps > 4096:
            return False
        # Stood on something: a body on a stair or a slope rests up to a
        # step off the surface under its middle, so that much is allowed,
        # and the walk is sampled on from the surface itself.
        support = [p for p in self.surfaces(start, brushes, True)
                   if abs(p[1]-start[1]) <= self.step_height + 0.01]
        if not support:
            return False
        previous = min(support, key=lambda p: abs(p[1]-start[1]))
        for index in range(1, steps+1):
            t = index/steps
            sample = (start[0]+(end[0]-start[0])*t, previous[1], start[2]+(end[2]-start[2])*t)
            candidates = [p for p in self.surfaces(sample, brushes, True)
                          if abs(p[1]-previous[1]) <= self.step_height + 0.01]
            if not candidates:
                return False
            point = min(candidates, key=lambda p: abs(p[1]-previous[1]))
            height = max(previous[1], point[1])
            if not self.clear((previous[0], height, previous[2]), (point[0], height, point[2]), brushes):
                return False
            previous = point
        return abs(previous[1]-end[1]) <= self.step_height + 0.01

    def movers(self):
        runtime = getattr(self.logic, 'mover_runtime', None)
        return (list(runtime.movers) if runtime is not None else
                [(i, b) for i, b in enumerate(self.logic.editor_state.brushes) if b.get('is_mover')])

    def _path_node(self, name):
        return next((t for t in self.logic.editor_state.things
                     if t.properties.get('type') == 'path_node' and t.name == name), None)

    def stops(self, index, brush, authored=False):
        """Ordered future centres, including reversals; never simulate the live brush."""
        if brush.get('hidden') or brush.get('disabled') or float(brush.get('speed', 64)) <= 0:
            return []
        if not authored and not brush.get('start_on', False):
            return []
        current = tuple(live_centre(brush))
        path = brush.get('path_target')
        runtime = getattr(self.logic, 'mover_runtime', None)
        if path:
            state = getattr(runtime, 'mover_path_states', {}).get(index)
            if state is None and not authored:
                return []
            name = path if authored else state['current_node']
            points, seen = [current], set()
            while name and len(points) < 33:
                node = self._path_node(name)
                if node is None:
                    break
                points.append(tuple(node.pos))
                if name in seen:
                    break
                seen.add(name)
                name = node.get_next_node_name()
            return points
        if brush.get('move_once'):
            return []  # Do not invent a return trip for one-shot scripted motion.
        origin = tuple(placement(brush).authored)
        raw = brush.get('direction', (0, 1, 0))
        length = math.sqrt(sum(float(v)**2 for v in raw))
        reach = max(0, float(brush.get('distance', 128)))
        if length < 1e-9 or reach < 1:
            return []
        end = tuple(origin[i]+float(raw[i])*reach/length for i in range(3))
        if authored:
            return [origin, end, origin]
        state = getattr(runtime, 'mover_states', {}).get(index, {})
        first, second = (end, origin) if state.get('forward', True) else (origin, end)
        return [current, first, second, first, second]

    def transfer(self, start, end, authored=False):
        best = None
        for index, mover in self.movers():
            if mover['size'][0] < self.hull[0]*2+4 or mover['size'][2] < self.hull[2]*2+4:
                continue
            centres = self.stops(index, mover, authored)
            for board_index, board in enumerate(centres[:-1]):
                top = board[1]+mover['size'][1]/2
                if abs(start[1]-top) > self.step_height+2:
                    continue
                if math.hypot(start[0]-board[0], start[2]-board[2]) > 1024:
                    continue
                offset = (max(-mover['size'][0]/2+self.hull[0]+3,
                              min(mover['size'][0]/2-self.hull[0]-3, start[0]-board[0])), 0,
                          max(-mover['size'][2]/2+self.hull[2]+3,
                              min(mover['size'][2]/2-self.hull[2]-3, start[2]-board[2])))
                boarding = (board[0]+offset[0], top, board[2]+offset[2])
                for exit_index in range(board_index+1, len(centres)):
                    exit = centres[exit_index]
                    if distance(board, exit) < 1 or abs(end[1]-exit[1]-mover['size'][1]/2) > self.step_height+2:
                        continue
                    if math.hypot(end[0]-exit[0], end[2]-exit[2]) > 1024:
                        continue
                    departing = (exit[0]+offset[0], exit[1]+mover['size'][1]/2, exit[2]+offset[2])
                    at_board = self.brushes({id(mover): board}, static=False)
                    at_exit = self.brushes({id(mover): exit}, static=False)
                    corridor = self.brushes(omit=(id(mover),))
                    if authored:
                        at_board = [b for b in at_board if not b.get('is_door')]
                        at_exit = [b for b in at_exit if not b.get('is_door')]
                        corridor = [b for b in corridor if not b.get('is_door')]
                    if not self.walkable(start, boarding, at_board) or not self.walkable(departing, end, at_exit):
                        continue
                    legs = centres[board_index:exit_index+1]
                    rider = [(p[0]+offset[0], p[1]+mover['size'][1]/2, p[2]+offset[2]) for p in legs]
                    if not all(self.clear(a, b, corridor) for a, b in zip(rider, rider[1:])):
                        continue
                    action = MoverTraversal(mover, start, end, board, exit, offset, legs)
                    if best is None or action.cost < best.cost:
                        best = action
        return best

    def blocker(self, start, end):
        for brush in self.brushes():
            if not self.clear(start, end, [brush]):
                kind = 'door' if brush.get('is_door') else 'mover' if brush.get('is_mover') else 'geometry'
                return f'Blocked by {kind}: {brush.get("name") or brush.get("id") or "unnamed"}'
        return 'No supported walking route'
