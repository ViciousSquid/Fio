"""
The Big World plugin: cell streaming for very large Fio maps.

Big World lets a Fio map hold hundreds of thousands of brushes/entities while
only the cells around the player take part in runtime rendering, collision,
entity processing and lighting. It is a **runtime scalability layer**, not a new
world format: it reuses Fio's existing 512-unit spatial grid, keeps every object
in place with its existing UUID, and cooperates with machinery Fio already has
(the render cull's ``hidden`` check, the spatial grid's local collision queries,
the AI/pickup ``disabled`` skip) rather than replacing any subsystem.

This module is the thin FioPlugin wiring:

* ``register``          — declare the :class:`BigWorldSettings` entity + its
                          property schema (its presence is the map's opt-in).
* ``on_play_start``     — if the map opts in, build a :class:`BigWorldSession`
                          and stream in the region around the player.
* ``on_tick``           — advance streaming when the player crosses a cell
                          boundary (cheap; early-outs otherwise).
* ``on_play_stop``      — tear the session down and restore the world exactly.
* ``connect``           — publish a ``bigworld`` service and draw the optional
                          debug overlay via the ``render.overlay`` event.

The plugin ships **disabled by default** and is auto-enabled by the manager only
for maps that contain a ``BigWorldSettings`` entity, so ordinary small maps pay
nothing and behave exactly as before (§19/§20).
"""

from __future__ import annotations

import weakref

from plugins.api import FioPlugin, TickContext, prop

# NOTE: nothing below the plugin's own declaration is imported here.
#
# ``.entities`` is deferred because it pulls in ``editor.things`` and therefore
# the editor package, and the plugin manager reads ``PLUGIN`` off this package at
# import time — an eager import would fire a re-entrant plugin-discovery pass
# (editor bootstrap → load_plugins) before ``PLUGIN`` is set.
#
# ``.manager`` / ``.runtime`` / ``.persistence`` / ``.streaming`` are deferred for
# a stronger reason: *Big World must be absent from a map that does not use it*.
# Being disabled is not the same as being absent. Every map load walks every
# plugin package, so importing the streaming runtime up here meant an ordinary
# Fio map paid for the cell manager, the session and the persistence layer being
# read, compiled and held in ``sys.modules`` for no reason. They are imported
# inside :meth:`on_play_start`, the one place that has just established the map
# really does opt in, so a map with no ``BigWorldSettings`` entity never loads a
# line of the Big World runtime.


