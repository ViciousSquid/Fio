"""What a monster perceived, and what it does about a noise.

One place decides that a monster perceived something: :meth:`MonsterAlerts.
perceived`. Every hearing path goes through :meth:`MonsterAlerts.hear`, which
calls it, and the sight transitions (``MonsterAI._sight_gained`` /
``_sight_lost``, and the glance of an investigating monster) call it too. It
raises the icon over the monster's head, the ``alert_icon`` property
(engine.monster_constants.ALERT_ICON_*), through ``_set_render_flag`` so the
render table hears of it the same tick and only when it changes:

* heard a noise -> yellow "!" for ALERT_SECONDS. The monster stops and faces
  the noise, then walks over ("?"), looks around through a full circle, and
  gives up: a patrolling monster resumes its route, any other walks home
  (where it stood when its AI state was made) and faces the way it faced.
  A newer noise heard at any point raises the "!" again and retargets; the
  home is never moved. The same noise heard on later ticks raises nothing
  (``state['heard_noise']`` is the time of the newest noise reacted to).
* spotted the player (sight range entered) -> red "!" for ALERT_SECONDS; any
  investigation ends and the monster chases at once, as it always did. Seen
  continuously, it is raised once.
* lost sight of the player -> red "?" for LOST_SIGHT_SECONDS; behaviour is
  unchanged.

The one exception: a monster whose target is in sight is chasing it and does
not listen (hearing runs on the out-of-sight path only), so a noise heard
while chasing raises nothing.

Nothing here runs per monster per tick except for monsters that have
something going on: the timed alerts are a dict of the few monsters showing
one, and investigation runs inside the out-of-sight search the AI already
runs per row.

State, in ``MonsterAI.monster_states[id(monster)]`` (plain JSON data, so a
savegame keeps it):

* ``home`` / ``home_angle``: where the monster stood and faced when its state
  was made;
* ``heard_noise``: the time stamp of the newest noise it reacted to;
* ``alert``: ``{'kind': 'heard' | 'seen' | 'lost', 'left': seconds}``;
* ``investigation``: ``{'phase', 'target', 'elapsed', 'stuck', 'best',
  'look', 'look_from', 'patrol'}`` with phase ``alert`` (standing, "!"),
  ``investigate`` (walking, "?"), ``look`` (turning, "?"), ``hunt`` (spotted
  the player by glancing, walking at it) or ``return`` (walking home).
"""

from __future__ import annotations

import math

import glm

from .change_journal import FACING, touch
from .monster_constants import (
    ALERT_ICON_HEARD, ALERT_ICON_INVESTIGATING, ALERT_ICON_LOST,
    ALERT_ICON_NONE, ALERT_ICON_SEEN, ALERT_SECONDS, HOME_ARRIVE_DISTANCE,
    INVESTIGATE_ARRIVE_DISTANCE, INVESTIGATE_LOOK_HALF_ANGLE,
    INVESTIGATE_LOOK_RANGE, INVESTIGATE_MAX_SECONDS, INVESTIGATE_PROGRESS,
    INVESTIGATE_STUCK_SECONDS, LOOK_AROUND_PAUSE_SECONDS, LOOK_AROUND_TURNS,
    LOOK_AROUND_TURN_SECONDS, LOST_SIGHT_SECONDS, MONSTER_MOVE_SPEED,
    MONSTER_SIGHT_RANGE, NOISE_HEARD_SECONDS, RETURN_STUCK_SECONDS,
    monster_eye_rise)
from .monster_facing import face_direction

#: The icon each alert kind shows.
ICON_OF_KIND = {'heard': ALERT_ICON_HEARD, 'seen': ALERT_ICON_SEEN,
                'lost': ALERT_ICON_LOST}
#: How long each alert kind shows.
SECONDS_OF_KIND = {'heard': ALERT_SECONDS, 'seen': ALERT_SECONDS,
                   'lost': LOST_SIGHT_SECONDS}
#: Investigation phases that show the yellow "?".
QUESTION_PHASES = ('investigate', 'look')
#: Noise sources in words, for the debug log.
NOISE_WORDS = {'gunfire': 'gunfire', 'player': 'gunfire',
               'water_enter': 'a splash', 'water_exit': 'a splash'}


