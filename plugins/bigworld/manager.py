"""
:class:`BigWorldManager` — the cell manager at the heart of Big World.

It builds a UUID-addressed index of the world's brushes, entities and lights,
groups them into 512-unit cells (the same grid :class:`engine.spatial_grid.SpatialGrid`
uses), and answers the only question the runtime asks each time the player
moves: *which cells are active, and what just entered or left the active set?*

Design constraints honoured here
--------------------------------
* **Reuse, don't replace.** Cell coordinates, the multi-cell spanning rule and
  the radius query are the engine's, imported from :mod:`engine.spatial` — the
  same module :class:`engine.spatial_grid.SpatialGrid` buckets collision brushes
  with. There is no second grid here: the cell buckets below *are* an engine
  :class:`~engine.spatial.CellIndex`, and this class adds only the streaming
  lifecycle (state, activation, reference counting) on top of it. No BVH /
  octree / BSP.
* **Identity is the UUID, cells are metadata.** Every object is keyed by its
  stable UUID (``brush['id']`` / ``thing.properties['id']``). Streaming a cell
  in or out never changes an object's UUID, and a brush that spans several cells
  is stored *once* and referenced from each — never duplicated.
* **Cost proportional to change, not to world size.** :meth:`update` early-outs
  until the player crosses a cell boundary, then touches only the handful of
  cells (and the objects in them) that entered or left the active region — never
  the whole world. Objects spanning several cells are reference-counted so a
  brush stays active while *any* active cell still references it.
* **Dependency-light.** Plain Python only, so the manager runs in the editor,
  the standalone player and headless tests alike. Lights and persistent globals
  are recognised by their ``type`` string / a marker property, not by importing
  editor classes.
"""

from __future__ import annotations

from collections import Counter
from typing import Dict, Iterable, List, Optional, Set, Tuple

from engine.brush_placement import authored_bounds

from .cell import (CELL_SIZE, BigWorldCell, CellCoord, CellState,
                   cell_distance_sq, cell_of_point, cells_for_aabb,
                   cells_within)

#: Default radius (world units) of the player's active region.
DEFAULT_ACTIVATION_RADIUS = 2048.0
#: Default outer radius at which an already-active cell is finally dropped.
#: The gap to :data:`DEFAULT_ACTIVATION_RADIUS` is the hysteresis band that
#: stops cells thrashing on/off when the player lingers on a boundary.
DEFAULT_DEACTIVATION_RADIUS = 2304.0

#: Entity ``type`` strings treated as global/persistent by default: they keep
#: ticking regardless of which cell they fall in (or whether they have a
#: position at all). A map may also mark any single entity persistent with a
#: truthy ``bw_persistent`` property.
DEFAULT_PERSISTENT_TYPES = frozenset({
    "worldmanager", "gamestate", "globalscript",
    "questcontroller", "logicstate", "logickeyvaluestore", "logicrelay",
})


def _normalise_type(type_name) -> str:
    """Lowercase + strip underscores — matches ``editor.things.from_dict``."""
    return str(type_name or "").replace("_", "").lower()



def brush_cells(brush: dict, cell_size: float) -> List[CellCoord]:
    """The cells a brush's home footprint covers.

    Its authored bounds (:func:`engine.brush_placement.authored_bounds`): an
    angled brush's planes, never its ``pos``/``size`` copy, and no runtime
    transform -- where it lives, not where a mover has carried it. One rule
    for the editor's index and play's, so both file a brush in the same cells.
    """
    if 'geometry' in brush or '_mesh_bounds' in brush:
        min_x, _min_y, min_z, max_x, _max_y, max_z = authored_bounds(brush)
    else:   # a plain box: the box rule, inline (indexing walks every brush)
        pos = brush.get("pos", (0.0, 0.0, 0.0))
        size = brush.get("size", (0.0, 0.0, 0.0))
        hx, hz = size[0] * 0.5, size[2] * 0.5
        min_x, max_x = pos[0] - hx, pos[0] + hx
        min_z, max_z = pos[2] - hz, pos[2] + hz
    return cells_for_aabb(min_x, min_z, max_x, max_z, cell_size)


