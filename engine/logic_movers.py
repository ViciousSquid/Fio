"""Mover and door runtime delegated from LogicThread.

LogicThread remains the simulation orchestrator. This module owns
mover/door initialization, state-table access, row reindexing, path-following,
door activation, and per-tick advancement.
"""

from __future__ import annotations

import math
import weakref
from collections import deque

import glm
import numpy as np

from .change_journal import moved, touch
from . import brush_placement
from .gameplay_sounds import (DOOR_SLIDE_SOUND, DOOR_SOUND_RADIUS, DOOR_SOUND_VOLUME,
                              DOOR_SWING_SOUND)
from .mover_table import CLOSED, CLOSING, OPEN, OPENING, MoverTable, swing_settings

#: Most monster door requests held between two door ticks (a paused world
#: keeps them): the oldest go first.
MONSTER_DOOR_REQUESTS = 256

try:
    from editor.debug_console import debug_log
except ImportError:
    def debug_log(category, message):
        print(f"[{category}] {message}")


# Map door_direction editor strings to movement vectors.
DOOR_DIRECTION_MAP = {
    "up":    [0,  1,  0],
    "down":  [0, -1,  0],
    "north": [0,  0,  1],
    "south": [0,  0, -1],
    "east":  [1,  0,  0],
    "west":  [-1, 0,  0],
}


