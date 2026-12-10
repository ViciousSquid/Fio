"""Runtime interaction domain for the unified Prop primitive.

Physics simulation is Soma's (engine.physics). PropSession owns all Prop
interaction state: carrying, collecting, dropping, collection respawns,
and the Prop spatial index.
"""
from __future__ import annotations

import math

import numpy as np

from .physics import HEAVY_MASS, STANDARD_MASS, world_gravity
from .physics import rigid
from .gravity_volumes import AFFECTS_PHYSICS, DEFAULT_DOWN as _WORLD_DOWN
from .prop_entity import PROP_TYPES
from .change_journal import touch
from .spatial import CellIndex, cell_of_point
from .pickup_look import DEFAULT_LOOK as DEFAULT_PICKUP_LOOK


def _vec(p):
    return float(p[0]), float(p[1]), float(p[2])


def _forward(player):
    if getattr(player, 'gravity_frame', None) is not None:
        from .gravity_frame import view_vectors
        return view_vectors(player.angle, player.pitch, player.gravity_frame)[0]
    return (math.sin(player.angle) * math.cos(player.pitch),
            math.sin(player.pitch),
            math.cos(player.angle) * math.cos(player.pitch))


def _length(v):
    return math.sqrt(sum(x * x for x in v))


def _dot(a, b):
    return sum(x * y for x, y in zip(a, b))


class CollectedIds(set):
    """The ``id()`` of every collected Prop, with a ``version`` that moves
    when the set does: the render publication leaves collected Props out of
    the rows a view draws, and works that out again only when it has."""

    __slots__ = ('version',)

    def __init__(self, *args):
        super().__init__(*args)
        self.version = 0

    def add(self, item):
        if item not in self:
            super().add(item)
            self.version += 1

    def discard(self, item):
        if item in self:
            super().discard(item)
            self.version += 1

    def remove(self, item):
        super().remove(item)
        self.version += 1

    def clear(self):
        if self:
            super().clear()
            self.version += 1

    def update(self, *others):
        before = len(self)
        super().update(*others)
        if len(self) != before:
            self.version += 1

    def difference_update(self, *others):
        before = len(self)
        super().difference_update(*others)
        if len(self) != before:
            self.version += 1


