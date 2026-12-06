"""Parented light and portal runtime delegated from LogicThread.

This subsystem owns the relationship between mover brushes and entities that
follow them. LogicThread remains responsible for session ordering and calls the
runtime at play-mode start, stop, and once per simulation tick.
"""

from __future__ import annotations

from .brush_placement import placed_box, rotation_matrix, runtime_spin
from .portal_transform import (
    rotate_frame, rotation_from_basis, unrotate_frame)


def _mover_centre(brush):
    """Where a mover's centre is now: its authored placement carried by the
    runtime transform the mover table owns (Stage 2b)."""
    return placed_box(brush)[:3]


def _mover_turn(brush):
    """A mover's rotation now, as 3x3 rows (None while unturned): the one
    its collision and drawing use, about its centre, any axis."""
    spin = runtime_spin(brush)
    if spin is None:
        return None
    return rotation_matrix(spin[:3], spin[3])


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
        """Fix each parented portal's place and orientation in its mover's
        own frame, from where both stand as play starts.

        A portal follows its mover rigidly: where it stands relative to the
        mover's centre, and which way it faces, are kept in the mover's
        frame and carried by the mover's whole transform every tick -- its
        centre and its rotation about any axis (_update_parented_portals).
        The frame is measured afresh at every start, from the portal as the
        designer left it, and never saved: a portal moved in the editor
        after a play is not snapped back to where it was then.
        """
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
            thing.properties["_original_rotation"] = [
                thing.get_yaw_degrees(), thing.get_pitch_degrees(),
                thing.get_roll_degrees()]

            centre = _mover_centre(brush)
            turn = _mover_turn(brush)
            local_pos = unrotate_frame(turn, (
                float(thing.pos[0]) - float(centre[0]),
                float(thing.pos[1]) - float(centre[1]),
                float(thing.pos[2]) - float(centre[2])))
            local_basis = tuple(unrotate_frame(turn, axis)
                                for axis in thing.get_basis())

            self._parented_portals.append(
                (thing, brush, local_pos, local_basis)
            )

    def _reset_parented_portals(self):
        logic = self.logic
        for portal, _brush, _local_pos, _local_basis in self._parented_portals:
            original = portal.properties.pop("_original_pos", None)
            if original is not None:
                portal.pos = list(original)

            original_rotation = portal.properties.pop("_original_rotation", None)
            if original_rotation is not None:
                portal.set_rotation_degrees(original_rotation)

        self._parented_portals = []
        self._written = {}

    def _update_parented_portals(self):
        """Carry each parented portal with its mover: its centre to the
        mover's centre plus its offset turned by the mover's rotation, its
        frame turned by the same rotation. (It used to be turned about the
        vertical by the mover's spin angle whatever the spin's axis, and
        swung round the centre the opposite way to the mover: a portal off
        a spinning brush's centre faced one way as it moved the other.)"""
        written = self._written
        for portal, brush, local_pos, local_basis in self._parented_portals:
            centre = _mover_centre(brush)
            spin = runtime_spin(brush)
            mover = (float(centre[0]), float(centre[1]), float(centre[2]),
                     None if spin is None else tuple(float(v) for v in spin))
            last = written.get(id(portal))
            if (last is not None and last[0] == mover
                    and list(portal.pos) == last[1]
                    and portal.properties.get('rotation') == last[2]):
                continue

            turn = _mover_turn(brush)
            offset = rotate_frame(turn, local_pos)
            portal.pos = [float(centre[0]) + offset[0],
                          float(centre[1]) + offset[1],
                          float(centre[2]) + offset[2]]
            basis = tuple(rotate_frame(turn, axis) for axis in local_basis)
            rotation = rotation_from_basis(basis)
            if portal.properties.get('rotation') != rotation:
                portal.set_rotation_degrees(rotation)
            written[id(portal)] = (mover, list(portal.pos),
                                   list(portal.properties.get('rotation')))
