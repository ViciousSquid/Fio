"""
Native play-session save / load for Fio.

Fio already knows how to *serialize a level* — :meth:`EditorState.get_level_data`
turns the live brush/thing scene (with every entity's current properties and
position) into a plain JSON-able dict, and :meth:`EditorState.load_from_data`
rebuilds it. That is the editor's document format, not a saved game: it captures
the map, but none of the *live* play-session state that only exists once you hit
Play — where the player is standing, how much health is left, which keys have
been picked up, which doors are open, which monsters are dead, and the active
cheat flags.

This module builds a *saved game* on top of that existing capability. A snapshot
is the serialized level (so entity health/dead/collected/hidden and positions
come along for free) plus a ``runtime`` block for the things the level format
never stores: the player transform and stats, the cheat flags, the collected-key
set, and the door / mover / monster animation state.

It is deliberately engine-native: no plugin, no bump to the plugin API
(:data:`plugins.api.API_VERSION` stays ``1.3.0``). :class:`~engine.logic_session.LogicSession`
owns the live-session ``save_session`` / ``load_session`` operations, and the
editor console grows ``save`` / ``load`` / ``quicksave`` / ``quickload`` commands
over that runtime surface.

Snapshot shape::

    {
      "fio_savegame": true,
      "save_version": 2,
      "save_mode": "full",
      "saved_at": "2026-08-21T18:44:00",
      "map": "Simple_Map_Test.json",
      "level": { ... EditorState.get_level_data() ... },
      "player": { pos, angle, pitch, velocity, camera_height,
                  physics_enabled, on_ground, in_water, swimming },
      "player2": { ... } | null,
      "runtime": {
        "god_mode", "buddha_mode", "notarget",
        "camera_mode", "overhead_height", "overhead_tilt", "overhead_orientation",
        "active_weapon", "weapons", "player_ammo", "current_hud_message",
        "player_health", "player_max_health", "player_armor", "player_dead",
        "player2_health", "player2_max_health", "player2_dead",
        "collected_keys": [ ... ],
        "door_states":   { "<index>": {"state", "progress"} },
        "mover_states":  { "<index>": {"progress", "forward"} },
        "monster_states": { "<entity id>": { ... } },
        "sky_cycle": { "clock", "speed", "held",
                       "lights": { "<entity id>": {"colour", "intensity"} } },
        "texture_lights": { "clock",
                            "lights": { "<entity id>": {"authored", "tint"} } }
      }
    }

Restore is applied as an *overlay* onto a live, already-playing session, so it
never rebuilds the scene mid-flight (which would invalidate the logic thread's
caches, spatial grid and object identities). Entity live state is matched back
by the stable UUID every brush and thing carries.

Save modes (``save_version`` 2)
-------------------------------
The same machinery serves three strategies, chosen by the ``save_mode`` metadata
key and reused rather than duplicated:

* ``full`` — the original behaviour: embed the whole level plus player/runtime
  state. Self-contained, largest, needs no base map to restore.
* ``delta`` — embed only the entities/brushes that *differ* from the base map
  (matched by UUID), plus player/runtime state. Smallest, but the base map must
  be present at load. A delta restores by overlaying just those changes onto a
  freshly-loaded base map — the exact same UUID overlay ``full`` uses, fed a
  partial level.
* ``both`` — store the compact delta *and* a complete fallback snapshot. The
  loader prefers the delta and silently falls back to the full snapshot when the
  base map is missing or incompatible.

Loading is automatic (:func:`restore_auto`): the mode is read from metadata, a
legacy save with no ``save_mode`` is treated as ``full``, and the base map is
validated by :func:`classify_base_map` (exact / related / incompatible) so the
loader only prompts when no safe automatic decision exists.
"""

from __future__ import annotations

import hashlib
import json
import os
import time
from typing import Any, Dict, List, Optional

from .change_journal import moved, touch
from .fileio import write_json_atomic
from .prop_entity import MASS_UNIT_KEY, MASS_UNIT_KG, masses_are_kg, migrate_legacy_records
from .spatial import PARKED_DISABLED_KEY, PARKED_HIDDEN_KEY

#: Bump only when the snapshot layout changes incompatibly. This is the *save
#: file* format version and is unrelated to the plugin API version. v2 adds the
#: explicit ``save_mode`` metadata and delta/both support; v1 saves (no
#: ``save_mode``) still load, treated as legacy ``full``. v3 saves the weapons
#: the player has (``runtime.weapons``) in place of v2's ``gun2_obtained``.
SAVE_VERSION = 3

#: Marker key so a stray JSON file is never mistaken for a Fio save.
_MAGIC = "fio_savegame"


def migrate_masses(data: dict) -> dict:
    """Bring a save written before mass was kilograms to kilograms, in place.

    A save says its masses are kilograms by its top-level
    :data:`engine.prop_entity.MASS_UNIT_KEY` (every snapshot
    :func:`build_snapshot` makes has it). One without holds each thing's
    ``mass`` in the old unit -- in its level, its delta's level and its Big
    World cell deltas -- and has each multiplied by
    :data:`engine.physics.rules.LEGACY_MASS_TO_KG` here, then is marked, so
    migrating it again changes nothing. Returns *data*."""
    if not isinstance(data, dict) or not data.get(_MAGIC) or masses_are_kg(data):
        return data
    levels = [data.get("level"), (data.get("delta") or {}).get("level")]
    levels += list((data.get("cell_deltas") or {}).values())
    for level in levels:
        if isinstance(level, dict):
            migrate_legacy_records(level.get("things"))
            if "version" in level:
                # A whole level: it now says what it holds.
                level[MASS_UNIT_KEY] = MASS_UNIT_KG
    data[MASS_UNIT_KEY] = MASS_UNIT_KG
    return data

#: The three save strategies. ``full`` is the default so behaviour is unchanged
#: for anyone who never touches the setting.
SAVE_MODE_FULL = "full"
SAVE_MODE_DELTA = "delta"
SAVE_MODE_BOTH = "both"
VALID_SAVE_MODES = frozenset({SAVE_MODE_FULL, SAVE_MODE_DELTA, SAVE_MODE_BOTH})

#: Optional ``world_mode`` metadata. ``"bigworld"`` marks a save whose delta is a
#: per-cell registry produced by a streaming (Big World) map, which forces delta
#: mode. Absent ⇒ an ordinary single-scene Fio map.
WORLD_MODE_BIGWORLD = "bigworld"


# ---------------------------------------------------------------------------
# small helpers
# ---------------------------------------------------------------------------

def _vec3(v) -> list:
    """A glm.vec3 / sequence as a plain ``[x, y, z]`` list of floats."""
    try:
        return [float(v.x), float(v.y), float(v.z)]
    except AttributeError:
        return [float(v[0]), float(v[1]), float(v[2])]


def _set_vec3(target, value) -> None:
    """Write ``[x, y, z]`` back into a glm.vec3 (in place) or a list."""
    if value is None:
        return
    x, y, z = float(value[0]), float(value[1]), float(value[2])
    try:
        target.x, target.y, target.z = x, y, z
    except AttributeError:
        target[0], target[1], target[2] = x, y, z


#: Brush dict keys the overlay is allowed to write back onto a live brush.
#: Everything else (geometry, positions, direction vectors, flags) comes from the
#: freshly-loaded map and must keep its runtime type — overwriting it with the
#: JSON-degraded (list) form breaks typed math in the engine. Only genuinely
#: gameplay-mutable brush state belongs here; door/mover animation is restored
#: separately via door_states/mover_states.
_BRUSH_OVERLAY_KEYS = frozenset({"hidden", "tint", "gravity_enabled",
                                 "gravity_direction", "gravity_strength",
                                 "gravity_blend_time"})

