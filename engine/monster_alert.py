"""What a monster perceived, and what it does about it.

One place decides that a monster perceived something: :meth:`MonsterAlerts.
perceived`. Every hearing path goes through :meth:`MonsterAlerts.hear`, which
calls it; the sight transitions (``MonsterAI._sight_gained`` /
``_sight_lost``, and the glance of an investigating monster) call it; a
spotting monster's shout reaches its listeners through it. Nothing else
raises an alert. It sets the icon over the monster's head, the ``alert_icon``
property (engine.monster_constants.ALERT_ICON_*), through ``_set_render_flag``
so the render table hears of it the same tick and only when it changes, and
the monster's awareness (AWARENESS_*):

* heard a noise -> yellow "!" for ALERT_SECONDS. The monster stops and faces
  the noise, then walks over (yellow "?"), looks around through a full
  circle, and gives up: a patrolling monster resumes its route, any other
  walks home (where it stood when its AI state was made) and faces the way it
  faced. A newer noise heard at any point raises the "!" again and
  retargets; the home is never moved. The same noise heard on later ticks
  raises nothing (``state['heard_noise']`` is the time of the newest noise
  reacted to). Suspicious.
* heard another monster shout (kind ``'shout'``) -> the same, to where the
  shouter stood. Shouts do not chain: only a monster's own sighting shouts.
* spotted the player (sight range entered) -> red "!" for ALERT_SECONDS; any
  investigation ends and the monster chases at once, as it always did, and
  it shouts: every awake listener in its own hearing range of the shouter,
  not seeing the player itself, hears it. Seen continuously, it is raised
  (and shouted) once. Certain.
* lost sight of the player -> red "?" for LOST_SIGHT_SECONDS; behaviour is
  unchanged. Suspicious.

After giving up (or losing the player) a monster stays more alert for
ALERTED_SECONDS: suspicious, hearing ALERTED_HEARING_MULT further, a new
noise's "!" ALERTED_ALERT_SECONDS long. Then calm.

The one exception: a monster whose target is in sight is chasing it and does
not listen (hearing runs on the out-of-sight path only), so a noise or shout
heard while chasing raises nothing. Sleeping and parked (BigWorld distant
or dormant) monsters never hear a shout; sleeping monsters still wake to the
player's own noises, as ever.

Nothing here runs per monster per tick except for monsters that have
something going on: the timed alerts are a dict of the few monsters with one,
and investigation runs inside the out-of-sight search the AI already runs per
row.

State, in ``MonsterAI.monster_states[id(monster)]`` (plain JSON data, so a
savegame keeps it):

* ``home`` / ``home_angle``: where the monster stood and faced when its state
  was made;
* ``heard_noise``: the time stamp of the newest noise it reacted to;
* ``alert``: ``{'kind': 'heard' | 'shout' | 'seen' | 'lost', 'left': s}``;
* ``alertness``: seconds of being more alert left;
* ``awareness``: AWARENESS_CALM / SUSPICIOUS / CERTAIN;
* ``investigation``: ``{'phase', 'target', 'elapsed', 'stuck', 'best',
  'look', 'look_from', 'patrol', 'bodies', 'body_t'}`` with phase ``alert``
  (standing, "!"), ``investigate`` (walking, "?"), ``look`` (turning, "?"),
  ``hunt`` (spotted the player by glancing, walking at it) or ``return``
  (walking home).
"""

from __future__ import annotations

import math

import glm
import numpy as np

from .change_journal import FACING, touch
from .monster_constants import (
    ALERT_ICON_HEARD, ALERT_ICON_INVESTIGATING, ALERT_ICON_LOST,
    ALERT_ICON_NONE, ALERT_ICON_SEEN, ALERT_SECONDS, ALERTED_ALERT_SECONDS,
    ALERTED_HEARING_MULT, ALERTED_SECONDS, AWARENESS_CALM, AWARENESS_CERTAIN,
    AWARENESS_SUSPICIOUS, BODY_CAP_EXTRA_SECONDS, BODY_CHECK_SECONDS,
    BODY_LOOK_EXTRA_TURNS, BODY_SIGHT_DISTANCE, BODY_SPOT_RADIUS,
    HOME_ARRIVE_DISTANCE, INVESTIGATE_ARRIVE_DISTANCE,
    INVESTIGATE_LOOK_HALF_ANGLE, INVESTIGATE_LOOK_RANGE,
    INVESTIGATE_MAX_SECONDS, INVESTIGATE_PROGRESS, INVESTIGATE_STUCK_SECONDS,
    LOOK_AROUND_PAUSE_SECONDS, LOOK_AROUND_TURNS, LOOK_AROUND_TURN_SECONDS,
    LOST_SIGHT_SECONDS, MONSTER_MOVE_SPEED, MONSTER_SIGHT_RANGE,
    NOISE_HEARD_SECONDS, RETURN_STUCK_SECONDS, monster_eye_rise)
