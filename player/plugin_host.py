"""
Player-side plugin host.

Lets the standalone ``.fiopak`` player load and *run* the plugins a package
depends on — so a game built with, say, the Tidy plugin actually plays outside
the editor. It is the player-side counterpart to the editor's native plugin lifecycle hooks; the player drives the same dispatch from its frame loop.

Responsibilities:

* **Load** plugins already installed with the player runtime. A ``.fiopak``
  is only a world container and is never used as a source of Python code.
* **Bridge** the player's free-look camera into the real ``LogicPlayer`` owner
  exposed by the bridge, while providing the plugin host's scene/I/O surfaces
  and building entity instances from the map's data.
* **Dispatch** ``on_play_start`` / ``on_tick`` / ``on_play_stop`` each frame.

Everything is guarded: if the plugin system isn't present or a package needs no
plugins, the host stays inert and the player runs exactly as before.

Note: the player's renderer is still bringing up map-geometry drawing, so plugin
*gameplay* runs here (state changes, HUD text) ahead of the visuals catching up
— ``things`` and ``hud_message`` are exposed for the renderer to consume once it
draws dynamic models.
"""

from __future__ import annotations

import math
import threading
from types import SimpleNamespace
from typing import List, Optional


from engine.items import ItemDefinitions
from engine.prop_runtime import PropSession
from engine.prop_entity import (Prop as CoreProp, PROP_Physics as CorePropPhysics,
                                legacy_model_properties)
from engine.logic_interaction import LogicInteraction
from engine.logic_player import LogicPlayer
from engine.logic_session import LogicSession
from engine.logic_combat import LogicCombat


class _CamPlayer:
    """Adapts the player's free-look camera to the engine player interface.

    Plugin runtimes read ``pos`` / ``angle`` / ``pitch`` / ``camera_height`` and
    build a forward vector as ``(sin a·cos p, sin p, cos a·cos p)``. The player
    camera uses a yaw in degrees whose ground forward is ``(cos yaw, sin yaw)``,
    so ``angle = 90° − yaw`` makes the two conventions agree, and ``pos`` is
    already the eye (``camera_height = 0``).
    """

    def __init__(self):
        self.pos = (0.0, 0.0, 0.0)
        self.angle = 0.0
        self.pitch = 0.0
        self.camera_height = 0.0

    def update(self, cam_pos, cam_yaw_deg: float, cam_pitch_deg: float):
        self.pos = (float(cam_pos[0]), float(cam_pos[1]), float(cam_pos[2]))
        self.angle = math.radians(90.0 - cam_yaw_deg)
        self.pitch = math.radians(cam_pitch_deg)


class _NullIO:
    """No-op I/O manager: plugin output fires are harmless on the player."""

    def fire_output(self, *args, **kwargs):
        pass


class _BridgeLogic:
    """The ``logic`` object the plugin lifecycle/tick hooks receive."""

    def __init__(self, things, plugin_manager=None):
        self.editor_state = SimpleNamespace(things=things, brushes=[])
        self.things = things
        self.play_mode = True
        self.io_manager = _NullIO()
        self._tick_lock = threading.RLock()
        self._plugin_manager = plugin_manager
        self.player_runtime = LogicPlayer(self)
        self.player_runtime.player = _CamPlayer()
        self.session_runtime = LogicSession(self)
        self.interaction_runtime = LogicInteraction(self)
        self.combat_runtime = LogicCombat(self)
        self.prop_runtime = PropSession(self)
        self._prop_drop_interceptor = None

    def _plugin_emit(self, event: str, **data):
        manager = self._plugin_manager
        if manager is None:
            return
        try:
            manager.emit(event, logic=self, **data)
        except Exception:
            pass


