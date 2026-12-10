"""GUI faces in play: what the player aims at, and pressing it (engine.gui_surface).

Each play tick, before the use key reaches doors and use-triggers, the
player's view ray is tested against every GUI face within reach
(:data:`engine.gui_surface.USE_REACH`) that nothing nearer blocks. The face it
meets is *focused*: the renderer draws its cursor and the hover highlight of
the button or list row under it (published as ``RenderState.gui_focus``).

A screen seen through an open portal pair is aimed at through it, within
the same reach: the ray goes into one portal and on out of its partner.

Pressing Use or Fire on a focused screen presses what is under the cursor,
and the press is the screen's alone (no door behind it opens, no shot is
fired): a button fires ``On<Name>`` on the brush, a list row selects the row
and fires ``On<Name>Select`` with the row's text as its value. Focusing and
leaving a screen fire ``OnGuiFocus`` / ``OnGuiBlur``.
"""

from __future__ import annotations

import math
import time

import numpy as np

from engine import gui_surface as gs

#: How long a pressed button shows pressed, seconds.
PRESS_SHOW = 0.15


def _key(brush, face):
    """The key a GUI face goes by, here and in engine.gui_surface_gl."""
    return (gs.carrier_id(brush), face)


class LogicGui:
    """The GUI faces of one play session, owned by the LogicThread."""

    def __init__(self, logic):
        self.logic = logic
        self._index_key = None
        self._brushes = ()
        self.focus = None          # (brush, face, layout, u, v, hit) or None
        self._pressed_until = 0.0
        self._pressed_hit = None
        self._boards = {}          # (key, index) -> [BoardMotion, next sound time]
        self._board_key = None
        self._board_carriers = ()

    def reset(self):
        self._index_key = None
        self._brushes = ()
        self.focus = None
        self._pressed_until = 0.0
        self._pressed_hit = None
        self._boards = {}
        self._board_key = None
        self._board_carriers = ()

    # -- the GUI brushes ---------------------------------------------------------
    def brushes(self):
        """The world's GUI carriers: brushes with GUI layouts, and Props
        with a GUI on a screen of their model (engine.gui_models), found
        again when the world or a layout changes."""
        state = getattr(self.logic, 'editor_state', None)
        all_brushes = getattr(state, 'brushes', None) or ()
        all_things = getattr(state, 'things', None) or ()
        key = (gs.revision, id(all_brushes), len(all_brushes),
               id(all_things), len(all_things),
               getattr(state, 'world_epoch', 0))
        if key != self._index_key:
            self._index_key = key
            self._brushes = ([b for b in all_brushes
                              if isinstance(b, dict) and gs.LAYOUTS_KEY in b]
                             + [t for t in all_things
                                if gs.is_thing(t) and gs.carries_layouts(t)])
        return self._brushes

    def board_carriers(self):
        """The GUI carriers with a split-flap board on any face, found again
        with :meth:`brushes` (each tick reads only these: hundreds of
        screens, every element of each, were ~0.4 ms a tick)."""
        carriers = self.brushes()
        if self._board_key != self._index_key:
            self._board_key = self._index_key
            self._board_carriers = [
                carrier for carrier in carriers
                if any(isinstance(layout, dict)
                       and any(element.get('type') == 'flapboard'
                               for element in gs.elements(layout))
                       for layout in gs.layouts(carrier).values())]
        return self._board_carriers

    def lookup(self):
        state = getattr(self.logic, 'editor_state', None)
        return gs.store_lookup(getattr(state, 'things', ()) or (),
                               getattr(state, 'brushes', ()) or ())

    # -- aiming --------------------------------------------------------------------
    def _aim(self):
        try:
            origin, direction = self.logic.combat_runtime._aim()
        except Exception:
            return None
        return (np.array((origin.x, origin.y, origin.z), dtype=np.float64),
                np.array((direction.x, direction.y, direction.z), dtype=np.float64))

    def _blocked(self, brush, origin, direction, distance):
        """Whether a blocking brush other than *brush* is nearer than
        *distance* along the ray."""
        logic = self.logic
        try:
            import glm
            combat = logic.combat_runtime
            rows = logic.collision_runtime.collision_rows()
        except Exception:
            return False
        if rows is None:
            return False
        ray_origin = glm.vec3(*origin)
        ray_dir = glm.vec3(*direction)
        try:
            hit_rows, dists = rows.ray_hits(ray_origin, ray_dir, distance)
        except Exception:
            return False
        thing = brush if gs.is_thing(brush) else None
        wanted = None if thing is not None else brush.get('id')
        for row, dist in zip(hit_rows.tolist(), dists.tolist()):
            if dist >= distance - 0.5:
                break
            other = rows.brushes[row]
            if other is brush or (wanted and other.get('id') == wanted):
                continue
            # A Prop's screen lies on its model: the model's own collision
            # is not in the way of it.
            if thing is not None and other.get('_physics_entity') is thing:
                continue
            if gs.LAYOUTS_KEY in other and gs.has_gui(other):
                continue
            if not combat._blocks_hitscan(other):
                continue
            if '_curve_collision' in other:
                if combat._ray_mesh(other, ray_origin, ray_dir, distance) >= distance - 0.5:
                    continue
            # Its box is met first; is the brush itself? (A box brush is its
            # box; a convex one is tested exactly.)
            if not self._shape_hit_before(other, origin, direction, distance - 0.5):
                continue
            return True
        return False

    @staticmethod
    def _shape_hit_before(brush, origin, direction, distance):
        """Whether the ray meets *brush*'s own shape before *distance*: a box
        brush is its box (already met); an angled one is clipped by its planes."""
        planes = (brush.get('geometry') or {}).get('planes') if isinstance(
            brush.get('geometry'), dict) else None
        if not planes:
            return True
        pos = np.asarray(brush.get('pos') or (0.0, 0.0, 0.0), dtype=np.float64)
        near, far = 0.0, distance
        for plane in planes:
            try:
                normal = np.asarray(plane['n'], dtype=np.float64)
                offset = float(plane['d']) + float(normal @ pos)
            except (KeyError, TypeError, ValueError):
                return True
            denom = float(normal @ direction)
            outside = float(normal @ origin) - offset
            if abs(denom) < 1e-12:
                if outside > 0.0:
                    return False
                continue
            t = -outside / denom
            if denom < 0.0:
                near = max(near, t)
            else:
                far = min(far, t)
            if near > far:
                return False
        return True

    #: How far a Prop's screen may lie from the Prop's origin, for the coarse
    #: reach test (:meth:`_may_reach`): generous, as a model may be scaled.
    THING_SCREEN_SLACK = 512.0

    def _may_reach(self, carrier, origin, reach):
        """Whether *carrier* is shown and near enough to *origin* that one of
        its faces could be within *reach*: a sphere test on where it stands,
        so the faces of the map's far screens are never worked out. A hidden
        carrier -- hidden by I/O, or parked by Big World -- has no screen to
        aim at."""
        if gs.is_thing(carrier):
            props = getattr(carrier, 'properties', None)
            if isinstance(props, dict) and props.get('hidden'):
                return False
            try:
                pos = carrier.pos
                centre = (float(pos[0]), float(pos[1]), float(pos[2]))
            except (TypeError, ValueError, IndexError, AttributeError):
                return True
            slack = self.THING_SCREEN_SLACK
        else:
            if carrier.get('hidden'):
                return False
            try:
                from engine import brush_placement
                cx, cy, cz, hx, hy, hz = brush_placement.placed_box(carrier)
                centre = (float(cx), float(cy), float(cz))
                slack = math.sqrt(float(hx) ** 2 + float(hy) ** 2 + float(hz) ** 2)
            except Exception:
                return True
        dx = centre[0] - float(origin[0])
        dy = centre[1] - float(origin[1])
        dz = centre[2] - float(origin[2])
        limit = reach + slack
        return dx * dx + dy * dy + dz * dz <= limit * limit

    def _nearest(self, origin, direction, reach):
        """``(brush, face, layout, t, u, v)`` of the nearest GUI face the
        ray meets within *reach*, unblocked, or None."""
        best = None
        for brush in self.brushes():
            if not self._may_reach(brush, origin, reach):
                continue
            for face, layout in gs.gui_faces(brush):
                if not layout.get('enabled', True):
                    continue
                frame = gs.face_frame(brush, face, layout)
                if frame is None:
                    continue
                hit = frame.ray_uv(origin, direction, reach)
                if hit is None:
                    continue
                t, u, v = hit
                if best is None or t < best[3]:
                    best = (brush, face, layout, t, u, v)
        if best is None:
            return None
        if self._blocked(best[0], origin, direction, best[3]):
            return None
        return best

    def _portal_pairs(self):
        """``(portal, its open partner)`` for every open portal pair."""
        portals = getattr(self.logic, 'portal_runtime', None)
        things = getattr(portals, 'portal_things', None) or ()
        targets = getattr(portals, 'portal_target_things', None) or ()
        pairs = []
        for portal, target in zip(things, targets):
            if target is None:
                continue
            try:
                if portal.is_active() and target.is_active():
                    pairs.append((portal, target))
            except Exception:
                continue
        return pairs

    def _through_portal(self, origin, direction, reach, nearer_than):
        """The GUI face seen through a portal: the ray goes into an open
        portal's aperture, front to back, nearer than *nearer_than* and
        within *reach*, and comes out of its partner with the reach left
        (engine.portal_transform). ``(brush, face, layout, t, u, v)`` with
        *t* the whole distance, or None."""
        pairs = self._portal_pairs()
        if not pairs:
            return None
        from engine import portal_transform as pt
        best = None
        for portal, target in pairs:
            try:
                normal = np.asarray(portal.get_normal(), dtype=np.float64)
                pos = np.asarray(portal.pos, dtype=np.float64)
            except Exception:
                continue
            denom = float(direction @ normal)
            ahead = float((origin - pos) @ normal)
            if denom >= -1e-9 or ahead <= 0.0:
                continue
            t = ahead / -denom
            if t > reach or (nearer_than is not None and t >= nearer_than):
                continue
            hit = origin + direction * t
            try:
                inside = portal.contains_point(float(hit[0]), float(hit[1]),
                                               float(hit[2]), margin=0.01)
            except Exception:
                inside = False
            if not inside:
                continue
            if self._blocked({}, origin, direction, t):
                continue
            basis_a, basis_b = portal.get_basis(), target.get_basis()
            out_origin = np.asarray(pt.map_point(portal.pos, basis_a, target.pos,
                                                 basis_b, hit), dtype=np.float64)
            out_dir = np.asarray(pt.map_direction(basis_a, basis_b, direction),
                                 dtype=np.float64)
            length = float(np.linalg.norm(out_dir))
            if length <= 1e-9:
                continue
            out_dir /= length
            found = self._nearest(out_origin, out_dir, reach - t)
            if found is None:
                continue
            total = t + found[3]
            if best is None or total < best[3]:
                best = found[:3] + (total,) + found[4:]
        return best

    def find_focus(self):
        """``(brush, face, layout, t, u, v)`` of the GUI face aimed at --
        face to face, or through an open portal -- or None."""
        if not self.brushes():
            return None
        aim = self._aim()
        if aim is None:
            return None
        origin, direction = aim
        direct = self._nearest(origin, direction, gs.USE_REACH)
        through = self._through_portal(origin, direction, gs.USE_REACH,
                                       None if direct is None else direct[3])
        return through if through is not None else direct

    # -- the tick ----------------------------------------------------------------------
    def tick(self, use_pressed=False):
        """Aim, hover and press; returns whether a use press was the
        screen's (and so is not the doors')."""
        self._tick_boards()
        found = self.find_focus()
        previous = self.focus
        if found is None:
            self.focus = None
        else:
            # Only a focused face reads the stores: store_lookup walks every
            # thing, which every tick of every map would otherwise pay.
            lookup = self.lookup()
            brush, face, layout, _t, u, v = found
            hit = gs.element_at(layout, u, v, lookup)
            self.focus = (brush, face, layout, u, v, hit)
        self._announce(previous, self.focus)
        self._beep_on_new_button(previous, self.focus)
        if use_pressed and self.focus is not None:
            self.press()
            return True
        return False

    def press(self):
        """Press what the cursor is on, if a screen is focused; returns
        whether one was (the press is then the screen's)."""
        if self.focus is None:
            return False
        brush, face, layout, _u, _v, hit = self.focus
        self._pressed_until = time.perf_counter() + PRESS_SHOW
        self._pressed_hit = (_key(brush, face), hit)
        if hit is None:
            return True
        index, row = hit
        for output, value in gs.press_element(layout, index, row, self.lookup()):
            if output:
                self._fire(brush, output, value)
        return True

    def _announce(self, previous, current):
        before = (previous[0], previous[1]) if previous else None
        after = (current[0], current[1]) if current else None
        if before is not None and after is not None and before[0] is after[0] and before[1] == after[1]:
            return
        if before is not None:
            self._fire(before[0], 'OnGuiBlur')
        if after is not None:
            self._fire(after[0], 'OnGuiFocus')

    def _beep_on_new_button(self, previous, current):
        """A gentle beep as the cursor comes onto a usable button: one it
        was not on the tick before (a greyed-out button stays silent)."""
        if current is None or current[5] is None or current[5][1] >= 0:
            return
        brush, face, layout, _u, _v, hit = current
        if (previous is not None and previous[0] is brush and previous[1] == face
                and previous[5] is not None and previous[5][0] == hit[0]):
            return
        items = gs.elements(layout)
        if not 0 <= hit[0] < len(items) or items[hit[0]].get('type') != 'button':
            return
        if not gs.element_enabled(items[hit[0]], gs.layout_lookup(layout, self.lookup())):
            return
        game_state = getattr(self.logic, 'game_state', None)
        if game_state is not None:
            from .gameplay_sounds import GUI_BEEP_SOUND, GUI_BEEP_VOLUME
            game_state.queue_sound({'file': GUI_BEEP_SOUND, 'volume': GUI_BEEP_VOLUME})

    # -- split-flap boards ----------------------------------------------------------
    #: Seconds between the clatter's bursts while a board turns.
    BOARD_SOUND_STEP = 0.22

    def _tick_boards(self):
        """Follow every split-flap board (engine.splitflap) as the view
        does, and clatter while its flaps fall: a burst every
        :data:`BOARD_SOUND_STEP`, from the board, as busy and as loud as the
        number of flaps falling."""
        carriers = self.board_carriers()
        boards = []
        for carrier in carriers:
            for face, layout in gs.layouts(carrier).items():
                if not isinstance(layout, dict) or not layout.get('enabled', True):
                    continue
                for index, element in enumerate(gs.elements(layout)):
                    if element.get('type') == 'flapboard':
                        boards.append((carrier, face, layout, index, element))
        if not boards:
            if self._boards:
                self._boards = {}
            return
        from engine import splitflap
        now = time.perf_counter()
        lookup = None
        game_state = getattr(self.logic, 'game_state', None)
        for carrier, face, layout, index, element in boards:
            # Only a board whose text has a {binding} reads the stores: the
            # lookup walks every thing.
            if lookup is None and '{' in str(element.get('text', '')):
                lookup = self.lookup()
            key = (_key(carrier, face), index)
            target = gs.flapboard_cells(element, gs.layout_lookup(layout, lookup))
            rate = splitflap.element_values(element)[6]
            held = self._boards.get(key)
            if held is None or held[0].size != len(target):
                self._boards[key] = [splitflap.BoardMotion(target, now), 0.0]
                continue
            motion = held[0]
            motion.update(target, now, rate=rate, seed=str(key))
            if game_state is None or not element.get('sound', True) or now < held[1]:
                continue
            count = motion.falling(now)
            if not count:
                continue
            held[1] = now + self.BOARD_SOUND_STEP
            density = 'few' if count <= 4 else 'some' if count <= 18 else 'many'
            take = 1 + int(now * 37.0) % 3
            volume = min(1.0, 0.35 + 0.65 * min(1.0, count / 60.0))
            position = None
            frame = gs.face_frame(carrier, face, layout)
            if frame is not None:
                x, y, w, h = gs.element_rect(element)
                cw, ch = gs.canvas_size(layout)
                position = tuple(float(v) for v in frame.point((x + w / 2) / cw, (y + h / 2) / ch))
            request = {'file': f'splitflap_{density}_{take}.wav', 'volume': volume}
            if position is not None:
                request.update(position=position, radius=1400.0)
            game_state.queue_sound(request)

    def _fire(self, brush, output, value=None):
        manager = getattr(self.logic, 'io_manager', None)
        if manager is None:
            return
        try:
            player = getattr(self.logic.player_runtime, 'player', None)
            manager.fire_output(brush, output, value=value, activator_entity=player)
        except Exception as exc:
            print(f'[GUI] {output}: {exc}')

    # -- publishing --------------------------------------------------------------------
    def published_focus(self):
        """``(key, u, v, hit, pressed)`` for RenderState.gui_focus, or None."""
        if self.focus is None:
            return None
        brush, face, _layout, u, v, hit = self.focus
        key = _key(brush, face)
        pressed = (time.perf_counter() < self._pressed_until
                   and self._pressed_hit == (key, hit))
        return (key, float(u), float(v), hit, pressed)