class LogicMovers:
    """Mover and door subsystem for a single LogicThread host."""

    def __init__(self, logic):
        self.logic = logic
        self._mover_table = MoverTable()
        # Held weakly (the logic thread holds this runtime): a parked path
        # follower is worked out along its path nodes.
        self._mover_table.logic = weakref.ref(logic)
        self._moving_rows = None
        self.movers = []
        self.doors = []
        self.mover_path_states = {}
        #: ``index -> name`` of the PathNode each mover last reached (a GUI's
        #: ``{Lift.node}``, engine.gui_bindings).
        self.reached_nodes = {}
        self._mover_brush_list = []
        self._door_brush_list = []
        #: The doors' state codes at the end of the last tick (_door_sounds).
        self._door_codes = None
        #: Doors monsters asked to have open (:meth:`request_monster_open`),
        #: appended by the monster AI thread and drained by this one at its
        #: door tick: ``(door index, id(brush), (x, y, z), hold seconds)``.
        self.monster_door_requests = deque(maxlen=MONSTER_DOOR_REQUESTS)
        from engine.logic_groups import LogicGroups
        self.groups = LogicGroups(logic)

    def _movers(self):
        """Return the dense mover table owned by this runtime."""
        return self._mover_table

    @property
    def mover_states(self):
        """Return the mover state mapping view."""
        return self._movers().movers.states

    @mover_states.setter
    def mover_states(self, states):
        self._movers().movers.replace_states(self.movers, states)

    @property
    def door_states(self):
        """Return the door state mapping view."""
        return self._movers().doors.states

    @door_states.setter
    def door_states(self, states):
        self._movers().doors.replace_states(self.doors, states)

    def _init_movers(self):
        logic = self.logic
        # Grouped brushes that do not move ride their group's mover or door:
        # entered as movers before the rows are built (engine.logic_groups).
        self.groups.attach()
        self.mover_path_states = {}
        self.reached_nodes = {}
        self.movers = []
        states = {}
        for i, brush in enumerate(logic.editor_state.brushes):
            if brush.get("is_mover"):
                # Its runtime transform lives in the mover table; nothing
                # is written into the brush (unified brush model, Stage 2b).
                self.movers.append((i, brush))

                path_target = brush.get("path_target", "")
                if path_target and brush.get("start_on", False):
                    self.mover_path_states[i] = {
                        "current_node": path_target,
                        "lerp_t": 0.0,
                        "origin": list(self._movers().position_of(brush)),
                        "waiting": False,
                        "wait_remaining": 0.0,
                    }
                elif not brush.get("move_once", False):
                    states[i] = {"progress": 0.0, "forward": True}

        self.mover_states = states
        self._mover_brush_list = [b for _, b in self.movers]

    def _reset_movers(self):
        """Play stopped: every mover is where it was authored again. Nothing
        to put back -- play never moved the dict -- but the tables are told."""
        logic = self.logic
        self.movers = []
        self.mover_states = {}
        self.reached_nodes = {}
        self._mover_brush_list = []
        self._movers().reset()
        for brush in logic.editor_state.brushes:
            if brush.get("is_mover"):
                moved(brush)
        self.groups.detach()

    def _init_doors(self):
        logic = self.logic
        self.doors = []
        self._door_codes = None
        self.monster_door_requests.clear()
        states = {}
        for i, brush in enumerate(logic.editor_state.brushes):
            if brush.get("is_door"):
                speed = float(brush.get("door_speed", brush.get("speed", 128.0)))
                distance = float(brush.get("door_distance", brush.get("distance", 128.0)))
                dir_str = brush.get("door_direction", "")
                direction = DOOR_DIRECTION_MAP.get(dir_str, [0, 1, 0])

                if "door_lip" in brush:
                    lip = float(brush.get("door_lip", 0.0))
                    distance = max(1.0, distance - lip)
                swing = swing_settings(brush)
                if swing is not None:
                    # A swinging leaf: the arc its free edge travels, so its
                    # speed is that edge's speed.
                    box = brush_placement.authored_box(brush)
                    width = 2.0 * max(box[3], box[5])
                    distance = max(1.0, width * math.radians(swing[0]))

                self.doors.append((i, brush))

                states[i] = {
                    "progress": 0.0,
                    "state": "closed",
                    "open_timer": 0.0,
                    "speed": speed,
                    "distance": distance,
                    "direction": direction,
                    "_direction_np": (
                        float(direction[0]),
                        float(direction[1]),
                        float(direction[2]),
                    ),
                }

        self.door_states = states
        self._door_brush_list = [b for _, b in self.doors]
        self._moving_rows = tuple(logic.editor_state.brushes)

    def _reset_doors(self):
        logic = self.logic
        self.doors = []
        self._door_codes = None
        self.monster_door_requests.clear()
        self.door_states = {}
        self._door_brush_list = []
        self._movers().reset()
        for brush in logic.editor_state.brushes:
            if brush.get("is_door"):
                moved(brush)

    def _trigger_door_open(self, door_idx: int, brush: dict, at=None):
        """Start opening a door if it is currently closed or closing. A
        swinging one opens away from *at* (x, y, z; by default the player)."""
        logic = self.logic
        if door_idx not in self.door_states:
            return
        state = self.door_states[door_idx]
        if state["state"] in ("closed", "closing"):
            self.aim_door_swing(door_idx, at)
            state["state"] = "opening"
            if logic.io_manager:
                logic.io_manager.fire_output(brush, "OnOpen")
            logic._plugin_emit("door_open", door=brush, door_idx=door_idx)

    def request_monster_open(self, door_idx, brush, at, hold=0.0):
        """A monster at *at* (x, y, z) wants door *door_idx* (*brush*) open:
        called from the monster AI thread, which never touches door state.
        Queued, and done by this thread at its next door tick
        (:meth:`_open_for_monsters`)."""
        self.monster_door_requests.append((door_idx, id(brush), at, hold))

    def _open_for_monsters(self):
        """The doors monsters asked for (engine.monster_doors): each one
        still the brush asked about, neither locked nor needing a key, is
        opened away from its monster if shut or shutting (as if used, so
        ``OnOpen`` fires), and one already open is kept open at least the
        *hold* asked (its open timer topped up), so it does not shut on a
        monster in its doorway. Nothing at all when none asked."""
        requests = self.monster_door_requests
        if not requests:
            return
        doors = self._movers().doors
        held = set()
        while requests:
            try:
                door_idx, brush_id, at, hold = requests.popleft()
            except IndexError:
                break
            row = doors.row_of_index.get(door_idx)
            if row is None or row >= len(doors.brushes):
                continue
            brush = doors.brushes[row]
            if (id(brush) != brush_id or brush.get("door_locked", False)
                    or brush.get("door_needs_key", False)):
                continue
            code = int(doors.code[row])
            if code in (CLOSED, CLOSING):
                self._trigger_door_open(door_idx, brush, at=at)
            elif code == OPEN and hold > 0.0 and row not in held:
                held.add(row)
                state = self.door_states[door_idx]
                if float(state["open_timer"]) < hold:
                    state["open_timer"] = float(hold)

    def aim_door_swing(self, door_idx: int, at=None):
        """A swinging door about to open: it opens away from *at* (x, y, z),
        by default the player, unless it always opens one way. A slide door,
        or one already part open, is left as it is."""
        doors = self._movers().doors
        row = doors.row_of_index.get(door_idx)
        if row is None or not doors.is_swing(row):
            return
        if at is None:
            player = self.logic.player_runtime.player
            if player is not None:
                at = (float(player.pos.x), float(player.pos.y), float(player.pos.z))
        doors.aim_swing(row, at)

    def _door_sounds(self):
        """A door that has just started to move makes its sound, where it
        is: a swinging door as it starts to open (DOOR_SWING_SOUND), a
        sliding door each time it starts to open or to close
        (DOOR_SLIDE_SOUND). Seen by the state codes changing since the last
        tick, whatever started the move (use, a trigger, an input, its
        timer); a door resuming after it waited for someone is not a start."""
        doors = self._movers().doors
        code = doors.code
        last = self._door_codes
        self._door_codes = code.copy()
        if last is None or len(last) != len(code):
            return
        changed = np.flatnonzero(code != last)
        if not len(changed):
            return
        queue = getattr(self.logic.game_state, 'queue_sound', None)
        if queue is None:
            return
        for row in changed.tolist():
            was, now = int(last[row]), int(code[row])
            opens = was in (CLOSED, CLOSING) and now in (OPENING, OPEN)
            closes = was in (OPEN, OPENING) and now in (CLOSING, CLOSED)
            if doors.is_swing(row):
                sound = DOOR_SWING_SOUND if opens else None
            else:
                sound = DOOR_SLIDE_SOUND if opens or closes else None
            if sound:
                queue({'file': sound, 'volume': DOOR_SOUND_VOLUME,
                       'position': [float(v) for v in doors.pos[row]],
                       'radius': DOOR_SOUND_RADIUS})

    def _reindex_moving_brushes(self):
        """Re-key mover and door state after the brush list changes in play.

        States are keyed by brush index, but edits can insert or delete brushes
        before a moving row. Surviving rows keep their runtime state by object
        identity; newly added movers and doors use normal initial state.
        """
        logic = self.logic
        movers, doors = self.movers, self.doors
        m_states, d_states = self.mover_states, self.door_states
        paths = self.mover_path_states

        kept_m = {
            id(brush): (
                dict(m_states[index]) if index in m_states else None,
                paths.get(index),
            )
            for index, brush in movers
        }
        kept_d = {
            id(brush): dict(d_states[index]) if index in d_states else None
            for index, brush in doors
        }

        self._init_movers()
        self._init_doors()

        m_new = {index: dict(state) for index, state in self.mover_states.items()}
        for index, brush in self.movers:
            if id(brush) in kept_m:
                state, path = kept_m[id(brush)]
                m_new.pop(index, None)
                self.mover_path_states.pop(index, None)
                if state is not None:
                    m_new[index] = state
                if path is not None:
                    self.mover_path_states[index] = path
        self.mover_states = m_new

        d_new = {index: dict(state) for index, state in self.door_states.items()}
        for index, brush in self.doors:
            if id(brush) in kept_d:
                d_new.pop(index, None)
                if kept_d[id(brush)] is not None:
                    d_new[index] = kept_d[id(brush)]
        self.door_states = d_new

    def _update_movers(self, delta: float):
        """Advance every mover one tick."""
        self._movers().tick_movers(self.logic, delta)

    def _update_mover_path(self, idx: int, brush: dict, delta: float):
        logic = self.logic
        state = self.mover_path_states[idx]
        node_name = state["current_node"]
        if not node_name:
            return

        node = logic.world_runtime.find_path_node_by_name(node_name)
        if node is None:
            debug_log("IO", f"Mover path: node '{node_name}' not found — stopping")
            self.mover_path_states.pop(idx, None)
            return

        if state["waiting"]:
            state["wait_remaining"] -= delta
            if state["wait_remaining"] <= 0.0:
                state["waiting"] = False
                next_name = node.get_next_node_name()
                if next_name:
                    state["origin"] = list(self._movers().position_of(brush))
                    state["current_node"] = next_name
                    state["lerp_t"] = 0.0
                else:
                    brush["start_on"] = False
                    # Journalled, so the mover table's start_on column
                    # follows and the mover stops at the end of its path.
                    touch(brush)
                    if logic.io_manager:
                        logic.io_manager.fire_output(brush, "OnFullyClosed")
                    self.mover_path_states.pop(idx, None)
            return

        origin = np.array(state["origin"], dtype=float)
        target = np.array(node.pos, dtype=float)
        segment_vec = target - origin
        segment_len = np.linalg.norm(segment_vec)

        if segment_len < 1.0:
            state["lerp_t"] = 1.0
        else:
            speed = brush.get("speed", 64.0) * node.get_speed()
            state["lerp_t"] += (speed * delta) / segment_len

        table = self._movers()
        if state["lerp_t"] >= 1.0:
            state["lerp_t"] = 1.0
            new_pos = target
            move_delta = new_pos - np.array(table.position_of(brush))
            table.move_to(brush, new_pos)

            if logic.player_runtime.player and logic.player_runtime.player.ground_object == brush:
                logic.player_runtime.player.pos += glm.vec3(
                    float(move_delta[0]),
                    float(move_delta[1]),
                    float(move_delta[2]),
                )

            self.reached_nodes[idx] = node_name
            if logic.io_manager:
                logic.io_manager.fire_output(
                    brush, "OnPathNodeReached", value=node_name
                )
                logic.io_manager.fire_output(brush, "OnFullyOpen")
                # The node hears it too, so each node can be wired on its
                # own (an elevator floor opening its door): value, the mover.
                logic.io_manager.fire_output(
                    node, "OnMoverArrived", value=brush.get("name", "")
                )

            if state.get("stop_here"):
                # MoveToPathNode: there, and stays (an elevator's floor).
                # Off, as at the end of a path (journalled, so the mover
                # table's start_on column follows), or its row would step
                # it back toward its authored travel.
                brush["start_on"] = False
                touch(brush)
                self.mover_path_states.pop(idx, None)
                return

            wait_time = node.get_wait_time()
            if wait_time > 0.0:
                state["waiting"] = True
                state["wait_remaining"] = wait_time
            else:
                next_name = node.get_next_node_name()
                if next_name:
                    state["origin"] = list(table.position_of(brush))
                    state["current_node"] = next_name
                    state["lerp_t"] = 0.0
                else:
                    if logic.io_manager:
                        logic.io_manager.fire_output(brush, "OnFullyClosed")
                    self.mover_path_states.pop(idx, None)
        else:
            t = state["lerp_t"]
            eased = (
                4 * t * t * t
                if t < 0.5
                else 1 - pow(-2 * t + 2, 3) / 2
            )
            new_pos = origin + segment_vec * eased
            move_delta = new_pos - np.array(table.position_of(brush))
            table.move_to(brush, new_pos)

            if logic.player_runtime.player and logic.player_runtime.player.ground_object == brush:
                logic.player_runtime.player.pos += glm.vec3(
                    float(move_delta[0]),
                    float(move_delta[1]),
                    float(move_delta[2]),
                )

    def _update_doors(self, delta: float):
        """Advance every door one tick (first opening those monsters asked
        for)."""
        if self.monster_door_requests:
            self._open_for_monsters()
        self._movers().tick_doors(self.logic, delta)
        self._door_sounds()
        # Movers and doors are where this tick put them: carry what is
        # grouped with them.
        self.groups.update()
