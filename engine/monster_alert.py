"""What a monster perceived, and what it does about it.

One place decides that a monster perceived something: :meth:`MonsterAlerts.
perceived`. Every hearing path goes through :meth:`MonsterAlerts.hear`, which
calls it; the sight transitions (``MonsterAI._sight_gained`` /
``_sight_lost``, and the glance of an investigating monster) call it; a
spotting monster's shout reaches its listeners through it. Nothing else
starts an investigation.

The icon over a monster's head, its ``alert_icon`` property
(engine.monster_constants.ALERT_ICON_*), is a pure readout of what the AI is
doing right now: :func:`icon_of` derives it from the behaviour state alone
(the investigation's phase and kind, ``in_sight``) and it is republished
through ``_set_render_flag`` whenever that state changes, so the render
table hears of it the same tick and only when it changes. There is no
timer of the icon's own:

* yellow "!" -- investigation phase ``alert``: the monster noticed something
  (a noise, a shout), has stopped and faces it. The phase lasts
  ALERT_SECONDS (ALERTED_ALERT_SECONDS while more alert), counted in
  ``investigation['left']``; that one timer ends the standing and the icon.
* yellow "?" -- phases ``investigate`` (walking to the spot) and ``look``
  (turning through a full circle there). Then it gives up: a patrolling
  monster resumes its route, any other walks home (phase ``return``, no
  icon; where it stood when its AI state was made) and faces the way it
  faced. A newer noise heard at any point starts a new ``alert`` phase and
  retargets; the home is never moved. The same noise heard on later ticks
  starts nothing (``state['heard_noise']`` is the time of the newest noise
  reacted to).
* red "!" -- the AI is certain and acting on it: its target is in sight range
  (``in_sight``: chasing, attacking), or it glanced the player beyond sight
  range and walks at it (phase ``hunt``). Shown exactly as long as that is
  true. Spotting the player (the transition) makes it shout once: every
  awake listener in its own hearing range of the shouter, not seeing the
  player itself, perceives a ``'shout'``. Shouts do not chain.
* red "?" -- it lost sight of the player it was chasing and searches for it:
  an investigation of kind ``'lost'`` that walks to where it last saw the
  player (``investigate``) and looks around there (``look``), then gives up
  as above.
* no icon -- calm, patrolling, returning home, asleep, dead.

After giving up a monster stays more alert for ALERTED_SECONDS (counted
once it has settled): suspicious, hearing ALERTED_HEARING_MULT further, its
``alert`` phase ALERTED_ALERT_SECONDS long. Then calm. That spell changes
behaviour, not the icon.

A monster whose target is in sight is chasing it and does not listen
(hearing runs on the out-of-sight path only), so nothing it hears starts an
investigation. Sleeping and parked (BigWorld distant or dormant) monsters
never hear a shout; sleeping monsters still wake to the player's own noises,
as ever.

Nothing here runs per monster per tick except for monsters that have
something going on: the spells of alertness are a dict of the few monsters
with one, and investigation runs inside the out-of-sight search the AI
already runs per row.

State, in ``MonsterAI.monster_states[id(monster)]`` (plain JSON data, so a
savegame keeps it):

* ``home`` / ``home_angle``: where the monster stood and faced when its state
  was made;
* ``heard_noise``: the time stamp of the newest noise it reacted to;
* ``chasing``: ``'player'`` or ``'monster'`` while its target is in sight;
* ``alertness``: seconds of being more alert left;
* ``awareness``: AWARENESS_CALM / SUSPICIOUS / CERTAIN;
* ``investigation``: ``{'kind', 'phase', 'target', 'left', 'tick',
  'elapsed', 'stuck', 'best', 'look', 'look_from', 'patrol', 'bodies',
  'body_t'}``, kind ``'heard' | 'shout' | 'lost'``, phase ``alert``
  (standing, "!"), ``investigate`` (walking, "?"), ``look`` (turning, "?"),
  ``hunt`` (walking at the player it glanced, red "!") or ``return``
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
    MONSTER_MOVE_SPEED, MONSTER_SIGHT_RANGE, NOISE_HEARD_SECONDS,
    RETURN_STUCK_SECONDS, monster_eye_rise)
from .monster_facing import face_direction
from .spatial import TIER_DISTANT, tier_of

#: Investigation phases that show a "?" (yellow; red for a 'lost' search).
QUESTION_PHASES = ('investigate', 'look')
#: Kinds of investigation that start with the 'alert' phase (yellow "!").
NOTICED_KINDS = ('heard', 'shout')
#: Noise sources in words, for the debug log.
NOISE_WORDS = {'gunfire': 'gunfire', 'player': 'gunfire',
               'water_enter': 'a splash', 'water_exit': 'a splash'}


def icon_of(state, props=None):
    """The icon (ALERT_ICON_*) that reads out what the AI in *state* is
    doing: derived from its behaviour state only."""
    if props is not None and (props.get('dead') or props.get('hidden')):
        return ALERT_ICON_NONE
    if state.get('in_sight'):
        return ALERT_ICON_SEEN
    inv = state.get('investigation')
    if not inv:
        return ALERT_ICON_NONE
    phase = inv.get('phase')
    if phase == 'hunt':
        return ALERT_ICON_SEEN
    if phase == 'alert':
        return ALERT_ICON_HEARD
    if phase in QUESTION_PHASES:
        return ALERT_ICON_LOST if inv.get('kind') == 'lost' else ALERT_ICON_INVESTIGATING
    return ALERT_ICON_NONE


def awareness_of(state):
    """How sure a monster in *state* is that the player is about."""
    inv = state.get('investigation')
    if state.get('in_sight') or (inv and inv.get('phase') == 'hunt'):
        return AWARENESS_CERTAIN
    if inv or state.get('alertness', 0.0) > 0.0:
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


def _certain(st):
    inv = st.get('investigation')
    return bool(st.get('in_sight') or (inv and inv.get('phase') == 'hunt'))


class MonsterAlerts:
    """The perceptions and investigations of one :class:`MonsterAI`."""

    def __init__(self, ai):
        self.ai = ai
        #: ``id(monster) -> monster`` for the monsters in a spell of being
        #: more alert (the only timer this runs outside the AI's own ticks).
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
        #: Where the player was on the previous tick and on this one: a
        #: monster that loses sight of it this tick last saw it at the former.
        self._player_before = None
        self._player_now = None

    # -- the one perception function ------------------------------------------

    def perceived(self, monster, kind, pos=None, event=None, state=None,
                  shouter=None):
        """*monster* perceived something: ``'heard'`` a noise *event* at
        *pos*, ``'shout'`` from *shouter* at *pos*, ``'seen'`` the player
        (it came into sight range, or a glance caught it), or ``'lost'``
        sight of the player it chased (*pos*: where it last saw it).

        The only place an investigation starts. Returns True when the
        monster reacted.
        """
        props = monster.properties
        if props.get('dead') or props.get('hidden'):
            return False
        ai = self.ai
        st = state if state is not None else ai._state_for(monster)
        if kind in NOTICED_KINDS:
            if kind == 'heard':
                st['heard_noise'] = float(event['time']) if event is not None else 0.0
            if _certain(st):
                return False            # chasing: what it hears changes nothing
            self._start(monster, st, kind, pos, 'alert')
        elif kind == 'seen':
            inv = st.pop('investigation', None)
            if inv is not None and inv.get('phase') == 'hunt' and st.get('in_sight'):
                # The sight range took over from the glance that spotted it.
                self._show(monster, st)
                return False
        elif kind == 'lost':
            if pos is None:
                pos = self._player_before or self._player_now
            if pos is None:
                return False            # no player to have seen
            self._start(monster, st, 'lost', pos, 'investigate')
        else:
            raise ValueError('unknown perception %r' % (kind,))
        icon = self._show(monster, st)
        if self.log is not None:
            self.log.append((kind, monster, icon))
        if ai.monster_debug_active:
            self._debug(monster, kind, pos, event, shouter)
        if kind == 'seen':
            self._shout(monster)
        return True

    def _start(self, monster, st, kind, pos, phase):
        """A new investigation of *kind* toward *pos*, from *phase*."""
        ai = self.ai
        props = monster.properties
        inv = st.get('investigation')
        if inv is None or inv.get('phase') in ('return', 'hunt'):
            patrol = bool(props.get('patrol') and props.get('patrol_target'))
        else:
            patrol = bool(inv.get('patrol'))
        if 'home' not in st:
            ai._record_home(monster, st)
        left = (ALERTED_ALERT_SECONDS if st.get('alertness', 0.0) > 0.0
                else ALERT_SECONDS) if phase == 'alert' else 0.0
        st['investigation'] = {
            'kind': kind, 'phase': phase,
            'target': [float(pos[0]), float(pos[1]), float(pos[2])],
            'left': left, 'tick': self._tick, 'elapsed': 0.0, 'stuck': 0.0,
            'best': None, 'look': 0.0, 'look_from': 0.0, 'patrol': patrol,
            'bodies': [], 'body_t': 0.0}
        here = monster.pos
        face_direction(monster, (pos[0] - here[0], 0.0, pos[2] - here[2]))
        if ai._portal_goals and id(monster) in ai._portal_goals:
            ai._drop_portal_goal(monster, st, 'investigating')

    def sight_changed(self, monster, gained, aggro_monster):
        """Its target came into (*gained*) or left sight range: the red "!"
        and its end are this, and a player chased out of sight is searched
        for (``'lost'``)."""
        st = self.ai._state_for(monster)
        st['in_sight'] = bool(gained)
        if gained:
            st['chasing'] = 'player' if aggro_monster is None else 'monster'
            if aggro_monster is None:
                self.perceived(monster, 'seen', state=st)
            else:
                st.pop('investigation', None)
                self._show(monster, st)
            return
        chased = st.pop('chasing', None)
        if aggro_monster is None and chased == 'player':
            self.perceived(monster, 'lost', state=st)
        else:
            self._show(monster, st)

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
            line = '%s lost sight of the player; searching at (%.0f, %.0f, %.0f)' % (
                name, pos[0], pos[1], pos[2])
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
            if st is not None and _certain(st):
                continue                # it sees the player itself
            if player is not None:
                lp, pp = listener.pos, player.pos
                if ((lp[0] - pp[0]) ** 2 + (lp[1] - pp[1]) ** 2
                        + (lp[2] - pp[2]) ** 2) <= seen_sq:
                    continue
            reach = hearing_range(props, st)
            if dist_sq <= reach * reach:
                self.perceived(listener, 'shout', (sx, sy, sz), state=st, shouter=shouter)

    # -- the spell of alertness --------------------------------------------------

    def tick(self, delta):
        """Count the spells of being more alert down (each from when its
        monster has settled: no investigation); one ends -> calm."""
        self._tick += 1
        self._bodies = None
        player = self.ai.lt.player_runtime.player
        self._player_before = self._player_now
        self._player_now = (None if player is None
                            else (float(player.pos[0]), float(player.pos[1]),
                                  float(player.pos[2])))
        states = self.ai.monster_states
        if states is not self._states:
            self._rebuild(states)
        if not self.active:
            return
        for key, monster in list(self.active.items()):
            st = states.get(key)
            if st is None or not st.get('alertness'):
                del self.active[key]
                continue
            if st.get('investigation'):
                continue
            st['alertness'] = float(st['alertness']) - delta
            if st['alertness'] <= 1e-9:
                del st['alertness']
                del self.active[key]
                self._show(monster, st)

    def _rebuild(self, states):
        """A new state dict (a restored save): who shows what in it."""
        self._states = states
        self.active = {}
        by_id = self.ai.lt.world_runtime.monster_by_id
        for key, st in states.items():
            if not (st.get('investigation') or st.get('alertness') or st.get('in_sight')):
                continue
            monster = by_id.get(key)
            if monster is None:
                continue
            if st.get('alertness'):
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
            st.pop('investigation', None)
            st.pop('alertness', None)
            st.pop('chasing', None)
            st['awareness'] = AWARENESS_CALM
        self.active.pop(id(monster), None)
        if monster.properties.get('alert_icon'):
            from .monster_ai import _set_render_flag
            _set_render_flag(monster, 'alert_icon', ALERT_ICON_NONE)

    def end_investigation(self, monster):
        """An investigation is over (it engaged an enemy, or was attacked)."""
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
        if phase == 'alert':
            # Standing, facing what it noticed: the phase's one timer, from
            # the tick after the one it noticed on.
            if inv.get('tick') != self._tick:
                inv['left'] = float(inv.get('left', 0.0)) - delta
            if inv['left'] <= 1e-9:
                phase = inv['phase'] = 'investigate'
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
            st['investigation'] = {'kind': 'seen', 'phase': 'hunt', 'patrol': patrol,
                                   'stuck': 0.0, 'best': None,
                                   'seen_at': [float(v) for v in player_pos]}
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
        st['investigation'] = {'kind': inv.get('kind'), 'phase': 'return',
                               'patrol': False, 'stuck': 0.0, 'best': None}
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
        it stays in view (the sight range takes over as it closes); out of
        view, search where it was last seen."""
        if not self._sees_player(monster, player_pos, cone=False):
            seen_at = inv.get('seen_at') or [float(v) for v in player_pos]
            patrol = inv.get('patrol', False)
            self.perceived(monster, 'lost', pos=seen_at, state=st)
            st['investigation']['patrol'] = patrol
            return True
        inv['seen_at'] = [float(v) for v in player_pos]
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