from .monster_facing import face_direction
from .spatial import TIER_DISTANT, tier_of

#: The icon each alert kind shows.
ICON_OF_KIND = {'heard': ALERT_ICON_HEARD, 'shout': ALERT_ICON_HEARD,
                'seen': ALERT_ICON_SEEN, 'lost': ALERT_ICON_LOST}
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


def awareness_of(state):
    """How sure a monster in *state* is that the player is about."""
    alert = state.get('alert')
    inv = state.get('investigation')
    if (state.get('in_sight') or (alert and alert.get('kind') == 'seen')
            or (inv and inv.get('phase') == 'hunt')):
        return AWARENESS_CERTAIN
    if alert or inv or state.get('alertness', 0.0) > 0.0:
        return AWARENESS_SUSPICIOUS
    return AWARENESS_CALM


def set_angle(monster, angle):
    """Face *angle* degrees (0 = +Z, 90 = +X), journalled only on change."""
    angle = float(angle) % 360.0
    previous = float(monster.properties.get('angle', 0.0))
    if abs((angle - previous + 180.0) % 360.0 - 180.0) > 1e-4:
        monster.properties['angle'] = angle
        touch(monster, FACING)


def hearing_range(props, state):
    """How far *props*' monster hears (further while more alert)."""
    reach = float(props.get('sight', MONSTER_SIGHT_RANGE))
    if state is not None and state.get('alertness', 0.0) > 0.0:
        reach *= ALERTED_HEARING_MULT
    return reach