#: A brush's GUI screens as play left them: page, parameters (a keypad's
#: entry), text set by I/O, shown and greyed-out elements, list rows and
#: their selection (engine.gui_surface.runtime_state). Restored only when a
#: record has it -- never taken away -- so a save from before GUIs keeps them
#: as the map authors them.
GUI_STATE_KEY = "gui_state"

#: The overlay keys a gravity volume's I/O changes in play
#: (engine.gravity_volumes.Volume.write_back). A record that lacks one says
#: nothing about it -- a delta (or a save from before they were saved) holds
#: only what it records -- unless it is the volume's whole record (it carries
#: the volume flag): then a missing key is the default, and is removed.
_BRUSH_GRAVITY_KEYS = frozenset({"gravity_enabled", "gravity_direction",
                                 "gravity_strength", "gravity_blend_time"})

#: Overlay keys a streaming layer may be parking at the instant a save is
#: restored, mapped to the key it stashed the authored value under (see
#: :mod:`engine.spatial`).
#:
#: A save records what an object *is*, not what streaming has temporarily made
#: it.  Written straight onto a parked object, a restored ``hidden``/``disabled``
#: is thrown away the moment the object's cell comes back — unparking overwrites
#: the live flag from the stash — so for a parked object the restored value has
#: to go into the stash instead.  That is the whole difference between a dormant
#: entity's persistent state surviving a save/load and silently reverting.
_PARKABLE_KEYS = {
    "hidden": PARKED_HIDDEN_KEY,
    "disabled": PARKED_DISABLED_KEY,
}


def _overlay_parkable(props: dict, key: str, saved: dict) -> None:
    """Restore one parkable flag onto a live object's property dict.

    *saved* is the object's saved record; the flag being **absent** from it is a
    restored value too, because a serialized level canonicalises a false
    ``hidden``/``disabled`` away.  Writing nothing when the value already
    matches keeps a restore from inventing keys the map never had.
    """
    mark = _PARKABLE_KEYS[key]
    want = bool(saved.get(key))
    if mark in props:                       # parked: streaming owns the flag
        if bool(props[mark]) != want:
            props[mark] = want
        return
    if bool(props.get(key)) == want:
        return
    if want:
        props[key] = True
    else:
        props.pop(key, None)


def _public_state(state: dict) -> dict:
    """A state dict without its cached, underscore-prefixed runtime fields.

    Animation state dicts stash caches the engine recomputes lazily — e.g. a
    mover's ``_direction_np`` (a NumPy array). Those must never round-trip
    through JSON: the array would come back a plain list and the engine would
    then try to multiply a list by a float. Persist only the real state; the
    caches rebuild on the next tick.
    """
    return {k: v for k, v in state.items() if not str(k).startswith("_")}


def _capture_pending_events(logic) -> list:
    """The I/O events that are queued but have not fired yet.

    A save taken while a delayed connection is in flight used to lose it: the
    queue lived only in memory, so a door due to open three seconds later simply
    never opened after a reload.  Events are stored with the time *remaining*
    rather than the absolute fire time, because the manager's clock restarts
    from zero on a fresh session and a stored deadline would be meaningless in
    it — and with UUIDs rather than object references, so a target resolves in
    the restored world the same way it would have in the old one.

    Timers are not captured here; a timer's countdown is its own state (see
    ``logic.timing_runtime.timer_states``) and this is only the queue.
    """
    manager = logic.io_manager
    if manager is None:
        return []
    now = float(manager.current_time)
    events = []
    for event in manager.pending_events:
        try:
            events.append({
                "remaining": max(0.0, float(event.fire_time) - now),
                "target_name": event.target_name,
                "target_id": event.target_id or "",
                "input": event.input_name,
                "parameter": event.parameter,
                "source_name": event.source_name,
                "source_id": event.source_id or "",
                "activator_id": event.activator_id or "",
            })
        except Exception:
            continue
    return events


def _restore_pending_events(logic, events) -> None:
    """Put a saved I/O queue back, rebasing every delay on the live clock."""
    manager = logic.io_manager
    if not events:
        return
    try:
        from editor.io_system import PendingEvent
    except Exception:       # pragma: no cover - editor-less player builds
        return
    now = float(manager.current_time)
    restored = []
    for data in events:
        try:
            restored.append(PendingEvent(
                fire_time=now + max(0.0, float(data.get("remaining", 0.0))),
                target_name=data.get("target_name", ""),
                input_name=data.get("input", ""),
                parameter=data.get("parameter", ""),
                source_name=data.get("source_name", ""),
                connection=None,
                target_id=data.get("target_id", "") or "",
                source_id=data.get("source_id", "") or "",
                activator_id=data.get("activator_id", "") or "",
            ))
        except Exception:
            continue
    manager.pending_events = restored


def _thing_id(thing) -> str:
    try:
        return thing.properties.get("id", "")
    except AttributeError:
        return ""


def _capture_player(player) -> Optional[dict]:
    if player is None:
        return None
    return {
        "pos": _vec3(player.pos),
        "angle": float(getattr(player, "angle", 0.0)),
        "pitch": float(getattr(player, "pitch", 0.0)),
        "velocity": _vec3(getattr(player, "velocity", (0.0, 0.0, 0.0))),
        "camera_height": float(getattr(player, "camera_height", 40.0)),
        "physics_enabled": bool(getattr(player, "physics_enabled", True)),
        "on_ground": bool(getattr(player, "on_ground", False)),
        "in_water": bool(getattr(player, "in_water", False)),
        "swimming": bool(getattr(player, "swimming", False)),
        "ducked": bool(getattr(player, "ducked", False)),
        **_capture_gravity_frame(player),
    }


def _capture_gravity_frame(player) -> dict:
    """The gravity frame the player stands in (engine.gravity_frame), only
    when it is not the world's: a save made outside every gravity volume is
    what it always was."""
    frame = getattr(player, "gravity_frame", None)
    if frame is None:
        return {}
    return {"gravity_down": [float(v) for v in frame.down]}


def _apply_gravity_frame(player, data: dict) -> None:
    from .gravity_frame import frame_for
    down = data.get("gravity_down")
    frame = None
    if isinstance(down, (list, tuple)) and len(down) == 3:
        try:
            frame = frame_for(tuple(float(v) for v in down))
        except (KeyError, TypeError, ValueError):
            frame = None
    if hasattr(player, "gravity_frame"):
        player.gravity_frame = frame
        # Put back, not rolled back: the view is upright in it at once.
        player.view_up = None if frame is None else frame.up
        player._gravity_roll = None


def _apply_player(player, data: Optional[dict]) -> None:
    if player is None or not data:
        return
    _set_vec3(player.pos, data.get("pos"))
    _set_vec3(getattr(player, "velocity", None), data.get("velocity"))
    if "angle" in data:
        player.angle = float(data["angle"])
    if "pitch" in data:
        player.pitch = float(data["pitch"])
    if "camera_height" in data:
        player.camera_height = float(data["camera_height"])
    if hasattr(player, "set_ducked"):
        # The saved position is the centre of whichever hull was in use.
        # A saved standing eye height becomes the one ducking scales from.
        ducked = bool(data.get("ducked", False))
        if not ducked and "camera_height" in data:
            player.stand_camera_height = player.camera_height
        player.set_ducked(ducked)
        # Put back, not walked back: the view is at the restored eye at once.
        player.view_offset = 0.0
    if "physics_enabled" in data:
        player.physics_enabled = bool(data["physics_enabled"])
    if "on_ground" in data:
        player.on_ground = bool(data["on_ground"])
    if "in_water" in data:
        player.in_water = bool(data["in_water"])
    if "swimming" in data:
        player.swimming = bool(data["swimming"])
    _apply_gravity_frame(player, data)


