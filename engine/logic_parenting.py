"""Parented light and portal runtime delegated from LogicThread.

This subsystem owns the relationship between mover brushes and entities that
follow them. LogicThread remains responsible for session ordering and calls the
runtime at play-mode start, stop, and once per simulation tick.
"""

from __future__ import annotations

import math

from .brush_placement import placed_box, runtime_spin


def _mover_centre(brush):
    """Where a mover's centre is now: its authored placement carried by the
    runtime transform the mover table owns (Stage 2b)."""
    return placed_box(brush)[:3]


def _mover_yaw(brush):
    """A mover's spin angle in degrees (0 while it does not turn)."""
    spin = runtime_spin(brush)
    return float(spin[3]) if spin is not None else 0.0


class LogicParenting:
    """Runtime for lights and portals parented to mover brushes."""

    def __init__(self, logic, *, light_type=None, portal_type=None):
        self.logic = logic
        self.light_type = light_type
        self.portal_type = portal_type
        self._parented_lights = []
        self._parented_portals = []
        #: id(entity) -> (mover placement, what was written), the last tick's.
        #: Writing a light's pos or a portal's yaw journals a change, which
        #: re-resolves the entity row and bumps draw_version -- every visible-
        #: entity, shadow and probe cache keyed on it was thrown away on every
        #: tick, with the mover standing still.  A tick whose mover has not
        #: moved, and whose entity still holds what was written, writes nothing.
        self._written = {}

    def _init_parented_lights(self):
        logic = self.logic
        self._parented_lights = []
        self._written = {}
        Light = self.light_type
        if not Light:
            return

        for thing in logic.editor_state.things:
            if not isinstance(thing, Light):
                continue

            parent_name = thing.properties.get("parent_mover", "")
            if not parent_name:
                continue

            brush = None
            for candidate in logic.editor_state.brushes:
                if candidate.get("is_mover") and candidate.get("name") == parent_name:
                    brush = candidate
                    break

            if brush is None:
                print(
                    f"[Light] Warning: parent_mover '{parent_name}' not found "
                    f"for light '{thing.name}'"
                )
                continue

            thing.properties["_original_pos"] = list(thing.pos)
            offset = thing.properties.get("parent_offset")
            if not offset or offset == [0.0, 0.0, 0.0]:
                centre = _mover_centre(brush)
                offset = [
                    thing.pos[0] - centre[0],
                    thing.pos[1] - centre[1],
                    thing.pos[2] - centre[2],
                ]
                thing.properties["parent_offset"] = offset

            self._parented_lights.append((thing, brush, offset))

    def _reset_parented_lights(self):
        logic = self.logic
        for light, _brush, _offset in self._parented_lights:
            original = light.properties.pop("_original_pos", None)
            if original is not None:
                light.pos = list(original)
        self._parented_lights = []
        self._written = {}

    def _update_parented_lights(self):
        logic = self.logic
        written = self._written
        for light, brush, offset in self._parented_lights:
            bpos = _mover_centre(brush)
            mover = (float(bpos[0]), float(bpos[1]), float(bpos[2]))
            last = written.get(id(light))
            if last is not None and last[0] == mover and list(light.pos) == last[1]:
                continue
            pos = [
                mover[0] + offset[0],
                mover[1] + offset[1],
                mover[2] + offset[2],
            ]
            light.pos = pos
            written[id(light)] = (mover, list(light.pos))

    def _init_parented_portals(self):
        logic = self.logic
        self._parented_portals = []
        Portal = self.portal_type
        if Portal is None:
            return

        for thing in logic.editor_state.things:
            if not isinstance(thing, Portal):
                continue

            parent_name = thing.properties.get("parent_mover", "")
            if not parent_name:
                continue

            brush = None
            for candidate in logic.editor_state.brushes:
                if candidate.get("is_mover") and candidate.get("name") == parent_name:
                    brush = candidate
                    break

            if brush is None:
                print(
                    f"[Portal] Warning: parent_mover '{parent_name}' not found "
                    f"for portal '{thing.properties.get('name', '')}'"
                )
                continue

            thing.properties["_original_pos"] = list(thing.pos)
            thing.properties["_original_yaw"] = thing.get_yaw_degrees()

            if thing.properties.get("parent_local_pos") is None:
                thing.set_parent_local_transform(
                    list(_mover_centre(brush)), _mover_yaw(brush))

            local_pos = thing.get_parent_local_pos()
            local_yaw = thing.get_parent_local_yaw()

            self._parented_portals.append(
                (thing, brush, local_pos, local_yaw)
            )

    def _reset_parented_portals(self):
        logic = self.logic
        for portal, _brush, _local_pos, _local_yaw in self._parented_portals:
            original = portal.properties.pop("_original_pos", None)
            if original is not None:
                portal.pos = list(original)

            original_yaw = portal.properties.pop("_original_yaw", None)
            if original_yaw is not None:
                portal.set_yaw_degrees(original_yaw)

        self._parented_portals = []
        self._written = {}

    def _update_parented_portals(self):
        logic = self.logic
        written = self._written
        for portal, brush, local_pos, local_yaw in self._parented_portals:
            mover_pos = _mover_centre(brush)
            mover_yaw = _mover_yaw(brush)
            mover = (float(mover_pos[0]), float(mover_pos[1]),
                     float(mover_pos[2]), mover_yaw)
            last = written.get(id(portal))
            if (last is not None and last[0] == mover
                    and list(portal.pos) == last[1]
                    and portal.get_yaw_degrees() == last[2]):
                continue

            yaw_rad = math.radians(mover_yaw)
            cos_y = math.cos(yaw_rad)
            sin_y = math.sin(yaw_rad)

            world_x = (
                mover_pos[0]
                + local_pos[0] * cos_y
                - local_pos[2] * sin_y
            )
            world_z = (
                mover_pos[2]
                + local_pos[0] * sin_y
                + local_pos[2] * cos_y
            )
            portal.pos = [
                world_x,
                mover_pos[1] + local_pos[1],
                world_z,
            ]

            portal.set_yaw_degrees(mover_yaw + local_yaw)
            written[id(portal)] = (mover, list(portal.pos), portal.get_yaw_degrees())