class PropSession:
    """Authoritative runtime registry and interaction state for Props.

    PropSession owns the Prop domain. The authoritative world data remains
    the Thing list; this registry and its spatial index are derived from it.
    No separate collection entity system exists.
    """

    DEFAULT_CARRY_REACH = 110.0
    DEFAULT_COLLECT_USE_REACH = 80.0
    DEFAULT_COLLECT_WALK_REACH = 32.0
    DROP_TERMINAL_VELOCITY = 2400.0
    SPRITE_CAMERA_FACING = -10000.0
    RESPAWN_FADE_DURATION = 2.0
    #: The least gap kept between the eye and the near side of a carried
    #: body, however small its carry_distance.
    MIN_CARRY_GAP = 30.0
    #: A held body (engine.physics.Soma.hold) kept further than this from
    #: the hands -- caught on a wall, under something -- for HOLD_BREAK_TIME
    #: seconds slips from them.
    HOLD_BREAK = 48.0
    HOLD_BREAK_TIME = 0.2
    #: How fast a thrown body leaves the hands, units a second, for one of
    #: STANDARD_MASS (20 kg) or less; heavier, it is slower by the square
    #: root of its mass over that.
    THROW_SPEED = 750.0

    def __init__(self, logic):
        self.logic = logic
        self.props = []
        self.held = None
        self.collected_ids = CollectedIds()
        #: Props `pick` froze (id -> Prop): held where they are, never
        #: carried, until Play stops.
        self.frozen = {}
        self.respawn_timers = {}
        #: Props already reported as giving an item that does not resolve.
        self._reported_items = set()
        self.respawn_fades = {}
        #: Rotating models: id(prop) -> (prop, RotateMotion).
        self.rotations = {}
        self._by_id = {}
        self._cells = CellIndex()
        self._filed = {}
        self._max_reach = self.DEFAULT_CARRY_REACH
        self.drop_interceptor = None
        #: How weapon pickups look (Settings > Appearance > Pickups), handed
        #: in by the view; the render publication resolves the entity table
        #: under it (engine.pickup_look).
        self.pickup_look = DEFAULT_PICKUP_LOOK
        #: The play clock the pickups spin on (seconds): it runs with the
        #: world, from 0 when Play starts, and stands still while the world is
        #: paused (a paused tick never reaches update_rotations).
        self.pickup_clock = 0.0
        self._falling = {}
        #: The held Prop's horizontal half-width (from its physics body), and
        #: which Prop it was measured for.
        self._held_extent = 0.0
        self._held_measured = None
        #: Seconds the held body has been too far from the hands.
        self._held_stuck = 0.0

    @staticmethod
    def is_prop(thing):
        return getattr(thing, "properties", {}).get("type") in PROP_TYPES

    @property
    def physics(self):
        return self.logic.session_runtime.physics_world

    # -- registry ---------------------------------------------------------

    def rebuild(self, things=None):
        """Re-derive the Prop registry from the authoritative Thing list."""
        if things is None:
            things = self.logic.editor_state.things
        current = [t for t in things if self.is_prop(t)]
        current_ids = {id(t) for t in current}

        for prop in self.props:
            if id(prop) not in current_ids:
                self._release(prop, restore_home=False)

        known = self._by_id
        for prop in current:
            if id(prop) not in known:
                self._adopt(prop)

        self.props = current
        self._by_id = {id(t): t for t in current}
        self.collected_ids = CollectedIds(
            id(t) for t in current
            if t.properties.get("collect_collected", False)
        )
        if self.held is not None and id(self.held) not in current_ids:
            self.held = None

        self._recalculate_max_reach()

    def adopt_things(self, things):
        """:meth:`rebuild` for Props that were just added to the scene."""
        added = False
        for thing in things:
            if not self.is_prop(thing) or id(thing) in self._by_id:
                continue
            self.props.append(thing)
            self._by_id[id(thing)] = thing
            if thing.properties.get("collect_collected", False):
                self.collected_ids.add(id(thing))
            self._adopt(thing)
            added = True
        return added

    def release_things(self, things):
        """:meth:`rebuild` for Props that just left the scene."""
        gone = {id(thing) for thing in things if id(thing) in self._by_id}
        if not gone:
            return False
        for thing in things:
            if id(thing) in gone:
                self._release(thing, restore_home=False)
                self._by_id.pop(id(thing), None)
                self.collected_ids.discard(id(thing))
        self.props = [prop for prop in self.props if id(prop) not in gone]
        if self.held is not None and id(self.held) in gone:
            self.held = None
        # Only a Prop that set the longest reach can shorten it.
        if any(self._interaction_reach(thing) >= self._max_reach
               for thing in things if id(thing) in gone):
            self._recalculate_max_reach()
        return True

    def by_id(self, entity_id):
        return self._by_id.get(entity_id)

    def _adopt(self, prop):
        prop.properties["_prop_home_pos"] = list(prop.pos)
        # A carried model is turned with the player and keeps that facing
        # where it is dropped (_turn_with_player writes its rotation): the
        # facing it was placed with is put back with its place.
        rotation = prop.properties.get("rotation")
        if isinstance(rotation, (list, tuple)):
            prop.properties["_prop_home_rotation"] = list(rotation)
        prop.properties.pop("_drop_requested", None)
        self._file(prop)
        if self.physics is not None:
            self.physics.set_rest_callback(prop, self._on_rest)
            self.physics.set_kinematic(prop, False)

    # -- `pick`: freeze, save -------------------------------------------------

    def freeze(self, prop):
        """Hold *prop*'s body where it is until Play stops (or unfreeze):
        still in the way of others, never moved by them, never carried.
        False when it has no body."""
        physics = self.physics
        if physics is None or physics.get_body(prop) is None:
            return False
        if self.held is prop:
            self.held = None
        physics.set_kinematic(prop, True)
        self.frozen[id(prop)] = prop
        return True

    def unfreeze(self, prop):
        """Let a frozen *prop* go: it falls and can be carried again."""
        if self.frozen.pop(id(prop), None) is None:
            return False
        if self.physics is not None:
            self.physics.set_kinematic(prop, False)
        return True

    def save_home(self, prop):
        """Make where *prop* is now the place Stop puts it back to."""
        if "_prop_home_pos" in prop.properties:
            prop.properties["_prop_home_pos"] = list(prop.pos)
        rotation = prop.properties.get("rotation")
        if "_prop_home_rotation" in prop.properties and isinstance(rotation, (list, tuple)):
            prop.properties["_prop_home_rotation"] = list(rotation)

    def _release(self, prop, restore_home=True):
        home = prop.properties.pop("_prop_home_pos", None)
        home_rotation = prop.properties.pop("_prop_home_rotation", None)
        prop.properties.pop("_drop_requested", None)
        self._unfile(prop)
        if self.physics is not None:
            self.physics.set_rest_callback(prop, None)
            self.physics.set_kinematic(prop, False)
        if restore_home and home is not None:
            prop.pos = home
        if (restore_home and home_rotation is not None
                and prop.properties.get("rotation") != home_rotation):
            prop.properties["rotation"] = home_rotation
            touch(prop)

    # -- spatial membership -----------------------------------------------

    def _interaction_reach(self, prop):
        p = prop.properties
        reach = 0.0

        if p.get("carry_enabled", False):
            try:
                reach = max(reach, float(
                    p.get("carry_reach", self.DEFAULT_CARRY_REACH)))
            except (TypeError, ValueError):
                reach = max(reach, self.DEFAULT_CARRY_REACH)

        if p.get("collect_enabled", False):
            activation = p.get("collect_activation", "walk_over")
            reach = max(
                reach,
                self.DEFAULT_COLLECT_USE_REACH
                if activation == "use"
                else self.DEFAULT_COLLECT_WALK_REACH,
            )

        return reach

    def _recalculate_max_reach(self):
        self._max_reach = self.DEFAULT_CARRY_REACH
        for prop in self.props:
            self._max_reach = max(self._max_reach, self._interaction_reach(prop))

    def _file(self, prop):
        coord = cell_of_point(float(prop.pos[0]), float(prop.pos[2]))
        self._cells.insert_point(prop, float(prop.pos[0]), float(prop.pos[2]))
        self._filed[id(prop)] = coord
        self._max_reach = max(self._max_reach, self._interaction_reach(prop))

    def _unfile(self, prop):
        coord = self._filed.pop(id(prop), None)
        if coord is not None:
            self._cells.remove_point(prop, coord)

    def moved(self, prop):
        previous = self._filed.get(id(prop))
        if previous is None:
            return
        x, z = float(prop.pos[0]), float(prop.pos[2])
        coord = cell_of_point(x, z)
        if coord == previous:
            return
        self._cells.remove_point(prop, previous)
        self._cells.insert_point(prop, x, z)
        self._filed[id(prop)] = coord

    def refile(self, props):
        for prop in props:
            self.moved(prop)

    def sync_physics_positions(self):
        """Re-file the bodies that crossed a cell boundary on the step just
        taken, and return them (empty when none did, or with no physics)."""
        physics = self.physics
        if physics is None:
            return ()
        moved = physics.entities_that_changed_cell()
        if moved:
            self.refile(moved)
        return moved

    def props_within(self, x, z, radius):
        cells = self._cells
        found = []
        for coord in cells.cells_within(x, z, radius):
            found.extend(cells.cell(coord))
        return found

    # -- lifecycle --------------------------------------------------------

    def start(self):
        self.held = None
        self.collected_ids.clear()
        self.respawn_timers.clear()
        self.respawn_fades.clear()
        self.rebuild()
        for prop in self.props:
            prop._respawn_fade_alpha = 1.0
        self.pickup_clock = 0.0
        self._start_rotations()

    def stop(self):
        for prop in self.props:
            self._release(prop)
            prop._respawn_fade_alpha = 1.0
            prop._carry_sprite_yaw = None       # one still held when Play stops
            prop._carry_turn = None
        self._stop_rotations()
        self.pickup_clock = 0.0
        self.held = None
        self.frozen = {}
        self.props = []
        self._by_id = {}
        self.collected_ids.clear()
        self.respawn_timers.clear()
        self.respawn_fades.clear()
        self._falling.clear()
        self._cells.clear()
        self._filed.clear()
        self._max_reach = self.DEFAULT_CARRY_REACH

    # -- Rotate animation (engine.model_rotate) ------------------------------
    #
    # A model Prop with Rotate on turns about its own axis during Play --
    # continuously, swinging, or turning to an angle -- driven by one
    # RotateMotion each (the same one the Animation tab's Preview runs). Only
    # the angle reaches the Prop (``_rotate_angle``, runtime state the
    # renderer draws); nothing is written into its properties, so Stop
    # leaves the map as it was.

    def _start_rotations(self):
        from .model_rotate import RotateMotion, axis_index, rotates_in_play
        self.rotations = {}
        for prop in self.props:
            prop._rotate_angle = 0.0
            props = prop.properties
            if not rotates_in_play(props):      # off, not a model, or physics
                continue
            bounds = None
            if str(props.get('rotate_axis', 'auto')).lower() not in ('x', 'y', 'z'):
                runtime = getattr(self.logic, 'collision_runtime', None)
                try:
                    bounds = runtime.compute_model_bounds(props['model_path']) if runtime else None
                except Exception:
                    bounds = None
            prop._rotate_axis = axis_index(props.get('rotate_axis'), bounds)
            motion = RotateMotion(props)
            self.rotations[id(prop)] = (prop, motion)
            prop._rotate_angle = motion.angle

    def _stop_rotations(self):
        for prop, _motion in self.rotations.values():
            prop._rotate_angle = 0.0
        for prop in self.props:
            prop._rotate_angle = 0.0
        self.rotations = {}

    def update_rotations(self, delta):
        """Step every Rotate. Called with the movers and the light paths, at
        the head of the tick: machinery turns through a cutscene, the death
        screen and the level-complete screen, as a mover moves through them,
        and a solid model has turned before the player moves against it.
        The pickups' spin clock runs with them."""
        self.pickup_clock += delta
        if not self.rotations:
            return
        turned = False
        for prop, motion in list(self.rotations.values()):
            before = motion.angle
            for event in motion.step(delta):
                if event == 'stopped':
                    self._fire(prop, "OnRotateStopped")
            if motion.angle != before:
                prop._rotate_angle = motion.angle
                turned = True
        if turned:
            # A solid model's collision turns with it (engine.logic_groups.
            # CarriedModels), before physics steps against it.
            groups = getattr(getattr(self.logic, 'mover_runtime', None), 'groups', None)
            if groups is not None:
                groups.follow_models()

    def _motion(self, prop):
        entry = self.rotations.get(id(prop))
        return None if entry is None else entry[1]

    def rotation_snapshot(self):
        """Every Rotate's progress, by its Prop's id (engine.savegame)."""
        out = {}
        for prop, motion in self.rotations.values():
            pid = str(prop.properties.get('id') or '')
            if pid:
                out[pid] = motion.snapshot()
        return out

    def restore_rotations(self, saved):
        """Carry each Rotate on from where :meth:`rotation_snapshot` found
        it: a valve turned after the save is as it was when it was saved,
        and so is the collision of a solid model that turned with it."""
        if not isinstance(saved, dict):
            return
        for prop, motion in self.rotations.values():
            entry = saved.get(str(prop.properties.get('id') or ''))
            if isinstance(entry, dict) and motion.restore(entry):
                prop._rotate_angle = motion.angle
        groups = getattr(getattr(self.logic, 'mover_runtime', None), 'groups', None)
        if groups is not None:
            groups.follow_models()

    def start_rotate(self, prop):
        """StartRotate (Turn: turn to its Angle); fires OnRotateStarted."""
        motion = self._motion(prop)
        if motion is None or not motion.start():
            return False
        self._fire(prop, "OnRotateStarted")
        return True

    def stop_rotate(self, prop):
        """StopRotate: Continuous coasts down, Swing eases to rest where it
        is, Turn turns back; OnRotateStopped once it has come to rest."""
        motion = self._motion(prop)
        if motion is None or not motion.stop():
            return False
        if not motion.moving:
            self._fire(prop, "OnRotateStopped")
        return True

    def toggle_rotate(self, prop):
        motion = self._motion(prop)
        if motion is None:
            return False
        return self.stop_rotate(prop) if motion.running else self.start_rotate(prop)

    def reverse_rotate(self, prop):
        """ReverseRotate: the other way (Turn: back, or on again)."""
        motion = self._motion(prop)
        if motion is None:
            return False
        if motion.mode == 'turn':
            return self.toggle_rotate(prop)
        return motion.reverse()

    def set_rotate_speed(self, prop, speed):
        """SetRotateSpeed: degrees a second, for this Play only."""
        motion = self._motion(prop)
        return False if motion is None else motion.set_speed(speed)

    def rotate_velocity_of(self, prop):
        """A Continuous rotation's speed now, degrees a second (0: none)."""
        motion = self._motion(prop)
        return 0.0 if motion is None else motion.velocity

    # -- I/O --------------------------------------------------------------

    def _fire(self, prop, output, activator=None):
        io = self.logic.io_manager
        if io is not None:
            if activator is None:
                io.fire_output(prop, output)
            else:
                io.fire_output(prop, output, activator_entity=activator)

    def _on_rest(self, prop):
        self._fire(prop, "OnRest")

    # -- interaction ------------------------------------------------------

    def tick(self, delta, use_pressed):
        player = self.logic.player_runtime.player
        if player is None:
            return

        self._update_respawns(delta)
        self._update_respawn_fades(delta)
        self._update_falling(delta)

        eye_pos = _vec(player.pos)
        if getattr(player, 'gravity_frame', None) is not None:
            from .gravity_frame import view_basis
            e = view_basis(player)[0]
            eye = (float(e.x), float(e.y), float(e.z))
        else:
            eye = (
                eye_pos[0],
                eye_pos[1] + float(getattr(player, "view_height",
                                           getattr(player, "camera_height", 40.0))),
                eye_pos[2],
            )
        forward = _forward(player)

        if self.held is not None:
            self._carry(eye, forward, use_pressed, delta)
            return

        # Walk-over collection is passive and therefore happens before any
        # use-driven carry/collection decision.
        if self._collect_walk_over():
            return

        if use_pressed:
            # A use-activated collectible wins over carrying the same Prop.
            if self._collect_in_view(eye, forward):
                return
            self._carry_in_view(eye, forward)

    def _carry_in_view(self, eye, forward):
        candidates = self.props_within(
            eye[0], eye[2], self._max_reach)
        best = None
        best_distance = None

        for prop in candidates:
            p = prop.properties
            if p.get("disabled") or not p.get("carry_enabled", False):
                continue
            if id(prop) in self.frozen:
                continue
            if p.get("collect_collected", False):
                continue
            if self._too_heavy(p):
                continue

            dx = float(prop.pos[0]) - eye[0]
            dy = float(prop.pos[1]) - eye[1]
            dz = float(prop.pos[2]) - eye[2]
            distance = _length((dx, dy, dz))
            reach = float(p.get("carry_reach", self.DEFAULT_CARRY_REACH))
            if distance < 0.001 or distance > reach:
                continue
            if _dot(forward, (
                dx / distance, dy / distance, dz / distance
            )) < 0.86:
                continue
            if best_distance is None or distance < best_distance:
                best, best_distance = prop, distance

        if best is not None:
            self.held = best
            # Lock the billboard's facing direction at pickup. The world
            # position still follows the player's view, but the sprite itself
            # no longer rotates with the camera.
            try:
                best._carry_sprite_yaw = float(self.logic.player_runtime.player.angle)
            except (TypeError, ValueError):
                best._carry_sprite_yaw = 0.0
            self._falling.pop(id(best), None)
            self._held_stuck = 0.0
            best._hold_yaw = None
            if self._holds(best):
                # Held as a body: taken in the first _carry.
                pass
            elif self.physics is not None:
                # Before its turn is remembered: taking a body over may turn
                # it (a barrel on its side is stood up in the hands).
                self.physics.set_kinematic(best, True)
            # A model turns with the player instead, so the side facing the
            # player stays facing them: without it the player's view swung
            # round a model that kept its world facing.
            if self._is_model(best):
                best._carry_turn = (best._carry_sprite_yaw,
                                    list(best.properties.get('rotation') or (0.0, 0.0, 0.0)))
            self._fire(best, "OnCarried")

    def _holds(self, prop):
        """Whether *prop* is carried as a body in the hands (Soma.hold): it
        has one, and its physics is on. Anything else is put where the hands
        are."""
        physics = self.physics
        return (physics is not None and hasattr(physics, 'hold')
                and bool(prop.properties.get("physics_enabled", False))
                and physics.get_body(prop) is not None)

    def throw(self):
        """Throw what the player holds as a body, along the view. False
        when nothing is held that way (the shot is then a shot)."""
        prop = self.held
        player = self.logic.player_runtime.player
        if prop is None or player is None or not self._holds(prop):
            return False
        forward = _forward(player)
        try:
            mass = max(1.0, float(prop.properties.get("mass", STANDARD_MASS)) / STANDARD_MASS)
        except (TypeError, ValueError):
            mass = 1.0
        speed = self.THROW_SPEED / math.sqrt(mass)
        velocity = [forward[i] * speed for i in range(3)]
        moving = getattr(player, "velocity", None)
        try:
            velocity = [velocity[i] + float(moving[i]) for i in range(3)]
        except (TypeError, ValueError, IndexError):
            pass
        self._let_go(prop, velocity)
        return True

    def _let_go(self, prop, velocity=None):
        """Out of the hands: a held body let go (thrown at *velocity*)."""
        self.held = None
        self._held_stuck = 0.0
        self.physics.let_go(prop, velocity)
        if velocity is None:
            drop = float(prop.properties.get("drop_velocity", 0.0) or 0.0)
            if drop:
                body = self.physics.get_body(prop)
                v = list(body.velocity)
                self.physics.wake(prop, [v[0], v[1] + drop, v[2]])
        prop._carry_sprite_yaw = None
        prop._carry_turn = None
        prop._hold_yaw = None
        self._fire(prop, "OnDropped")

    @staticmethod
    def _too_heavy(properties):
        """A Prop at the heaviest mass is never picked up, whatever its Carry
        setting says: it is the mass at which the player cannot push it
        either (engine.physics.HEAVY_MASS)."""
        try:
            return float(properties.get("mass", STANDARD_MASS)) >= HEAVY_MASS
        except (TypeError, ValueError):
            return False

    def _carry_extent(self, prop):
        """How far the held Prop reaches toward the eye from its centre: its
        physics body's horizontal half-width, or 0 without a body."""
        body = self.physics.get_body(prop) if self.physics is not None else None
        if body is None:
            return 0.0
        half = body.half_extents
        return max(float(half[0]), float(half[2]))

    def _collectable(self, prop):
        p = prop.properties
        return (
            p.get("collect_enabled", False)
            and not p.get("collect_collected", False)
            and not p.get("disabled", False)
        )

    def _item(self, prop):
        """The compiled item an ``item`` pickup gives, or None."""
        return self.logic.combat_runtime.items.resolve(
            prop.properties.get("collect_item"))

    def _activation(self, prop):
        """How *prop* is collected: walked over, or used.

        An item says for itself: a pickup item by its definition, a weapon by
        walking over it. Health, ammo and keys use the Prop's own setting.
        """
        p = prop.properties
        if p.get("collect_type") == "item":
            item = self._item(prop)
            return item.pickup.activation if item is not None and item.pickup else "walk_over"
        return p.get("collect_activation", "walk_over")

    def _collect_walk_over(self):
        player = self.logic.player_runtime.player
        if player is None:
            return False

        player_pos = _vec(player.pos)
        for prop in self.props_within(
            player_pos[0], player_pos[2],
            self.DEFAULT_COLLECT_WALK_REACH,
        ):
            if not self._collectable(prop):
                continue
            if self._activation(prop) != "walk_over":
                continue

            dx = float(prop.pos[0]) - player_pos[0]
            dy = float(prop.pos[1]) - player_pos[1]
            dz = float(prop.pos[2]) - player_pos[2]
            if (_length((dx, dy, dz)) <= self.DEFAULT_COLLECT_WALK_REACH
                    and self._collect(prop)):
                return True
        return False

    def _collect_in_view(self, eye, forward):
        candidates = self.props_within(
            eye[0], eye[2], self.DEFAULT_COLLECT_USE_REACH)
        best = None
        best_distance = None

        for prop in candidates:
            if not self._collectable(prop):
                continue
            if self._activation(prop) != "use":
                continue

            dx = float(prop.pos[0]) - eye[0]
            dy = float(prop.pos[1]) - eye[1]
            dz = float(prop.pos[2]) - eye[2]
            distance = _length((dx, dy, dz))
            if distance < 0.001 or distance > self.DEFAULT_COLLECT_USE_REACH:
                continue
            if _dot(forward, (
                dx / distance, dy / distance, dz / distance
            )) <= 0.8:
                continue
            if best_distance is None or distance < best_distance:
                best, best_distance = prop, distance

        if best is None:
            return False

        if best.properties.get("collect_type") == "item":
            item = self._item(best)
            collect_label = item.name if item is not None else "Item"
        else:
            collect_label = str(
                best.properties.get("collect_type", "health")
            ).replace("_", " ").title()
        self.logic.interaction_runtime.current_hud_message = f"[E] Collect {collect_label}"
        return self._collect(best)

    # -- what collecting gives ----------------------------------------------

    def _give_health(self, amount):
        player_runtime = self.logic.player_runtime
        player_runtime.player_health = min(
            player_runtime.player_max_health,
            player_runtime.player_health + amount,
        )

    def _give_ammo(self, amount):
        try:
            current_ammo = max(0, int(self.logic.combat_runtime.player_ammo))
        except (AttributeError, TypeError, ValueError):
            current_ammo = 0
        self.logic.combat_runtime.player_ammo = current_ammo + max(0, amount)

    def _give_key(self, key_name):
        if key_name:
            self.logic.player_runtime.collected_keys.add(key_name)
            self.logic.interaction_runtime.current_hud_key_name = key_name

    def _give_item(self, item):
        """Apply what *item* -- a compiled weapon or pickup -- gives.

        Returns False when there is nothing to give (a pickup naming a weapon
        item that does not resolve), so the Prop stays where it is.
        """
        if item.kind == "weapon":
            self.logic.combat_runtime.give_weapon(item, switch=True)
            return True
        pickup = item.pickup
        if pickup.effect == "health":
            self._give_health(pickup.amount)
        elif pickup.effect == "ammo":
            self._give_ammo(pickup.amount)
        elif pickup.effect == "armor":
            self.logic.player_runtime.give_armor(pickup.amount)
        elif pickup.effect == "key":
            self._give_key(pickup.key_name)
        elif pickup.effect == "weapon":
            weapon = self.logic.combat_runtime.items.resolve(pickup.item_id)
            if weapon is None or weapon.kind != "weapon":
                return False
            self.logic.combat_runtime.give_weapon(weapon, switch=True)
        return True

    def _collect(self, prop, *, grant=None, collector=None):
        """Collect *prop*; False (and nothing happens) if it gives nothing."""
        p = prop.properties
        collect_type = p.get("collect_type", "health")
        value = p.get("collect_value", 25)

        try:
            value_num = int(value)
        except (TypeError, ValueError):
            value_num = 25

        item = None
        if grant is not None:
            item = self._item(prop) if collect_type == "item" else None
            if collect_type == "item" and item is None:
                self._report_unknown_item(prop)
                return False
            if not grant(collect_type, value_num, item):
                return False
        elif collect_type == "health":
            self._give_health(value_num)
        elif collect_type == "key":
            self._give_key(p.get("collect_key_name", ""))
        elif collect_type == "ammo":
            self._give_ammo(value_num)
        elif collect_type == "item":
            item = self._item(prop)
            if item is None or not self._give_item(item):
                # An unknown item, or one whose definition does not compile,
                # gives nothing -- and never stands in as another item.
                self._report_unknown_item(prop)
                return False
            self.logic.interaction_runtime.current_hud_message = f"Collected {item.name}"

        p["collect_collected"] = True
        self.collected_ids.add(id(prop))
        if self.physics is not None:
            self.physics.set_kinematic(prop, True)

        self._fire(prop, "OnCollected", activator=collector)

        emit = self.logic._plugin_emit
        if emit is not None:
            emit(
                "prop_collected",
                prop=prop,
                collect_type=collect_type,
                value=value_num,
                **({"collector": collector} if collector is not None else {}),
            )

        if item is not None and item.pickup is not None:
            # A pickup item's definition says whether it comes back.
            respawns, respawn_time = item.pickup.respawns, item.pickup.respawn_time
        else:
            respawns = p.get("collect_respawns", False)
            try:
                respawn_time = float(p.get("collect_respawn_time", 20.0))
            except (TypeError, ValueError):
                respawn_time = 20.0
        if respawns:
            self.respawn_timers[id(prop)] = {
                "remaining": max(0.0, respawn_time),
                "entity": prop,
            }
        return True

    def _report_unknown_item(self, prop):
        """Say once per Prop why it cannot be collected."""
        key = id(prop)
        if key in self._reported_items:
            return
        self._reported_items.add(key)
        item_id = prop.properties.get("collect_item")
        error = self.logic.combat_runtime.items.errors.get(item_id)
        reason = f"its definition is invalid: {error}" if error else "there is no such item"
        print(f"[Props] {prop.properties.get('name', 'Prop')} gives item "
              f"{item_id!r}, but {reason}")

    def collect_prop(self, prop, *, grant=None, collector=None):
        """Collect a registered Prop, optionally for a non-player actor.

        ``grant(kind, amount, compiled_item) -> bool`` applies that actor's
        reward; False leaves the Prop untouched. The Prop domain still owns
        consumption, physics, I/O and respawns. ``collector`` is the entity
        supplied as the OnCollected activator and prop_collected event actor.
        Without these arguments, the native human-player path is unchanged.
        Call on the logic thread (or while holding the session tick lock).
        """
        if prop is None or id(prop) not in self._by_id:
            return False
        if not self._collectable(prop):
            return False
        return self._collect(prop, grant=grant, collector=collector)

    def respawn_prop(self, prop):
        """Force a collected Prop back into its authored live state."""
        if prop is None or id(prop) not in self._by_id:
            return False
        pid = id(prop)
        self.respawn_timers.pop(pid, None)
        prop.properties["collect_collected"] = False
        self._start_respawn_fade(prop)
        self.collected_ids.discard(pid)
        if self.held is prop:
            self.held = None
        if self.physics is not None:
            self.physics.set_kinematic(prop, False)
        self._fire(prop, "OnRespawn")
        return True

    def _update_respawns(self, delta):
        if not self.respawn_timers:
            return

        finished = []
        for pid, state in list(self.respawn_timers.items()):
            state["remaining"] -= delta
            if state["remaining"] <= 0.0:
                finished.append(pid)

        for pid in finished:
            state = self.respawn_timers.pop(pid)
            prop = state.get("entity")
            if prop is None or id(prop) != pid:
                continue
            if id(prop) not in self._by_id:
                continue

            prop.properties["collect_collected"] = False
            self.collected_ids.discard(pid)
            self._start_respawn_fade(prop)
            if self.physics is not None:
                self.physics.set_kinematic(prop, False)
            self._fire(prop, "OnRespawn")

    def _start_respawn_fade(self, prop):
        """Make a newly respawned Prop fully transparent for a 2-second fade."""
        pid = id(prop)
        prop._respawn_fade_alpha = 0.0
        self.respawn_fades[pid] = {
            "remaining": self.RESPAWN_FADE_DURATION,
            "entity": prop,
        }

    def _update_respawn_fades(self, delta):
        if not self.respawn_fades:
            return

        finished = []
        for pid, state in list(self.respawn_fades.items()):
            prop = state.get("entity")
            if prop is None or id(prop) != pid or id(prop) not in self._by_id:
                finished.append(pid)
                continue

            state["remaining"] -= max(0.0, float(delta))
            remaining = max(0.0, state["remaining"])
            prop._respawn_fade_alpha = (
                1.0 - remaining / self.RESPAWN_FADE_DURATION
            )
            if remaining <= 0.0:
                prop._respawn_fade_alpha = 1.0
                finished.append(pid)

        for pid in finished:
            self.respawn_fades.pop(pid, None)

    def _update_falling(self, delta):
        """Advance released non-physics Props until they rest on the floor."""
        if not self._falling:
            return

        physics = self.physics
        raycast_down = getattr(
            self.logic.session_runtime.spatial_grid,
            "raycast_down",
            None,
        )
        if raycast_down is None and physics is not None:
            raycast_down = getattr(physics, "raycast_down", None)
        terrain_heights = getattr(
            self.logic.session_runtime.spatial_grid, "terrain_heights", None)

        # Dropped props fall by the live physics' gravity, as bodies do.
        drop_gravity = -world_gravity(physics)
        # In a gravity volume, by its gravity (engine.gravity_volumes): asked
        # only while the map has one.
        field = getattr(self.logic, "gravity_runtime", None)
        if field is not None and not field.active:
            field = None
        # Nothing under it at all: it stops falling at the level's kill
        # height (LogicPlayer.kill_height) instead of falling for ever.
        players = getattr(self.logic, "player_runtime", None)
        kill_height = getattr(players, "kill_height", None)
        try:
            kill_y = float(kill_height()) if callable(kill_height) else None
        except Exception:
            kill_y = None
        if kill_y is None:
            from .player import Player
            kill_y = Player.KILL_HEIGHT_DEFAULT
        finished = []
        for pid, state in tuple(self._falling.items()):
            prop = state.get("entity")
            if prop is None or id(prop) != pid or id(prop) not in self._by_id:
                finished.append(pid)
                continue

            fall = drop_gravity
            if field is not None:
                here = field.gravity_at(
                    float(prop.pos[0]), float(prop.pos[1]), float(prop.pos[2]),
                    AFFECTS_PHYSICS)
                if here.volume is not None and (
                        here.down != _WORLD_DOWN or here.zero_g):
                    if self._fall_along(prop, state, here, drop_gravity, delta):
                        finished.append(pid)
                    continue
                fall = drop_gravity * here.scale
            velocity = min(
                self.DROP_TERMINAL_VELOCITY,
                float(state.get("velocity", 0.0)) + fall * delta,
            )
            # Falling the world's way: what it keeps drifting along if it
            # comes into zero-g.
            state["drift"] = _WORLD_DOWN
            old_y = float(prop.pos[1])
            new_y = old_y - velocity * delta
            half_height = self._drop_half(prop)

            floor_y = None
            if raycast_down is not None:
                try:
                    floor_y = raycast_down(
                        float(prop.pos[0]),
                        float(prop.pos[2]),
                        start_y=max(old_y + half_height, new_y + half_height),
                    )
                except TypeError:
                    floor_y = raycast_down(
                        float(prop.pos[0]),
                        float(prop.pos[2]),
                    )

            if terrain_heights is not None:
                # The terrain is ground too, where the map has one.
                ground = terrain_heights([float(prop.pos[0])], [float(prop.pos[2])])
                if ground is not None and ground[0] == ground[0] and (
                        floor_y is None or ground[0] > floor_y):
                    floor_y = float(ground[0])

            if floor_y is not None and new_y <= float(floor_y) + half_height:
                prop.pos = [prop.pos[0], float(floor_y) + half_height, prop.pos[2]]
                self.moved(prop)
                finished.append(pid)
                if abs(float(prop.pos[1]) - old_y) > self.REST_STILL:
                    state.pop("rested", None)       # fell some way to land
                io = self.logic.io_manager
                if io is not None and not state.get("rested"):
                    # (Not again for one that came to rest drifting in
                    # zero-g and has not moved since.)
                    io.fire_output(prop, "OnRest")
                continue

            if not math.isfinite(new_y) or new_y < kill_y:
                # Out of the world: retired where it left it, no longer
                # updated. It does not rest on anything, so no OnRest.
                if math.isfinite(new_y):
                    prop.pos = [prop.pos[0], kill_y, prop.pos[2]]
                    self.moved(prop)
                finished.append(pid)
                continue

            prop.pos = [prop.pos[0], new_y, prop.pos[2]]
            self.moved(prop)
            state["velocity"] = velocity
            state.pop("rested", None)

        for pid in finished:
            self._falling.pop(pid, None)

    @staticmethod
    def _drop_half(prop):
        """Half a dropped Prop's height: how far over what it lands on its
        origin rests."""
        try:
            size = prop.properties.get("sprite_size", [32.0, 32.0])
            if isinstance(size, (list, tuple)) and len(size) >= 2:
                return max(1.0, float(size[1]) * 0.5)
        except (TypeError, ValueError):
            pass
        return 16.0

    #: Longest move a dropped Prop falling in a gravity volume makes before
    #: the world is looked at again (units): under the thinnest wall.
    DROP_PROBE_STEP = 8.0

    #: A Prop landing no further than this (units) from where it lay has
    #: not moved: one already come to rest is not reported resting again.
    REST_STILL = 1e-3

    def _fall_along(self, prop, state, here, drop_gravity, delta):
        """One tick of a dropped Prop falling along a gravity volume's own
        *here* (:class:`engine.gravity_volumes.GravityState`, not the
        world's down). In zero-g it drifts the way it was going, slowing.
        It lands on the world's surface across its fall. True when it came
        to rest."""
        down = np.asarray(here.down, dtype=np.float64)
        velocity = float(state.get("velocity", 0.0))
        if here.zero_g:
            velocity *= math.exp(-rigid.ZERO_G_DAMPING * delta)
            way = np.asarray(state.get("drift", down), dtype=np.float64)
        else:
            velocity = min(self.DROP_TERMINAL_VELOCITY,
                           velocity + drop_gravity * here.scale * delta)
            way = down
        state["drift"] = tuple(way.tolist())
        state["velocity"] = velocity
        go = velocity * delta
        if not go > 1e-9:
            return False
        half = self._drop_half(prop)
        grid = self.logic.session_runtime.spatial_grid
        pos = np.asarray(prop.pos, dtype=np.float64)
        start = pos.copy()
        steps = max(1, int(math.ceil(go / self.DROP_PROBE_STEP)))
        for _ in range(steps):
            before = pos + way * half
            nxt = pos + way * (go / steps)
            foot = nxt + way * half
            depth, normal = rigid.world_contacts(grid, foot[None], before[None])
            landed = depth[0] > 0.0 and float(normal[0] @ -way) > 0.5
            if not landed:
                # Right through a wall thinner than the step: met where the
                # fall first enters it (rigid.sweep, from a hair behind, so
                # a step from right on a face counts), if that faces it.
                back = before - way * rigid.EDGE
                share = float(rigid.sweep(grid, foot[None], back[None], seam=0.0)[0])
                if share < 1.0:
                    tip = back + (foot - back) * share
                    d, n = rigid.world_contacts(grid, tip[None], back[None])
                    if d[0] > 0.0 and float(n[0] @ -way) > 0.5:
                        nxt, depth, landed = tip - way * half, d, True
            if landed:
                # Landed: back out along the fall, onto the surface.
                pos = nxt - way * depth[0]
                prop.pos = [float(pos[0]), float(pos[1]), float(pos[2])]
                self.moved(prop)
                if np.abs(pos - start).max() > self.REST_STILL:
                    state.pop("rested", None)       # moved to land
                io = self.logic.io_manager
                if here.zero_g:
                    # Drifted into it: stopped there, and come to rest --
                    # once. Kept falling, so a change of gravity moves it.
                    state["velocity"] = 0.0
                    if not state.get("rested") and io is not None:
                        io.fire_output(prop, "OnRest")
                    state["rested"] = True
                    return False
                if io is not None and not state.get("rested"):
                    io.fire_output(prop, "OnRest")
                return True
            pos = nxt
            state.pop("rested", None)
        prop.pos = [float(pos[0]), float(pos[1]), float(pos[2])]
        self.moved(prop)
        return False

    @staticmethod
    def _is_model(prop):
        p = prop.properties
        return p.get("render_mode") == "model" and bool(p.get("model_path"))

    def _hold(self, prop, hands):
        """Hold *prop* at *hands*, turned as far as the player has turned
        since taking it. True when it can no longer be held (its body went)."""
        player = self.logic.player_runtime.player
        try:
            yaw = float(player.angle)
        except (TypeError, ValueError, AttributeError):
            yaw = 0.0
        turn = getattr(prop, "_hold_yaw", None)
        taken = self.physics.hold(prop, hands, 0.0 if turn is None
                                  else math.degrees(yaw - turn))
        if taken is None:
            self.held = None
            return True
        if taken:
            prop._hold_yaw = yaw
        return False

    def _turn_with_player(self, prop, extra=0.0):
        """Keep a carried model's facing relative to the player: its yaw
        follows how far the player has turned since picking it up (and
        *extra* radians: the turn of a portal it is held through)."""
        turn = getattr(prop, "_carry_turn", None)
        if turn is None:
            return
        yaw0, rotation0 = turn
        try:
            delta = math.degrees(float(self.logic.player_runtime.player.angle)
                                 - yaw0 + extra)
        except (TypeError, ValueError, AttributeError):
            return
        rotation = list(rotation0) + [0.0] * (3 - len(rotation0))
        rotation[1] = float(rotation0[1]) + delta
        if rotation != prop.properties.get("rotation"):
            prop.properties["rotation"] = rotation
            touch(prop)

    def _hands_through_portal(self, eye, hands, prop):
        """Where the hands are when the reach from *eye* to *hands* goes
        into an open portal: on through it, out of its partner, so what the
        player carries goes through ahead of them (a held body is steered to
        the aperture and the portal takes it, engine.logic_portals). A Prop
        wider or taller than the aperture is held short of it instead, let
        go of when the player presses it up to the aperture, and left
        behind. Returns ``(hands, yaw
        turn through the portal in radians)``."""
        portals = getattr(self.logic, 'portal_runtime', None)
        if portals is None or not getattr(portals, 'portal_things', None):
            return hands, 0.0
        try:
            crossing = portals.segment_through(eye, hands)
        except Exception:
            return hands, 0.0
        if crossing is None:
            return hands, 0.0
        portal_a, portal_b, t = crossing
        if portals.fits_aperture(portal_a, prop):
            through = list(portals.map_through(portal_a, portal_b, hands))
            body = self.physics.get_body(prop) if self._holds(prop) else None
            if body is not None:
                # Held bodies are left out of the portals' own crossing test:
                # once this one is into the aperture, it is taken through.
                portals.take_held_through(prop, portal_a, portal_b)
                # A body is steered to the hands, not put there: until it is
                # through, the hands straight ahead take it into the aperture
                # (and the portal takes it through); then the hands through.
                centre = [float(v) for v in body.centre]
                ahead = sum((centre[i] - hands[i]) ** 2 for i in range(3))
                beyond = sum((centre[i] - through[i]) ** 2 for i in range(3))
                if ahead < beyond:
                    return hands, 0.0
            return through, portals.yaw_turn(portal_a, portal_b)
        reach = _length([hands[i] - eye[i] for i in range(3)])
        if reach <= 1e-6:
            return hands, 0.0
        room = t * reach - self._held_extent - 1.0
        if room < self.MIN_CARRY_GAP:
            # Pressed up against an aperture it cannot go through: the
            # player lets go of it there, and goes on without it.
            prop.properties['_drop_requested'] = True
        short = max(1.0, room) / reach
        return [eye[i] + (hands[i] - eye[i]) * short for i in range(3)], 0.0

    def drop_held(self):
        """Let go of what the player carries, where it is (a portal it is
        too big for, say). Nothing when nothing is carried."""
        prop = self.held
        if prop is None:
            return
        if self._holds(prop):
            self._let_go(prop)
            return
        self._put_down(prop)

    def _put_down(self, prop):
        """Let go of a Prop carried in place (not as a body in the hands):
        it falls from where it is."""
        p = prop.properties
        self.held = None
        physics_body = (
            self.physics.get_body(prop)
            if self.physics is not None
            and hasattr(self.physics, "get_body")
            else None
        )
        use_physics_drop = (
            physics_body is not None
            and bool(p.get("physics_enabled", False))
        )
        if self.physics is not None:
            self.physics.set_kinematic(prop, False)
        if use_physics_drop:
            self.physics.wake(
                prop,
                [0.0, float(p.get("drop_velocity", 0.0)), 0.0],
            )
        else:
            # A carryable Prop does not have to opt into authored physics.
            # Releasing it therefore owns a tiny vertical drop state here so
            # non-physics Props still fall to the world's floor instead of
            # becoming permanently suspended at the carry position.
            self._falling[id(prop)] = {
                "entity": prop,
                "velocity": float(p.get("drop_velocity", 0.0)),
            }
        prop._carry_sprite_yaw = None
        prop._carry_turn = None              # it keeps the facing it was carried at
        self._fire(prop, "OnDropped")

    def _carry(self, eye, forward, use_pressed, delta=0.0):
        prop = self.held
        p = prop.properties
        offset = p.get("carry_offset", [0.0, -6.0, 0.0])
        if self._held_measured is not prop:
            self._held_extent = self._carry_extent(prop)
            self._held_measured = prop
        # carry_distance is the gap from the eye to the held body's near side:
        # its own half-width goes on top, so a body is held as clear of the
        # face at any size or scale. Without a physics body there is no size
        # to measure, and it is the distance to the Prop's origin.
        gap = float(p.get("carry_distance", 55.0))
        if self._held_extent > 0.0:
            gap = max(gap, self.MIN_CARRY_GAP)
        distance = gap + self._held_extent

        hands = [
            eye[0] + forward[0] * distance + float(offset[0]),
            eye[1] + forward[1] * distance + float(offset[1]),
            eye[2] + forward[2] * distance + float(offset[2]),
        ]
        hands, yaw_through = self._hands_through_portal(eye, hands, prop)
        if self._holds(prop):
            # A body in the hands: steered to them, never put there, so a
            # wall stops it. Kept from them too long, it slips.
            if self._hold(prop, hands):
                return
            gap = self.physics.hold_gap(prop)
            if gap is not None and gap > self.HOLD_BREAK:
                self._held_stuck += float(delta)
            else:
                self._held_stuck = 0.0
            if self._held_stuck >= self.HOLD_BREAK_TIME:
                self._let_go(prop)
                return
            if not (use_pressed or p.pop("_drop_requested", False)):
                # Attack throws, unprompted; the drop hint shows the first
                # hold of the session only.
                self.logic.interaction_runtime.hint("drop", "[E] Drop")
                return
            interceptor = self.drop_interceptor
            if interceptor is not None:
                try:
                    if interceptor(prop):
                        return
                except Exception as exc:
                    print(f"[PropSession] drop interceptor failed: {exc!r}")
            self._let_go(prop)
            return

        prop.pos = hands
        self.moved(prop)
        self._turn_with_player(prop, yaw_through)

        if not (use_pressed or p.pop("_drop_requested", False)):
            self.logic.interaction_runtime.hint("drop", "[E] Drop")
            return

        interceptor = self.drop_interceptor
        if interceptor is not None:
            try:
                if interceptor(prop):
                    return
            except Exception as exc:
                print(f"[PropSession] drop interceptor failed: {exc!r}")

        self._put_down(prop)