# ---------------------------------------------------------------------------
# snapshot build / restore
# ---------------------------------------------------------------------------

def _capture_moving_brushes(logic) -> dict:
    """Where every mover and door brush is, by UUID, and whether it runs.

    The level record restores no brush transform (delta saves carry none at
    all), and a mover or door is only repositioned from its restored
    ``progress`` while it is moving: a door saved closed but open at load
    time stayed open -- drawn and solid in the wrong place -- and a path
    mover, whose position is not a function of any saved state, stayed
    wherever it had got to.
    """
    from engine import brush_placement
    out = {}
    for brush in logic.editor_state.brushes:
        if not (brush.get("is_mover") or brush.get("is_door")):
            continue
        bid = brush.get("id")
        if not bid or brush.get("pos") is None:
            continue
        # Where it is now -- its authored centre carried by its runtime
        # transform, which the mover table owns (Stage 2b) -- and its spin.
        spin = brush_placement.runtime_spin(brush)
        out[str(bid)] = {
            "pos": _vec3(brush_placement.placed_box(brush)[:3]),
            "rot": float(spin[3]) if spin is not None else 0.0,
            "start_on": bool(brush.get("start_on", False)),
        }
    return out


def _capture_explosions(logic) -> dict:
    """Barrels burning, blown up, or lying as husks (engine.explosions)."""
    runtime = getattr(logic, "explosion_runtime", None)
    return runtime.capture() if runtime is not None else {}


def _capture_rotations(logic) -> dict:
    """Each rotating model's progress, by UUID (engine.model_rotate)."""
    props = getattr(logic, "prop_runtime", None)
    try:
        return _jsonify(props.rotation_snapshot()) if props is not None else {}
    except Exception:
        return {}


def _capture_light_paths(logic) -> dict:
    """Each path-following light's journey, by UUID (engine.light_paths)."""
    paths = getattr(logic, "light_path_runtime", None)
    try:
        return _jsonify(paths.snapshot()) if paths is not None else {}
    except Exception:
        return {}


def _capture_sky_cycle(logic) -> dict:
    """The sky cycle's clock (engine.sky_cycle), when the map has one."""
    cycle = getattr(logic, "sky_cycle_runtime", None)
    try:
        return _jsonify(cycle.snapshot()) if cycle is not None else {}
    except Exception:
        return {}


def _capture_texture_lights(logic) -> dict:
    """The animation clock and the texture-following lights' own colours
    (engine.texture_light)."""
    lights = getattr(logic, "texture_light_runtime", None)
    try:
        return _jsonify(lights.snapshot()) if lights is not None else {}
    except Exception:
        return {}


def _restore_moving_brushes(logic, saved) -> None:
    """Put mover and door brushes back where :func:`_capture_moving_brushes`
    found them: into the mover table, which owns their runtime transform
    (the brush keeps its authored ``pos``). A save's ``pos`` was always the
    brush's centre in play, so older saves restore the same way. Journalled
    as moves, which is how the render tables learn of a move made outside
    the tick."""
    if not saved:
        return
    table = logic.mover_runtime._movers()
    for brush in logic.editor_state.brushes:
        entry = saved.get(str(brush.get("id")))
        if not entry:
            continue
        try:
            table.restore_placement(brush, _vec3(entry["pos"]),
                                    float(entry.get("rot", 0.0)))
            if "start_on" in entry:
                brush["start_on"] = bool(entry["start_on"])
        except (KeyError, TypeError, ValueError, IndexError):
            continue
        moved(brush)


def _capture_sleeping_gravity(logic, gravity, raw, monster_states) -> None:
    """A monster with no AI state yet (asleep, or a triggered ambush) can
    still be falling in a gravity volume (engine.monster_gravity moves it
    before the AI's sleeping return): its fall is saved too, in a state
    record holding the defaults the AI starts every monster with, so a
    restore resumes the fall and the record reads as any other."""
    from .monster_constants import MONSTER_SHOOT_INTERVAL
    for mon in logic.world_runtime.monster_things:
        if id(mon) in raw:
            continue
        vel = gravity.saved_velocity(mon)
        sid = _thing_id(mon) if vel is not None else ""
        if sid:
            monster_states[sid] = {
                "shoot_timer": MONSTER_SHOOT_INTERVAL, "anim_timer": 0.0,
                "in_sight": False, "vel_y": 0.0, "gravity_vel": vel}


def _build_full_snapshot(logic, *, map_name: str = "") -> dict:
    """Capture the live play session on *logic*, the active runtime host, as a dict.

    Call while a play session is active. The returned dict is JSON-serialisable
    and self-contained (it embeds the whole level), so it can be written to disk
    and loaded in a fresh session, or applied back in the same one.
    """
    # Movers and doors Big World has parked are not ticked: each is brought
    # to now, so the save holds where it has got to (its state, placement
    # and path), as for every other.
    try:
        logic.mover_runtime._movers().settle_parked()
    except Exception:
        pass
    # Not swallowed: a level that cannot be serialised must fail the save.
    # Carrying on with an empty level wrote a save with no world in it over
    # the player's slot and reported success.
    level = logic.editor_state.get_level_data()

    # Not swallowed either: an error here used to write a save with no
    # monster state at all and report success. The caller holds the monster
    # lock (LogicSession.save_session), so the AI thread is not adding to the
    # dict while it is read.
    monster_states: Dict[str, Any] = {}
    raw = logic.monster_ai.monster_states or {}
    gravity = getattr(logic.monster_ai, "gravity", None)
    by_obj_id = {id(t): t for t in logic.world_runtime.monster_things}
    for obj_id, state in raw.items():
        mon = by_obj_id.get(obj_id)
        sid = _thing_id(mon) if mon is not None else ""
        if sid:
            # investigating_sound holds a transient (pos, expiry) tuple tied
            # to wall-clock time; drop it rather than persist a stale timer.
            # _public_state also strips any cached _-prefixed runtime fields.
            clean = _public_state(state)
            clean.pop("investigating_sound", None)
            # Falling or drifting in a gravity volume (engine.monster_gravity).
            vel = gravity.saved_velocity(mon) if gravity is not None else None
            if vel is not None:
                clean["gravity_vel"] = vel
            monster_states[sid] = clean
    if gravity is not None:
        _capture_sleeping_gravity(logic, gravity, raw, monster_states)

    runtime = {
        "god_mode": bool(logic.player_runtime.god_mode),
        "buddha_mode": bool(logic.player_runtime.buddha_mode),
        "notarget": bool(logic.player_runtime.notarget),
        "camera_mode": logic.camera.camera_mode,
        "overhead_height": float(logic.camera.overhead_height),
        "overhead_tilt": float(logic.camera.overhead_tilt),
        "overhead_orientation": logic.camera.overhead_orientation,
        "active_weapon": logic.combat_runtime.active_weapon,
        "weapons": sorted(logic.combat_runtime.weapons),
        "player_ammo": max(0, int(logic.combat_runtime.player_ammo)),
        "current_hud_message": logic.interaction_runtime.current_hud_message,
        "player_health": logic.player_runtime.player_health,
        "player_max_health": logic.player_runtime.player_max_health,
        "player_armor": logic.player_runtime.player_armor,
        "player_dead": bool(logic.player_runtime.player_dead),
        "player2_health": logic.player_runtime.player2_health,
        "player2_max_health": logic.player_runtime.player2_max_health,
        "player2_dead": bool(logic.player_runtime.player2_dead),
        "collected_keys": sorted(str(k) for k in logic.player_runtime.collected_keys),
        # A Once trigger that has fired never fires again: loading the game
        # must not re-arm it (only its Reset input does).
        "fired_once_triggers": sorted(logic.trigger_runtime.fired_once_triggers, key=str),
        "door_states": {str(i): _public_state(s) for i, s in logic.mover_runtime.door_states.items()},
        "mover_states": {str(i): _public_state(s) for i, s in logic.mover_runtime.mover_states.items()},
        "monster_states": monster_states,
        "timer_states": {str(k): dict(s)
                         for k, s in logic.timing_runtime.timer_states.items()},
        "pending_io_events": _capture_pending_events(logic),
        "moving_brushes": _capture_moving_brushes(logic),
        "light_paths": _capture_light_paths(logic),
        "sky_cycle": _capture_sky_cycle(logic),
        "texture_lights": _capture_texture_lights(logic),
        "rotations": _capture_rotations(logic),
        "explosions": _capture_explosions(logic),
        "mover_path_states": {
            str(i): _jsonify(_public_state(s))
            for i, s in (logic.mover_runtime.mover_path_states or {}).items()},
    }

    return {
        _MAGIC: True,
        "save_version": SAVE_VERSION,
        MASS_UNIT_KEY: MASS_UNIT_KG,
        "save_mode": SAVE_MODE_FULL,
        "saved_at": time.strftime("%Y-%m-%dT%H:%M:%S"),
        "map": map_name or "",
        "level": level,
        "player": _capture_player(logic.player_runtime.player),
        "player2": _capture_player(logic.player_runtime.player2),
        "runtime": runtime,
    }