class ActivationDelta:
    """What one :meth:`BigWorldManager.update` changed.

    ``changed`` is False when the player has not crossed a cell boundary (the
    overwhelmingly common per-frame case), in which case every list is empty and
    the runtime does nothing. When it *is* True, the ``*_entering`` / ``*_leaving``
    lists hold the **net** transitions — objects whose active reference count
    went 0→1 (entering) or 1→0 (leaving) — already accounting for objects shared
    between several cells, so the runtime applies each effect exactly once.
    """

    __slots__ = ("changed", "entering_cells", "leaving_cells",
                 "brushes_entering", "brushes_leaving",
                 "things_entering", "things_leaving",
                 "lights_entering", "lights_leaving", "things_refiled")

    def __init__(self):
        self.changed = False
        self.entering_cells: List[CellCoord] = []
        self.leaving_cells: List[CellCoord] = []
        self.brushes_entering: List[dict] = []
        self.brushes_leaving: List[dict] = []
        self.things_entering: List = []
        self.things_leaving: List = []
        self.lights_entering: List = []
        self.lights_leaving: List = []
        #: Entities a move re-filed into another cell (still resident or not).
        self.things_refiled: List = []

    def __repr__(self) -> str:  # pragma: no cover - cosmetic
        if not self.changed:
            return "<ActivationDelta unchanged>"
        return (f"<ActivationDelta +{len(self.entering_cells)}/-{len(self.leaving_cells)} cells "
                f"brush +{len(self.brushes_entering)}/-{len(self.brushes_leaving)} "
                f"thing +{len(self.things_entering)}/-{len(self.things_leaving)} "
                f"light +{len(self.lights_entering)}/-{len(self.lights_leaving)}>")


class SyncDelta(ActivationDelta):
    """What one :meth:`BigWorldManager.sync_things` changed.

    The residency lists of an :class:`ActivationDelta`, plus ``registered`` --
    the objects newly filed, active or not -- and ``unregistered``, the objects
    that left the scene and were unfiled.
    """

    __slots__ = ("registered", "unregistered")

    def __init__(self):
        super().__init__()
        self.registered: List = []
        self.unregistered: List = []


