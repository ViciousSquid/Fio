"""Render-state projection delegated from LogicThread.

Owns frustum math, HUD render-state fading, and the double-buffered
RenderTable/EntityTable projection. LogicThread remains the simulation
orchestrator; the published render state is owned by ThreadedGameState.
"""

from __future__ import annotations

import math

from .lens_water import wets_bottom_half
import time
import weakref

import glm
import numpy as np

from . import brush_placement, change_detection
from .change_journal import JOURNAL, STATE
from .entity_table import ENT_PROP
from .logic_combat import NO_PROJECTILES as _NO_PROJECTILES
from .view_distance import ViewDistance


def _sealed(array):
    """*array*, read-only: published as a version (M4), never written."""
    array.flags.writeable = False
    return array




def _model_matrices(scale, turns):
    """``(model, normal)`` columns (column-major: the 4x4 ``(n, 16)`` and the
    normal matrix's three columns ``(n, 12)``, as the entity table holds them) for models
    scaled by *scale* ``(n, 3)`` (the table's ``model_scale``) and turned by
    the quaternions *turns*: what ``_model_transform_columns`` builds from a
    Prop's ``rotation`` and ``scale``, for a blended turn."""
    from .physics.rigid import qmat
    count = len(turns)
    scale = np.asarray(scale, dtype=np.float64)
    scale = np.where(np.abs(scale) > 1e-9, scale, 1.0)
    rotation = qmat(np.asarray(turns, dtype=np.float64))
    model = np.zeros((count, 16), dtype=np.float32)
    normal = np.zeros((count, 12), dtype=np.float32)      # three columns of four
    turned = rotation * scale[:, None, :]          # R . S: columns scaled
    inverse = rotation / scale[:, None, :]         # (R . S)^-T = R . S^-1
    for column in range(3):
        model[:, 4 * column:4 * column + 3] = turned[:, :, column]
        normal[:, 4 * column:4 * column + 3] = inverse[:, :, column]
    model[:, 15] = 1.0
    return model, normal


#: Bodies from which :func:`overlay_body_positions` writes their blended
#: positions into the entity table in one indexed assignment; below it, one
#: row at a time. Both write the same rows
#: (tests/physics/test_soma_solver.py). Measured on the development
#: container, microseconds (re-measure by timing both writes)::
#:
#:     bodies   rows   indexed
#:          1   0.33      2.02
#:          4   0.96      2.24
#:          8   1.74      2.55
#:         16   3.41      3.16
#:         32   6.54      3.97
OVERLAY_VECTOR_FROM = 14


def overlay_body_positions(etable, physics, records, peer=None):
    """Draw the physics bodies between their simulation steps.

    Soma steps at 30 Hz under a 60 Hz logic tick; between
    two steps it says where each moving body is to be *drawn* and how it is
    turned (``Soma.render_poses()``). Those go into
    *etable*'s ``pos`` and model-matrix columns -- the render projection,
    never read back -- and nowhere else: an entity's ``pos``, ``rotation``
    and the change journal stay the simulation's own, so nothing that reads
    them (collision, I/O, saving, the next step) ever sees a blended pose.

    The projection re-reads a row only when the journal names it, so a row
    drawn blended keeps that pose until it is overwritten: each frame
    the rows blended last time and not this time -- a body that stopped,
    or a row adopted from *peer*, the other buffer's table -- are put back
    where their entities are. *records* holds, per table, the rows blended
    last time; the caller keeps it. Returns how many rows were written.
    """
    key = id(etable)
    generation, before = records.get(key, (None, {}))
    if generation != etable.generation:
        # Rebuilt or adopted: the rows may hold the peer's blending too.
        if peer is not None:
            before = dict(before)
            before.update(records.get(id(peer), (None, {}))[1])
    entities, blended, turns = (), None, None
    if physics is not None:
        poses = getattr(physics, 'render_poses', None)
        if callable(poses):
            entities, blended, turns = poses()
        else:
            produce = getattr(physics, 'render_positions', None)
            if callable(produce):
                entities, blended = produce()
    slot_of = etable._slot_of_obj
    now = {}
    pos = etable.pos
    matrices = getattr(etable, 'model_base_matrix', None)
    normals = getattr(etable, 'model_normal_matrix', None)
    # The bodies' slots, then their columns written as tables.
    slots, found = [], []
    for k, entity in enumerate(entities):
        slot = slot_of.get(id(entity))
        if slot is None:
            continue
        slots.append(slot)
        found.append(k)
        now[id(entity)] = entity
    written = len(slots)
    if len(slots) < OVERLAY_VECTOR_FROM:
        for slot, k in zip(slots, found):
            pos[slot] = blended[k]
    else:
        pos[slots] = blended[found]
    if slots:
        if turns is not None and matrices is not None:
            model, normal = _model_matrices(etable.model_scale[slots], turns[found])
            matrices[slots] = model
            normals[slots] = normal
    restore = []
    for oid, entity in before.items():
        if oid in now:
            continue
        slot = slot_of.get(oid)
        if slot is None:
            continue
        try:
            pos[slot] = [float(v) for v in entity.pos[:3]]
        except (TypeError, ValueError, IndexError):
            continue
        restore.append((slot, entity))
        written += 1
    if restore and matrices is not None:
        from .entity_table import _model_transform_columns
        for slot, entity in restore:
            model, normal = _model_transform_columns(entity)
            matrices[slot] = model
            normals[slot] = normal
    if written:
        etable.draw_version += 1
    records[key] = (etable.generation, now)
    return written