# ---------------------------------------------------------------------------
# delta build  (only what differs from the base map, matched by UUID)
# ---------------------------------------------------------------------------

def _jsonify(value):
    """Round-trip *value* through JSON so two representations compare equal.

    NumPy arrays/scalars, glm vectors, tuples and sets all become the plain
    lists/numbers they serialize to, so a live (typed) value and a base value
    loaded from disk don't register a false difference purely from their runtime
    type. Used only for *comparison*; the stored data is the original value.
    """
    return _plain(value)


def _jsonify_slow(value):
    return json.loads(json.dumps(value, default=_json_default))


_JSON_KEYS = {True: "true", False: "false", None: "null"}


def _plain(value):
    """:func:`_jsonify` without the text in between: the same plain value the
    JSON round trip gives, built directly (a Big World cell commit compares a
    few thousand records). Anything it does not know is round-tripped."""
    kind = type(value)
    if kind is str or value is None or kind is bool or kind is int:
        return value
    if kind is float:
        return value
    if isinstance(value, dict):
        out = {}
        for key, item in value.items():
            if type(key) is not str:
                if key is True or key is False or key is None:
                    key = _JSON_KEYS[key]
                elif type(key) is int:
                    key = str(key)
                else:
                    return _jsonify_slow(value)      # the encoder's own rules
            out[key] = _plain(item)
        return out
    if isinstance(value, (list, tuple)):
        return [_plain(item) for item in value]
    if isinstance(value, str):
        return str.__str__(value)
    if isinstance(value, bool):
        return bool(value)
    if isinstance(value, int):
        return int.__index__(value)
    if isinstance(value, float):
        return float(value)
    return _jsonify_slow(value)


def _thing_state(t_data: dict) -> dict:
    """The gameplay-comparable part of a serialized thing.

    Just position and the public (non underscore-prefixed) properties, minus the
    I/O connections the overlay never writes back. This is exactly the surface
    :func:`_overlay_entities` restores, so comparing it is what decides whether a
    thing belongs in the delta.
    """
    props = {
        k: v for k, v in (t_data.get("properties") or {}).items()
        if not str(k).startswith("_") and k != "_io_connections"
    }
    state = {"pos": _jsonify(t_data.get("pos")), "properties": _jsonify(props)}
    if _is_store_record(t_data):
        # A LogicState's values are not properties, and they are most of what
        # a save is for: compared here so a changed store is in the delta.
        state["store"] = _jsonify(_store_values(t_data))
    return state


def _is_store_record(t_data: dict) -> bool:
    return (t_data.get("properties") or {}).get("type") == "logic_state"


def _store_values(t_data: dict) -> dict:
    """The values a serialized LogicState holds: its ``runtime_data``, or its
    authored ``initial_data`` when the record carries none."""
    runtime = t_data.get("runtime_data")
    if isinstance(runtime, dict):
        return runtime
    initial = (t_data.get("properties") or {}).get("initial_data")
    return initial if isinstance(initial, dict) else {}


def _restore_store(live, t_data: dict) -> None:
    """Put a saved LogicState's values back on the live entity and into the
    process-wide registry the I/O handlers and plugins read."""
    if not (_is_store_record(t_data) and hasattr(live, "_sync_to_persistent")):
        return
    from editor import state_values
    live._runtime_data = state_values.load_store(_store_values(t_data))
    live._sync_to_persistent()


def _gui_state(b_data: dict):
    """What play changed in a serialized brush's GUIs (engine.gui_surface
    .runtime_state): its own ``gui_state`` (a delta record), else read from
    its ``gui_faces`` (a whole record); None for a brush with no GUI."""
    if GUI_STATE_KEY in b_data:
        return b_data[GUI_STATE_KEY]
    faces = b_data.get("gui_faces")
    if not faces:
        return None
    from engine.gui_surface import runtime_state
    return runtime_state(faces)


def _brush_overlay(b_data: dict) -> dict:
    """The gameplay-mutable overlay slice of a serialized brush (by value)."""
    out = {k: b_data[k] for k in _BRUSH_OVERLAY_KEYS if k in b_data}
    gui = _gui_state(b_data)
    if gui is not None:
        out[GUI_STATE_KEY] = gui
    return out


def _brushes_by_id(brushes) -> dict:
    out = {}
    for b in brushes or []:
        bid = b.get("id") if isinstance(b, dict) else None
        if bid:
            out[bid] = b
    return out


def _things_by_id(things) -> dict:
    out = {}
    for t in things or []:
        tid = (t.get("properties") or {}).get("id")
        if tid:
            out[tid] = t
    return out


def compute_delta_level(base_level: dict, live_level: dict, base_states=None) -> dict:
    """A partial level holding only entities/brushes that changed from *base*.

    Both arguments are level documents in :meth:`EditorState.get_level_data`
    shape (see :func:`normalize_base_level`). The result is fed straight to
    :func:`_overlay_entities` on restore — a *partial* level of just the changed
    records — so delta restore reuses the full-save UUID overlay unchanged.

    Only meaningful gameplay differences survive: positions and public
    properties for things (dead/collected/hidden/health/… all live there), and
    the gameplay-mutable overlay keys for brushes. Unchanged world data is not
    duplicated. Entities that exist live but not in the base (e.g. spawned at
    runtime) are recorded best-effort; the UUID overlay simply skips them if the
    base map can't supply a match on restore.

    *base_states*, a dict the caller keeps, holds what is compared of each
    base record between calls (keyed by the record, which must not change
    while it is used): a streaming layer diffing one cell at a time against
    the same base works each base record out once, not once a commit.
    """
    if base_states is None:
        thing_base, brush_base = _thing_state, lambda b: _jsonify(_brush_overlay(b))
    else:
        def thing_base(record):
            kept = base_states.get(id(record))
            if kept is None or kept[0] is not record:
                kept = base_states[id(record)] = (record, _thing_state(record))
            return kept[1]

        def brush_base(record):
            key = ('brush', id(record))
            kept = base_states.get(key)
            if kept is None or kept[0] is not record:
                kept = base_states[key] = (record, _jsonify(_brush_overlay(record)))
            return kept[1]
    base_things = _things_by_id((base_level or {}).get("things", []))
    delta_things: List[dict] = []
    for t in (live_level or {}).get("things", []):
        tid = (t.get("properties") or {}).get("id")
        if not tid:
            continue
        base_t = base_things.get(tid)
        if base_t is None or thing_base(base_t) != _thing_state(t):
            delta_things.append(t)

    base_brushes = _brushes_by_id((base_level or {}).get("brushes", []))
    delta_brushes: List[dict] = []
    for b in (live_level or {}).get("brushes", []):
        bid = b.get("id")
        if not bid:
            continue
        base_b = base_brushes.get(bid)
        live_ov = _brush_overlay(b)
        if base_b is None or _jsonify(live_ov) != brush_base(base_b):
            entry = {"id": bid}
            entry.update(live_ov)
            if b.get("is_gravity_volume"):
                # The record holds every gravity key the volume has (it is
                # the whole overlay): flagged so, a key it lacks is the
                # default on restore, not left as play has since made it.
                # Records from before carry no flag and keep what they omit.
                entry["is_gravity_volume"] = True
            delta_brushes.append(entry)

    return {"things": delta_things, "brushes": delta_brushes}


