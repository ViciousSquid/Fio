"""Trigger and activation runtime delegated from LogicThread.

This module owns trigger detection, polling, use-trigger prompting, trigger
enter/exit dispatch, and persistent hurt-trigger cadence. The LogicThread
remains the simulation owner and is supplied as the runtime host so trigger
actions can access player, I/O, physics, persistence, and plugin state without
duplicating those systems here.
"""

import math
import random
import threading
import time

import glm
import numpy as np

from .constants import brush_aabb_bounds
from . import gameplay_sounds as _gameplay_sounds
try:
    from editor.debug_console import debug_log
except ImportError:
    def debug_log(category, message):
        print(f"[{category}] {message}")


def _trigger_is_once(brush) -> bool:
    """Whether a trigger brush fires only once ('Once', any case). A trigger
    with no type is Once: what the editor shows it as and makes it
    (brush_kinds.make_trigger).

    A Once trigger fires the first time it is entered and never again in the
    play session -- not on re-entry, not after a save is loaded (the fired
    set is saved with the game), and no OnEndTouch but the one that closes
    the pass it fired on."""
    return str(brush.get('trigger_type', 'Once')).strip().lower() == 'once'


def _trigger_activation(brush) -> str:
    """'touch' or 'use'. Older editor builds wrote the setting under
    The canonical field is ``trigger_activation``."""
    return str(brush.get('trigger_activation', 'touch') or 'touch').strip().lower()


def _trigger_damage(brush):
    """A hurt trigger's damage: the editor's ``hurt_amount``, else ``damage``."""
    value = brush.get('hurt_amount', brush.get('damage', 10))
    try:
        return max(0, int(value))
    except (TypeError, ValueError):
        return 10


#: ``trigger_save`` values a trigger may request, and the console command each
#: runs. Anything else (including the default, 'none') does nothing.
_TRIGGER_SAVE_COMMANDS = {'quicksave': 'quicksave', 'quickload': 'quickload'}


def _trigger_save(brush):
    """The console command a trigger's optional save action asks for, or None."""
    return _TRIGGER_SAVE_COMMANDS.get(
        str(brush.get('trigger_save', 'none') or 'none').strip().lower())




def _use_centre(brush):
    """Where a use trigger is now: its authored ``pos``, or -- one that moves
    (a mover or door, or a brush riding its group's mover: a lift's car
    buttons) -- the centre of its derived world box, so it is used where it
    has been carried to, not where it was placed."""
    if brush.get('is_mover') or brush.get('is_door') or brush.get('is_physics'):
        from .brush_placement import world_bounds
        lo_x, lo_y, lo_z, hi_x, hi_y, hi_z = world_bounds(brush)
        return ((lo_x + hi_x) * 0.5, (lo_y + hi_y) * 0.5, (lo_z + hi_z) * 0.5)
    centre = brush.get('pos', (0.0, 0.0, 0.0))
    return (float(centre[0]), float(centre[1]), float(centre[2]))