class BigWorldPlugin(FioPlugin):
    name = "bigworld"
    version = "1.0.0"
    description = "Cell streaming: keep only the area around the player active in huge maps."
    category = "Big World"
    api_version = "3.0.0"   # built against Fio's API 3.0
    # Disabled by default: only maps that place a BigWorldSettings entity use it.
    # The manager auto-enables the plugin when such a map loads (auto_enable_for_map),
    # so streaming maps just work while ordinary maps never pay for it.
    enabled = False
    _sessions = weakref.WeakKeyDictionary()

    #: Normalised ``type`` of the entity whose presence opts a map in. Kept here
    #: as a bare string rather than read off ``.entities`` so asking "does this
    #: map use Big World?" costs no import at all.
    SETTINGS_TYPE = "bigworldsettings"

    # -- load time ----------------------------------------------------------
    def register(self, api):
        from .config import FIELDS
        from .entities import BigWorldSettings  # lazy: pulls in editor.things
        api.register_entity(BigWorldSettings, menu_label="Big World Settings")
        # One per map: a second would leave the session's config ambiguous
        # (only the first is ever read). Placement, clone and paste refuse it.
        api.register_singleton_entity(self.SETTINGS_TYPE)
        # The schema is derived, not written out again: the entity's defaults
        # and the runtime's coercion read the same table, so a field can't be
        # editable here and invisible to the session (see .config).
        api.register_properties(self.SETTINGS_TYPE, [
            prop(f.key, f.kind, f.label, default=f.default,
                 min=f.min, max=f.max, help=f.help)
            for f in FIELDS
        ])

    # -- runtime host wiring ------------------------------------------------
    def connect(self, host):
        # Keep the host so the overlay handler can reach the live session, and
        # publish the session as a service other plugins/tools can query.
        self._host = host
        host.on("render.overlay", self._on_overlay)
        host.on("world_rebuilt", self._on_world_rebuilt)
        host.on("things_changed", self._on_things_changed)
        host.on("physics.crossed_cell", self._on_bodies_crossed)

    # -- opt-in test --------------------------------------------------------
    @classmethod
    def map_uses_bigworld(cls, things) -> bool:
        """Whether a map actually needs Big World.

        The opt-in is the presence of a ``BigWorldSettings`` entity, and this is
        the *only* question asked of a map before any part of the streaming
        runtime is imported. Accepts live entities or raw map-thing dicts, so a
        map loader can ask before it has built anything.
        """
        for t in things or ():
            props = getattr(t, "properties", None)
            if not isinstance(props, dict):
                if not isinstance(t, dict):
                    continue
                props = t.get("properties", t) or {}
            typ = str(props.get("type") or "").replace("_", "").lower()
            if typ == cls.SETTINGS_TYPE:
                return True
        return False

    # -- play lifecycle -----------------------------------------------------
    def on_play_prepare(self, logic):
        """Park before the world is built: only the starting cells are built.

        Runs before the session builds model collision, physics bodies and
        the spatial grid. Every prop outside the cells around the PlayerStart
        has its model collision deferred -- no model file read, no proxy, no
        body -- and the session builds each as its cell comes in
        (:meth:`BigWorldSession._build_deferred`). On a map of thousands of
        props this is most of the time Play took to start.
        """
        things = logic.editor_state.things
        if not self.map_uses_bigworld(things):
            return
        from .persistence import config_from_settings, find_settings_thing
        settings = find_settings_thing(things)
        if settings is None:
            return
        cfg = config_from_settings(settings)
        if not cfg["enabled"] or cfg.get("disk_streaming"):
            return
        collision = getattr(logic, "collision_runtime", None)
        defer = getattr(collision, "defer_model_collision", None)
        if defer is None:
            return
        pos = self._start_pos(logic)
        if pos is None:
            return
        from .manager import BigWorldManager
        manager = BigWorldManager(
            activation_radius=cfg["activation_radius"],
            deactivation_radius=cfg["deactivation_radius"],
        )
        manager.index_world(logic.editor_state.brushes, things)
        manager.update(pos, force=True)
        defer([t for t in things
               if (getattr(t, "properties", None) or {}).get("model_path")
               and manager.registered(t) and not manager.is_thing_active(t)])

    @staticmethod
    def _start_pos(logic):
        """Where the player starts: the chosen PlayerStart, or the player."""
        start = getattr(logic.session_runtime, "spawn_start", None)
        pos = getattr(start, "pos", None)
        if pos is None:
            player = getattr(logic.player_runtime, "player", None)
            pos = getattr(player, "pos", None)
        if pos is None:
            return None
        try:
            return (float(pos[0]), float(pos[1]), float(pos[2]))
        except (TypeError, ValueError, IndexError):
            return None

    def on_play_start(self, logic):
        things = logic.editor_state.things
        if not self.map_uses_bigworld(things):
            # PluginManager.services is shared across logic instances, so an
            # ordinary map must clear a Big World service published by the
            # previous play session before returning to the normal path.
            self._host.provide("bigworld", None)
            self._host.provide("savegame.restore", None)
            return

        # Big World owns the camera ceiling only while a BigWorld session is
        # actually active. Ordinary maps never need to expose a camera object.
        logic.camera.overhead_height_limit = None
        from .persistence import config_from_settings, find_settings_thing
        from .runtime import BigWorldSession

        settings = find_settings_thing(things)
        if settings is None:
            self._host.provide("bigworld", None)
            self._host.provide("savegame.restore", None)
            return
        cfg = config_from_settings(settings)
        if not cfg["enabled"]:
            self._host.provide("bigworld", None)
            self._host.provide("savegame.restore", None)
            return
        session = None
        restore_handler = None
        if cfg.get("disk_streaming"):
            # Experimental disk-streaming path: genuinely free unloaded cells,
            # re-streaming them from a pristine in-memory partition of the map.
            # Fails safe to the in-RAM session if anything goes wrong.
            try:
                from .streaming import DiskStreamingSession, MemoryCellSource
                source = MemoryCellSource.from_logic(logic)
                session = DiskStreamingSession(
                    logic, source,
                    load_radius=cfg["activation_radius"],
                    evict_radius=cfg["deactivation_radius"],
                )
                session.start()
                restore_handler = session.restore_saved
            except Exception:
                # Undo whatever a half-started session already claimed (the
                # camera-horizon limit, above all) before falling back.
                try:
                    if session is not None:
                        session.stop()
                except Exception:
                    pass
                session = None
        if session is None:
            session = BigWorldSession(
                logic,
                activation_radius=cfg["activation_radius"],
                deactivation_radius=cfg["deactivation_radius"],
                terrain_fill=cfg["terrain_fill"],
                terrain_infinite=cfg["terrain_infinite"],
                terrain_stream_radius=cfg["terrain_stream_radius"],
                sim_near_radius=cfg["sim_near_radius"],
                terrain_stream=cfg["terrain_stream"],
            )
            session.start()
        session._show_debug = cfg["show_cell_debug"]
        self._sessions[logic] = session
        # Expose the live session as a service (renderer/other plugins/tools).
        self._host.provide("bigworld", session)
        self._host.provide("savegame.restore", restore_handler)

    def on_play_stop(self, logic):
        session = self._sessions.get(logic)
        if session is not None:
            session.stop()
            self._sessions.pop(logic, None)
        self._host.provide("bigworld", None)
        self._host.provide("savegame.restore", None)

    def on_tick(self, logic, ctx: TickContext):
        session = self._sessions.get(logic)
        if session is not None:
            session.tick()

    def _on_world_rebuilt(self, ev):
        """Keep the session's registry in step with the scene.

        The engine emits ``world_rebuilt`` from its full entity-cache rebuild;
        smaller membership changes arrive as ``things_changed`` (see
        :meth:`_on_things_changed`). Only a running session
        has anything to reconcile, so an ordinary map does nothing here and
        imports nothing.
        """
        session = self._sessions.get(ev.get("logic"))
        sync = getattr(session, "sync_world", None)
        if sync is not None:
            sync()

    def _on_things_changed(self, ev):
        """Things came or went without a rebuild (a barrel's fire and debris,
        a spawn): file and unfile just those."""
        session = self._sessions.get(ev.get("logic"))
        sync = getattr(session, "sync_world", None)
        if sync is not None:
            sync(added=ev.get("added") or (), removed=ev.get("removed") or ())

    def _on_bodies_crossed(self, ev):
        """Re-file the physics bodies that crossed a cell boundary this step,
        so one rolling out of the live region is parked with the cells it
        rolled into rather than simulated over them (see
        :meth:`BigWorldSession.refile_things`)."""
        session = self._sessions.get(ev.get("logic"))
        if session is not None:
            session.refile_things(ev.get("entities") or ())

    # -- debug overlay ------------------------------------------------------
    def _on_overlay(self, ev):
        """Draw the Big World stats panel + active-cell minimap (editor viewport).

        Uses the live QPainter from the ``render.overlay`` event. Fully guarded:
        no session, not in play mode, or debug turned off ⇒ draws nothing.
        """
        if not ev.get("play_mode"):
            return
        host = self._host
        logic = host.logic
        session = self._sessions.get(logic)
        if session is None or not getattr(session, "_show_debug", False):
            return
        painter = ev.get("painter")
        if painter is None:
            return
        try:
            self._paint_debug(painter, session, ev.get("width", 0), ev.get("height", 0))
        except Exception:
            pass  # never let a debug draw take down the frame

    def _paint_debug(self, painter, session, width, height):
        from PyQt5.QtCore import QRect
        from PyQt5.QtGui import QColor, QFont

        s = session.stats()
        pc = s.get("player_cell")
        pc_txt = f"{pc[0]}, {pc[1]}" if pc else "-"
        horizon = s.get("visual_horizon")
        lines = [
            ("Player Cell", pc_txt),
            ("Active Cells", f"{s['active_cells']}"),
            ("Loaded Cells", f"{s['loaded_cells']}"),
            ("Configured Radius", f"{s['configured_activation_radius']:.0f}"),
            ("Visual Horizon", f"{horizon:.0f}" if horizon is not None else "-"),
            ("Effective Radius", f"{s['activation_radius']:.0f}"),
            ("Active Brushes", f"{s['active_brushes']:,}"),
            ("Total Brushes", f"{s['total_brushes']:,}"),
            ("Active Entities", f"{s['active_entities']:,}"),
            ("Total Entities", f"{s['total_entities']:,}"),
            ("Active Lights", f"{s['active_lights']:,} / {s['total_lights']:,}"),
        ]
        if s.get("terrain_fill"):
            if s.get("terrain_infinite"):
                stream_txt = "∞"  # ∞: streaming forever, no world edge
            else:
                stream_txt = "on" if s.get("terrain_streaming") else "off"
            lines.append(("Terrain Chunks",
                          f"{s.get('terrain_chunks', 0):,} (stream {stream_txt})"))

        pad = 10
        row_h = 16
        panel_w = 230
        panel_h = pad * 2 + row_h * (len(lines) + 1)
        x0 = 12
        y0 = 90  # sit below Fio's own top-left debug text

        painter.save()
        painter.setRenderHint(painter.Antialiasing, False)
        painter.fillRect(QRect(x0, y0, panel_w, panel_h), QColor(10, 12, 20, 200))
        painter.setPen(QColor(120, 90, 200))
        painter.drawRect(QRect(x0, y0, panel_w, panel_h))

        font = QFont("Consolas", 9)
        painter.setFont(font)
        painter.setPen(QColor(180, 150, 240))
        painter.drawText(x0 + pad, y0 + pad + row_h - 4, "BIG WORLD")

        painter.setFont(QFont("Consolas", 8))
        y = y0 + pad + row_h * 2 - 4
        for label, value in lines:
            painter.setPen(QColor(150, 150, 170))
            painter.drawText(x0 + pad, y, label)
            painter.setPen(QColor(230, 230, 245))
            painter.drawText(x0 + pad + 130, y, value)
            y += row_h

        self._paint_minimap(painter, session, x0, y0 + panel_h + 8)
        painter.restore()

    def _paint_minimap(self, painter, session, x0, y0):
        """A tiny top-down map of loaded cells, active ones highlighted."""
        from PyQt5.QtCore import QRect
        from PyQt5.QtGui import QColor

        mgr = session.manager
        if not mgr.cells:
            return
        pc = mgr._last_player_cell or (0, 0)
        span = 8  # cells each way around the player
        px_per_cell = 12
        size = (span * 2 + 1) * px_per_cell
        painter.fillRect(QRect(x0, y0, size, size), QColor(10, 12, 20, 200))
        painter.setPen(QColor(120, 90, 200))
        painter.drawRect(QRect(x0, y0, size, size))
        for cx in range(pc[0] - span, pc[0] + span + 1):
            for cz in range(pc[1] - span, pc[1] + span + 1):
                coord = (cx, cz)
                cell = mgr.cells.get(coord)
                if cell is None:
                    continue
                sx = x0 + (cx - (pc[0] - span)) * px_per_cell
                sz = y0 + (cz - (pc[1] - span)) * px_per_cell
                if coord in mgr.active_cells:
                    col = QColor(110, 200, 130, 230)
                else:
                    col = QColor(60, 60, 80, 200)
                painter.fillRect(QRect(sx + 1, sz + 1, px_per_cell - 2, px_per_cell - 2), col)
        # Player cell marker.
        sx = x0 + span * px_per_cell
        sz = y0 + span * px_per_cell
        painter.setPen(QColor(255, 220, 120))
        painter.drawRect(QRect(sx + 1, sz + 1, px_per_cell - 2, px_per_cell - 2))