def _base_map_identity(base_level: dict, map_name: str) -> dict:
    """Stable identity of the base map a delta was taken from.

    Records the map name/path plus a structural fingerprint (a hash over the
    sorted set of thing and brush UUIDs) and entity counts. The fingerprint is
    tiny and independent of order or of any gameplay mutation, so it stays valid
    for BigWorld maps and survives a reload. It is what :func:`classify_base_map`
    checks the current map against.
    """
    thing_ids = sorted(
        (t.get("properties") or {}).get("id", "")
        for t in (base_level or {}).get("things", [])
    )
    brush_ids = sorted(
        b.get("id", "") for b in (base_level or {}).get("brushes", [])
    )
    thing_ids = [i for i in thing_ids if i]
    brush_ids = [i for i in brush_ids if i]
    raw = ("\n".join(thing_ids) + "\x00" + "\n".join(brush_ids)).encode("utf-8")
    return {
        "name": os.path.basename(map_name or ""),
        "fingerprint": hashlib.sha1(raw).hexdigest()[:16],
        "thing_count": len(thing_ids),
        "brush_count": len(brush_ids),
    }


def normalize_base_level(raw_level: dict) -> dict:
    """Re-serialize an on-disk map document through the editor's own pipeline.

    Loading a raw map file and running it back out through
    :meth:`EditorState.get_level_data` reproduces exactly the normalization the
    live level went through (type coercion in ``Thing.to_dict``, brush-id
    backfill, I/O handling), so a delta diff compares like with like and doesn't
    invent changes from mere on-disk formatting. Falls back to the raw document
    if the editor state can't be constructed head-less.
    """
    try:
        from editor.editor_state import EditorState
        st = EditorState()
        st.load_from_data(raw_level or {})
        level = st.get_level_data()
    except Exception:
        return raw_level or {}
    # A store built here reads the live registry, so its record would hold
    # the running game's values. The base map's values are the authored ones.
    for t_data in level.get("things", []):
        if _is_store_record(t_data):
            t_data.pop("runtime_data", None)
    return level


def build_snapshot(logic, *, map_name: str = "",
                   save_mode: str = SAVE_MODE_FULL,
                   base_level: Optional[dict] = None,
                   world_mode: Optional[str] = None,
                   cell_deltas: Optional[dict] = None,
                   base_world: Optional[dict] = None) -> dict:
    """Build a save dict for the live play session in the requested *save_mode*.

    * ``full`` (default) — the self-contained snapshot; identical to v1 plus the
      explicit ``save_mode`` marker. Needs no *base_level*.
    * ``delta`` — metadata, base-map identity, the changed-only delta level, and
      player/runtime state. Requires *base_level* (the normalized base map).
    * ``both`` — the delta *and* the complete snapshot as a fallback.

    ``delta``/``both`` silently degrade to ``full`` when no *base_level* is
    available, so a save is never lost just because the base map couldn't be
    resolved.

    When *world_mode* is ``"bigworld"`` a Big World save is forced: the strategy
    is always ``delta`` (a full world snapshot is never written), the changes are
    stored as the per-cell *cell_deltas* registry keyed by cell id, and
    *base_world* carries the base-world identity. This is selected automatically
    for streaming maps; ordinary maps never reach it.
    """
    full = _build_full_snapshot(logic, map_name=map_name)

    if world_mode == WORLD_MODE_BIGWORLD:
        base_map = base_world or _base_map_identity(base_level or {}, map_name)
        return {
            _MAGIC: True,
            "save_version": SAVE_VERSION,
            MASS_UNIT_KEY: MASS_UNIT_KG,
            "save_mode": SAVE_MODE_DELTA,   # forced: Big World never full-saves
            "world_mode": WORLD_MODE_BIGWORLD,
            "saved_at": full.get("saved_at"),
            "map": map_name or "",
            "base_map": base_map,
            "cell_deltas": cell_deltas or {},
            "player": full.get("player"),
            "player2": full.get("player2"),
            "runtime": full.get("runtime"),
        }

    if save_mode == SAVE_MODE_FULL or not base_level:
        return full

    delta_level = compute_delta_level(base_level, full.get("level", {}) or {})
    base_map = _base_map_identity(base_level, map_name)
    common = {
        _MAGIC: True,
        "save_version": SAVE_VERSION,
        MASS_UNIT_KEY: MASS_UNIT_KG,
        "saved_at": full.get("saved_at"),
        "map": map_name or "",
        "base_map": base_map,
        "delta": {"level": delta_level},
        "player": full.get("player"),
        "player2": full.get("player2"),
        "runtime": full.get("runtime"),
    }
    if save_mode == SAVE_MODE_BOTH:
        common["save_mode"] = SAVE_MODE_BOTH
        # The complete snapshot rides along as a recovery/fallback path.
        common["level"] = full.get("level", {})
    else:
        common["save_mode"] = SAVE_MODE_DELTA
    return common


#: Runtime-only monster keys a restored record may lack: the AI's aggro
#: target (an ``id()``), a corpse's fall velocity, a pending kill input.
_TRANSIENT_THING_KEYS = frozenset({"_aggro_target", "_vel_y", "_kill"})


def _drop_absent_keys(live_props: dict, saved_props: dict) -> None:
    """Remove what the object gained after the record was taken.

    A restored record is the object's whole property dict, so a public key
    it lacks did not exist then: a monster killed after a save stayed
    ``dead`` through loading it. Other underscore keys are engine runtime
    state set when play started (a parented light's ``_original_pos``) and
    are left alone, as are connections and the streaming layer's marks.
    """
    for key in [k for k in live_props if k not in saved_props]:
        name = str(key)
        if key == "_io_connections" or key in _PARKABLE_KEYS:
            continue
        if name.startswith("_") and key not in _TRANSIENT_THING_KEYS:
            continue
        del live_props[key]