class LogicTriggers:
    """Trigger subsystem for a single LogicThread host."""

    TRIGGER_POLL_TICK = 0.25
    TRIGGER_POLL_EPSILON = 1.0e-9
    HURT_INTERVAL = 0.5
    #: Directional damage marks kept for the HUD (the newest ones).
    DAMAGE_MARKS_KEPT = 8

    def __init__(self, logic):
        self.logic = logic
        #: Player plugin events raised off the tick (_emit_player_event).
        self._deferred_events = []
        self._deferred_lock = threading.Lock()
        self.fired_once_triggers = set()
        #: Once triggers whose firing pass is still open: their one
        #: OnEndTouch is still to come.
        self._once_open = set()
        #: Triggers the player walked into the wrong way (_going_its_way):
        #: their entry did not count, nor will their exit.
        self._wrong_way = set()
        #: Dolly zoom view effects (engine.dolly_zoom) of the triggers the
        #: player is walking through.
        from .dolly_zoom import DollyZoomRuntime
        self.dolly = DollyZoomRuntime()
        self.hurt_trigger_timers = {}
        self._trigger_contacts = {}
        self.player_in_triggers = set()
        self._nonplayer_trigger_contacts = {}
        self._trigger_poll_elapsed = 0.0
        self._trigger_poll_elapsed_by_bid = {}
        # Broad-phase candidates tested by _trigger_overlaps (a work count).
        self.pairs_tested = 0
        self._trigger_use_generation = 0
        self._trigger_use_seen = {}
        self._trigger_use_prompt = ""
        self._trigger_brushes = []
        self._trigger_brush_by_bid = {}
        self._use_trigger_entries = []

    def rebuild_trigger_index(self, brushes):
        """Build the live trigger index from the authoritative brush list."""
        self._trigger_brushes = [
            (brush.get("id") or index, brush)
            for index, brush in enumerate(brushes)
            if brush.get("is_trigger")
        ]
        self._trigger_brush_by_bid = dict(self._trigger_brushes)
        self._refresh_use_triggers()

    def clear_trigger_index(self):
        """Release the trigger index for the finished play session."""
        self._trigger_brushes = []
        self._trigger_brush_by_bid = {}
        self._use_trigger_entries = []

    @staticmethod
    def _trigger_filters(brush):
        """The actors this trigger detects (engine.actor_filters): 'player',
        'props' (physics props) and 'monsters'. Missing filters are the
        compatibility default: player only."""
        from .actor_filters import parse
        return parse(brush.get('trigger_filters'), default=('player',))

    def _reset_trigger_state(self):
        """Create or clear all trigger occupancy and scheduler state.

        Containers are cleared in place when they already exist, so any
        holder of a reference (e.g. ``player_in_triggers``) sees the reset.
        """
        logic = self.logic

        def fresh(name):
            getattr(self, name).clear()

        # Active occupants keyed by trigger id, then (entity type, entity id).
        # Each trigger is sampled at its own configured interval; unchanged
        # contacts are retained between that trigger's polls.
        fresh('_trigger_contacts')
        # Mirrors for code that inspects player-only or non-player state.
        fresh('player_in_triggers')
        fresh('_nonplayer_trigger_contacts')
        # Scheduler: wakes every TRIGGER_POLL_TICK and polls only triggers
        # whose own interval has elapsed; never scans at the 60 Hz tick rate.
        # A trigger's clock starts at its staggered phase
        # (_trigger_poll_phase) the first time the scheduler sees it.
        self._trigger_poll_elapsed = 0.0
        fresh('_trigger_poll_elapsed_by_bid')
        fresh('_once_open')
        fresh('_wrong_way')
        self.dolly.reset()
        # Each use-key press gets a generation number consumed independently
        # per trigger, so a fast trigger cannot steal a slower one's press.
        self._trigger_use_generation = 0
        fresh('_trigger_use_seen')
        # Evaluated per tick by _sample_use_prompt; kept as an attribute only
        # so the render state and tests can read the frame's current prompt.
        self._trigger_use_prompt = ""
        self._refresh_use_triggers()

    @staticmethod
    def use_trigger_contains(distance_sq, use_radius):
        """Whether something at *distance_sq* is inside a use trigger's volume.

        **Fio's authored use volume is a sphere.** ``use_radius`` is the exact
        activation radius in every direction, which is what a mapper writing
        ``use_radius = 128`` means and what 2.4.2 implemented
        (``glm.distance(player, trigger) < use_radius``).

        The spatial broad phase bounds a use trigger with an axis-aligned box
        of the same radius because that is what a batched pass can do cheaply.
        That box is an **acceleration structure, not a second trigger shape**:
        it fully contains the sphere, so it can only ever admit candidates, and
        this predicate is the only thing that decides. Letting the box decide
        made a button usable from up to sqrt(3) times its authored radius on
        the diagonal.

        Squared throughout -- no square roots, and it vectorises, so the
        prompt pass and the firing pass share one definition rather than
        keeping two that can drift apart.
        """
        radius = np.asarray(use_radius, dtype=np.float64)
        result = np.asarray(distance_sq) < radius * radius
        # Preserve the historical scalar-bool API while retaining NumPy
        # vectorisation for batched prompt/culling callers.
        if np.ndim(result) == 0:
            return bool(result)
        return result

    def _refresh_use_triggers(self):
        """The use-activated subset of the trigger list, in trigger order.

        Kept apart because the prompt for a use trigger is evaluated every
        tick while occupancy for everything else stays on the poll scheduler.
        Refreshed wherever the trigger list is rebuilt and again on each poll,
        so an activation mode changed at runtime is picked up.
        """
        # Tolerates being called before the trigger list exists: state reset
        # runs during construction, ahead of the first cache build.
        self._use_trigger_entries = [
            (bid, brush)
            for bid, brush in self._trigger_brushes
            if _trigger_activation(brush) == 'use'
        ]

    #: What a use trigger with no Use Label is called on the HUD.
    DEFAULT_USE_LABEL = "Activate"
    DEFAULT_USE_PROMPT = f"[E] {DEFAULT_USE_LABEL}"

    def _use_prompt_candidates(self):
        """(bid, brush, centre, radius) for every use trigger a prompt may name."""
        for bid, brush in self._use_trigger_entries:
            if brush.get('disabled', False):
                continue
            if 'player' not in self._trigger_filters(brush):
                continue
            # A spent 'once' trigger does nothing, so it must not keep
            # advertising itself -- 2.4.2 suppressed the prompt for exactly
            # this case and the rewrite dropped the check.
            if _trigger_is_once(brush) and bid in self.fired_once_triggers:
                continue
            yield (bid, brush, _use_centre(brush),
                   float(brush.get('use_radius', 96.0)))

    def _sample_use_prompt(self):
        """The '[E] ...' line for the use trigger the player is facing, now.

        Occupancy for touch triggers is the expensive pass -- every entity
        against every trigger -- and stays on the poll scheduler. This is only
        the use-activated subset, which is buttons, and it is evaluated against
        the live player position and angle so the prompt appears and clears the
        moment the player moves or turns instead of up to a poll interval
        later. The arithmetic is one batched pass over that subset.
        """
        player = self.logic.player_runtime.player
        if player is None or not self._use_trigger_entries:
            return ""

        candidates = list(self._use_prompt_candidates())
        if not candidates:
            return ""

        centres = np.asarray([c[2] for c in candidates], dtype=np.float64)
        radii = np.asarray([c[3] for c in candidates], dtype=np.float64)
        pos = player.pos
        origin = np.asarray(
            (float(pos[0]), float(pos[1]), float(pos[2])), dtype=np.float64)

        offset = centres - origin
        distance_sq = np.einsum('ij,ij->i', offset, offset)
        in_range = self.use_trigger_contains(distance_sq, radii)
        if not in_range.any():
            return ""

        if getattr(player, 'gravity_frame', None) is not None:
            from .gravity_frame import flat_forward
            forward = np.asarray(flat_forward(player), dtype=np.float64)
        else:
            forward = np.asarray(
                (math.sin(player.angle), 0.0, math.cos(player.angle)),
                dtype=np.float64)
        # Facing is undefined when the player stands on the trigger centre;
        # 2.4.2 and the poll path both treat that as facing it.
        coincident = distance_sq <= 1.0e-8
        with np.errstate(invalid='ignore', divide='ignore'):
            facing = (offset @ forward) / np.sqrt(distance_sq)
        usable = in_range & (coincident | (facing > 0.5))
        if not usable.any():
            return ""

        index = int(np.flatnonzero(usable)[0])
        label = candidates[index][1].get('use_label', '') or self.DEFAULT_USE_LABEL
        return f"[E] {label}"

    def _trigger_poll_interval(self, brush):
        """Return a valid per-trigger polling interval in seconds."""
        try:
            value = float(brush.get('trigger_poll_interval', 1.0))
        except (TypeError, ValueError):
            return 1.0
        if not math.isfinite(value) or value <= 0.0:
            return 1.0

        allowed = (1.0, 0.5, 0.25)
        return min(allowed, key=lambda interval: abs(interval - value))

    def _trigger_poll_phase(self, slot, interval):
        """Where a trigger's poll clock starts: staggered by its place in the
        trigger list, so triggers with the same interval share the scheduler
        ticks between them instead of all falling due on the same one.

        The *slot*-th trigger with a 1 s interval starts 0, 0.25, 0.5 or
        0.75 s in (round-robin), so a quarter of them are due at each
        scheduler tick; 0.5 s triggers alternate between two ticks; 0.25 s
        triggers are due every tick anyway. Each trigger still polls exactly
        once per interval -- only the first poll comes sooner, never later
        -- and the order is the level's, so a run is reproducible.
        """
        steps = max(1, int(round(interval / self.TRIGGER_POLL_TICK)))
        return (slot % steps) * self.TRIGGER_POLL_TICK

    def _trigger_overlaps(self, positions, type_mask, bounds, filter_masks):
        """Every (entity row, trigger row) where the entity's position is inside
        the trigger's box and the trigger's filter takes its category.

        A sorted-axis sweep, once per category: that category's entities are
        sorted by X, each trigger whose filter takes it finds the slice of
        them inside its X span by binary search, and only those candidates are
        tested on Y and Z -- all in NumPy, with no Python loop over entities or
        triggers. The work is the sort plus the candidates, not the full
        entities x triggers product a dense test builds. Inclusive bounds, in
        float32, exactly as the dense test had them. ``pairs_tested`` counts
        the candidates, so the work is measurable.
        """
        empty = np.zeros(0, dtype=np.intp)
        found_entities, found_triggers = [], []
        for bit in (1, 2, 4):
            rows = np.flatnonzero(type_mask == bit)
            triggers = np.flatnonzero(filter_masks & bit)
            if rows.size == 0 or triggers.size == 0:
                continue
            xs = positions[rows, 0]
            order = np.argsort(xs, kind='stable')
            xs = xs[order]
            box = bounds[triggers]
            lo = np.searchsorted(xs, box[:, 0], side='left')
            hi = np.searchsorted(xs, box[:, 3], side='right')
            counts = np.maximum(hi - lo, 0)
            total = int(counts.sum())
            self.pairs_tested += total
            if total == 0:
                continue
            pair_trigger = np.repeat(np.arange(triggers.size), counts)
            starts = np.repeat(np.cumsum(counts) - counts, counts)
            pair_entity = rows[order[lo[pair_trigger] + (np.arange(total) - starts)]]
            p = positions[pair_entity]
            b = box[pair_trigger]
            keep = ((p[:, 1] >= b[:, 1]) & (p[:, 1] <= b[:, 4]) &
                    (p[:, 2] >= b[:, 2]) & (p[:, 2] <= b[:, 5]))
            found_entities.append(pair_entity[keep])
            found_triggers.append(triggers[pair_trigger[keep]])
        if not found_entities:
            return empty, empty
        return np.concatenate(found_entities), np.concatenate(found_triggers)

    def _poll_triggers(self, use_key_pressed=False, trigger_ids=None):
        """Run one batched trigger poll for the triggers that are due.

        The scheduler wakes every 0.25 s, but only triggers whose configured
        polling interval has elapsed are included in the NumPy broad-phase.
        With the default 1.0 s setting this preserves the old 1 Hz workload.
        """
        if not self.logic.player_runtime.player:
            return

        if use_key_pressed:
            self._trigger_use_generation += 1

        if trigger_ids is None:
            trigger_ids = {
                bid for bid, _ in self._trigger_brushes
            }
        else:
            trigger_ids = set(trigger_ids)

        if not trigger_ids:
            return

        # The use-activated subset can change if a brush's activation mode is
        # edited mid-session; refreshing it here keeps the per-tick prompt pass
        # correct without walking the whole trigger list every frame.
        self._refresh_use_triggers()

        # Snapshot the trigger AABBs due for this poll.
        trigger_entries = []
        polled_ids = set()
        for bid, brush in self._trigger_brushes:
            if bid not in trigger_ids:
                continue

            polled_ids.add(bid)
            if brush.get('disabled', False):
                continue

            activation = _trigger_activation(brush)
            if activation == 'use':
                center = _use_centre(brush)
                radius = float(brush.get('use_radius', 96.0))
                bounds = (
                    float(center[0]) - radius,
                    float(center[1]) - radius,
                    float(center[2]) - radius,
                    float(center[0]) + radius,
                    float(center[1]) + radius,
                    float(center[2]) + radius,
                )
            else:
                bounds = brush_aabb_bounds(brush)

            filters = self._trigger_filters(brush)
            filter_mask = (
                (1 if 'player' in filters else 0) |
                (2 if 'props' in filters else 0) |
                (4 if 'monsters' in filters else 0)
            )
            if filter_mask:
                trigger_entries.append(
                    (bid, brush, bounds, filter_mask, activation)
                )

        # Preserve contacts for triggers that were not due. Replace only the
        # state belonging to triggers sampled on this pass.
        new_contacts = dict(self._trigger_contacts)
        for bid in polled_ids:
            new_contacts.pop(bid, None)

        if not trigger_entries:
            self._trigger_contacts = new_contacts
            self.player_in_triggers = {
                bid for bid, contacts in new_contacts.items()
                if any(entity_type == 'player' for entity_type, _ in contacts)
            }
            self._nonplayer_trigger_contacts = {
                bid: {
                    contact for contact in contacts
                    if contact[0] != 'player'
                }
                for bid, contacts in new_contacts.items()
                if any(contact[0] != 'player' for contact in contacts)
            }
            return

        # ------------------------------------------------------------------
        # Snapshot the eligible entities into one compact array: only the
        # categories some due trigger filters on (a poll of player-only
        # triggers never walks the props or monsters). The first row is
        # always the player; props and monsters follow.
        # ------------------------------------------------------------------
        wanted = 0
        for entry in trigger_entries:
            wanted |= entry[3]

        entities = [self.logic.player_runtime.player]
        entity_types = [1]  # player
        entity_ids = [id(self.logic.player_runtime.player)]

        if wanted & 2:
            # Physics props only: a plain Prop is scenery -- it never moves,
            # so one placed in a trigger would set it off at every start.
            from .prop_entity import is_physics_prop
            for entity in self.logic.prop_runtime.props:
                if (is_physics_prop(entity)
                        and not getattr(entity, 'properties', {}).get('disabled', False)):
                    entities.append(entity)
                    entity_types.append(2)
                    entity_ids.append(id(entity))

        if wanted & 4:
            for entity in self.logic.world_runtime.monster_things:
                if not getattr(entity, 'properties', {}).get('disabled', False):
                    entities.append(entity)
                    entity_types.append(4)
                    entity_ids.append(id(entity))

        positions = np.asarray(
            [entity.pos for entity in entities],
            dtype=np.float32,
        )
        entity_type_mask = np.asarray(entity_types, dtype=np.uint8)

        # ------------------------------------------------------------------
        # ONE vectorised broad-phase over only the trigger subset that is due:
        # a sorted-axis sweep per category (_trigger_overlaps), so the work
        # follows the entities each trigger's X span can reach rather than
        # every entity x every trigger. No Python entity x trigger loop.
        # ------------------------------------------------------------------
        trigger_bounds = np.asarray(
            [entry[2] for entry in trigger_entries],
            dtype=np.float32,
        )
        trigger_filter_masks = np.asarray(
            [entry[3] for entry in trigger_entries],
            dtype=np.uint8,
        )
        entity_indices, trigger_indices = self._trigger_overlaps(
            positions, entity_type_mask, trigger_bounds, trigger_filter_masks)
        # Which due triggers the player (row 0) is inside: the use-trigger
        # pass below only ever asks about the player.
        player_inside = {
            int(trigger_index)
            for entity_index, trigger_index in zip(entity_indices, trigger_indices)
            if entity_index == 0
        }

        for entity_index, trigger_index in zip(entity_indices, trigger_indices):
            entry = trigger_entries[int(trigger_index)]
            bid = entry[0]
            entity_type = entity_type_mask[int(entity_index)]
            category = (
                'player' if entity_type == 1
                else 'props' if entity_type == 2
                else 'monsters'
            )
            new_contacts.setdefault(bid, set()).add(
                (category, entity_ids[int(entity_index)])
            )

        old_contacts = self._trigger_contacts

        # ------------------------------------------------------------------
        # Only changed contacts generate trigger enter/exit I/O.
        # Unchanged occupancy produces no I/O work.
        # ------------------------------------------------------------------
        for bid in polled_ids:
            old = old_contacts.get(bid, set())
            new = new_contacts.get(bid, set())
            entered = new - old
            exited = old - new

            if entered:
                brush = self._trigger_brush_by_bid.get(bid)
                if brush:
                    for activator_type, entity_id in entered:
                        if activator_type == 'player':
                            activator = self.logic.player_runtime.player
                        elif activator_type == 'props':
                            activator = (self.logic.prop_runtime.by_id(entity_id)
                                         if True else None)
                        else:
                            activator = self.logic.world_runtime.monster_by_id.get(entity_id)

                        if activator is not None:
                            # Use triggers are activation-driven rather than
                            # touch-state-driven; their broad-phase contact is
                            # handled below, but it must not fire OnStartTouch
                            # merely because the player entered its AABB.
                            if _trigger_activation(brush) != 'use':
                                self._on_trigger_enter(
                                    brush,
                                    bid,
                                    activator_type=activator_type,
                                    activator_entity=activator,
                                )

            if exited:
                brush = self._trigger_brush_by_bid.get(bid)
                if brush:
                    for activator_type, entity_id in exited:
                        if activator_type == 'player':
                            activator = self.logic.player_runtime.player
                        elif activator_type == 'props':
                            activator = (self.logic.prop_runtime.by_id(entity_id)
                                         if True else None)
                        else:
                            activator = self.logic.world_runtime.monster_by_id.get(entity_id)

                        if activator is not None:
                            if _trigger_activation(brush) != 'use':
                                self._on_trigger_exit(
                                    brush,                                    bid,
                                    activator_type=activator_type,
                                    activator_entity=activator,
                                )

                    # A player leaving a hurt trigger clears its cadence.
                    if any(entity_type == 'player' for entity_type, _ in exited):
                        self.hurt_trigger_timers.pop(bid, None)

        self._trigger_contacts = new_contacts

        # Maintain the legacy mirrors from the same sampled contact state.
        self.player_in_triggers = {
            bid for bid, contacts in new_contacts.items()
            if any(entity_type == 'player' for entity_type, _ in contacts)
        }
        self._nonplayer_trigger_contacts = {
            bid: {
                contact for contact in contacts
                if contact[0] != 'player'
            }
            for bid, contacts in new_contacts.items()
            if any(contact[0] != 'player' for contact in contacts)
        }

        # ------------------------------------------------------------------
        # Use triggers: broad-phase already identified candidate player
        # contacts. Facing and the queued use-key generation are the
        # narrow-phase.
        # ------------------------------------------------------------------
        for trigger_index, entry in enumerate(trigger_entries):
            bid, brush, bounds, _, activation = entry
            if activation != 'use':
                continue

            generation = self._trigger_use_generation
            last_seen = self._trigger_use_seen.get(bid, generation)
            use_edge = last_seen < generation
            self._trigger_use_seen[bid] = generation

            if trigger_index not in player_inside:
                continue
            if not use_edge:
                continue

            center = np.asarray(_use_centre(brush), dtype=np.float32)
            offset = center - positions[0]
            distance_sq = float(np.dot(offset, offset))
            # The sphere is what decides; the broad-phase box only nominated
            # this trigger as a candidate. Same predicate the prompt uses, so
            # what the player is shown and what pressing E does cannot drift.
            if not self.use_trigger_contains(
                    distance_sq, float(brush.get('use_radius', 96.0))):
                continue
            if distance_sq > 1.0e-8:
                to_trigger = offset / math.sqrt(distance_sq)
                facing = self.logic.player_runtime.player
                if getattr(facing, 'gravity_frame', None) is not None:
                    from .gravity_frame import flat_forward
                    p_forward = np.asarray(flat_forward(facing), dtype=np.float32)
                else:
                    p_forward = np.asarray(
                        [math.sin(facing.angle), 0.0, math.cos(facing.angle)],
                        dtype=np.float32,
                    )
                if float(np.dot(p_forward, to_trigger)) <= 0.5:
                    continue

            if _trigger_is_once(brush) and bid in self.fired_once_triggers:
                continue

            self._on_trigger_enter(
                brush,
                bid,
                activator_type='player',
                activator_entity=self.logic.player_runtime.player,
            )

        # ------------------------------------------------------------------
        # Persistent hurt triggers are evaluated only for triggers sampled on
        # this pass, never on the 60 Hz logic path.
        # ------------------------------------------------------------------
        for bid in polled_ids:
            if bid not in self.player_in_triggers:
                continue
            brush = self._trigger_brush_by_bid.get(bid)
            if (
                brush
                and brush.get('trigger_action') == 'hurt'
                and _trigger_activation(brush) != 'use'
            ):
                self._process_hurt_trigger(
                    brush,
                    bid,
                    self._trigger_poll_interval(brush),
                )

        # Use prompts are no longer sampled here: _sample_use_prompt evaluates
        # them every tick against the live player position and angle, which is
        # both more responsive and cheaper than carrying per-trigger prompt
        # state between polls.

    def _handle_triggers(self, use_key_pressed: bool, delta=None):
        """Schedule trigger polls without scanning occupancy at 60 Hz."""
        if use_key_pressed:
            self._trigger_use_generation += 1

        # The use prompt is evaluated here, every tick, against the live player
        # position and angle -- not republished from the last poll. Sampling it
        # at the poll cadence made it appear up to a poll interval late and
        # linger that long after the player turned away.
        #
        # Set only when there is one. _handle_triggers runs after
        # _handle_interactions and PropSession.tick in _tick_play_mode, so this
        # is the last word on the HUD line before the render state is
        # published; assigning unconditionally wiped the line those earlier
        # stages had just set, which is what silently removed "NEED: <key>",
        # "[E] Open", "[E] Unlock (...)", "[E] Pick up ...",
        # "[E] Complete Level" and "[E] Drop" from the HUD.
        self._trigger_use_prompt = self._sample_use_prompt()
        if self._trigger_use_prompt:
            interaction = self.logic.interaction_runtime
            if self._trigger_use_prompt == self.DEFAULT_USE_PROMPT:
                # The generic "[E] Activate" is a how-to hint: shown for the
                # first use trigger faced this session only.
                interaction.hint("trigger", self._trigger_use_prompt)
            else:
                # A Use Label is the map author's own words: always shown.
                interaction.current_hud_message = self._trigger_use_prompt

        step = float(delta) if delta is not None else float(self.logic.TICK_DURATION)
        self._trigger_poll_elapsed += max(0.0, step)

        scheduler_tick = self.TRIGGER_POLL_TICK
        # Tolerance: 15 x (1/60) sums to 0.2499999..., which would otherwise
        # push every poll one logic tick late (same epsilon as per-trigger).
        while self._trigger_poll_elapsed + self.TRIGGER_POLL_EPSILON >= scheduler_tick:
            self._trigger_poll_elapsed = max(0.0, self._trigger_poll_elapsed - scheduler_tick)

            due_ids = set()
            for slot, (bid, brush) in enumerate(self._trigger_brushes):
                interval = self._trigger_poll_interval(brush)
                elapsed = self._trigger_poll_elapsed_by_bid.get(bid)
                if elapsed is None:
                    elapsed = self._trigger_poll_phase(slot, interval)
                elapsed += scheduler_tick
                if elapsed + self.TRIGGER_POLL_EPSILON >= interval:
                    due_ids.add(bid)
                    elapsed %= interval
                self._trigger_poll_elapsed_by_bid[bid] = elapsed

            if due_ids:
                self._poll_triggers(trigger_ids=due_ids)

        if self.dolly.active:
            player = self.logic.player_runtime.player
            if player is not None:
                position = (float(player.pos.x), float(player.pos.y), float(player.pos.z))
                yaw = float(player.angle)
                pitch = float(getattr(player, 'pitch', 0.0) or 0.0)
                forward = (math.sin(yaw) * math.cos(pitch), math.sin(pitch),
                           math.cos(yaw) * math.cos(pitch))
                self.dolly.update(step, position, self.logic.camera.frustum_fov, forward)

    #: Played from the player when a blow kills them.
    DEATH_SOUND = _gameplay_sounds.DEATH_SOUND

    def _apply_player_damage(self, damage):
        with self.logic.player_runtime.damage_lock:
            source = self.logic.player_runtime.damage_source
            self.logic.player_runtime.damage_source = None
            if self.logic.player_runtime.god_mode:
                return
            was_alive = self.logic.player_runtime.player_health > 0
            # Every source of player damage comes through here, so armor
            # applies to all of them alike: it takes the damage first.
            player_runtime = self.logic.player_runtime
            absorbed = min(player_runtime.player_armor, max(0, damage))
            player_runtime.player_armor -= absorbed
            self.logic.player_runtime.player_health = max(
                0, self.logic.player_runtime.player_health - (damage - absorbed))
            if self.logic.player_runtime.buddha_mode and self.logic.player_runtime.player_health < 2:
                self.logic.player_runtime.player_health = 2
            became_dead = was_alive and self.logic.player_runtime.player_health <= 0
            took_damage = was_alive and damage > 0
            if took_damage and source is not None:
                marks = player_runtime.damage_marks
                marks.append([float(source[0]), float(source[1]),
                              float(source[2]), time.perf_counter()])
                del marks[:-self.DAMAGE_MARKS_KEPT]

            # Queue the pain response at the instant damage is applied. Copy the
            # player position so subsequent movement cannot move the sound
            # source before the render thread consumes the request.
            pain_position = None
            if took_damage and self.logic.player_runtime.player:
                pain_position = (
                    float(self.logic.player_runtime.player.pos.x),
                    float(self.logic.player_runtime.player.pos.y),
                    float(self.logic.player_runtime.player.pos.z),
                )

        if took_damage and pain_position is not None:
            # The blow that kills: the player's death cry, from where they fall
            # (a sound in the world, not a global one), in place of a pain cry.
            pain_file = (self.DEATH_SOUND if became_dead
                         else random.choice(_gameplay_sounds.PAIN_SOUNDS))
            self.logic.game_state.queue_sound({
                "file": pain_file,
                "volume": 1.0,
                "position": pain_position,
                "radius": 512.0,
            })

        # Emit outside the lock so a handler can't deadlock on the damage path.
        self._emit_player_event("player_damage", damage=damage, health=self.logic.player_runtime.player_health)
        if became_dead:
            self._emit_player_event("player_death")

    def _emit_player_event(self, event, **data):
        """Emit a player plugin event now on the tick, else queue it to the tick.

        Monster attacks reach _apply_player_damage on the MonsterAI thread,
        holding the monster lock. A listener taking the tick lock there (the
        deathmatch plugin's kill() does) inverts the engine's lock order and
        deadlocks against the logic thread, so off the tick the event waits
        in a queue, as foreign I/O outputs do, and drain_deferred_events
        delivers it at the start of the next tick. The tick, and a UI thread
        call serialised with it, both hold the tick lock.
        """
        logic = self.logic
        owned = getattr(logic._tick_lock, '_is_owned', None)
        if owned is None or owned():
            logic._plugin_emit(event, **data)
            return
        with self._deferred_lock:
            self._deferred_events.append((event, data))

    def drain_deferred_events(self):
        """Deliver the player events queued off the tick, in order (on the tick)."""
        if not self._deferred_events:
            return
        with self._deferred_lock:
            events = list(self._deferred_events)
            self._deferred_events.clear()
        for event, data in events:
            self.logic._plugin_emit(event, **data)

    def discard_deferred_events(self):
        """Drop queued player events: their session has ended."""
        with self._deferred_lock:
            self._deferred_events.clear()

    def _on_trigger_enter(
        self,
        brush: dict,
        trigger_id: int,
        activator_type='player',
        activator_entity=None,
    ):
        # Authored as 'Once'/'Multiple' by the editor and the shipped maps; the
        # raw compare against 'once' made every Once trigger fire on each entry.
        once = _trigger_is_once(brush)
        if once and trigger_id in self.fired_once_triggers:
            return
        if activator_type == 'player' and not self._going_its_way(brush):
            # A dolly trigger with a set direction, walked the other way:
            # not an entry (engine.dolly_zoom.heads_its_way).
            self._wrong_way.add(trigger_id)
            return

        action = brush.get('trigger_action', 'target')

        if action == 'teleport':
            target_node_name = brush.get('target_node', '')
            if target_node_name:
                node = self.logic.world_runtime.find_path_node_by_name(target_node_name)
                if node and (activator_entity or self.logic.player_runtime.player):
                    activator = activator_entity or self.logic.player_runtime.player
                    dest = glm.vec3(node.pos[0], node.pos[1], node.pos[2])
                    if activator is self.logic.player_runtime.player:
                        self.logic.player_runtime.player.pos = dest
                        self.logic.player_runtime.player.velocity = glm.vec3(0, 0, 0)
                        self.logic.portal_runtime.note_player_teleported()
                    else:
                        activator.pos = [dest.x, dest.y, dest.z]
                        physics_world = self.logic.session_runtime.physics_world
                        if physics_world is not None:
                            try:
                                physics_world.sync_entity_position(activator, wake=True)
                            except (AttributeError, TypeError, ValueError):
                                pass
                    if self.logic.io_manager:
                        self.logic.io_manager.fire_output(
                            brush, 'OnTeleport', activator_entity=activator
                        )
                    debug_log("IO", f"Trigger teleported {activator_type} → '{target_node_name}' "
                                     f"({node.pos[0]:.0f}, {node.pos[1]:.0f}, {node.pos[2]:.0f})")
            else:
                debug_log("Warning", "Trigger action 'teleport' used but no target_node set.")

        elif action == 'hurt':
            # Only the player has damage/health semantics at present.
            if activator_type == 'player':
                damage = _trigger_damage(brush)
                self._apply_player_damage(damage)
                # A Once trigger hurts once: no blows after the first.
                if not once:
                    self.hurt_trigger_timers[trigger_id] = self.HURT_INTERVAL

        elif action == 'target':
            if self.logic.io_manager:
                self.logic.io_manager.fire_output(
                    brush, 'OnStartTouch', activator_entity=activator_entity
                )
                self.logic.io_manager.fire_output(
                    brush, 'OnTrigger', activator_entity=activator_entity
                )

        # A dolly zoom plays for the player while they walk through.
        if activator_type == 'player' and brush.get('dolly_zoom'):
            self._begin_dolly(brush, trigger_id)

        # Optional checkpoint: the save/load runs on the UI thread, where the
        # console's quicksave/quickload own the save slot, one frame later.
        save = _trigger_save(brush)
        if save:
            self.logic.game_state.queue_console_command(save)

        self.logic._plugin_emit(
            "trigger_enter",
            trigger=brush,
            action=action,
            trigger_id=trigger_id,
            activator_type=activator_type,
        )
        if once:
            self.fired_once_triggers.add(trigger_id)
            self._once_open.add(trigger_id)

    def trigger_id_of(self, brush):
        """The id this runtime keys *brush* by (its ``id``, else its place in
        the brush list), or None for a brush that is not a live trigger."""
        bid = brush.get('id')
        if bid is not None and bid in self._trigger_brush_by_bid:
            return bid
        for bid, live in self._trigger_brushes:
            if live is brush:
                return bid
        return None

    def claim_once(self, brush):
        """Whether *brush* may fire now, outside an entry (TouchTest): always
        for a Multiple trigger; for a Once trigger only if it has never
        fired, and then this is its one firing."""
        if not _trigger_is_once(brush):
            return True
        bid = self.trigger_id_of(brush)
        if bid is None:
            bid = brush.get('id') or id(brush)
        if bid in self.fired_once_triggers:
            return False
        self.fired_once_triggers.add(bid)
        return True

    def rearm(self, brush):
        """The Reset input: a Once trigger that has fired may fire once more
        (on the next entry). An activator already inside must leave and come
        back: being inside is not entering. A Multiple trigger ignores it."""
        if not _trigger_is_once(brush):
            return
        bid = self.trigger_id_of(brush)
        for key in {bid, brush.get('id')} - {None}:
            self.fired_once_triggers.discard(key)
            self._once_open.discard(key)

    def _going_its_way(self, brush):
        if not brush.get('dolly_zoom'):
            return True
        from .dolly_zoom import heads_its_way
        player = self.logic.player_runtime.player
        if player is None:
            return True
        velocity = getattr(player, 'velocity', None)
        velocity = (0.0, 0.0, 0.0) if velocity is None else (
            float(velocity.x), float(velocity.y), float(velocity.z))
        return heads_its_way(brush, velocity, float(player.angle))

    def _begin_dolly(self, brush, trigger_id):
        player = self.logic.player_runtime.player
        if player is None or self.logic.camera.is_overhead():
            return
        eye_height = float(getattr(player, 'view_height',
                                   getattr(player, 'camera_height', 0.0)) or 0.0)
        eye = (float(player.pos.x), float(player.pos.y) + eye_height, float(player.pos.z))
        self.dolly.begin(trigger_id, brush, eye, float(player.angle),
                         self.logic.editor_state.brushes,
                         float(getattr(player, 'pitch', 0.0) or 0.0))

    def _on_trigger_exit(
        self,
        brush: dict,
        trigger_id: int,
        activator_type='player',
        activator_entity=None,
    ):
        if activator_type == 'player':
            self.dolly.end(trigger_id)
            if trigger_id in self._wrong_way:
                # Its entry did not count; nor does leaving.
                self._wrong_way.discard(trigger_id)
                return
        if _trigger_is_once(brush):
            # A Once trigger's one OnEndTouch closes the pass it fired on;
            # leaving it on any later pass is nothing.
            if trigger_id not in self._once_open:
                return
            self._once_open.discard(trigger_id)
        if self.logic.io_manager:
            self.logic.io_manager.fire_output(
                brush, 'OnEndTouch', activator_entity=activator_entity
            )
        self.logic._plugin_emit(
            "trigger_exit",
            trigger=brush,
            trigger_id=trigger_id,
            activator_type=activator_type,
        )

    def _process_hurt_trigger(self, brush: dict, trigger_id: int, poll_interval=1.0):
        if trigger_id in self.hurt_trigger_timers:
            self.hurt_trigger_timers[trigger_id] -= float(poll_interval)
            if self.hurt_trigger_timers[trigger_id] <= 0:
                damage = _trigger_damage(brush)
                self._apply_player_damage(damage)
                self.hurt_trigger_timers[trigger_id] = self.HURT_INTERVAL