class LogicRender:
    """Render-facing projection and culling for LogicThread."""

    def frame_screen_lights(self, logic, brushes, table):
        """The emissive screens' lights this frame (engine.screen_light):
        GUI screens in their GUIs' colours, animated ones by the texture
        clock the view animates them by (the first frame while editing)."""
        state = logic.editor_state
        things = getattr(state, 'things', None) or ()
        play = logic.session_runtime.play_mode
        textures = getattr(logic, 'texture_light_runtime', None)
        clock = textures.clock if (play and textures is not None) else 0.0
        structure = (id(brushes), len(brushes), table.generation,
                     table.material_version, id(things), len(things),
                     getattr(state, 'world_epoch', 0), play)
        try:
            return self.screen_lights.lights(brushes, things, clock=clock,
                                             structure=structure)
        except Exception as exc:
            print(f'[Screen light] {exc}')
            return None

    #: Seconds a directional damage indicator stays, fading as it goes.
    DAMAGE_MARK_TIME = 1.6

    def __init__(self, logic):
        self.logic = logic
        self.view_distance = ViewDistance()
        self.culling_enabled = True
        self._last_edited = {}
        #: Per entity table: the physics bodies drawn between steps last
        #: frame (overlay_body_positions).
        self._body_overlays = {}
        #: Per table: the editor's Filter menu applied to its rows, and the
        #: entity rows a view draws (filtered, or without collected Props).
        self._filtered_brushes = {}
        self._drawn_things = {}
        #: The emissive screens' lights (engine.screen_light), joined to the
        #: emissive brushes' and the caustics' in the frame's light list.
        from engine.screen_light import Joiner, ScreenLights
        self.screen_lights = ScreenLights()
        self._screen_join = Joiner()

        # Health HUD fade is render-owned state. LogicThread supplies the
        # authoritative health value; this runtime owns the projection timing
        # and display alpha.
        self.hud_fade_enabled = True
        self._hud_health_fade_in_duration = 1.5
        self._hud_health_fade_out_duration = 4.0
        self._hud_health_alpha = 0.5
        self._hud_health_last_value = None
        self._hud_health_fade_started = None
        self._hud_health_fade_from = 0.5
        self._hud_health_fade_phase = "idle"

        # Cinematic HUD fade is also render-owned state.
        self._hud_cinematic_last_active = False
        self._hud_cinematic_fade_started = None

    def extract_frustum_planes(self, proj_view: glm.mat4):
        # Read each GLM column once; the scalar arithmetic stays unchanged.
        m = tuple(tuple(proj_view[col]) for col in range(4))
        planes = []
        planes.append(
            self.normalize_plane(
                m[0][3] + m[0][0],
                m[1][3] + m[1][0],
                m[2][3] + m[2][0],
                m[3][3] + m[3][0],
            )
        )
        planes.append(
            self.normalize_plane(
                m[0][3] - m[0][0],
                m[1][3] - m[1][0],
                m[2][3] - m[2][0],
                m[3][3] - m[3][0],
            )
        )
        planes.append(
            self.normalize_plane(
                m[0][3] + m[0][1],
                m[1][3] + m[1][1],
                m[2][3] + m[2][1],
                m[3][3] + m[3][1],
            )
        )
        planes.append(
            self.normalize_plane(
                m[0][3] - m[0][1],
                m[1][3] - m[1][1],
                m[2][3] - m[2][1],
                m[3][3] - m[3][1],
            )
        )
        planes.append(
            self.normalize_plane(
                m[0][3] + m[0][2],
                m[1][3] + m[1][2],
                m[2][3] + m[2][2],
                m[3][3] + m[3][2],
            )
        )
        planes.append(
            self.normalize_plane(
                m[0][3] - m[0][2],
                m[1][3] - m[1][2],
                m[2][3] - m[2][2],
                m[3][3] - m[3][2],
            )
        )
        return planes

    @staticmethod
    def normalize_plane(a, b, c, d):
        length = math.sqrt(a * a + b * b + c * c)
        if length < 1e-8:
            return (0, 0, 0, 0)
        return (a / length, b / length, c / length, d / length)

    @staticmethod
    def aabb_in_frustum(planes, center, half_size):
        for plane in planes:
            a, b, c, d = plane
            px = center[0] + half_size[0] if a >= 0 else center[0] - half_size[0]
            py = center[1] + half_size[1] if b >= 0 else center[1] - half_size[1]
            pz = center[2] + half_size[2] if c >= 0 else center[2] - half_size[2]
            if a * px + b * py + c * pz + d < 0:
                return False
        return True

    def aabb_in_frustum_batch(self, planes, centers, halves):
        """Vectorized equivalent of calling aabb_in_frustum for every box."""
        c = np.asarray(centers, dtype=np.float64).reshape(-1, 3)
        h = np.asarray(halves, dtype=np.float64).reshape(-1, 3)
        if c.size == 0:
            return np.ones(len(centers), dtype=bool)
        return self.aabb_in_frustum_bounds(
            planes, np.concatenate((c, h), axis=1)
        )

    @staticmethod
    def _frustum_operands(planes):
        """``(weights, limits)`` of *planes* for the positive-vertex test:
        a box is inside where ``weights @ bounds.T >= limits`` on every
        plane."""
        p = np.asarray(planes, dtype=np.float64)
        normals = p[:, :3]
        return np.concatenate((normals, np.abs(normals)), axis=1), -p[:, 3:]

    @staticmethod
    def aabb_in_frustum_bounds(planes, bounds):
        """Evaluate positive-vertex AABB/frustum tests as one NumPy product."""
        p = np.asarray(planes, dtype=np.float64)
        normals = p[:, :3]
        weights = np.concatenate((normals, np.abs(normals)), axis=1)
        return (weights @ bounds.T >= -p[:, 3:]).all(axis=0)

    def set_hud_fade_enabled(self, enabled: bool):
        """Enable or disable the damage-driven health HUD fade."""
        logic = self.logic
        with logic._tick_lock:
            enabled = bool(enabled)
            if enabled == self.hud_fade_enabled:
                return
            self.hud_fade_enabled = enabled
            self._hud_health_alpha = 0.5 if enabled else 1.0
            self._hud_health_fade_started = None
            self._hud_health_fade_from = self._hud_health_alpha
            self._hud_health_fade_phase = "idle"
            self._hud_health_last_value = logic.player_runtime.player_health

    def update_hud_health_alpha(self, now: float) -> float:
        """Advance the health HUD fade state machine and return its alpha."""
        logic = self.logic

        if not self.hud_fade_enabled:
            self._hud_health_alpha = 1.0
            self._hud_health_fade_started = None
            self._hud_health_fade_from = 1.0
            self._hud_health_fade_phase = "idle"
            self._hud_health_last_value = logic.player_runtime.player_health
            return self._hud_health_alpha

        def _sample(at):
            phase = self._hud_health_fade_phase
            if phase == "in":
                started = self._hud_health_fade_started
                if started is None:
                    self._hud_health_alpha = 1.0
                    self._hud_health_fade_from = 1.0
                    self._hud_health_fade_started = at
                    self._hud_health_fade_phase = "out"
                    return self._hud_health_alpha

                elapsed = max(0.0, at - started)
                if elapsed + 1e-12 < self._hud_health_fade_in_duration:
                    t = elapsed / self._hud_health_fade_in_duration
                    self._hud_health_alpha = (
                        self._hud_health_fade_from
                        + (1.0 - self._hud_health_fade_from) * t
                    )
                    return self._hud_health_alpha

                self._hud_health_alpha = 1.0
                self._hud_health_fade_from = 1.0
                self._hud_health_fade_phase = "out"
                out_elapsed = elapsed - self._hud_health_fade_in_duration
            elif phase == "out":
                started = self._hud_health_fade_started
                if started is None:
                    self._hud_health_alpha = 0.5
                    self._hud_health_fade_phase = "idle"
                    return self._hud_health_alpha
                out_elapsed = max(
                    0.0,
                    at
                    - started
                    - self._hud_health_fade_in_duration,
                )
            else:
                self._hud_health_alpha = 0.5
                return self._hud_health_alpha

            if out_elapsed + 1e-12 >= self._hud_health_fade_out_duration:
                self._hud_health_alpha = 0.5
                self._hud_health_fade_started = None
                self._hud_health_fade_phase = "idle"
                return self._hud_health_alpha

            t = max(
                0.0,
                min(
                    1.0,
                    out_elapsed / self._hud_health_fade_out_duration,
                ),
            )
            self._hud_health_alpha = 1.0 - (0.5 * t)
            return self._hud_health_alpha

        health = logic.player_runtime.player_health
        health_changed = (
            self._hud_health_last_value is not None
            and health != self._hud_health_last_value
        )

        if health_changed:
            _sample(now)
            self._hud_health_last_value = health
            self._hud_health_fade_started = now
            self._hud_health_fade_from = self._hud_health_alpha
            self._hud_health_fade_phase = "in"
        elif self._hud_health_last_value is None:
            self._hud_health_last_value = health

        return _sample(now)

    def peer_render_dirty(self, own_dirty, peer_table, snapshot_epoch):
        """Return the peer table's dirty objects when it can repair a rebuild."""
        logic = self.logic
        if own_dirty is not None or peer_table is None:
            return None
        peer_epoch = getattr(peer_table, "_epoch", None)
        if peer_epoch is None:
            return None
        return logic.editor_state.render_dirty_since(
            peer_epoch, through_epoch=snapshot_epoch
        )[1]

    @staticmethod
    def publish_pickups(logic, etable, prop_runtime):
        """The pickups' share of the frame (engine.pickup_look), after every
        position is in the table: the spinning ones turned to the play clock
        (one column step; the clock stands still while the world is paused
        and at 0 while editing), and the light at the lit ones worked out
        again when a light or a pickup has changed. A map with neither costs
        two version checks."""
        play = bool(logic.session_runtime.play_mode)
        # Seen from the overhead camera an upright plate turning about its
        # vertical axis shows its edge; there the pickups face the camera.
        facing = play and logic.camera.is_overhead()
        etable.advance_pickups(prop_runtime.pickup_clock if play else 0.0, facing)
        sight = None
        if play:
            grid = getattr(logic.session_runtime, 'spatial_grid', None)
            if grid is not None:
                def sight(start, end, _los=grid.has_line_of_sight):
                    return _los(glm.vec3(*start), glm.vec3(*end))
        etable.light_pickups(play, sight)

    def cull_brushes(self, table, frustum_planes, keep):
        """The slots of *table*'s rows in *keep* (a mask over its live rows)
        whose box meets the frustum, as a read-only array.

        Derived bounds (brush_placement): a spinning row is tested as the
        AABB of its turned box, so it is never culled while drawn. Until any
        row has turned (RenderTable.turning) every row's box is its bounds,
        and the resolver is not asked.

        The visible set's version is its identity (M4): kept per table, the
        same read-only array is handed back while the frustum, *keep* (the
        same object: ``RenderTable.shown`` hands one out until a ``hidden``
        value changes) and the table's rows stand. Rows written since
        (``RenderTable.transforms_since``) are re-tested alone; a new frustum
        is culled whole, and a result equal to the last keeps the last array.
        Whatever consumes the visible set recognises an unchanged one by
        identity, at no cost that grows with the world.
        """
        cache = getattr(self, '_cull_cache', None)
        if cache is None:
            cache = self._cull_cache = {}
        count = table.count
        entry = cache.get(id(table))
        if entry is not None and entry[7]() is not table:
            entry = None                    # another table at that address
        if (entry is not None and entry[0] == table.generation
                and entry[1] == count and entry[3] is keep
                and entry[2] == frustum_planes):
            if entry[4] == table.transform_version:
                if change_detection.ORACLE:
                    self._check_cull(table, frustum_planes, keep, entry[6])
                return entry[6]
            rows = table.transforms_since(entry[4])
            if rows is not None and len(rows) * 4 < count:
                entry[4] = table.transform_version
                rows = rows[rows < count]
                if len(rows):
                    bounds = table.bounds[rows]
                    if table.turning:
                        bounds = brush_placement.turned_bounds(bounds, table.rot[rows])
                    # The planes as the test's two operands, worked out
                    # once for this entry's frustum: for a row or two they
                    # were most of the test (aabb_in_frustum_bounds).
                    operands = entry[8]
                    if operands is None:
                        operands = entry[8] = self._frustum_operands(frustum_planes)
                    inside = keep[rows] & (
                        operands[0] @ bounds.T >= operands[1]).all(axis=0)
                    if (inside != entry[5][rows]).any():
                        mask = entry[5].copy()
                        mask[rows] = inside
                        entry[5] = mask
                        entry[6] = self._shared_visible(np.flatnonzero(mask))
                if change_detection.ORACLE:
                    self._check_cull(table, frustum_planes, keep, entry[6])
                return entry[6]
        bounds = table.bounds[:count]
        if table.turning:
            bounds = brush_placement.turned_bounds(bounds, table.rot[:count])
        mask = keep & self.aabb_in_frustum_bounds(frustum_planes, bounds)
        slots = self._shared_visible(np.flatnonzero(mask))
        if len(cache) > 4:                  # tables gone (a session ended)
            for key in [k for k, e in cache.items() if e[7]() is None]:
                del cache[key]
        cache[id(table)] = [table.generation, count, frustum_planes, keep,
                            table.transform_version, mask, slots,
                            weakref.ref(table), None]
        return slots

    # -- the rows a view draws, kept by change ----------------------------------
    #
    # Each of these hands back the same read-only array while what it was
    # made from stands, so a frame in which nothing changed reads no row --
    # and whatever consumes the array (the cull, the renderer's passes) knows
    # an unchanged set by identity.

    @staticmethod
    def _kept_for(kept, table):
        """*kept*'s entry for *table*, or None; the dead are dropped."""
        entry = kept.get(id(table))
        if entry is not None and entry[0]() is not table:
            entry = None                    # another table at that address
        if entry is None and len(kept) > 4:
            for key in [k for k, e in kept.items() if e[0]() is None]:
                del kept[key]
        return entry

    def filtered_brush_rows(self, table, keep, view_filters):
        """``(mask, slots)`` of *table*'s rows in *keep* (``shown()``'s
        mask) that the editor's Filter menu leaves in view.

        Worked out when the filters, the rows, their classes or -- under a
        cordon -- their boxes change; a visgroup's ids are then read from
        the brushes once, not every frame."""
        cordon = view_filters.cordon
        state = (view_filters.version, table.generation, table.material_version,
                 table.count)
        if cordon.enabled:
            state += (table.transform_version, table.extent_version,
                      tuple(cordon.lo), tuple(cordon.hi))
        kept = self._filtered_brushes
        entry = self._kept_for(kept, table)
        if entry is not None and entry[1] == state and entry[2] is keep:
            if change_detection.ORACLE and not np.array_equal(
                    entry[3], keep & ~view_filters.hidden_brush_rows(
                        table.class_bits[:table.count], table)):
                change_detection.missed("kept filtered brush rows are stale")
            return entry[3], entry[4]
        mask = keep & ~view_filters.hidden_brush_rows(
            table.class_bits[:table.count], table)
        if entry is not None and change_detection.same_rows(entry[3], mask):
            mask, slots = entry[3], entry[4]    # equal: the arrays it had
        else:
            mask = _sealed(mask)
            slots = _sealed(np.flatnonzero(mask))
        kept[id(table)] = (weakref.ref(table), state, keep, mask, slots)
        return mask, slots

    def _keep_things(self, etable, state, held, build):
        """*build()*'s slot array for *etable*, kept while *state* is equal
        and *held* is the same object; an equal result keeps the last
        array."""
        kept = self._drawn_things
        entry = self._kept_for(kept, etable)
        if entry is not None and entry[1] == state and entry[2] is held:
            if change_detection.ORACLE and not np.array_equal(entry[3], build()):
                change_detection.missed("kept drawn entity rows are stale")
            return entry[3]
        slots = build()
        if entry is not None and change_detection.same_rows(entry[3], slots):
            slots = entry[3]
        elif slots.flags.writeable:
            slots = _sealed(slots)
        kept[id(etable)] = (weakref.ref(etable), state, held, slots)
        return slots

    def filtered_thing_rows(self, etable, view_filters):
        """*etable*'s rows the editor's Filter menu leaves in view."""
        cordon = view_filters.cordon
        state = ('filter', view_filters.version, etable.generation, etable.count)
        if cordon.enabled:
            # Entities move without a new generation.
            state += (etable.draw_version, tuple(cordon.lo), tuple(cordon.hi))
        rows = etable.all_slots

        def build():
            return rows[~view_filters.hidden_entity_rows(etable)[rows]]
        return self._keep_things(etable, state, rows, build)

    def things_without_collected(self, etable, collected):
        """*etable*'s rows without the collected Props (*collected*: the
        ``id()`` of each). Their rows are looked up by id when the set or the
        rows change; no Prop is read."""
        version = getattr(collected, 'version', None)
        if version is None:                 # a plain set: told by its contents
            version = frozenset(collected)
        state = ('collected', version, etable.generation, etable.class_version,
                 etable.count)

        def build():
            dropped = np.asarray(etable.slots_of_objects(collected), dtype=np.intp)
            dropped = dropped[(etable.class_bits[dropped] & ENT_PROP) != 0]
            if not len(dropped):
                return etable.all_slots
            keep = np.ones(etable.count, dtype=bool)
            keep[dropped] = False
            return np.flatnonzero(keep)
        return self._keep_things(etable, state, collected, build)

    def _shared_visible(self, slots):
        """*slots*, sealed -- or the visible set made last (for either
        table) when it holds the same rows: the two render buffers' tables
        take turns every frame, and a consumer handed the same object from
        both recognises an unchanged set by identity. One comparison, made
        only when a set is made, never on a still frame."""
        last = getattr(self, '_last_visible', None)
        if last is not None and change_detection.same_rows(last, slots):
            return last
        self._last_visible = slots = _sealed(slots)
        return slots

    def _check_cull(self, table, frustum_planes, keep, slots):
        """Oracle: the kept visible set is what culling afresh gives."""
        count = table.count
        bounds = table.bounds[:count]
        if table.turning:
            bounds = brush_placement.turned_bounds(bounds, table.rot[:count])
        fresh = np.flatnonzero(keep & self.aabb_in_frustum_bounds(frustum_planes, bounds))
        if not np.array_equal(fresh, slots):
            change_detection.missed(
                "kept visible set differs from a fresh cull: %s"
                % np.setxor1d(fresh, slots)[:8].tolist())

    def prepare_render_state(self):
        logic = self.logic
        started = time.perf_counter()
        write_state = logic.game_state.get_write_state()
        write_state.local_spectator = False
        write_state.spectator_glasses = ()
        write_state.is_play_mode = logic.session_runtime.play_mode
        write_state.light_fade_range = (
            getattr(logic, 'light_fade_range', None) if write_state.is_play_mode else None)
        # The sky cycle's moment (engine.sky_cycle.Frame, immutable), in play.
        cycle = getattr(logic, 'sky_cycle_runtime', None)
        write_state.sky_cycle = (
            cycle.frame if cycle is not None and write_state.is_play_mode else None)
        # The logic_timer shown on screen (show_on_screen), in play.
        timing = getattr(logic, 'timing_runtime', None)
        write_state.screen_timer = (
            timing.screen_timer() if timing is not None and write_state.is_play_mode else None)
        # The clock animated textures show their frames by, in play: the one
        # the texture-following lights took their colours by this tick.
        textures = getattr(logic, 'texture_light_runtime', None)
        write_state.texture_clock = (
            textures.clock if textures is not None and write_state.is_play_mode else None)
        view_fov = 0.0

        if logic.session_runtime.play_mode and logic.player_runtime.player:
            cs = logic.cutscene_runtime.state
            if cs and "cam_pos" in cs:
                cam_pos = glm.vec3(*cs["cam_pos"])
                cam_angle = cs.get("cam_angle", 0.0)
                cam_pitch = cs.get("cam_pitch", 0.0)
                direction = glm.vec3(
                    math.cos(cam_angle) * math.cos(cam_pitch),
                    math.sin(cam_pitch),
                    math.sin(cam_angle) * math.cos(cam_pitch),
                )
                view_matrix = glm.lookAt(
                    cam_pos,
                    cam_pos + direction,
                    glm.vec3(0, 1, 0),
                )
                write_state.player_pos = cam_pos
                write_state.player_angle = cam_angle
                write_state.player_pitch = cam_pitch
                fov = cs["fov"] if cs.get("fov") else 90.0
            else:
                player_pos = glm.vec3(
                    logic.player_runtime.player.pos.x,
                    logic.player_runtime.player.pos.y,
                    logic.player_runtime.player.pos.z,
                )
                player_angle = logic.player_runtime.player.angle
                player_pitch = logic.player_runtime.player.pitch
                # The eye the player sees from (it eases after a duck).
                camera_height = getattr(logic.player_runtime.player, 'view_height',
                                        logic.player_runtime.player.camera_height)
                ct = logic.camera.camera_transition
                if ct:
                    dur = ct["duration"]
                    t = (
                        1.0
                        if dur <= 0.0
                        else max(
                            0.0,
                            min(1.0, ct["elapsed"] / dur),
                        )
                    )
                    t = t * t * (3.0 - 2.0 * t)
                    player = logic.player_runtime.player
                    a = logic.camera.transition_endpoint(
                        ct["from_overhead"],
                        player,
                        player_pos,
                        player_angle,
                        player_pitch,
                        camera_height,
                    )
                    b = logic.camera.transition_endpoint(
                        ct["to_overhead"],
                        player,
                        player_pos,
                        player_angle,
                        player_pitch,
                        camera_height,
                    )
                    cam_pos = a[0] + (b[0] - a[0]) * t
                    direction, up_vec = logic.camera.tween_view(
                        a[1], a[2], b[1], b[2], t, ct)
                    view_matrix = glm.lookAt(
                        cam_pos,
                        cam_pos + direction,
                        up_vec,
                    )
                    fov = a[3] + (b[3] - a[3]) * t
                elif logic.camera.is_overhead():
                    cam_pos, direction, up_vec = logic.camera._overhead_camera(
                        player_pos,
                        player_angle,
                    )
                    view_matrix = glm.lookAt(
                        cam_pos,
                        cam_pos + direction,
                        up_vec,
                    )
                    fov = logic.camera.frustum_fov
                else:
                    cam_pos = player_pos + glm.vec3(
                        0,
                        camera_height,
                        0,
                    )
                    direction = glm.vec3(
                        math.sin(player_angle) * math.cos(player_pitch),
                        math.sin(player_pitch),
                        math.cos(player_angle) * math.cos(player_pitch),
                    )
                    view_matrix = glm.lookAt(
                        cam_pos,
                        cam_pos + direction,
                        glm.vec3(0, 1, 0),
                    )
                    fov = logic.camera.frustum_fov
                    # A dolly zoom trigger widens the first-person view (and
                    # so the frustum culled against below); the player's
                    # own angle is untouched.
                    view_fov = logic.trigger_runtime.dolly.fov(fov)
                    if view_fov:
                        fov = view_fov
                player = logic.player_runtime.player
                if ((player.gravity_frame is not None or player.view_up is not None)
                        and not ct and not logic.camera.is_overhead()):
                    # In a gravity volume (engine.gravity_frame): the view in
                    # the player's frame, its roll easing in. The look angles
                    # published are the world's for the same forward (what
                    # reads them -- the listener, the lens -- has no roll).
                    from .gravity_frame import view_basis
                    cam_pos, direction, up_vec = view_basis(player)
                    view_matrix = glm.lookAt(cam_pos, cam_pos + direction, up_vec)
                    player_angle = math.atan2(direction.x, direction.z)
                    player_pitch = math.asin(max(-1.0, min(1.0, direction.y)))
                write_state.player_pos = player_pos
                write_state.player_angle = player_angle
                write_state.player_pitch = player_pitch
        else:
            editor_camera = logic.camera.get_editor_camera()
            write_state.editor_camera_pos = glm.vec3(editor_camera.pos)
            write_state.editor_camera_yaw = editor_camera.yaw
            write_state.editor_camera_pitch = editor_camera.pitch
            write_state.editor_camera_fov = editor_camera.fov
            view_matrix = editor_camera.get_view_matrix()
            fov = editor_camera.fov

        # The view angle a view effect asks for (0.0: the player's own).
        write_state.view_fov = view_fov
        # A Shake (purely visual) wobbles the view and nothing else.
        view_matrix = logic.shake_runtime.apply(view_matrix)
        write_state.camera_view_matrix = view_matrix

        cinematic_active = bool(logic.cutscene_runtime.state)
        now = time.perf_counter()
        if cinematic_active:
            self._hud_cinematic_last_active = True
            self._hud_cinematic_fade_started = None
            hud_alpha = 0.0
        elif self._hud_cinematic_last_active:
            self._hud_cinematic_last_active = False
            self._hud_cinematic_fade_started = now
            hud_alpha = 0.0
        elif self._hud_cinematic_fade_started is not None:
            hud_alpha = min(
                1.0,
                max(
                    0.0,
                    (now - self._hud_cinematic_fade_started) / 4.0,
                ),
            )
            if hud_alpha >= 1.0:
                self._hud_cinematic_fade_started = None
        else:
            hud_alpha = 1.0

        health_hud_alpha = self.update_hud_health_alpha(now)

        write_state.cinematic_camera_active = cinematic_active
        write_state.hud_alpha = hud_alpha
        write_state.hud_health_alpha = health_hud_alpha
        write_state.player_health = logic.player_runtime.player_health
        write_state.player_max_health = logic.player_runtime.player_max_health
        write_state.player_dead = logic.player_runtime.player_dead
        write_state.player_ammo = max(0, int(logic.combat_runtime.player_ammo))
        if logic.session_runtime.play_mode and logic.player_runtime.player and not logic.cutscene_runtime.state:
            _player = logic.player_runtime.player
            write_state.player_underwater = bool(_player.eye_underwater)
            write_state.underwater_tint = list(_player.water_tint)
            write_state.player_wading = wets_bottom_half(
                _player.water_depth_frac, _player.eye_underwater)
        else:
            write_state.player_underwater = False
            write_state.player_wading = False
        write_state.collected_keys = set(logic.player_runtime.collected_keys)
        write_state.hud_message = logic.interaction_runtime.current_hud_message
        write_state.hud_prompt_key = logic.interaction_runtime.current_hud_key_name
        gui = getattr(logic, 'gui_runtime', None)
        write_state.gui_focus = (gui.published_focus()
                                 if gui is not None and logic.session_runtime.play_mode else None)
        write_state.active_weapon = logic.combat_runtime.active_weapon
        write_state.hud_weapon, write_state.weapon_offset = (
            logic.combat_runtime.shown_weapon())
        write_state.weapon_switch_serial = logic.combat_runtime.weapon_switch_serial
        write_state.player_armor = logic.player_runtime.player_armor
        write_state.muzzle_flash_active = logic.combat_runtime.muzzle_flash_active
        write_state.shot_ready = logic.combat_runtime.shot_ready(time.perf_counter())
        write_state.camera_transition_active = bool(logic.camera.camera_transition)

        if logic.session_runtime.play_mode and logic.combat_runtime._monster_projectiles:
            logic.combat_runtime._publish_projectile_render_snapshot()
        else:
            logic.combat_runtime.projectile_positions = _NO_PROJECTILES
            logic.combat_runtime.rocket_positions = _NO_PROJECTILES
            logic.combat_runtime.projectile_sprite_batches = ()
        write_state.projectiles = logic.combat_runtime.projectile_positions
        write_state.projectile_sprite_batches = logic.combat_runtime.projectile_sprite_batches
        write_state.rockets = logic.combat_runtime.rocket_positions
        write_state.monster_debug_active = logic.monster_ai.monster_debug_active
        write_state.monster_debug_rays = list(
            logic.monster_ai._debug_rays
        )
        write_state.monster_hitboxes = (
            logic.combat_runtime.hitbox_snapshot()
            if logic.combat_runtime.show_hitboxes else None)

        write_state.bullet_marks = logic.combat_runtime.mark_positions()

        current_time = time.perf_counter()
        combat = logic.combat_runtime
        # The level's placed decals are rows of the same table as blood;
        # the world revision and the change journal say which to remake.
        combat.blood.place(logic.editor_state.things,
                           show_selection=not logic.session_runtime.play_mode,
                           epoch=getattr(logic.editor_state, 'world_epoch', None))
        write_state.decals = combat.blood.frame(
            current_time, combat.BLOOD_LIFETIME, combat.BLOOD_FADE_TIME)

        # Where recent hits on the player came from, each with what is left
        # of it (1 at the hit, 0 when DAMAGE_MARK_TIME has passed). The HUD
        # turns a position into a bearing with the camera it draws under.
        marks = logic.player_runtime.damage_marks
        if marks:
            clock = current_time
            life = self.DAMAGE_MARK_TIME
            live = tuple(
                (m[0], m[1], m[2], 1.0 - (clock - m[3]) / life)
                for m in list(marks) if clock - m[3] < life)
            if not live:
                del marks[:]
            write_state.damage_marks = live
        else:
            write_state.damage_marks = ()

        far = (
            self.view_distance.far_plane
        )
        projection = glm.perspective(
            glm.radians(fov),
            logic.camera.frustum_aspect,
            1.0,
            far,
        )
        proj_view = projection * view_matrix
        frustum_planes = self.extract_frustum_planes(proj_view)

        brushes = logic.editor_state.brushes

        table = write_state.render_table
        etable = write_state.entity_table

        render_dirty_snapshot = logic.editor_state.render_dirty_snapshot()
        snapshot_epoch, _current_dirty = render_dirty_snapshot
        table_epoch = getattr(table, "_epoch", None)
        world_epoch, render_dirty = logic.editor_state.render_dirty_since(
            table_epoch,
            through_epoch=snapshot_epoch,
        )
        if (
            len(brushes) != table.count
            and any(b.get("id") is None for b in brushes)
        ):
            logic.editor_state.ensure_entity_ids()

        edited = (
            ()
            if logic.session_runtime.play_mode
            else logic.editor_state.edited_objects()
        )
        edited_ids = {id(obj): obj for obj in edited}
        left = [
            obj
            for oid, obj in self._last_edited.items()
            if oid not in edited_ids
        ]
        if left:
            JOURNAL.record_many(left, STATE)
        self._last_edited = edited_ids
        peer = logic.game_state.peer_state()
        peer_table = (
            peer.render_table if peer is not write_state else None
        )
        table.begin_frame(
            brushes,
            world_epoch,
            dirty_objects=render_dirty,
            edited=edited,
            peer=peer_table,
            peer_dirty=self.peer_render_dirty(
                render_dirty,
                peer_table,
                snapshot_epoch,
            ),
        )
        if logic.session_runtime.play_mode:
            logic.mover_runtime._movers().publish(logic, table)

        refs = table.refs
        total_count = table.count

        keep, all_slots = table.shown()
        # The editor's Filter menu: filtered brushes are not published, so no
        # renderer is asked to draw them.
        view_filters = logic.editor_state.view_filters
        filtering = view_filters.active and not logic.session_runtime.play_mode
        if filtering and total_count:
            keep, all_slots = self.filtered_brush_rows(table, keep, view_filters)
        if self.culling_enabled and total_count:
            visible_slots = self.cull_brushes(table, frustum_planes, keep)
        else:
            visible_slots = all_slots

        culled_count = total_count - len(visible_slots)

        write_state.render_table = table
        write_state.render_refs = refs
        write_state.visible_brush_slots = visible_slots
        write_state.all_brush_slots = all_slots
        write_state.total_brushes = total_count
        write_state.culled_brushes = culled_count

        things = logic.editor_state.things
        etable = write_state.entity_table
        peer_etable = (
            peer.entity_table if peer is not write_state else None
        )
        # The weapon pickups' look (Settings > Appearance > Pickups): a
        # comparison while it stands, one gather over the icon rows when it
        # changes.
        prop_runtime = logic.prop_runtime
        etable.set_pickup_look(prop_runtime.pickup_look)
        thing_hidden = etable.begin_frame(
            things,
            world_epoch,
            dirty_objects=render_dirty,
            effect_runtime=logic.session_runtime.play_mode,
            effect_store=logic.session_runtime.effect_store,
            peer=peer_etable,
            peer_dirty=self.peer_render_dirty(
                render_dirty,
                peer_etable,
                snapshot_epoch,
            ),
        )
        # Emissive Glow brushes (neon) are lights that are not entities.
        # The emissive brushes' lights and the water caustics' (RenderTable.
        # aux_lights), and the emissive screens' (engine.screen_light):
        # lights that are not entities.
        etable.set_aux_lights(self._screen_join(
            table.aux_lights(), self.frame_screen_lights(logic, brushes, table)))
        if logic.session_runtime.play_mode or self._body_overlays:
            # Physics bodies drawn between their steps (Soma):
            # the projection only, never an entity's own pos.
            overlay_body_positions(
                etable,
                logic.session_runtime.physics_world
                if logic.session_runtime.play_mode else None,
                self._body_overlays, peer=peer_etable)
            if not logic.session_runtime.play_mode:
                self._body_overlays.clear()
        self.publish_pickups(logic, etable, prop_runtime)
        erefs = etable.refs
        thing_count = etable.count

        logic.editor_state.clear_render_dirty(render_dirty_snapshot)

        visible_thing_slots = etable.all_slots
        collected = logic.prop_runtime.collected_ids
        if logic.session_runtime.play_mode and collected and thing_count:
            visible_thing_slots = self.things_without_collected(etable, collected)
        elif filtering and thing_count:
            # Filtered entities are left out of the rows this view draws;
            # a filtered light still lights the editor, as in Radiant.
            visible_thing_slots = self.filtered_thing_rows(etable, view_filters)

        write_state.has_portals = bool(len(etable.portal_slots))
        write_state.entity_table = etable
        write_state.entity_refs = erefs
        write_state.visible_thing_slots = visible_thing_slots
        write_state.thing_hidden = thing_hidden
        write_state.timestamp = time.perf_counter()

        if logic.session_runtime.play_mode and logic.player_runtime.player2:
            p2_pos = glm.vec3(logic.player_runtime.player2.pos)
            p2_cam = p2_pos + glm.vec3(
                0,
                getattr(logic.player_runtime.player2, 'view_height',
                        logic.player_runtime.player2.camera_height),
                0,
            )
            p2_angle = logic.player_runtime.player2.angle
            p2_pitch = logic.player_runtime.player2.pitch
            p2_dir = glm.vec3(
                math.sin(p2_angle) * math.cos(p2_pitch),
                math.sin(p2_pitch),
                math.cos(p2_angle) * math.cos(p2_pitch),
            )
            write_state.player2_pos = p2_pos
            write_state.player2_angle = p2_angle
            write_state.player2_pitch = p2_pitch
            p2 = logic.player_runtime.player2
            if p2.gravity_frame is not None or p2.view_up is not None:
                # Player 2 in a gravity volume: its view in its own frame,
                # as the primary player's above.
                from .gravity_frame import view_basis
                p2_cam, p2_dir, p2_up = view_basis(p2)
                write_state.player2_view_matrix = glm.lookAt(
                    p2_cam, p2_cam + p2_dir, p2_up)
            else:
                write_state.player2_view_matrix = glm.lookAt(
                    p2_cam,
                    p2_cam + p2_dir,
                    glm.vec3(0, 1, 0),
                )
            write_state.player2_health = logic.player_runtime.player2_health
            write_state.player2_max_health = logic.player_runtime.player2_max_health
            write_state.player2_dead = logic.player_runtime.player2_dead
            write_state.player2_underwater = bool(logic.player_runtime.player2.eye_underwater)
            write_state.splitscreen_active = True
        else:
            write_state.splitscreen_active = False

        write_state.level_complete_ui = logic.interaction_runtime.level_complete_ui
        write_state.prepare_ms = (time.perf_counter() - started) * 1000.0