def _overlay_entities(logic, level: dict, *, complete: bool = False) -> None:
    """Restore live entity state (position + properties) from a saved level.

    Matches by stable UUID so it survives a full scene reload; entities present
    in the save but not the live scene (or vice-versa) are skipped quietly.
    *complete* says each thing record is the object's whole property dict (a
    save's level, a delta's records, the base map), so what a record lacks is
    removed (:func:`_drop_absent_keys`); otherwise records are merged.
    """
    if not level:
        return

    # -- things: restore pos + mutable properties by id --------------------
    live_things = {}
    for t in logic.editor_state.things:
        tid = _thing_id(t)
        if tid:
            live_things[tid] = t
    # A restore teleports entities, so the Prop domain's spatial index has to
    # be told about the Props among them.  Collected and handed over as a batch
    # rather than one call per Thing: a save restores the whole level at once.
    prop_session = logic.prop_runtime
    restored_props = []
    placed = []
    for t_data in level.get("things", []):
        props = t_data.get("properties", {}) or {}
        tid = props.get("id", "")
        live = live_things.get(tid)
        if live is None:
            continue
        try:
            if "pos" in t_data and t_data["pos"] is not None:
                live.pos = list(t_data["pos"])
                placed.append(live)
                if prop_session is not None:
                    restored_props.append(live)
            for k, v in props.items():
                if k == "_io_connections" or k in _PARKABLE_KEYS:
                    continue
                live.properties[k] = v
            if complete:
                _drop_absent_keys(live.properties, props)
            # hidden/disabled last, and through the parking-aware writer: they
            # are the two flags a streaming layer borrows, and the two a stale
            # restore leaves visibly wrong.
            for k in _PARKABLE_KEYS:
                _overlay_parkable(live.properties, k, props)
            _restore_store(live, t_data)
        except Exception:
            continue
        finally:
            touch(live)

    if prop_session is not None and restored_props:
        prop_session.refile(restored_props)
    # The physics bodies among them are where the save put them, and their
    # rotation (a property, restored above) with them.
    session = getattr(logic, 'session_runtime', None)
    physics = getattr(session, 'physics_world', None)
    restore = getattr(physics, 'restore_placements', None)
    if restore is not None and placed:
        restore(placed)

    # -- brushes: restore only genuinely gameplay-mutable state by id ------
    # Static geometry (pos/size/direction/…) comes from the freshly-loaded map
    # and must keep its runtime type; door/mover animation is restored via the
    # door_states/mover_states dicts, not from the brush record.
    live_brushes = {b.get("id"): b for b in logic.editor_state.brushes if b.get("id")}
    for b_data in level.get("brushes", []):
        live = live_brushes.get(b_data.get("id"))
        if live is None:
            continue
        whole = bool(b_data.get("is_gravity_volume"))
        for k in _BRUSH_OVERLAY_KEYS:
            if k in _PARKABLE_KEYS:
                _overlay_parkable(live, k, b_data)
            elif k in b_data:
                live[k] = b_data[k]
            elif k not in _BRUSH_GRAVITY_KEYS or whole:
                live.pop(k, None)
        gui = _gui_state(b_data)
        if gui is not None and live.get("gui_faces"):
            from engine.gui_surface import restore_runtime_state
            restore_runtime_state(live, gui)
        touch(live)


def _restore_runtime_and_players(logic, data: dict) -> None:
    """Apply the player/runtime half of a save (shared by full and delta).

    The ``runtime``/``player``/``player2`` blocks are laid out identically in
    every mode, so full and delta restore both call this after their respective
    entity overlay. Caller is responsible for having overlaid entity state first.
    """
    runtime = data.get("runtime", {}) or {}

    # Linked portals share one active state; a save from before that rule
    # may hold a pair that disagrees.
    from editor.portal_links import normalize_portal_groups
    normalize_portal_groups(logic.editor_state.things)

    # Player(s)
    _apply_player(logic.player_runtime.player, data.get("player"))
    _apply_player(logic.player_runtime.player2, data.get("player2"))
    # The player was put back, not walked back: no portal crossing.
    if data.get("player"):
        logic.portal_runtime.note_player_teleported()
    # Gravity volumes as the restored brushes say (their live state is
    # written onto them, so it was saved with the level).
    gravity = getattr(logic, "gravity_runtime", None)
    if gravity is not None and gravity.volumes:
        gravity.reload()

    # Player cheat flags belong to LogicPlayer.
    player_runtime = logic.player_runtime
    for attr in ("god_mode", "buddha_mode", "notarget"):
        if attr in runtime:
            setattr(player_runtime, attr, bool(runtime[attr]))

    # Player runtime state belongs to LogicPlayer; preserve the save schema
    # while restoring directly into that owner.
    player_runtime = logic.player_runtime
    for attr in (
        "player_health", "player_max_health", "player_armor", "player_dead",
        "player2_health", "player2_max_health", "player2_dead",
    ):
        if attr in runtime:
            setattr(player_runtime, attr, runtime[attr])

    if "fired_once_triggers" in runtime:
        triggers = logic.trigger_runtime
        triggers.fired_once_triggers.clear()
        triggers.fired_once_triggers.update(
            v for v in (runtime["fired_once_triggers"] or ()) if isinstance(v, (str, int)))
        # Whatever pass was open closed with the game it was saved in.
        triggers._once_open.clear()

    interaction = logic.interaction_runtime
    if "current_hud_message" in runtime:
        interaction.current_hud_message = runtime["current_hud_message"]

    combat = logic.combat_runtime
    if "active_weapon" in runtime:
        combat.active_weapon = runtime["active_weapon"]
    if "weapons" in runtime:
        combat.weapons = set(runtime["weapons"])
    elif "active_weapon" in runtime:
        # A v2 save: it recorded the weapon in hand and whether the shotgun had
        # been picked up, which is what the player had.
        combat.weapons = {w for w in (runtime["active_weapon"],) if w}
        if runtime.get("gun2_obtained"):
            combat.weapons.add("gun2")
    if "player_ammo" in runtime:
        combat.player_ammo = int(runtime["player_ammo"])

    # Camera state belongs to LogicCamera.
    if "camera_mode" in runtime:
        logic.camera.set_camera_mode(runtime["camera_mode"])
    for attr in ("overhead_height", "overhead_tilt", "overhead_orientation"):
        if attr in runtime:
            setattr(logic.camera, attr, runtime[attr])

    # Collected keys — rebuild the set from the saved list.
    try:
        logic.player_runtime.collected_keys = set(runtime.get("collected_keys", []) or [])
    except Exception:
        pass

    # Mover/door brush transforms first: the states below animate from them.
    try:
        _restore_moving_brushes(logic, runtime.get("moving_brushes"))
    except Exception:
        pass
    # Path-following lights: their journeys, or the next tick puts each back
    # where it had got to before the load (its pos is the level overlay's).
    try:
        paths = getattr(logic, "light_path_runtime", None)
        if paths is not None:
            paths.restore(runtime.get("light_paths"))
    except Exception:
        pass
    # The animation clock and the lights that follow a picture's colour:
    # their own colours back (the overlay put back a frame's colour).
    try:
        textures = getattr(logic, "texture_light_runtime", None)
        if textures is not None:
            textures.restore(runtime.get("texture_lights"))
    except Exception:
        pass
    # The time of day: after the entity overlay, which put back the lights'
    # values of the moment saved; the cycle writes them from its clock again.
    try:
        cycle = getattr(logic, "sky_cycle_runtime", None)
        if cycle is not None:
            cycle.restore(runtime.get("sky_cycle"))
    except Exception:
        pass
    # Rotating models: where each had turned to, or a valve opened after
    # the save stays open -- and its solid collision with it -- after the load.
    try:
        props = getattr(logic, "prop_runtime", None)
        if props is not None:
            props.restore_rotations(runtime.get("rotations"))
    except Exception:
        pass
    # Barrels burning, blown up or lying as husks: after the entity overlay,
    # whose ids they are matched by.
    try:
        explosions = getattr(logic, "explosion_runtime", None)
        if explosions is not None and "explosions" in runtime:
            explosions.restore(runtime.get("explosions"))
    except Exception:
        pass
    if "mover_path_states" in runtime:
        try:
            logic.mover_runtime.mover_path_states = {
                int(i): dict(s)
                for i, s in (runtime.get("mover_path_states") or {}).items()}
        except Exception:
            pass

    # Door / mover animation state (keys serialize as strings → back to int).
    # _public_state drops any cached _-prefixed fields (e.g. a mover's
    # _direction_np NumPy cache) that an older save may still carry, so the
    # engine rebuilds them with the right type on the next tick.
    try:
        logic.mover_runtime.door_states = {int(i): _public_state(s) for i, s in runtime.get("door_states", {}).items()}
    except Exception:
        pass
    try:
        logic.mover_runtime.mover_states = {int(i): _public_state(s) for i, s in runtime.get("mover_states", {}).items()}
    except Exception:
        pass

    # Monster combat state, remapped from stable id back to the live object id.
    try:
        saved_ms = runtime.get("monster_states", {}) or {}
        if saved_ms and logic.monster_ai is not None:
            by_sid = {}
            for t in logic.world_runtime.monster_things:
                sid = _thing_id(t)
                if sid:
                    by_sid[sid] = t
            remapped = {}
            for sid, state in saved_ms.items():
                mon = by_sid.get(sid)
                if mon is not None:
                    remapped[id(mon)] = _public_state(state)
            logic.monster_ai.monster_states = remapped
            # Monsters in gravity volumes are placed afresh (their saved
            # velocity is taken as each comes under a volume's gravity).
            gravity = getattr(logic.monster_ai, "gravity", None)
            if gravity is not None:
                gravity.reset()
    except Exception:
        pass

    # Logic-timer countdowns, keyed by the timer's UUID so they survive the
    # reload the way every other piece of entity state does.
    try:
        saved_timers = runtime.get("timer_states", {}) or {}
        logic.timing_runtime.timer_states.clear()
        logic.timing_runtime.timer_states.update(
            {str(k): dict(s) for k, s in saved_timers.items()}
        )
    except Exception:
        pass

    # Delayed I/O still in flight.  Restored after the entity overlay, so the
    # UUIDs these events name resolve against the world they will fire into.
    try:
        _restore_pending_events(logic, runtime.get("pending_io_events", []) or [])
    except Exception:
        pass

    # Rebuild the I/O entity lookup caches, since we mutated properties, and
    # refresh the monster sprite cache so dead/alive billboards match the
    # restored health immediately.
    try:
        logic.world_runtime.build_entity_caches()
    except Exception:
        pass
    try:
        from editor.things import Monster
        Monster.clear_sprite_cache()
    except Exception:
        pass

    # A restore moves `hidden`/`disabled` on arbitrary objects, and those are
    # what the host's *durable* derived state is built from — the collision
    # grid above all, which files a brush by `authored_hidden` once and then
    # outlives every frame. Announce it here, at the end of the one function
    # every restore path funnels through, and therefore *after* the state it
    # describes has actually moved: announcing up front would have a host
    # rebuild those caches from the pre-restore world.
    logic.world_runtime.notify_authored_visibility_changed()