def icon_of(state, props=None):
    """The icon a monster in *state* shows (ALERT_ICON_*)."""
    if props is not None and (props.get('dead') or props.get('hidden')):
        return ALERT_ICON_NONE
    alert = state.get('alert')
    if alert:
        return ICON_OF_KIND.get(alert.get('kind'), ALERT_ICON_NONE)
    inv = state.get('investigation')
    if inv and inv.get('phase') in QUESTION_PHASES:
        return ALERT_ICON_INVESTIGATING
    return ALERT_ICON_NONE


def set_angle(monster, angle):
    """Face *angle* degrees (0 = +Z, 90 = +X), journalled only on change."""
    angle = float(angle) % 360.0
    previous = float(monster.properties.get('angle', 0.0))
    if abs((angle - previous + 180.0) % 360.0 - 180.0) > 1e-4:
        monster.properties['angle'] = angle
        touch(monster, FACING)


class MonsterAlerts:
    """The alerts and investigations of one :class:`MonsterAI`."""

    def __init__(self, ai):
        self.ai = ai
        #: ``id(monster) -> monster`` for the monsters showing a timed alert.
        self.active = {}
        #: The ``monster_states`` dict :attr:`active` describes; a restored
        #: save replaces it, and :meth:`tick` rebuilds from the new one.
        self._states = None
        #: Set to a list to record every perception as ``(kind, monster,
        #: icon)`` (tests and diagnostics); None records nothing.
        self.log = None

    # -- the one perception function ------------------------------------------

    def perceived(self, monster, kind, pos=None, event=None, state=None):
        """*monster* perceived something: ``'heard'`` a noise *event* at
        *pos*, ``'seen'`` the player, or ``'lost'`` sight of the player.

        The only place an alert is raised. Returns True when it was.
        """
        props = monster.properties
        if props.get('dead') or props.get('hidden'):
            return False
        ai = self.ai
        st = state if state is not None else ai._state_for(monster)
        alert = st.get('alert')
        if kind == 'heard':
            st['heard_noise'] = float(event['time']) if event is not None else 0.0
            inv = st.get('investigation')
            if inv is None or inv.get('phase') in ('return', 'hunt'):
                patrol = bool(props.get('patrol') and props.get('patrol_target'))
            else:
                patrol = bool(inv.get('patrol'))
            if 'home' not in st:
                ai._record_home(monster, st)
            st['investigation'] = {
                'phase': 'alert', 'target': [float(pos[0]), float(pos[1]), float(pos[2])],
                'elapsed': 0.0, 'stuck': 0.0, 'best': None, 'look': 0.0,
                'look_from': 0.0, 'patrol': patrol}
            here = monster.pos
            face_direction(monster, (pos[0] - here[0], 0.0, pos[2] - here[2]))
            if ai._portal_goals and id(monster) in ai._portal_goals:
                ai._drop_portal_goal(monster, st, 'heard a noise')
            if alert and alert.get('kind') == 'seen':
                pass                    # a noise never turns a red "!" yellow
            else:
                st['alert'] = {'kind': 'heard', 'left': ALERT_SECONDS}
        elif kind == 'seen':
            st.pop('investigation', None)
            if alert and alert.get('kind') == 'seen':
                return False            # still showing: seen continuously
            st['alert'] = {'kind': 'seen', 'left': ALERT_SECONDS}
        elif kind == 'lost':
            st['alert'] = {'kind': 'lost', 'left': LOST_SIGHT_SECONDS}
        else:
            raise ValueError('unknown perception %r' % (kind,))
        self.active[id(monster)] = monster
        icon = self._show(monster, st)
        if self.log is not None:
            self.log.append((kind, monster, icon))
        if ai.monster_debug_active:
            self._debug(monster, kind, pos, event)
        return True

    def _debug(self, monster, kind, pos, event):
        from .monster_ai import debug_log
        name = monster.properties.get('name', '?')
        if kind == 'heard':
            words = NOISE_WORDS.get((event or {}).get('source', ''), 'a noise')
            line = '%s heard %s at (%.0f, %.0f, %.0f)' % (
                name, words, pos[0], pos[1], pos[2])
        elif kind == 'seen':
            line = '%s spotted the player' % name
        else:
            line = '%s lost sight of the player' % name
        debug_log("MonsterAI", line)

    # -- hearing ----------------------------------------------------------------

    def hear(self, monster, state=None):
        """The newest-unheard noise *monster* hears now, or None.

        Every hearing path calls this: it is where hearing is decided, and a
        noise it returns has been perceived (yellow "!") already.
        """
        props = monster.properties
        if not props.get('can_hear', False):
            return None
        events = self.ai.lt.combat_runtime.get_recent_noise_events(
            max_age=NOISE_HEARD_SECONDS)
        if not events:
            return None
        st = state if state is not None else self.ai.monster_states.get(id(monster))
        if st is not None and 'heard_noise' in st:
            heard = st['heard_noise']
            events = [e for e in events if e['time'] > heard]
            if not events:
                return None
        hearing_range = float(props.get('sight', MONSTER_SIGHT_RANGE))
        event = self.ai._nearest_audible_noise(glm.vec3(monster.pos), hearing_range, events)
        if event is None:
            return None
        self.perceived(monster, 'heard', event['pos'], event=event, state=st)
        return event

    # -- timed alerts -------------------------------------------------------------

    def tick(self, delta):
        """Count the shown alerts down; one ends -> the icon after it."""
        states = self.ai.monster_states
        if states is not self._states:
            self._rebuild(states)
        if not self.active:
            return
        for key, monster in list(self.active.items()):
            st = states.get(key)
            alert = st.get('alert') if st is not None else None
            if alert is None:
                del self.active[key]
                continue
            alert['left'] = float(alert['left']) - delta
            if alert['left'] > 1e-9:
                continue
            del st['alert']
            del self.active[key]
            inv = st.get('investigation')
            if inv is not None and inv.get('phase') == 'alert':
                inv['phase'] = 'investigate'
            self._show(monster, st)

    def _rebuild(self, states):
        """A new state dict (a restored save): who shows what in it."""
        self._states = states
        self.active = {}
        by_id = self.ai.lt.world_runtime.monster_by_id
        for key, st in states.items():
            if not (st.get('alert') or st.get('investigation')):
                continue
            monster = by_id.get(key)
            if monster is None:
                continue
            if st.get('alert'):
                self.active[key] = monster
            self._show(monster, st)

    def _show(self, monster, st):
        from .monster_ai import _set_render_flag
        icon = icon_of(st, monster.properties)
        _set_render_flag(monster, 'alert_icon', icon)
        return icon

    def clear(self, monster):
        """*monster* died, was hidden or was attacked: nothing shows, and an
        investigation ends."""
        st = self.ai.monster_states.get(id(monster))
        if st is not None:
            st.pop('alert', None)
            st.pop('investigation', None)
        self.active.pop(id(monster), None)
        if monster.properties.get('alert_icon'):
            from .monster_ai import _set_render_flag
            _set_render_flag(monster, 'alert_icon', ALERT_ICON_NONE)

    def end_investigation(self, monster):
        """An investigation is over (it engaged an enemy, or was attacked);
        a shown alert runs its course."""
        st = self.ai.monster_states.get(id(monster))
        if st is not None and st.pop('investigation', None) is not None:
            self._show(monster, st)

    # -- investigation --------------------------------------------------------------

    def search(self, monster, st, mtype, delta, player_pos, can_walk=True):
        """The out-of-sight tick of a monster: listen, and carry on any
        investigation. True when the investigation took the tick (the
        monster does not patrol)."""
        inv = st.get('investigation')
        if inv is None or inv.get('phase') != 'hunt':
            self.hear(monster, st)
            inv = st.get('investigation')
        if inv is None:
            return False
        phase = inv['phase']
        if phase == 'return':
            return self._return_home(monster, st, inv, mtype, delta, can_walk)
        if phase == 'hunt':
            return self._hunt(monster, st, inv, mtype, delta, player_pos, can_walk)
        inv['elapsed'] = float(inv.get('elapsed', 0.0)) + delta
        if inv['elapsed'] >= INVESTIGATE_MAX_SECONDS:
            return self._give_up(monster, st, inv)
        if phase == 'alert' and 'alert' not in st:
            phase = inv['phase'] = 'investigate'     # (a save without the alert)
            self._show(monster, st)
        if phase == 'investigate':
            target = glm.vec3(*inv['target'])
            here = glm.vec3(monster.pos)
            dist = self._distance(target, here, mtype)
            if dist <= INVESTIGATE_ARRIVE_DISTANCE:
                self._start_look(monster, st, inv)
            else:
                moved = can_walk and self._walk(monster, target, here, mtype, delta)
                if moved:
                    dist = self._distance(target, glm.vec3(monster.pos), mtype)
                best = inv.get('best')
                if best is None or dist < best - INVESTIGATE_PROGRESS:
                    inv['best'] = dist
                    inv['stuck'] = 0.0
                else:
                    inv['stuck'] = float(inv.get('stuck', 0.0)) + delta
                    if inv['stuck'] >= INVESTIGATE_STUCK_SECONDS:
                        self._start_look(monster, st, inv)
        elif phase == 'look':
            inv['look'] = float(inv.get('look', 0.0)) + delta
            per = LOOK_AROUND_TURN_SECONDS + LOOK_AROUND_PAUSE_SECONDS
            if inv['look'] >= LOOK_AROUND_TURNS * per:
                set_angle(monster, inv['look_from'])
                return self._give_up(monster, st, inv)
            turn = int(inv['look'] // per)
            part = min(1.0, (inv['look'] - turn * per) / LOOK_AROUND_TURN_SECONDS)
            set_angle(monster, inv['look_from'] + (360.0 / LOOK_AROUND_TURNS) * (turn + part))
        # Glancing along its facing as it goes: the player in view is spotted.
        if self._sees_player(monster, player_pos, cone=True):
            patrol = inv.get('patrol', False)
            self.perceived(monster, 'seen', state=st)
            st['investigation'] = {'phase': 'hunt', 'patrol': patrol,
                                   'stuck': 0.0, 'best': None}
            self._show(monster, st)
        return True

    def _start_look(self, monster, st, inv):
        inv['phase'] = 'look'
        inv['look'] = 0.0
        inv['look_from'] = float(monster.properties.get('angle', 0.0))
        self._show(monster, st)

    def _give_up(self, monster, st, inv):
        """Done looking (or out of time): back to the route, or home."""
        if inv.get('patrol') or 'home' not in st:
            st.pop('investigation', None)
            self._show(monster, st)
            return False            # the patrol carries on this very tick
        st['investigation'] = {'phase': 'return', 'patrol': False,
                               'stuck': 0.0, 'best': None}
        self._show(monster, st)
        return True

    def _return_home(self, monster, st, inv, mtype, delta, can_walk):
        home = glm.vec3(*st['home'])
        here = glm.vec3(monster.pos)
        dist = self._distance(home, here, mtype)
        if dist <= HOME_ARRIVE_DISTANCE:
            set_angle(monster, st.get('home_angle', monster.properties.get('angle', 0.0)))
            st.pop('investigation', None)
            return True
        moved = can_walk and self._walk(monster, home, here, mtype, delta)
        if moved:
            dist = self._distance(home, glm.vec3(monster.pos), mtype)
        best = inv.get('best')
        if best is None or dist < best - INVESTIGATE_PROGRESS:
            inv['best'] = dist
            inv['stuck'] = 0.0
        else:
            inv['stuck'] = float(inv.get('stuck', 0.0)) + delta
            if inv['stuck'] >= RETURN_STUCK_SECONDS:
                st.pop('investigation', None)     # cannot get home: stays
        return True

    def _hunt(self, monster, st, inv, mtype, delta, player_pos, can_walk):
        """Spotted by a glance beyond sight range: walk at the player while
        it stays in view; the sight range takes over as it closes."""
        if not self._sees_player(monster, player_pos, cone=False):
            patrol = inv.get('patrol', False)
            st.pop('investigation', None)
            self.perceived(monster, 'lost', state=st)
            if not patrol and 'home' in st:
                st['investigation'] = {'phase': 'return', 'patrol': False,
                                       'stuck': 0.0, 'best': None}
            return True
        here = glm.vec3(monster.pos)
        if can_walk:
            self._walk(monster, glm.vec3(player_pos), here, mtype, delta)
        return True

    # -- helpers ----------------------------------------------------------------------

    def _distance(self, target, here, mtype):
        if mtype == 'flying':
            return glm.length(target - here)
        return glm.length(self.ai._ground_vector(target, here))

    def _walk(self, monster, target, here, mtype, delta):
        """One step toward *target*, sliding along walls; True if it moved."""
        ai = self.ai
        direction = target - here
        length = glm.length(direction)
        if length <= 0.001:
            return False
        direction = direction / length
        if mtype != 'flying':
            direction = ai._flatten(direction)
            if direction is None:
                return False
        face_direction(monster, direction)
        moved = ai._try_step(here, direction * MONSTER_MOVE_SPEED * delta)
        if moved is None:
            return False
        monster.pos = [moved.x, moved.y, moved.z]
        return True

    def _sees_player(self, monster, player_pos, cone):
        """The player within INVESTIGATE_LOOK_RANGE, in clear line of sight
        and, with *cone*, within INVESTIGATE_LOOK_HALF_ANGLE of the
        monster's facing."""
        ai = self.ai
        if ai.lt.player_runtime.notarget or player_pos is None:
            return False
        pos = monster.pos
        dx = float(player_pos[0]) - pos[0]
        dy = float(player_pos[1]) - pos[1]
        dz = float(player_pos[2]) - pos[2]
        if dx * dx + dy * dy + dz * dz > INVESTIGATE_LOOK_RANGE * INVESTIGATE_LOOK_RANGE:
            return False
        if cone:
            flat = math.hypot(dx, dz)
            if flat > 1e-6:
                a = math.radians(float(monster.properties.get('angle', 0.0)))
                if (math.sin(a) * dx + math.cos(a) * dz) / flat < math.cos(
                        math.radians(INVESTIGATE_LOOK_HALF_ANGLE)):
                    return False
        eye = glm.vec3(pos[0], pos[1] + monster_eye_rise(monster.properties), pos[2])
        player = ai.lt.player_runtime.player
        target = glm.vec3(float(player_pos[0]),
                          float(player_pos[1]) + float(getattr(player, 'camera_height', 0.0)),
                          float(player_pos[2]))
        return ai._has_line_of_sight(eye, target)


# -- drawing (GL-free: the host draws these with Renderer.draw_billboards) -----

def icon_batches(table, hidden=None, clock=0.0):
    """The icons to draw over monsters' heads: ``[(icon, positions)]``, one
    entry per icon shown, *positions* a float32 ``(k, 3)`` of billboard
    centres -- just over the top of each sprite, bobbing gently.

    Reads only the flagged rows of *table* (an EntityTable; see its
    ``alert_slots``); with no monster alerted it returns ``[]`` at once.
    *hidden* is the frame's ``thing_hidden`` per row, if any.
    """
    import numpy as np
    from .monster_constants import (ALERT_ICON_BOB, ALERT_ICON_BOB_HZ,
                                    ALERT_ICON_GAP, ALERT_ICON_SIZE)
    rows = table.alert_slots()
    if not len(rows):
        return []
    if hidden is not None:
        hidden = np.asarray(hidden, dtype=bool)
        keep = rows < len(hidden)
        keep[keep] = ~hidden[rows[keep]]
        rows = rows[keep]
        if not len(rows):
            return []
    pos = table.pos[rows].astype(np.float32)
    rise = (table.sprite_size[rows, 1] * 0.5 + ALERT_ICON_GAP
            + ALERT_ICON_SIZE[1] * 0.5)
    # Each monster bobs on its own phase (its slot), so a group does not
    # bounce in step.
    phase = 2.0 * math.pi * ALERT_ICON_BOB_HZ * float(clock) + rows * 1.7
    pos[:, 1] += rise + ALERT_ICON_BOB * np.sin(phase).astype(np.float32)
    icons = table.monster_alert[rows]
    batches = []
    for icon in np.unique(icons).tolist():
        batches.append((int(icon), pos[icons == icon]))
    return batches