class MonsterAlerts:
    """The alerts and investigations of one :class:`MonsterAI`."""

    def __init__(self, ai):
        self.ai = ai
        #: ``id(monster) -> monster`` for the monsters with a timer running:
        #: an alert showing, or a spell of being more alert.
        self.active = {}
        #: The ``monster_states`` dict :attr:`active` describes; a restored
        #: save replaces it, and :meth:`tick` rebuilds from the new one.
        self._states = None
        #: Set to a list to record every perception as ``(kind, monster,
        #: icon)`` (tests and diagnostics); None records nothing.
        self.log = None
        #: Ticks seen, and this tick's dead monsters (found on first need).
        self._tick = 0
        self._bodies = None

    # -- the one perception function ------------------------------------------

    def perceived(self, monster, kind, pos=None, event=None, state=None,
                  shouter=None):
        """*monster* perceived something: ``'heard'`` a noise *event* at
        *pos*, ``'shout'`` from *shouter* at *pos*, ``'seen'`` the player,
        or ``'lost'`` sight of the player.

        The only place an alert is raised. Returns True when it was.
        """
        props = monster.properties
        if props.get('dead') or props.get('hidden'):
            return False
        ai = self.ai
        st = state if state is not None else ai._state_for(monster)
        alert = st.get('alert')
        if kind in ('heard', 'shout'):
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
                'look_from': 0.0, 'patrol': patrol, 'bodies': [], 'body_t': 0.0}
            here = monster.pos
            face_direction(monster, (pos[0] - here[0], 0.0, pos[2] - here[2]))
            if ai._portal_goals and id(monster) in ai._portal_goals:
                ai._drop_portal_goal(monster, st, 'heard something')
            if alert and alert.get('kind') == 'seen':
                pass                    # a noise never turns a red "!" yellow
            else:
                left = (ALERTED_ALERT_SECONDS if st.get('alertness', 0.0) > 0.0
                        else ALERT_SECONDS)
                st['alert'] = {'kind': kind, 'left': left}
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
            self._debug(monster, kind, pos, event, shouter)
        if kind == 'seen':
            self._shout(monster)
        return True

    def _debug(self, monster, kind, pos, event, shouter):
        from .monster_ai import debug_log
        name = monster.properties.get('name', '?')
        if kind == 'heard':
            words = NOISE_WORDS.get((event or {}).get('source', ''), 'a noise')
            line = '%s heard %s at (%.0f, %.0f, %.0f)' % (
                name, words, pos[0], pos[1], pos[2])
        elif kind == 'shout':
            line = '%s heard %s shout' % (
                name, shouter.properties.get('name', '?') if shouter is not None else '?')
        elif kind == 'seen':
            line = '%s spotted the player' % name
        else:
            line = '%s lost sight of the player' % name
        debug_log("MonsterAI", line)

    # -- hearing ----------------------------------------------------------------

    def hear(self, monster, state=None):
        """The newest-unheard player noise *monster* hears now, or None.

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
        event = self.ai._nearest_audible_noise(
            glm.vec3(monster.pos), hearing_range(props, st), events)
        if event is None:
            return None
        self.perceived(monster, 'heard', event['pos'], event=event, state=st)
        return event

    def _shout(self, shouter):
        """*shouter* spotted the player: every monster that hears it (its own
        hearing range, the test hearing a noise uses) comes to look -- awake,
        listening, resident (not parked) and not seeing the player itself."""
        ai = self.ai
        sx, sy, sz = (float(v) for v in shouter.pos)
        t = ai.table
        if t.rows_read and t.count:
            # The dense pass's rows: who could hear at all, as columns.
            n = t.count
            d = t.pos[:n] - np.array((sx, sy, sz))
            dist_sq = np.einsum('ij,ij->i', d, d)
            could = (t.can_hear[:n] & t.awake[:n] & ~t.dead[:n] & ~t.hidden[:n]
                     & ~t.disabled[:n] & ~t.in_sight[:n])
            rows = np.flatnonzero(could)
            listeners = [(t.monsters[r], float(dist_sq[r])) for r in rows.tolist()]
        else:
            # The per-monster path keeps no table: the monster list itself.
            listeners = []
            for m in (ai._tick_monsters or ai.lt.world_runtime.monster_things):
                p = m.pos
                listeners.append((m, (p[0] - sx) ** 2 + (p[1] - sy) ** 2 + (p[2] - sz) ** 2))
        states = ai.monster_states
        # Who sees the player itself, by the sight rule (its sight range),
        # whichever monster's tick has come first this tick.
        player = None if ai.lt.player_runtime.notarget else ai.lt.player_runtime.player
        seen_sq = MONSTER_SIGHT_RANGE * MONSTER_SIGHT_RANGE
        for listener, dist_sq in listeners:
            if listener is shouter:
                continue
            props = listener.properties
            if (not props.get('can_hear', False) or not props.get('awake', False)
                    or props.get('dead') or props.get('hidden') or props.get('disabled')
                    or tier_of(listener) >= TIER_DISTANT):
                continue
            st = states.get(id(listener))
            if st is not None:
                inv = st.get('investigation')
                alert = st.get('alert')
                if (st.get('in_sight') or (inv and inv.get('phase') == 'hunt')
                        or (alert and alert.get('kind') == 'seen')):
                    continue            # it sees the player itself
            if player is not None:
                lp, pp = listener.pos, player.pos
                if ((lp[0] - pp[0]) ** 2 + (lp[1] - pp[1]) ** 2
                        + (lp[2] - pp[2]) ** 2) <= seen_sq:
                    continue
            reach = hearing_range(props, st)
            if dist_sq <= reach * reach:
                self.perceived(listener, 'shout', (sx, sy, sz), state=st, shouter=shouter)

    # -- timers -------------------------------------------------------------------

    def tick(self, delta):
        """Count the alerts and spells of alertness down; one ends -> what
        the monster shows and how aware it is after it."""
        self._tick += 1
        self._bodies = None
        states = self.ai.monster_states
        if states is not self._states:
            self._rebuild(states)
        if not self.active:
            return
        for key, monster in list(self.active.items()):
            st = states.get(key)
            if st is None:
                del self.active[key]
                continue
            changed = False
            alert = st.get('alert')
            if alert is not None:
                alert['left'] = float(alert['left']) - delta
                if alert['left'] <= 1e-9:
                    del st['alert']
                    changed = True
                    inv = st.get('investigation')
                    if inv is not None and inv.get('phase') == 'alert':
                        inv['phase'] = 'investigate'
                    if alert.get('kind') == 'lost' and inv is None:
                        st['alertness'] = ALERTED_SECONDS   # gave up on the player
            elif st.get('alertness', 0.0) > 0.0:
                # (Counted only once no alert shows: a spell of alertness
                # runs from when the monster settles.)
                st['alertness'] = float(st['alertness']) - delta
                if st['alertness'] <= 1e-9:
                    del st['alertness']
                    changed = True
            if not st.get('alert') and not st.get('alertness'):
                del self.active[key]
            if changed:
                self._show(monster, st)

    def _rebuild(self, states):
        """A new state dict (a restored save): who shows what in it."""
        self._states = states
        self.active = {}
        by_id = self.ai.lt.world_runtime.monster_by_id
        for key, st in states.items():
            if not (st.get('alert') or st.get('investigation') or st.get('alertness')):
                continue
            monster = by_id.get(key)
            if monster is None:
                continue
            if st.get('alert') or st.get('alertness'):
                self.active[key] = monster
            self._show(monster, st)

    def _show(self, monster, st):
        """Publish what *monster* shows, and note how aware it is."""
        from .monster_ai import _set_render_flag
        st['awareness'] = awareness_of(st)
        icon = icon_of(st, monster.properties)
        _set_render_flag(monster, 'alert_icon', icon)
        return icon

    def clear(self, monster):
        """*monster* died or was hidden: nothing shows, and an investigation
        ends."""
        st = self.ai.monster_states.get(id(monster))
        if st is not None:
            st.pop('alert', None)
            st.pop('investigation', None)
            st.pop('alertness', None)
            st['awareness'] = AWARENESS_CALM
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
        cap = INVESTIGATE_MAX_SECONDS + BODY_CAP_EXTRA_SECONDS * len(inv.get('bodies', ()))
        if inv['elapsed'] >= cap:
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
            turns = LOOK_AROUND_TURNS + BODY_LOOK_EXTRA_TURNS * len(inv.get('bodies', ()))
            if inv['look'] >= turns * per:
                set_angle(monster, inv['look_from'])
                return self._give_up(monster, st, inv)
            turn = int(inv['look'] // per)
            part = min(1.0, (inv['look'] - turn * per) / LOOK_AROUND_TURN_SECONDS)
            set_angle(monster, inv['look_from'] + (360.0 / LOOK_AROUND_TURNS) * (turn + part))
        if inv.get('phase') in QUESTION_PHASES:
            inv['body_t'] = float(inv.get('body_t', 0.0)) + delta
            if inv['body_t'] >= BODY_CHECK_SECONDS:
                inv['body_t'] = 0.0
                self._look_for_bodies(monster, inv)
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
        """Done looking (or out of time): back to the route, or home; more
        alert for a while."""
        st['alertness'] = ALERTED_SECONDS
        self.active[id(monster)] = monster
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
            self._show(monster, st)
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
                self._show(monster, st)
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
                self._show(monster, st)
            return True
        here = glm.vec3(monster.pos)
        if can_walk:
            self._walk(monster, glm.vec3(player_pos), here, mtype, delta)
        return True

    # -- bodies ------------------------------------------------------------------------

    def _dead_bodies(self):
        """``(positions (k, 3), names)`` of this tick's visible dead monsters:
        the dense table's rows, or the monster list on the per-monster path;
        found once a tick, and only when an investigator asks."""
        if self._bodies is not None:
            return self._bodies
        ai = self.ai
        t = ai.table
        if t.rows_read and t.count:
            n = t.count
            rows = np.flatnonzero(t.dead[:n] & ~t.hidden[:n])
            pos = t.pos[rows].copy()
            names = [t.props[r].get('id') or str(id(t.monsters[r])) for r in rows.tolist()]
        else:
            dead = [m for m in (ai._tick_monsters or ai.lt.world_runtime.monster_things)
                    if m.properties.get('dead') and not m.properties.get('hidden')]
            pos = np.array([list(m.pos) for m in dead], dtype=np.float64).reshape(-1, 3)
            names = [m.properties.get('id') or str(id(m)) for m in dead]
        self._bodies = (pos, names)
        return self._bodies

    def _look_for_bodies(self, monster, inv):
        """A body near the spot, in sight: look around longer (once a body)."""
        pos, names = self._dead_bodies()
        if not len(names):
            return
        target = np.asarray(inv['target'], dtype=np.float64)
        here = np.asarray(monster.pos, dtype=np.float64)
        to_spot = pos - target
        to_me = pos - here
        near = ((np.einsum('ij,ij->i', to_spot, to_spot) <= BODY_SPOT_RADIUS ** 2)
                & (np.einsum('ij,ij->i', to_me, to_me) <= BODY_SIGHT_DISTANCE ** 2))
        if not near.any():
            return
        counted = inv.setdefault('bodies', [])
        eye = glm.vec3(here[0], here[1] + monster_eye_rise(monster.properties), here[2])
        for i in np.flatnonzero(near).tolist():
            if names[i] in counted:
                continue
            body = glm.vec3(*map(float, pos[i]))
            if not self.ai._has_line_of_sight(eye, body + glm.vec3(0.0, 8.0, 0.0)):
                continue
            counted.append(names[i])
            if self.ai.monster_debug_active:
                from .monster_ai import debug_log
                debug_log("MonsterAI", '%s found a body' % monster.properties.get('name', '?'))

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
        if mtype == 'flying' and moved.y < here.y:
            moved = ai._floor_clamp(monster, moved)      # never into the floor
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