def restore_snapshot(logic, data: dict) -> None:
    """Apply a full snapshot from :func:`build_snapshot` onto a live session.

    *logic* must be the active play-mode runtime host whose loaded map
    matches the save. Restore is an overlay — the scene is not rebuilt — so
    object identities, caches and the spatial grid stay valid.
    """
    if not isinstance(data, dict) or not data.get(_MAGIC):
        raise ValueError("not a Fio save file")
    migrate_masses(data)
    # Live entity state first, so anything derived from it below is consistent.
    _overlay_entities(logic, data.get("level", {}) or {}, complete=True)
    _restore_runtime_and_players(logic, data)


def restore_delta(logic, data: dict, base_level: Optional[dict] = None) -> None:
    """Apply a delta save onto a *freshly-loaded base map* live session.

    The delta's partial level (only the changed entities/brushes) is fed to the
    very same UUID overlay a full restore uses; entities the base map doesn't
    have are skipped safely. Player/runtime state is then restored as usual.

    A delta holds only what differed from the base map, so applied to a
    session that has moved on since (a quickload in play) everything it does
    not mention keeps its later state: a monster alive at the save and killed
    since stayed dead. Given *base_level* (the normalized base map), those
    entities are first put back to the base.
    """
    if not isinstance(data, dict) or not data.get(_MAGIC):
        raise ValueError("not a Fio save file")
    migrate_masses(data)
    delta_level = ((data.get("delta") or {}).get("level")) or {}
    if base_level:
        in_delta = {(t.get("properties") or {}).get("id")
                    for t in delta_level.get("things", [])}
        in_delta_brushes = {b.get("id") for b in delta_level.get("brushes", [])}
        _overlay_entities(logic, {
            "things": [t for t in base_level.get("things", [])
                       if (t.get("properties") or {}).get("id") not in in_delta],
            "brushes": [b for b in base_level.get("brushes", [])
                        if b.get("id") not in in_delta_brushes],
        }, complete=True)
    _overlay_entities(logic, delta_level, complete=True)
    _restore_runtime_and_players(logic, data)


# ---------------------------------------------------------------------------
# base-map validation & automatic loading
# ---------------------------------------------------------------------------

#: How the current map relates to the base map a delta was taken from.
BASE_EXACT = "exact"            # identical fingerprint → apply the delta as-is
BASE_RELATED = "related"        # same map, minor edits → UUID overlay, warn
BASE_INCOMPATIBLE = "incompatible"  # different map → do not blindly apply


def classify_base_map(data: dict, current_level: dict,
                      current_map_name: str = "") -> str:
    """Decide how safely a delta save applies to the currently-loaded map.

    Compares the ``base_map`` identity stored in *data* against the live map
    (its normalized level document and name):

    * :data:`BASE_EXACT` — same structural fingerprint. Apply automatically.
    * :data:`BASE_RELATED` — same map name (or a large UUID overlap) but the
      fingerprint drifted from minor edits. Apply via UUID overlay, warn.
    * :data:`BASE_INCOMPATIBLE` — different map and little/no UUID overlap. Do
      not blindly apply.

    A save with no ``base_map`` block (shouldn't happen for delta/both) is
    treated as :data:`BASE_RELATED` so the safe overlay still runs.
    """
    base = data.get("base_map") or {}
    if not base:
        return BASE_RELATED

    current = _base_map_identity(current_level or {}, current_map_name)
    if base.get("fingerprint") and base.get("fingerprint") == current.get("fingerprint"):
        return BASE_EXACT

    same_name = (
        base.get("name")
        and base.get("name") == current.get("name")
    )
    # Measure UUID overlap so a renamed-but-same map is still recognised, and a
    # genuinely different map of coincidentally equal name is not over-trusted.
    base_ids = {
        (t.get("properties") or {}).get("id")
        for t in ((data.get("level") or {}).get("things", []))
    }
    base_ids.discard(None)
    if not base_ids:
        # Delta-only saves don't carry the full base thing set; fall back to the
        # cheaper name signal, treating a same-name map as related.
        return BASE_RELATED if same_name else BASE_INCOMPATIBLE

    live_ids = {
        (t.get("properties") or {}).get("id")
        for t in (current_level or {}).get("things", [])
    }
    live_ids.discard(None)
    overlap = len(base_ids & live_ids) / float(len(base_ids))

    if same_name or overlap >= 0.5:
        return BASE_RELATED
    return BASE_INCOMPATIBLE