class BigWorldManager:
    """Indexes a world into cells and streams the active set as the player moves."""

    def __init__(self, cell_size: float = CELL_SIZE,
                 activation_radius: float = DEFAULT_ACTIVATION_RADIUS,
                 deactivation_radius: float = DEFAULT_DEACTIVATION_RADIUS,
                 persistent_types: Optional[Iterable[str]] = None):
        self.cell_size = float(cell_size)
        self.activation_radius = float(activation_radius)
        # Never let the deactivation radius fall below the activation radius, or
        # cells would drop the same frame they were added (thrash, not hysteresis).
        self.deactivation_radius = max(float(deactivation_radius), self.activation_radius)
        self.persistent_types: Set[str] = {
            _normalise_type(t) for t in (persistent_types or DEFAULT_PERSISTENT_TYPES)
        }

        # (cell_x, cell_z) -> BigWorldCell
        self.cells: Dict[CellCoord, BigWorldCell] = {}
        # UUID -> object, the single source of identity for each kind.
        self._brush_by_id: Dict[str, dict] = {}
        self._thing_by_id: Dict[str, object] = {}
        self._light_by_id: Dict[str, object] = {}
        # Entities that ignore streaming entirely (world managers, global scripts).
        self.persistent_things: List = []
        self._persistent_by_id: Dict[str, object] = {}
        # UUID -> the cells a light is filed under, the anchor cell its position
        # was in and the radius it was filed with. A carried torch or a spell's
        # glow moves, so its filing has to be able to follow it like an
        # entity's does (see refile_moved_things).
        self._light_cells: Dict[str, Tuple[CellCoord, ...]] = {}
        self._light_anchor: Dict[str, CellCoord] = {}
        self._light_radius: Dict[str, float] = {}
        # UUID -> the cell a point entity is currently filed under. A brush is
        # filed by its footprint and never moves; an entity walks, and where it
        # is filed has to be able to follow it (see refile_moved_things).
        self._thing_cell: Dict[str, CellCoord] = {}

        # Live active state.
        self.active_cells: Set[CellCoord] = set()
        # UUID -> number of active cells that reference it. An object is active
        # iff its count > 0; spanning objects stay active while any active cell
        # still holds them.
        self._brush_active_ref: Counter = Counter()
        self._thing_active_ref: Counter = Counter()
        self._light_active_ref: Counter = Counter()
        self._active_brush_ids: Set[str] = set()
        self._active_thing_ids: Set[str] = set()
        self._active_light_ids: Set[str] = set()

        self._last_player_cell: Optional[CellCoord] = None

    # ------------------------------------------------------------------
    # Identity
    # ------------------------------------------------------------------

    @staticmethod
    def brush_uuid(brush: dict) -> str:
        """The identity a brush is streamed under.

        Normally its persistent UUID (``brush['id']``). A brush that has not been
        given one yet — a box drawn in the editor and not saved since — falls
        back to a key derived from the live object, valid for this session only.
        That is deliberate: :meth:`BigWorldSession.start` parks *every* brush, so
        a brush this index refused to file could never be activated again and
        would simply vanish from play. Streaming an unsaved brush under a
        session-local key is right; losing it is not.
        """
        uuid = brush.get("id")
        if uuid:
            return str(uuid)
        return "#%d" % id(brush)

    @staticmethod
    def thing_uuid(thing) -> str:
        """The identity an entity is streamed under (see :meth:`brush_uuid`)."""
        props = getattr(thing, "properties", None)
        if isinstance(props, dict):
            uuid = props.get("id")
            if uuid:
                return str(uuid)
        return "#%d" % id(thing)

    def _is_light(self, thing) -> bool:
        return _normalise_type(getattr(thing, "properties", {}).get("type")) == "light"

    def _is_persistent(self, thing) -> bool:
        props = getattr(thing, "properties", {}) or {}
        if props.get("bw_persistent"):
            return True
        return _normalise_type(props.get("type")) in self.persistent_types

    # ------------------------------------------------------------------
    # Build / index
    # ------------------------------------------------------------------

    def _cell(self, coord: CellCoord) -> BigWorldCell:
        cell = self.cells.get(coord)
        if cell is None:
            cell = BigWorldCell(coord[0], coord[1])
            self.cells[coord] = cell
        return cell

    def index_world(self, brushes: Iterable[dict], things: Iterable) -> None:
        """(Re)build the whole cell index from a world's brushes and entities.

        Called once when a streaming session starts (and re-callable if the
        static world is rebuilt — a rare event, exactly like re-populating the
        spatial grid). Cheap relative to a frame budget even for hundreds of
        thousands of objects: a single linear pass that reuses the grid's cell
        maths. Existing UUIDs are read, never regenerated.
        """
        self.cells.clear()
        self._brush_by_id.clear()
        self._thing_by_id.clear()
        self._light_by_id.clear()
        self.persistent_things = []
        self._persistent_by_id.clear()
        self._thing_cell.clear()
        self._light_cells.clear()
        self._light_anchor.clear()
        self._light_radius.clear()
        self.active_cells.clear()
        self._brush_active_ref.clear()
        self._thing_active_ref.clear()
        self._light_active_ref.clear()
        self._active_brush_ids.clear()
        self._active_thing_ids.clear()
        self._active_light_ids.clear()
        self._last_player_cell = None

        for brush in brushes or ():
            self.add_brush(brush)
        for thing in things or ():
            self.add_thing(thing)

    def add_brush(self, brush: dict) -> None:
        """Index one brush into every cell its XZ footprint overlaps."""
        uuid = self.brush_uuid(brush)
        self._brush_by_id[uuid] = brush
        for coord in brush_cells(brush, self.cell_size):
            self._cell(coord).brushes.append(brush)

    def add_thing(self, thing) -> None:
        """Index one entity: a persistent global, a light, or a point entity."""
        uuid = self.thing_uuid(thing)
        if self._is_persistent(thing) or getattr(thing, "pos", None) is None:
            # No position and not marked persistent: treat as global so it is
            # never silently frozen (fail safe — see §10 "do not assume every
            # entity can safely be unloaded").
            self.persistent_things.append(thing)
            self._persistent_by_id[uuid] = thing
            return
        pos = thing.pos

        if self._is_light(thing):
            self._light_by_id[uuid] = thing
            radius = float(getattr(thing, "properties", {}).get("radius", self.cell_size))
            coords = self._light_coords(pos, radius)
            self._light_cells[uuid] = coords
            self._light_anchor[uuid] = cell_of_point(pos[0], pos[2], self.cell_size)
            self._light_radius[uuid] = radius
            for coord in coords:
                self._cell(coord).lights.append(thing)
        else:
            self._thing_by_id[uuid] = thing
            coord = cell_of_point(pos[0], pos[2], self.cell_size)
            self._thing_cell[uuid] = coord
            self._cell(coord).things.append(thing)

    def _light_coords(self, pos, radius: float) -> Tuple[CellCoord, ...]:
        """The cells a light of *radius* at *pos* reaches."""
        x, z = float(pos[0]), float(pos[2])
        return tuple(cells_for_aabb(x - radius, z - radius, x + radius,
                                    z + radius, self.cell_size))

    def registered(self, thing) -> bool:
        """Whether *thing* itself (not merely its UUID) is in the index."""
        uuid = self.thing_uuid(thing)
        return any(index.get(uuid) is thing for index in (
            self._thing_by_id, self._light_by_id, self._persistent_by_id))

    # ------------------------------------------------------------------
    # Keeping the index in step with the scene
    # ------------------------------------------------------------------

    def sync_things(self, things, player_pos=None) -> "SyncDelta":
        """Reconcile the entity index with the scene's live entity list.

        :meth:`index_world` runs once, when the session starts, so anything the
        game creates afterwards -- creatures materialised from spawn points,
        travellers stepping off the journey board, torches lit at dusk -- was
        never filed: it had no cell, so no crossing could park it and no tier
        was ever stamped on it, and an unstamped entity reads ``NEAR``. Every
        one of them was fully simulated wherever it stood. Things the game
        removed stayed filed instead, held by their cells and serialised into
        the save by the next cell commit.

        The engine rebuilds its entity caches whenever the scene's membership
        changes, and this is called at that boundary: entities that are not in
        the index are filed, ones that left the scene are unfiled, and an object
        that replaced another under the same UUID takes its place. That pass is
        ``O(entities)``, the same order as the rebuild that triggers it, and it
        never runs per frame.

        A newly filed entity is admitted exactly as one that walked into a cell
        is (:meth:`refile_moved_things`): it joins the active set if its cell is
        active, and a cell that held nothing until now is activated if it lies
        inside the activation radius of *player_pos*. Returns a
        :class:`SyncDelta`; its residency lists are the net transitions, for the
        caller to apply exactly as it applies a residency delta.
        """
        delta = SyncDelta()
        live: Dict[str, object] = {}
        for thing in things or ():
            live[self.thing_uuid(thing)] = thing

        for index in (self._thing_by_id, self._light_by_id, self._persistent_by_id):
            for uuid, thing in list(index.items()):
                if live.get(uuid) is not thing:
                    self._unfile(uuid, thing, delta)

        self._register_new(live, player_pos, delta)
        return delta

    def sync_changes(self, added=(), removed=(), player_pos=None) -> "SyncDelta":
        """:meth:`sync_things` for a known change: *added* entities were put
        into the scene and *removed* ones taken out. Only they are visited --
        a barrel's debris coming and going no longer walks every entity.
        """
        delta = SyncDelta()
        for thing in removed or ():
            self._unfile(self.thing_uuid(thing), thing, delta)
        live: Dict[str, object] = {}
        for thing in added or ():
            uuid = self.thing_uuid(thing)
            # An object that replaced another under the same UUID takes its
            # place, as in sync_things.
            for index in (self._thing_by_id, self._light_by_id, self._persistent_by_id):
                other = index.get(uuid)
                if other is not None and other is not thing:
                    self._unfile(uuid, other, delta)
            live[uuid] = thing
        self._register_new(live, player_pos, delta)
        return delta

    def _register_new(self, live, player_pos, delta) -> None:
        """File each of *live* (uuid -> thing) that is not filed yet."""
        reach = None
        if player_pos is not None:
            px, pz = float(player_pos[0]), float(player_pos[2])
            reach = (px, pz, self.activation_radius * self.activation_radius)
        for uuid, thing in live.items():
            if self.registered(thing):
                continue
            self.add_thing(thing)
            delta.registered.append(thing)
            delta.changed = True
            if uuid in self._persistent_by_id:
                continue
            if uuid in self._light_by_id:
                self._admit(thing, self._light_cells[uuid], self._light_active_ref,
                            self._active_light_ids, delta.lights_entering,
                            delta, reach)
            else:
                self._admit(thing, (self._thing_cell[uuid],), self._thing_active_ref,
                            self._active_thing_ids, delta.things_entering,
                            delta, reach)

    def _admit(self, thing, coords, refs, active_ids, entering, delta, reach) -> None:
        """Give a newly filed object the references its cells hold for it."""
        for coord in coords:
            if coord in self.active_cells:
                entering.extend(self._ref_up([thing], refs, active_ids,
                                             self.thing_uuid))
            elif reach is not None and cell_distance_sq(
                    coord[0], coord[1], reach[0], reach[1],
                    self.cell_size) <= reach[2]:
                self.load_cell(*coord)
                b, t, l = self.activate_cell(*coord)
                delta.entering_cells.append(coord)
                delta.brushes_entering.extend(b)
                delta.things_entering.extend(t)
                delta.lights_entering.extend(l)

    def _unfile(self, uuid: str, thing, delta: "SyncDelta") -> None:
        """Forget one object that is no longer in the scene."""
        if self._persistent_by_id.get(uuid) is thing:
            del self._persistent_by_id[uuid]
            try:
                self.persistent_things.remove(thing)
            except ValueError:
                pass
        elif self._light_by_id.get(uuid) is thing:
            del self._light_by_id[uuid]
            for coord in self._light_cells.pop(uuid, ()):
                self._drop_from(self.cells.get(coord), "lights", thing)
            self._light_anchor.pop(uuid, None)
            self._light_radius.pop(uuid, None)
            self._light_active_ref.pop(uuid, None)
            self._active_light_ids.discard(uuid)
        elif self._thing_by_id.get(uuid) is thing:
            del self._thing_by_id[uuid]
            self._drop_from(self.cells.get(self._thing_cell.pop(uuid, None)),
                            "things", thing)
            self._thing_active_ref.pop(uuid, None)
            self._active_thing_ids.discard(uuid)
        else:
            return
        delta.unregistered.append(thing)
        delta.changed = True

    @staticmethod
    def _drop_from(cell, bucket: str, obj) -> None:
        if cell is None:
            return
        try:
            getattr(cell, bucket).remove(obj)
        except ValueError:
            pass

    # ------------------------------------------------------------------
    # Streaming API (state transitions; future disk streaming slots in here)
    # ------------------------------------------------------------------

    def load_cell(self, cell_x: int, cell_z: int) -> BigWorldCell:
        """Ensure a cell's contents are in memory.

        For the in-RAM milestone the whole map is already resident, so this only
        guarantees the cell exists and marks it loaded/inactive. An async
        disk-streaming milestone overrides this to read the cell off disk while
        keeping this exact signature — the runtime above it never changes.
        """
        cell = self._cell((int(cell_x), int(cell_z)))
        if cell.state == CellState.UNLOADED:
            cell.state = CellState.INACTIVE
        return cell

    def unload_cell(self, cell_x: int, cell_z: int) -> None:
        """Mark a cell unloaded (a no-op for the in-RAM milestone beyond state).

        Deactivates first if needed so an unloaded cell can never stay active.
        A disk-streaming milestone overrides this to actually free the bytes.
        """
        coord = (int(cell_x), int(cell_z))
        if coord in self.active_cells:
            self.deactivate_cell(*coord)
        cell = self.cells.get(coord)
        if cell is not None:
            cell.state = CellState.UNLOADED

    def activate_cell(self, cell_x: int, cell_z: int) -> Tuple[list, list, list]:
        """Mark a cell active and return objects that became newly active.

        Returns ``(brushes, things, lights)`` whose active reference count rose
        from 0 to 1 as a result of this cell — i.e. the objects the runtime must
        now switch *on*. Objects shared with an already-active cell are omitted
        (they were already on).
        """
        coord = (int(cell_x), int(cell_z))
        cell = self.cells.get(coord)
        if cell is None or coord in self.active_cells:
            return ([], [], [])
        self.active_cells.add(coord)
        cell.state = CellState.ACTIVE
        return (
            self._ref_up(cell.brushes, self._brush_active_ref, self._active_brush_ids,
                         self.brush_uuid),
            self._ref_up(cell.things, self._thing_active_ref, self._active_thing_ids,
                         self.thing_uuid),
            self._ref_up(cell.lights, self._light_active_ref, self._active_light_ids,
                         self.thing_uuid),
        )

    def deactivate_cell(self, cell_x: int, cell_z: int) -> Tuple[list, list, list]:
        """Mark a cell inactive and return objects that became fully inactive.

        Returns ``(brushes, things, lights)`` whose active reference count fell
        from 1 to 0 — the objects the runtime must switch *off*. Objects still
        referenced by another active cell are omitted (they stay on).
        """
        coord = (int(cell_x), int(cell_z))
        cell = self.cells.get(coord)
        if cell is None or coord not in self.active_cells:
            return ([], [], [])
        self.active_cells.discard(coord)
        cell.state = CellState.INACTIVE
        return (
            self._ref_down(cell.brushes, self._brush_active_ref, self._active_brush_ids,
                           self.brush_uuid),
            self._ref_down(cell.things, self._thing_active_ref, self._active_thing_ids,
                           self.thing_uuid),
            self._ref_down(cell.lights, self._light_active_ref, self._active_light_ids,
                           self.thing_uuid),
        )

    # ------------------------------------------------------------------
    # Entities that moved
    # ------------------------------------------------------------------

    def refile_moved_things(self, player_pos) -> ActivationDelta:
        """Re-file resident entities that have walked into a different cell.

        A brush is filed by its footprint and stays where the mapper put it.
        An entity walks, and the cell it was *authored* in stops describing
        where it is — so a monster that chases the player two cells from home
        was parked with a cell it had already left, freezing and hiding it in
        the middle of a fight, while a monster that wandered towards the player
        stayed dormant standing next to them.

        Only the **resident** entities are considered, and that is what keeps
        this bounded: a parked entity carries ``disabled``, so nothing
        simulates it, so it cannot have moved.  The cost is therefore
        ``O(active entities)`` on a crossing — the same order as the residency
        work that crossing already does — and never mentions the world.

        Like residency itself this runs on crossings, not per frame, so an
        entity's filing is accurate to within one player cell movement.  That
        errs towards keeping a mover resident rather than dropping it, which is
        the same safe direction the tier model chooses.

        Returns an :class:`ActivationDelta` holding only what the *move*
        changed, for the caller to apply exactly as it applies a residency
        delta.
        """
        delta = ActivationDelta()
        px, pz = float(player_pos[0]), float(player_pos[2])
        r2 = self.activation_radius * self.activation_radius

        for uuid in list(self._active_thing_ids):
            thing = self._thing_by_id.get(uuid)
            if thing is not None:
                self._refile(uuid, thing, delta, px, pz, r2)

        # Lights move too: a carried torch, a spell's glow. A light is filed by
        # its reach, so it is re-filed when its centre changes cell, keeping the
        # radius it was filed with -- a flickering flame changes its radius every
        # frame, and that is no reason to churn its filing.
        for uuid in list(self._active_light_ids):
            light = self._light_by_id.get(uuid)
            pos = getattr(light, "pos", None)
            if pos is None:
                continue
            anchor = cell_of_point(float(pos[0]), float(pos[2]), self.cell_size)
            if anchor == self._light_anchor.get(uuid):
                continue
            self._light_anchor[uuid] = anchor
            old = self._light_cells.get(uuid, ())
            new = self._light_coords(pos, self._light_radius.get(uuid, self.cell_size))
            self._light_cells[uuid] = new
            gained = [c for c in new if c not in old]
            lost = [c for c in old if c not in new]
            if not gained and not lost:
                continue
            delta.changed = True
            for coord in gained:
                self._cell(coord).lights.append(light)
                if coord in self.active_cells:
                    self._ref_up([light], self._light_active_ref,
                                 self._active_light_ids, self.thing_uuid)
                elif cell_distance_sq(coord[0], coord[1], px, pz,
                                      self.cell_size) <= r2:
                    b, t, l = self.activate_cell(*coord)
                    delta.entering_cells.append(coord)
                    delta.brushes_entering.extend(b)
                    delta.things_entering.extend(t)
                    delta.lights_entering.extend(l)
            for coord in lost:
                self._drop_from(self.cells.get(coord), "lights", light)
                if coord in self.active_cells:
                    delta.lights_leaving.extend(self._ref_down(
                        [light], self._light_active_ref,
                        self._active_light_ids, self.thing_uuid))
        return delta

    def refile_things(self, things, player_pos) -> ActivationDelta:
        """Re-file the given entities if they have left the cell they are
        filed in: :meth:`refile_moved_things` for a list somebody else drew up.

        The physics engine knows exactly which bodies crossed a cell boundary
        on a step, and a body thrown or rolling travels on its own while the
        player stands still -- out of the live region, where it would keep
        being simulated, and drawn, over cells that are parked. Re-filing just
        those bodies as they cross costs what moved, not what is resident.

        Only resident entities this manager filed are considered: anything
        else (a persistent global, an unregistered entity, one already parked)
        is skipped. Returns an :class:`ActivationDelta`, applied like any other.
        """
        delta = ActivationDelta()
        px, pz = float(player_pos[0]), float(player_pos[2])
        r2 = self.activation_radius * self.activation_radius
        for thing in things:
            uuid = self.thing_uuid(thing)
            if uuid in self._active_thing_ids and self._thing_by_id.get(uuid) is thing:
                self._refile(uuid, thing, delta, px, pz, r2)
        return delta

    def _refile(self, uuid, thing, delta, px, pz, r2) -> None:
        """Move one resident entity's filing to the cell it now stands in."""
        pos = getattr(thing, "pos", None)
        if pos is None:
            return
        new_coord = cell_of_point(float(pos[0]), float(pos[2]), self.cell_size)
        old_coord = self._thing_cell.get(uuid)
        if old_coord == new_coord:
            return

        old_cell = self.cells.get(old_coord) if old_coord else None
        if old_cell is not None:
            try:
                old_cell.things.remove(thing)
            except ValueError:
                pass
        self._cell(new_coord).things.append(thing)
        self._thing_cell[uuid] = new_coord
        delta.changed = True
        delta.things_refiled.append(thing)

        # Gain the destination's reference *before* releasing the origin's,
        # so an entity crossing between two active cells never blinks out.
        if new_coord in self.active_cells:
            self._ref_up([thing], self._thing_active_ref,
                         self._active_thing_ids, self.thing_uuid)
        elif cell_distance_sq(new_coord[0], new_coord[1], px, pz,
                              self.cell_size) <= r2:
            # It walked into a cell that held nothing, so the cell was
            # never a candidate for the active set — but it is in range, so
            # activate it now rather than parking an entity at the player's
            # feet.
            b, t, l = self.activate_cell(*new_coord)
            delta.entering_cells.append(new_coord)
            delta.brushes_entering.extend(b)
            delta.things_entering.extend(t)
            delta.lights_entering.extend(l)

        if old_coord in self.active_cells:
            gone = self._ref_down([thing], self._thing_active_ref,
                                  self._active_thing_ids, self.thing_uuid)
            delta.things_leaving.extend(gone)

    @staticmethod
    def _ref_up(objects, refs: Counter, active_ids: Set[str], key_fn) -> list:
        newly = []
        for obj in objects:
            uuid = key_fn(obj)
            if refs[uuid] == 0:
                active_ids.add(uuid)
                newly.append(obj)
            refs[uuid] += 1
        return newly

    @staticmethod
    def _ref_down(objects, refs: Counter, active_ids: Set[str], key_fn) -> list:
        gone = []
        for obj in objects:
            uuid = key_fn(obj)
            c = refs.get(uuid, 0)
            if c <= 1:
                refs.pop(uuid, None)
                active_ids.discard(uuid)
                gone.append(obj)
            else:
                refs[uuid] = c - 1
        return gone

    # ------------------------------------------------------------------
    # Active-cell calculation
    # ------------------------------------------------------------------

    def get_active_cells(self, player_pos, radius: Optional[float] = None) -> Set[CellCoord]:
        """The set of cells whose 512×512 area intersects the player's circle.

        A pure query with no side effects (used by :meth:`update`, tests and
        debug views). It obtains candidate cells from the *square* that bounds
        the radius — cheap integer ranges over the grid — then keeps only those
        whose nearest edge is within the circular *radius* of the player. It
        never measures distance to individual brushes; work is O(candidate
        cells), a small constant for a 2048-unit radius (≈9×9 cells).
        """
        r = self.activation_radius if radius is None else float(radius)
        px, pz = float(player_pos[0]), float(player_pos[2])
        return cells_within(self.cells, px, pz, r, self.cell_size)

    def update(self, player_pos, force: bool = False) -> ActivationDelta:
        """Recompute the active set for the player's position; stream the diff.

        Cheap by construction: it early-outs with an empty (``changed=False``)
        delta unless the player has crossed into a new cell (or ``force``). When
        it does run it activates only the cells that entered the region and
        deactivates only those that left, applying **hysteresis** — a cell is
        added within :attr:`activation_radius` but not dropped until beyond
        :attr:`deactivation_radius` — so a player loitering on a boundary does
        not thrash cells on and off.
        """
        delta = ActivationDelta()
        px, pz = float(player_pos[0]), float(player_pos[2])
        player_cell = cell_of_point(px, pz, self.cell_size)
        if not force and player_cell == self._last_player_cell:
            return delta
        self._last_player_cell = player_cell

        new_active = self._compute_active_with_hysteresis(px, pz)
        entering = new_active - self.active_cells
        leaving = self.active_cells - new_active
        if not entering and not leaving:
            return delta

        delta.changed = True
        delta.entering_cells = sorted(entering)
        delta.leaving_cells = sorted(leaving)
        for coord in delta.entering_cells:
            self.load_cell(*coord)
            b, t, l = self.activate_cell(*coord)
            delta.brushes_entering.extend(b)
            delta.things_entering.extend(t)
            delta.lights_entering.extend(l)
        for coord in delta.leaving_cells:
            b, t, l = self.deactivate_cell(*coord)
            delta.brushes_leaving.extend(b)
            delta.things_leaving.extend(t)
            delta.lights_leaving.extend(l)
        return delta

    def _compute_active_with_hysteresis(self, px: float, pz: float) -> Set[CellCoord]:
        """Cells that should be active given the current active set (hysteresis).

        Two radius queries against the engine's grid helper: everything inside
        the tighter *activation* radius joins the active set, and a cell that is
        already active is retained while it stays inside the wider
        *deactivation* radius. The gap between them is what stops a player
        loitering on a boundary from thrashing cells on and off.

        Only ever reached on a cell crossing, never per frame, so the two walks
        cost nothing worth having a second hand-rolled grid traversal for.
        """
        entering = cells_within(self.cells, px, pz, self.activation_radius,
                                self.cell_size)
        retained = cells_within(self.cells, px, pz, self.deactivation_radius,
                                self.cell_size) & self.active_cells
        return entering | retained

    # ------------------------------------------------------------------
    # Queries the runtime / renderer consume
    # ------------------------------------------------------------------

    def active_brushes(self) -> List[dict]:
        """The live active brush set (deduped across spanning cells)."""
        return [self._brush_by_id[u] for u in self._active_brush_ids
                if u in self._brush_by_id]

    def active_things(self) -> List:
        return [self._thing_by_id[u] for u in self._active_thing_ids
                if u in self._thing_by_id]

    def active_lights(self) -> List:
        return [self._light_by_id[u] for u in self._active_light_ids
                if u in self._light_by_id]

    def is_brush_active(self, brush: dict) -> bool:
        return self.brush_uuid(brush) in self._active_brush_ids

    def is_thing_active(self, thing) -> bool:
        """True if an entity is active — persistent globals are always active."""
        if self._is_persistent(thing):
            return True
        return self.thing_uuid(thing) in self._active_thing_ids \
            or self.thing_uuid(thing) in self._active_light_ids

    # ------------------------------------------------------------------
    # Stats (debug / profiling)
    # ------------------------------------------------------------------

    def stats(self) -> dict:
        """A snapshot of counts for the debug overlay and benchmarks."""
        return {
            "player_cell": self._last_player_cell,
            "activation_radius": self.activation_radius,
            "deactivation_radius": self.deactivation_radius,
            "cell_size": self.cell_size,
            "active_cells": len(self.active_cells),
            "loaded_cells": sum(1 for c in self.cells.values() if c.is_loaded),
            "total_cells": len(self.cells),
            "active_brushes": len(self._active_brush_ids),
            "total_brushes": len(self._brush_by_id),
            "active_entities": len(self._active_thing_ids),
            "total_entities": len(self._thing_by_id),
            "active_lights": len(self._active_light_ids),
            "total_lights": len(self._light_by_id),
            "persistent_entities": len(self.persistent_things),
        }

    def unregistered_things(self, things) -> List:
        """The entities of *things* the index does not hold (debug / audits)."""
        return [t for t in things or () if not self.registered(t)]
