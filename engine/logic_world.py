"""World/entity indexing runtime delegated from LogicThread.

Owns play-session entity lookup caches, filtered entity indexes and the dense
LevelChanger activation projection. The host remains responsible for tick
ordering and for invoking this rebuild when world topology changes.
"""

from __future__ import annotations

import numpy as np


class LogicWorld:
    """Runtime indexes for entities and world rows."""

    def __init__(
        self,
        logic,
        *,
        levelchanger_type=None,
        monster_type=None,
        timer_type=None,
        path_node_type=None,
    ):
        self.logic = logic
        self.terrain = None
        self.visibility_changes = 0
        self.levelchanger_type = levelchanger_type
        self.monster_type = monster_type
        self.timer_type = timer_type
        self.path_node_type = path_node_type
        self.levelchanger_things = []
        self.levelchanger_centres = np.empty((0, 3), dtype=np.float32)
        self.levelchanger_radii = np.empty(0, dtype=np.float32)
        self.levelchanger_eligible = np.empty(0, dtype=bool)
        self.monster_things = []
        self.monster_by_id = {}
        self.monster_spawn_health = {}
        self.name_cache = {}
        self.id_cache = {}
        self.indexed_things = ()
        self.indexed_brushes = ()
        self.timer_things = []
        self._rows_epoch = None
        self._rows_watch = 0

    def build_entity_caches(self):
        """Build lookup and hot-path entity indexes for the current world."""
        logic = self.logic

        # Every entity is addressed by its UUID from here on -- the id cache
        # below, and the world-streaming registry that listens for this
        # rebuild -- so one spawned without an id is given one now, by the
        # module that owns the world.
        ensure_ids = getattr(logic.editor_state, "ensure_entity_ids", None)
        if ensure_ids is not None:
            ensure_ids()

        self.name_cache = {}
        self.id_cache = {}

        for brush in logic.editor_state.brushes:
            name = brush.get("name")
            if name:
                self.name_cache[name] = brush
            entity_id = brush.get("id")
            if entity_id:
                self.id_cache[entity_id] = brush

        for thing in logic.editor_state.things:
            name = thing.properties.get("name")
            if name:
                self.name_cache[name] = thing
            entity_id = thing.properties.get("id")
            if entity_id:
                self.id_cache[entity_id] = thing

        logic.trigger_runtime.rebuild_trigger_index(logic.editor_state.brushes)

        logic.prop_runtime.rebuild(logic.editor_state.things)

        LevelChanger = self.levelchanger_type
        self.levelchanger_things = [
            thing
            for thing in logic.editor_state.things
            if LevelChanger and isinstance(thing, LevelChanger)
        ]
        self.refresh_levelchanger_table()

        MonsterThing = self.monster_type
        self.monster_things = [
            thing
            for thing in logic.editor_state.things
            if MonsterThing and isinstance(thing, MonsterThing)
        ]
        self.monster_by_id = {id(thing): thing for thing in self.monster_things}

        live = self.monster_by_id
        with logic.session_runtime.monster_lock:
            states = logic.monster_ai.monster_states
            for key in [key for key in states if key not in live]:
                del states[key]

        LogicTimer = self.timer_type
        self.timer_things = [
            thing
            for thing in logic.editor_state.things
            if LogicTimer and isinstance(thing, LogicTimer)
        ]

        self.indexed_things = tuple(logic.editor_state.things)
        self.indexed_brushes = tuple(logic.editor_state.brushes)

        if (
            logic.session_runtime.play_mode
            and logic.mover_runtime._moving_rows is not None
            and self.indexed_brushes != logic.mover_runtime._moving_rows
        ):
            logic.mover_runtime._reindex_moving_brushes()
            logic.collision_runtime.mark_dirty()

        logic.portal_runtime.rebuild_links()

        # The scene's membership just changed (or a session just started):
        # let a world-streaming layer register the entities it has not seen
        # and forget the ones that left, at this same boundary.
        emit = getattr(logic, "_plugin_emit", None)
        if emit is not None:
            emit("world_rebuilt")

    # -- membership changes without a rebuild -------------------------------

    def _special_types(self):
        """Entity types whose indexes are rebuilt whole (rare in a session)."""
        logic = self.logic
        portal = getattr(getattr(logic, "portal_runtime", None), "portal_type", None)
        return tuple(t for t in (self.levelchanger_type, self.monster_type,
                                 self.timer_type, portal) if t)

    def add_things(self, things):
        """Index *things*, just appended to the scene, without a rebuild.

        A barrel's fire, fireball and debris, a console clone, a spawned
        prop: :meth:`build_entity_caches` walked every brush and thing of the
        world for each of them. Here only the new things are visited. A
        LevelChanger, Monster, Timer or Portal falls back to the rebuild:
        their indexes are dense projections of the whole set.
        """
        things = list(things)
        if not things:
            return
        logic = self.logic
        special = self._special_types()
        if special and any(isinstance(thing, special) for thing in things):
            self.build_entity_caches()
            return
        ensure = getattr(logic.editor_state, "ensure_ids_for", None)
        if ensure is not None:
            ensure(things)
        for thing in things:
            props = thing.properties
            name = props.get("name")
            if name:
                self.name_cache[name] = thing
            entity_id = props.get("id")
            if entity_id:
                self.id_cache[entity_id] = thing
        logic.prop_runtime.adopt_things(things)
        self.indexed_things = tuple(logic.editor_state.things)
        self._emit_membership(added=things, removed=())

    def remove_things(self, things):
        """Unindex *things*, just taken out of the scene, without a rebuild
        (see :meth:`add_things`)."""
        things = list(things)
        if not things:
            return
        logic = self.logic
        special = self._special_types()
        if special and any(isinstance(thing, special) for thing in things):
            self.build_entity_caches()
            return
        gone = {id(thing) for thing in things}
        for thing in things:
            props = thing.properties
            name = props.get("name")
            if name and self.name_cache.get(name) is thing:
                del self.name_cache[name]
                # The rebuild maps a shared name to the last thing holding it.
                for other in reversed(logic.editor_state.things):
                    if other.properties.get("name") == name and id(other) not in gone:
                        self.name_cache[name] = other
                        break
            entity_id = props.get("id")
            if entity_id and self.id_cache.get(entity_id) is thing:
                del self.id_cache[entity_id]
        logic.prop_runtime.release_things(things)
        self.indexed_things = tuple(logic.editor_state.things)
        # Portal links are by slot: things after the removed ones moved up.
        portals = getattr(logic, "portal_runtime", None)
        if portals is not None and getattr(portals, "portal_things", None):
            portals.rebuild_links()
        self._emit_membership(added=(), removed=things)

    def _emit_membership(self, added, removed):
        """Tell plugins what came and went: ``things_changed``, with the
        ``added`` and ``removed`` lists. ``world_rebuilt`` is the full
        rebuild's (:meth:`build_entity_caches`) alone."""
        emit = getattr(self.logic, "_plugin_emit", None)
        if emit is not None:
            emit("things_changed", added=list(added), removed=list(removed))

    def find_entity_by_name(self, name: str):
        """Resolve an entity by name against the live world/session cache."""
        logic = self.logic
        if not name:
            return None
        if not logic.session_runtime.play_mode:
            return self.scan_entity("name", name)
        return self.name_cache.get(name)

    def find_entity_by_id(self, entity_id: str):
        """Resolve an entity by stable id against the live world/cache."""
        logic = self.logic
        if not entity_id:
            return None
        if not logic.session_runtime.play_mode:
            return self.scan_entity("id", entity_id)
        return self.id_cache.get(entity_id)

    def find_group_members(self, name: str = '', group_id: str = ''):
        """The members of the group a connection targets -- the visgroup
        whose UUID is *group_id*, else the group called *name* -- or None
        when there is none (engine.io_groups)."""
        from engine.io_groups import resolve_group
        return resolve_group(self.logic.editor_state, name, group_id)

    def scan_entity(self, key, value):
        """Search the live editor world outside a play session."""
        logic = self.logic
        for thing in reversed(logic.editor_state.things):
            if thing.properties.get(key) == value:
                return thing
        for brush in reversed(logic.editor_state.brushes):
            if brush.get(key) == value:
                return brush
        return None

    def find_path_node_by_name(self, name: str):
        """Return the named PathNode, or None."""
        logic = self.logic
        PathNode = self.path_node_type
        if not name or PathNode is None:
            return None

        entity = self.name_cache.get(name)
        if entity is not None and isinstance(entity, PathNode):
            return entity

        for thing in logic.editor_state.things:
            if (
                isinstance(thing, PathNode)
                and thing.properties.get("name", "") == name
            ):
                return thing
        return None

    def refresh_levelchanger_table(self):
        """Pack LevelChanger activation geometry into dense numeric columns."""
        logic = self.logic
        things = self.levelchanger_things
        count = len(things)

        if not count:
            self.levelchanger_centres = np.empty(
                (0, 3), dtype=np.float32
            )
            self.levelchanger_radii = np.empty(
                0, dtype=np.float32
            )
            self.levelchanger_eligible = np.empty(
                0, dtype=bool
            )
            return

        self.levelchanger_centres = np.asarray(
            [thing.pos for thing in things],
            dtype=np.float32,
        ).reshape(count, 3)

        self.levelchanger_radii = np.asarray(
            [
                float(thing.properties.get("radius", 128.0))
                for thing in things
            ],
            dtype=np.float32,
        )

        self.levelchanger_eligible = np.asarray(
            [
                not thing.properties.get("disabled", False)
                and thing.properties.get("usable", True)
                for thing in things
            ],
            dtype=bool,
        )

    def notify_visibility_changed(self):
        """Record a drawable-world invalidation without rebuilding collision."""
        self.visibility_changes += 1

    def notify_authored_visibility_changed(self):
        """Rebuild collision after an authored visibility change."""
        logic = self.logic
        self.notify_visibility_changed()
        logic.collision_runtime.refresh_collision_brushes_cache()
        grid = logic.session_runtime.spatial_grid
        if grid is not None:
            grid.populate(logic.collision_runtime._collision_brushes_cache)

    def watch_world_rows(self):
        """Re-index the play session briefly after an authored world edit."""
        logic = self.logic
        row_watch_ticks = 30

        epoch = logic.editor_state.world_epoch
        if epoch != self._rows_epoch:
            self._rows_epoch = epoch
            self._rows_watch = row_watch_ticks

        if not self._rows_watch:
            return

        self._rows_watch -= 1
        brushes_changed = tuple(logic.editor_state.brushes) != self.indexed_brushes
        things_changed = tuple(logic.editor_state.things) != self.indexed_things
        if brushes_changed or things_changed:
            self.build_entity_caches()

    def release_session_indexes(self):
        """Drop references held by play-session world indexes."""
        logic = self.logic

        self.name_cache = {}
        self.id_cache = {}
        self.indexed_things = ()
        self.indexed_brushes = ()
        logic.mover_runtime._moving_rows = None

        self.monster_by_id = {}
        self.monster_things = []
        self.timer_things = []
        self._rows_epoch = None
        self._rows_watch = 0

        self.levelchanger_things = []
        self.levelchanger_centres = np.empty((0, 3), dtype=np.float32)
        self.levelchanger_radii = np.empty(0, dtype=np.float32)
        self.levelchanger_eligible = np.empty(0, dtype=bool)

        logic.trigger_runtime.clear_trigger_index()

        logic.portal_runtime.clear_links()