def restore_auto(logic, data: dict, *, current_map_name: str = "",
                 base_level: Optional[dict] = None) -> dict:
    """Restore *data* automatically, choosing the path from its ``save_mode``.

    Returns a small report ``{"mode": <mode actually used>, "warning": str}``.
    Raises ``ValueError`` when no safe automatic restore is possible (e.g. a
    delta-only save against a clearly incompatible map, with no full fallback).
    The caller may surface a prompt in that ambiguous/blocked case; ordinary
    loads never prompt.
    """
    if not isinstance(data, dict) or not data.get(_MAGIC):
        raise ValueError("not a Fio save file")
    migrate_masses(data)

    # Big World delta save: a per-cell registry rather than a flat delta level.
    if data.get("world_mode") == WORLD_MODE_BIGWORLD:
        return _restore_bigworld(logic, data, current_map_name)

    mode = data.get("save_mode")
    if mode is None:
        # Legacy v1 (or any) save without an explicit mode → full snapshot.
        mode = SAVE_MODE_FULL

    if mode == SAVE_MODE_FULL:
        restore_snapshot(logic, data)
        return {"mode": SAVE_MODE_FULL, "warning": ""}

    # delta / both both need the current map assessed against the base identity.
    # The map as loaded (*base_level*) when known: mid-session the live level
    # has moved on, which is not the map having changed.
    if base_level:
        current_level = base_level
    else:
        try:
            current_level = logic.editor_state.get_level_data()
        except Exception:
            current_level = {}
    cls = classify_base_map(data, current_level, current_map_name)

    if mode == SAVE_MODE_DELTA:
        if cls == BASE_INCOMPATIBLE:
            raise ValueError(
                "this delta save was made on a different base map "
                f"('{(data.get('base_map') or {}).get('name', '?')}'); "
                "load that map first, or use a full/both save"
            )
        restore_delta(logic, data, base_level)
        warning = ""
        if cls == BASE_RELATED:
            warning = ("base map has changed since this delta was saved; "
                       "applied by UUID, entities that no longer exist were skipped")
        return {"mode": SAVE_MODE_DELTA, "warning": warning}

    if mode == SAVE_MODE_BOTH:
        if cls in (BASE_EXACT, BASE_RELATED):
            try:
                restore_delta(logic, data, base_level)
                warning = ("" if cls == BASE_EXACT else
                           "base map changed; applied delta by UUID, missing "
                           "entities skipped")
                return {"mode": SAVE_MODE_DELTA, "warning": warning}
            except Exception:
                pass  # fall through to the full fallback below
        # Incompatible base map (or the delta path failed) → the fallback.
        restore_snapshot(logic, data)
        return {
            "mode": SAVE_MODE_FULL,
            "warning": "base map incompatible; restored from the full fallback snapshot",
        }

    raise ValueError(f"unknown save_mode '{mode}'")


def _flatten_cell_deltas(cell_deltas: dict) -> dict:
    """Recombine a Big World per-cell registry into one partial level.

    Restoration matches by UUID, not by cell, so every cell's changed records are
    merged back into a single delta level for the standard overlay. Engine-side
    and Big-World-agnostic (mirrors ``persistence.flatten_cell_delta_registry``).
    """
    things: list = []
    brushes: list = []
    for cell in (cell_deltas or {}).values():
        if not isinstance(cell, dict):
            continue
        things.extend(cell.get("things", []) or [])
        brushes.extend(cell.get("brushes", []) or [])
    return {"things": things, "brushes": brushes}


def _restore_bigworld(logic, data: dict, current_map_name: str = "") -> dict:
    """Restore a Big World delta save: validate the world, overlay all cells.

    Validates the base-world identity (fail safe on a clearly different world),
    flattens the per-cell registry and overlays it onto the resident world by
    UUID via the same overlay a normal delta restore uses. The registry is also
    handed to the live Big World session so cells that stream in later carry the
    saved changes.
    """
    # Disk-streaming session: the world isn't fully resident, so it can't be
    # overlaid wholesale — hand off to the session, which streams cells in and
    # re-applies each cell's delta as it loads.
    restore_handler = (
        logic.plugins.services.get("savegame.restore")
        if logic.plugins is not None
        else None
    )
    if restore_handler is not None:
        return restore_handler(data, current_map_name=current_map_name)

    try:
        current_level = logic.editor_state.get_level_data()
    except Exception:
        current_level = {}
    cls = classify_base_map(data, current_level, current_map_name)
    if cls == BASE_INCOMPATIBLE:
        raise ValueError(
            "this Big World save was made on a different world "
            f"('{(data.get('base_map') or {}).get('name', '?')}'); "
            "load that world first"
        )

    cell_deltas = data.get("cell_deltas", {}) or {}
    _overlay_entities(logic, _flatten_cell_deltas(cell_deltas))
    _restore_runtime_and_players(logic, data)

    # Hand the registry to the live streaming session so a cell streamed in later
    # re-applies its saved changes (belt-and-braces for a disk-streamed future;
    # in the in-RAM model the overlay above already reached every resident cell).
    session = (
        logic.plugins.services.get("bigworld")
        if logic.plugins is not None
        else None
    )
    if session is not None:
        session.registry = cell_deltas

    warning = ""
    if cls == BASE_RELATED:
        warning = ("base world changed since this save; applied by UUID, "
                   "missing entities skipped")
    return {"mode": SAVE_MODE_DELTA, "world_mode": WORLD_MODE_BIGWORLD,
            "warning": warning}


# ---------------------------------------------------------------------------
# file IO
# ---------------------------------------------------------------------------

def _json_default(o):
    """Coerce values the stock JSON encoder rejects into plain JSON.

    The embedded level can carry runtime-typed values that aren't JSON-native —
    NumPy arrays/scalars written by the geometry and terrain layers, glm vectors,
    Python sets. Rather than hunt down every field, this makes the whole snapshot
    safe: arrays/vectors become lists, NumPy scalars become Python numbers, sets
    become lists, and anything else falls back to its string form.
    """
    # NumPy arrays and scalars both expose tolist() (scalars → a Python scalar).
    tolist = getattr(o, "tolist", None)
    if callable(tolist):
        try:
            return tolist()
        except Exception:
            pass
    if isinstance(o, (set, frozenset)):
        return list(o)
    # glm vectors and other iterable sequence-likes.
    try:
        return list(o)
    except TypeError:
        return str(o)


def write(path: str, snapshot: dict) -> None:
    """Write *snapshot* to *path* as JSON (creating parent dirs as needed)."""
    directory = os.path.dirname(os.path.abspath(path))
    if directory:
        os.makedirs(directory, exist_ok=True)
    # Atomic: a quicksave overwrites the same slot every time, and a failure
    # part-way through must not cost the player the save they already had.
    # allow_nan=False: a NaN or infinity would write fine and then be refused
    # on load (validate_snapshot), after it had replaced the good save. It
    # raises ValueError here instead, before the old file is touched.
    write_json_atomic(path, snapshot, indent=2, default=_json_default,
                      allow_nan=False)


def read(path: str) -> dict:
    """Read and validate a Fio save file at *path*; returns the snapshot dict."""
    with open(path, "r", encoding="utf-8") as fh:
        data = json.load(fh)
    if not isinstance(data, dict) or not data.get(_MAGIC):
        raise ValueError(f"'{path}' is not a Fio save file")
    ver = data.get("save_version", 0)
    if isinstance(ver, bool) or not isinstance(ver, (int, float)):
        raise ValueError(f"'{path}' has an invalid save_version: {ver!r}")
    if ver > SAVE_VERSION:
        raise ValueError(
            f"save '{path}' is version {ver}, newer than this build supports "
            f"(v{SAVE_VERSION})"
        )
    # A save is shareable input and restore writes it straight into the live
    # world: refuse a malformed one here, before anything is touched.
    from engine.level_validation import validate_snapshot
    try:
        validate_snapshot(data)
    except ValueError as exc:
        raise ValueError(f"'{os.path.basename(path)}' is not a valid save: {exc}") from None
    return migrate_masses(data)