class PlayerPluginHost:
    def __init__(self):
        """Host plugins installed with the player runtime."""
        self.manager = None
        self.bridge: Optional[_BridgeLogic] = None
        self.active = False
        # True between build_and_start() and stop(): a session is running.
        self._playing = False
        self.hud_message = ""

    # ------------------------------------------------------------------
    @property
    def things(self) -> List:
        """Plugin entity instances for the current scene (for rendering)."""
        return self.bridge.things if self.bridge is not None else []

    # ------------------------------------------------------------------
    def load(self, package=None) -> bool:
        """Load plugins installed with the player runtime.

        ``package`` is accepted for the caller-side world lifecycle, but it is
        never used as a source of Python code. ``FioPackage`` rejects any
        archive containing a top-level ``plugins/`` payload before this method
        can be reached.
        """
        try:
            from plugins.manager import get_manager, load_plugins
        except Exception:
            return False

        try:
            load_plugins()
            self.manager = get_manager()
        except Exception as exc:
            print(f"[Fio Player] plugin load failed: {exc}")
            return False

        self.active = bool(self.manager and self.manager.plugins)
        return self.active

    # ------------------------------------------------------------------
    def _activate_required_plugins(self, map_data: dict) -> List:
        """Enable the *global* plugins a map declares and apply their config.

        Global plugins (e.g. ``topdown``) place no entities, so they can't be
        auto-enabled from ``things``. A map/package names them under
        ``required_plugins`` (baked in at export), with optional per-plugin
        settings under ``plugin_config``. Returns the plugins activated.
        """
        names = map_data.get("required_plugins") if isinstance(map_data, dict) else None
        if not isinstance(names, (list, tuple)):
            return []
        cfg = map_data.get("plugin_config")
        cfg = cfg if isinstance(cfg, dict) else {}
        activated: List = []
        for nm in names:
            plugin = self.manager.find_plugin(str(nm))
            if plugin is None:
                continue
            try:
                self.manager.set_enabled(plugin, True)
            except Exception:
                pass
            applier = getattr(plugin, "apply_config", None)
            if callable(applier):
                try:
                    applier(cfg.get(str(nm)) or cfg.get(plugin.name) or {})
                except Exception:
                    pass
            activated.append(plugin)
        return activated

    def build_and_start(self, map_data: dict) -> None:
        """Instantiate core Props and plugin entities, then start play."""
        if not self.active or self.manager is None:
            return
        # A new map ends the session the previous one started.
        self.stop()

        try:
            self.manager.auto_enable_for_map(map_data)
        except Exception:
            pass

        required = self._activate_required_plugins(map_data)
        things = []
        for t in map_data.get("things", []):
            if not isinstance(t, dict):
                continue

            typ = t.get("type") or t.get("properties", {}).get("type")
            if not typ:
                continue
            norm = str(typ).replace("_", "").lower()
            properties = dict(t.get("properties", {}))

            if norm == "model":
                # A model is a Prop, in the player as in the editor.
                properties = legacy_model_properties(properties)
                norm = "prop"
            if norm == "prop":
                cls = CoreProp
            elif norm == "propphysics":
                cls = CorePropPhysics
            else:
                cls = self.manager.entity_class_for_type(typ)
            if cls is None:
                continue

            try:
                things.append(
                    cls(
                        pos=list(t.get("pos", [0, 0, 0])),
                        properties=properties,
                    )
                )
            except Exception:
                continue

        if not things and not required:
            self.active = False
            return

        self.bridge = _BridgeLogic(things, self.manager)
        # The map's items, compiled as the editor's play session compiles them.
        definitions = ItemDefinitions()
        definitions.load(map_data.get("items"))
        self.bridge.combat_runtime.items = definitions.registry()
        self._playing = True
        # The engine's Prop registry, exactly as the editor logic thread builds
        # it: one session, filled from the authoritative thing list.  The player
        # does not decide for itself which Things are Props.
        self.bridge.prop_runtime.start()

        try:
            binder = getattr(self.manager, "bind_host", None)
            if binder is not None:
                binder(self.bridge, kind="player")
        except Exception as exc:
            print(f"[Fio Player] plugin host bind failed: {exc}")

        try:
            self.manager.dispatch_play_start(self.bridge)
            emit = getattr(self.manager, "emit", None)
            if emit is not None:
                emit("play_start", logic=self.bridge)
        except Exception as exc:
            print(f"[Fio Player] plugin play-start failed: {exc}")

    def tick(self, dt: float, cam_pos, cam_yaw_deg: float, cam_pitch_deg: float,
             use_pressed: bool) -> None:
        if not self._playing or self.bridge is None or self.manager is None:
            return

        self.bridge.player_runtime.player.update(cam_pos, cam_yaw_deg, cam_pitch_deg)
        self.bridge.interaction_runtime.current_hud_message = ""
        self.bridge.interaction_runtime.current_hud_key_name = None

        props = self.bridge.prop_runtime
        if props is not None:
            props.tick(dt, bool(use_pressed))
            props.sync_physics_positions()

        try:
            self.manager.tick(
                self.bridge,
                use_pressed=bool(use_pressed),
                interaction_consumed=bool(self.bridge.interaction_runtime.current_hud_message),
                delta=dt,
            )
        except Exception:
            return

        self.hud_message = self.bridge.interaction_runtime.current_hud_message

    def camera_override(self, cam_pos, cam_yaw_deg: float, cam_pitch_deg: float):
        """Let a plugin replace the render camera (pos, yaw°, pitch°).

        The player draws from a free-look ``pos``/``yaw``/``pitch`` camera; a
        camera plugin (e.g. ``topdown``) answers the ``camera.player_view`` event
        to move it overhead. Fully guarded and early-outs when nothing listens,
        so a package with no camera plugin renders exactly as before. The input
        camera the caller passes is left untouched — only the returned copy is
        overridden — so movement still happens on the ground.
        """
        default = (cam_pos, cam_yaw_deg, cam_pitch_deg)
        if not self.active or self.manager is None or self.bridge is None:
            return default
        emit = getattr(self.manager, "emit", None)
        if emit is None:
            return default
        has = getattr(self.manager, "has_listeners", None)
        if has is not None and not has("camera.player_view"):
            return default
        try:
            self.bridge.player_runtime.player.update(cam_pos, cam_yaw_deg, cam_pitch_deg)
            ev = emit("camera.player_view", logic=self.bridge,
                      player=self.bridge.player_runtime.player, pos=tuple(cam_pos),
                      yaw=float(cam_yaw_deg), pitch=float(cam_pitch_deg))
            if ev is None:
                return default
            pos = ev.get("pos", cam_pos)
            yaw = ev.get("yaw", cam_yaw_deg)
            pitch = ev.get("pitch", cam_pitch_deg)
            return ((float(pos[0]), float(pos[1]), float(pos[2])),
                    float(yaw), float(pitch))
        except Exception:
            return default

    def stop(self) -> None:
        """End the play session: stop the Props, then the plugins. Idempotent.

        A second call (a level switch and then a quit, say) finds no session
        and does nothing, rather than dispatching ``on_play_stop`` again; and a
        Prop session that fails to stop cannot keep the plugins from hearing
        that play ended.  The bridge, and so :attr:`things`, stays readable:
        it is the world as the session left it.
        """
        bridge = self.bridge
        if not self._playing or bridge is None or self.manager is None:
            return
        self._playing = False

        props = bridge.prop_runtime
        bridge.prop_runtime = None
        if props is not None:
            try:
                props.stop()
            except Exception as exc:
                print(f"[Fio Player] prop session stop failed: {exc}")

        try:
            self.manager.dispatch_play_stop(bridge)
            emit = getattr(self.manager, "emit", None)
            if emit is not None:
                emit("play_stop", logic=bridge)
        except Exception as exc:
            print(f"[Fio Player] plugin play-stop failed: {exc}")
