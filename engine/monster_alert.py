"""What a monster perceived, and what it does about it.

One place decides that a monster perceived something: :meth:`MonsterAlerts.
perceived`. Every hearing path goes through :meth:`MonsterAlerts.hear`, which
calls it; the sight transitions (``MonsterAI._sight_gained`` /
``_sight_lost``, through :meth:`MonsterAlerts.sight_changed`, and the glance
of an investigating monster) call it; a spotting monster's shout reaches its
listeners through it; so do the reactions hooked into paths that already run
when something happens -- a death (:meth:`died`), a hurt (:meth:`hurt`), a
player's bullet striking (:meth:`shot_landed`) -- and the two that look
while something exists to look at: a player's projectile in flight, a body
lying in view. Nothing else starts an investigation.

The icon over a monster's head, its ``alert_icon`` property
(engine.monster_constants.ALERT_ICON_*), is a pure readout of what the AI is
doing right now: :func:`icon_of` derives it from the behaviour state alone
(the investigation's phase and kind, ``in_sight``) and it is republished
through ``_set_render_flag`` whenever that state changes, so the render
table hears of it the same tick and only when it changes. There is no
timer of the icon's own:

* yellow "!" -- investigation phase ``alert``: the monster noticed something,
  has stopped and faces it. The phase lasts ALERT_SECONDS
  (ALERTED_ALERT_SECONDS while more alert; DEATH_ALERT_SECONDS for a death
  it saw), counted in ``investigation['left']``; that one timer ends the
  standing and the icon. What it noticed, the investigation's *kind*:

  - ``'heard'`` a player noise (gunfire, a splash, a portal transit, an
    explosion), toward the noise;
  - ``'shout'`` from a monster that spotted the player, toward the shouter;
  - ``'body'``: it saw a dead monster while patrolling or investigating
    (each body once per monster), toward the body;
  - ``'death'``: it saw another monster die, toward the spot;
  - ``'hurt'`` by an attacker it cannot see (the player out of sight
    range), toward where the shot came from; it wakes the hurt monster;
  - ``'shot'``: a player's bullet struck, or projectile passed, within
    SHOT_NOTICE_RADIUS of it, toward where the shot came from.

* yellow "?" -- phases ``investigate`` (walking to the spot) and ``look``
  (turning through a full circle there; longer for a body). Then it gives
  up: a patrolling monster resumes its route, any other walks home (phase
  ``return``, no icon; where it stood when its AI state was made) and faces
  the way it faced. Something new noticed at any point starts a new
  ``alert`` phase and retargets; the home is never moved. The same noise
  heard on later ticks starts nothing (``state['heard_noise']`` is the time
  of the newest noise reacted to).
* red "!" -- it has just spotted its target: its target came into sight
  range (``in_sight``: it chases, attacks), or it glanced the player beyond
  sight range and walks at it (phase ``hunt``). Shown from that transition
  for SEEN_ICON_SECONDS (``state['seen_icon']``, counted down with the
  spells of alertness) while it stays certain, then no icon while it goes
  on chasing; spotted again after losing sight, shown again. Spotting the
  player makes it shout once: every awake listener in its own hearing range
  of the shouter, not seeing the player itself, perceives a ``'shout'``.
  Shouts do not chain.
* red "?" -- it lost sight of the player it was chasing and searches for it:
  an investigation of kind ``'lost'`` that walks to where it last saw the
  player (``investigate``) and looks around there (``look``), then gives up
  as above.
* no icon -- calm, patrolling, chasing past the red "!"'s second, returning
  home, asleep, dead.

A certain monster (red "!") notices nothing else: what it hears, a body, a
shot, a hurt from the player it is chasing change nothing.

After giving up a monster stays more alert for ALERTED_SECONDS (counted
once it has settled): suspicious, hearing ALERTED_HEARING_MULT further, its
``alert`` phase ALERTED_ALERT_SECONDS long. Then calm. That spell changes
behaviour, not the icon.

Sound does not travel through walls, but it does through doors: a noise or
a shout reaches a listener in reach only along a line from (just above)
where the sound was made to the listener's position that meets no wall
(:func:`sound_reaches`, over ``MonsterAI._has_line_of_sound``:
SpatialGrid.has_line_of_sound, the wall test monster sight uses with every
door left out), tested once per noise and listener and only for listeners
already in reach. A doorway on the line lets it through, its door open or
shut; a mover blocks it as a wall does.

A human type monster opens the doors in its way as it walks (investigating,
hunting, going home, patrolling), and remembers the doors it went through
while investigating, to go back through them before it walks home or
resumes its patrol: engine.monster_doors. A walk waiting at a door is not
stuck.

Sleeping and parked (BigWorld distant or dormant) monsters notice none of
this but a noise (a sleeping monster still wakes to the player's own noises,
as ever) and a hurt (which wakes the hurt monster).

Nothing here runs per monster per tick except for monsters that have
something going on: the spells of alertness are a dict of the few monsters
with one; investigation runs inside the out-of-sight search the AI already
runs per row; bodies are looked for only while there are some, and passing
projectiles only while a player's projectile flies.

State, in ``MonsterAI.monster_states[id(monster)]`` (plain JSON data, so a
savegame keeps it):

* ``home`` / ``home_angle``: where the monster stood and faced when its state
  was made;
* ``heard_noise``: the time stamp of the newest noise it reacted to;
* ``chasing``: ``'player'`` or ``'monster'`` while its target is in sight;
* ``seen_icon``: seconds of the red "!" left since it spotted its target;
* ``alertness``: seconds of being more alert left;
* ``awareness``: AWARENESS_CALM / SUSPICIOUS / CERTAIN;
* ``bodies_seen``: the bodies it has reacted to; ``body_t``: time since it
  last looked for one;
* ``investigation``: ``{'kind', 'phase', 'target', 'left', 'tick',
  'elapsed', 'stuck', 'best', 'look', 'look_from', 'patrol'}``, phase
  ``alert`` (standing, "!"), ``investigate`` (walking, "?"), ``look``
  (turning, "?"), ``hunt`` (walking at the player it glanced, red "!") or
  ``return`` (walking home; or, ``patrol`` true, back through the doors it
  went through before it resumes its route; ``leg`` names the stretch it
  walks);
* ``door_trail``: the doors it went through investigating, its way back
  (engine.monster_doors).
"""

from __future__ import annotations

import math
import time

import glm
import numpy as np

from .change_journal import FACING, touch
from .monster_constants import (
    ALERT_ICON_HEARD, ALERT_ICON_INVESTIGATING, ALERT_ICON_LOST,
    ALERT_ICON_NONE, ALERT_ICON_SEEN, ALERT_SECONDS, ALERTED_ALERT_SECONDS,
    ALERTED_HEARING_MULT, ALERTED_SECONDS, AWARENESS_CALM, AWARENESS_CERTAIN,
    AWARENESS_SUSPICIOUS, BODY_CAP_EXTRA_SECONDS, BODY_CHECK_SECONDS,
    BODY_LOOK_EXTRA_TURNS, DEATH_ALERT_SECONDS, HOME_ARRIVE_DISTANCE,
    INVESTIGATE_ARRIVE_DISTANCE, INVESTIGATE_LOOK_HALF_ANGLE,
    INVESTIGATE_LOOK_RANGE, INVESTIGATE_MAX_SECONDS, INVESTIGATE_PROGRESS,
    INVESTIGATE_STUCK_SECONDS, LOOK_AROUND_PAUSE_SECONDS, LOOK_AROUND_TURNS,
    LOOK_AROUND_TURN_SECONDS, MONSTER_MOVE_SPEED, MONSTER_SIGHT_RANGE,
    NOISE_HEARD_SECONDS, RETURN_STUCK_SECONDS, SEEN_ICON_SECONDS, SHOT_NOTICE_RADIUS,
    SOUND_RISE,
    monster_eye_rise)
from .monster_facing import face_direction
from .spatial import TIER_DISTANT, tier_of

#: Investigation phases that show a "?" (yellow; red for a 'lost' search).
QUESTION_PHASES = ('investigate', 'look')
#: Kinds of investigation that start with the 'alert' phase (yellow "!").
NOTICED_KINDS = ('heard', 'shout', 'body', 'hurt', 'death', 'shot')
#: Kinds a sleeping monster never notices (it wakes to a noise; a hurt
#: wakes it).
AWAKE_KINDS = ('shout', 'body', 'death', 'shot')
#: Kinds that are about a body: the look around it is longer.
BODY_KINDS = ('body', 'death')
#: Phases in which a monster looks for bodies (patrolling: no investigation).
BODY_LOOK_PHASES = ('investigate', 'look', 'return')
#: Noise sources in words, for the debug log.
NOISE_WORDS = {'gunfire': 'gunfire', 'player': 'gunfire',
               'water_enter': 'a splash', 'water_exit': 'a splash',
               'portal': 'a portal', 'explosion': 'an explosion'}
#: The debug log line of each reaction (name, then where).
REACTION_WORDS = {'body': '%s found a body at (%.0f, %.0f, %.0f)',
                  'death': '%s saw a monster die at (%.0f, %.0f, %.0f)',
                  'hurt': '%s was hurt by an attacker it cannot see; '
                          'looking toward (%.0f, %.0f, %.0f)',
                  'shot': '%s noticed a shot land nearby; '
                          'looking toward (%.0f, %.0f, %.0f)'}


def icon_of(state, props=None):
    """The icon (ALERT_ICON_*) that reads out what the AI in *state* is
    doing: derived from its behaviour state only."""
    if props is not None and (props.get('dead') or props.get('hidden')):
        return ALERT_ICON_NONE
    inv = state.get('investigation')
    if state.get('in_sight') or (inv and inv.get('phase') == 'hunt'):
        # Certain: the red "!" for its first second, then chasing unmarked.
        return ALERT_ICON_SEEN if state.get('seen_icon', 0.0) > 0.0 else ALERT_ICON_NONE
    if not inv:
        return ALERT_ICON_NONE
    phase = inv.get('phase')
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


def sound_reaches(line_of_sight, source, point):
    """Whether a sound made at *source* reaches *point* (a listener's
    position) along a line that meets no wall: *line_of_sight* is the wall
    test for sound (``MonsterAI._has_line_of_sound``, i.e.
    SpatialGrid.has_line_of_sound: line of sight's, doors left out), from
    SOUND_RISE above *source*. Every
    sound test is this one function, and the ``debugsounds`` overlay is meant
    to cut its discs with it too, so what it shows is what monsters hear.

    The rise: a noise made at floor level (a splash at the player's feet)
    lies on the floor's top face, and a ray from there counts that face as
    blocking every line."""
    return line_of_sight(
        glm.vec3(float(source[0]), float(source[1]) + SOUND_RISE, float(source[2])),
        glm.vec3(float(point[0]), float(point[1]), float(point[2])))


def body_name(monster):
    """How a body is remembered (``state['bodies_seen']``)."""
    return str(monster.properties.get('id') or id(monster))


def _certain(st):
    inv = st.get('investigation')
    return bool(st.get('in_sight') or (inv and inv.get('phase') == 'hunt'))


def _eye(monster):
    p = monster.pos
    return glm.vec3(float(p[0]), float(p[1]) + monster_eye_rise(monster.properties),
                    float(p[2]))


class MonsterAlerts:
    """The perceptions and investigations of one :class:`MonsterAI`."""

    def __init__(self, ai):
        self.ai = ai
        #: ``id(monster) -> monster`` for the monsters showing a red "!" or
        #: in a spell of being more alert (the only timers this runs outside
        #: the AI's own ticks).
        self.active = {}
        #: The ``monster_states`` dict :attr:`active` describes; a restored
        #: save replaces it, and :meth:`tick` rebuilds from the new one.
        self._states = None
        #: Set to a list to record every perception as ``(kind, monster,
        #: icon)`` (tests and diagnostics); None records nothing.
        self.log = None
        self._tick = 0
        #: Where the player was on the previous tick and on this one: a
        #: monster that loses sight of it this tick last saw it at the former.
        self._player_before = None
        self._player_now = None
        #: ``id(monster) -> monster`` of the dead monsters lying about
        #: (filled as they die, and from the world when a state dict is new).
        self.bodies = {}
        #: ``[(body, (x, y, z))]``: where the bodies lay as this tick began.
        #: Looked at instead of the live positions, which a falling body
        #: changes during the tick at a moment that depends on the order the
        #: AI runs monsters in (the dense pass falls every body first).
        self._body_spots = ()
        #: Whether a sound reached a listener: ``{noise time: {id(listener):
        #: bool}}``, each pair tested once; dropped as the noises age out.
        self._carries = {}
        #: Line tests made for sound (tests and diagnostics).
        self.sound_line_tests = 0

    # -- the one perception function ------------------------------------------

    def perceived(self, monster, kind, pos=None, event=None, state=None,
                  shouter=None, body=None):
        """*monster* perceived something at *pos*: one of NOTICED_KINDS
        (a noise *event*, a *shouter*'s shout, a *body*, ...), ``'seen'``
        the player (it came into sight range, or a glance caught it), or
        ``'lost'`` sight of the player it chased (*pos*: where it last saw
        it).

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
            if body is not None:
                seen = st.setdefault('bodies_seen', [])
                if body_name(body) not in seen:
                    seen.append(body_name(body))
            if _certain(st):
                return False            # acting on certainty: this changes nothing
            if kind in AWAKE_KINDS and not props.get('awake', False):
                return False
            if kind == 'hurt':
                props['awake'] = True
            self._start(monster, st, kind, pos, 'alert')
        elif kind == 'seen':
            inv = st.pop('investigation', None)
            if inv is not None and inv.get('phase') == 'hunt' and st.get('in_sight'):
                # The sight range took over from the glance that spotted it.
                self._show(monster, st)
                return False
            self._spotted(monster, st)
        elif kind == 'lost':
            st.pop('seen_icon', None)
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
        if phase != 'alert':
            left = 0.0
        elif kind == 'death':
            left = DEATH_ALERT_SECONDS
        elif st.get('alertness', 0.0) > 0.0:
            left = ALERTED_ALERT_SECONDS
        else:
            left = ALERT_SECONDS
        st['investigation'] = {
            'kind': kind, 'phase': phase,
            'target': [float(pos[0]), float(pos[1]), float(pos[2])],
            'left': left, 'tick': self._tick, 'elapsed': 0.0, 'stuck': 0.0,
            'best': None, 'look': 0.0, 'look_from': 0.0, 'patrol': patrol}
        here = monster.pos
        face_direction(monster, (pos[0] - here[0], 0.0, pos[2] - here[2]))
        if ai._portal_goals and id(monster) in ai._portal_goals:
            ai._drop_portal_goal(monster, st, 'investigating')

    def _spotted(self, monster, st):
        """It spotted its target: the red "!" for SEEN_ICON_SECONDS."""
        st['seen_icon'] = SEEN_ICON_SECONDS
        self.active[id(monster)] = monster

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
                self._spotted(monster, st)
                self._show(monster, st)
            return
        st.pop('seen_icon', None)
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
        elif kind == 'lost':
            line = '%s lost sight of the player; searching at (%.0f, %.0f, %.0f)' % (
                name, pos[0], pos[1], pos[2])
        else:
            line = REACTION_WORDS[kind] % (name, pos[0], pos[1], pos[2])
        debug_log("MonsterAI", line)

    # -- hearing ----------------------------------------------------------------

    def hear(self, monster, state=None):
        """The newest-unheard player noise *monster* hears now, or None.

        Every hearing path calls this: it is where hearing is decided, and a
        noise it returns has been perceived (yellow "!") already. Heard: the
        nearest noise within its reach (hearing range times the noise's
        loudness) that reaches it along a clear line (:meth:`_reaches`).
        """
        props = monster.properties
        if not props.get('can_hear', False):
            return None
        events = self.ai.lt.combat_runtime.get_recent_noise_events(
            max_age=NOISE_HEARD_SECONDS)
        if not events:
            return None
        st = state if state is not None else self.ai.monster_states.get(id(monster))
        heard = st.get('heard_noise') if st is not None else None
        reach = hearing_range(props, st)
        mx, my, mz = (float(v) for v in monster.pos)
        within = []
        for event in events:
            if heard is not None and event['time'] <= heard:
                continue
            ex, ey, ez = event['pos']
            dist_sq = (mx - ex) ** 2 + (my - ey) ** 2 + (mz - ez) ** 2
            r = reach * event.get('loudness', 1.0)
            if dist_sq <= r * r:
                within.append((dist_sq, event))
        if not within:
            return None
        within.sort(key=lambda pair: pair[0])
        for _dist_sq, event in within:
            if self._reaches(event, monster):
                self.perceived(monster, 'heard', event['pos'], event=event, state=st)
                return event
        return None

    def _reaches(self, event, listener):
        """Whether noise *event* reaches *listener* (in its reach) along a
        clear line: tested once per noise and listener."""
        cache = self._carries.get(event['time'])
        if cache is None:
            cache = self._carries[event['time']] = {}
        key = id(listener)
        carried = cache.get(key)
        if carried is None:
            carried = cache[key] = self._line_of_sound(event['pos'], listener)
        return carried

    def _line_of_sound(self, source, listener):
        """Whether the sound made at *source* reaches *listener* (its
        position) through no wall (doors let it through):
        :func:`sound_reaches`."""
        self.sound_line_tests += 1
        return sound_reaches(self.ai._has_line_of_sound, source, listener.pos)

    # -- who is about -----------------------------------------------------------

    def _awake_near(self, centre, radius, exclude=None):
        """``[(monster, dist_sq)]``: the awake, living, shown, enabled,
        resident (not parked) monsters within *radius* of *centre*, as the
        dense table's columns when the dense pass runs, else from the
        monster list."""
        ai = self.ai
        cx, cy, cz = (float(v) for v in centre)
        r_sq = radius * radius
        t = ai.table
        found = []
        if t.rows_read and t.count:
            n = t.count
            d = t.pos[:n] - np.array((cx, cy, cz))
            dist_sq = np.einsum('ij,ij->i', d, d)
            rows = np.flatnonzero(t.awake[:n] & ~t.dead[:n] & ~t.hidden[:n]
                                  & ~t.disabled[:n] & (dist_sq <= r_sq))
            candidates = [(t.monsters[r], float(dist_sq[r])) for r in rows.tolist()]
        else:
            candidates = []
            for m in (ai._tick_monsters or ai.lt.world_runtime.monster_things):
                p = m.pos
                dist_sq = (p[0] - cx) ** 2 + (p[1] - cy) ** 2 + (p[2] - cz) ** 2
                if dist_sq <= r_sq:
                    candidates.append((m, dist_sq))
        for m, dist_sq in candidates:
            props = m.properties
            if (m is exclude or not props.get('awake', False) or props.get('dead')
                    or props.get('hidden') or props.get('disabled')
                    or tier_of(m) >= TIER_DISTANT):
                continue
            found.append((m, dist_sq))
        return found

    def _shout(self, shouter):
        """*shouter* spotted the player: every monster that hears it (its own
        hearing range, along a clear line, as a noise is heard) comes to look
        -- awake, listening, resident (not parked) and not seeing the player
        itself."""
        ai = self.ai
        states = ai.monster_states
        # Who sees the player itself, by the sight rule (its sight range),
        # whichever monster's tick has come first this tick.
        player = None if ai.lt.player_runtime.notarget else ai.lt.player_runtime.player
        seen_sq = MONSTER_SIGHT_RANGE * MONSTER_SIGHT_RANGE
        widest = ALERTED_HEARING_MULT * max(
            [float(m.properties.get('sight', MONSTER_SIGHT_RANGE))
             for m in ai.lt.world_runtime.monster_things] or [MONSTER_SIGHT_RANGE])
        at = tuple(float(v) for v in shouter.pos)
        for listener, dist_sq in self._awake_near(at, widest, exclude=shouter):
            props = listener.properties
            if not props.get('can_hear', False):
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
            if dist_sq > reach * reach:
                continue
            if not self._line_of_sound(at, listener):
                continue                # the shout does not go through walls (doors, it does)
            self.perceived(listener, 'shout', at, state=st, shouter=shouter)

    # -- reactions hooked into what already happens ------------------------------

    def died(self, monster):
        """*monster* just died (every death path calls this): it lies as a
        body, and every awake monster that sees it die (in sight range, along
        a clear line) goes to the spot at once."""
        self.clear(monster)
        self.bodies[id(monster)] = monster
        spot = tuple(float(v) for v in monster.pos)
        target = glm.vec3(spot[0], spot[1], spot[2])
        for witness, _dist_sq in self._awake_near(spot, MONSTER_SIGHT_RANGE,
                                                  exclude=monster):
            st = self.ai.monster_states.get(id(witness))
            if st is not None and _certain(st):
                continue
            if self.ai._has_line_of_sight(_eye(witness), target):
                self.perceived(witness, 'death', spot, state=st, body=monster)

    def hurt(self, monster, source):
        """*monster* was hurt from *source* (where the shot came from) by an
        attacker it does not hold as its target: unless it sees the player
        (red "!"), it wakes, faces that way and goes to look."""
        props = monster.properties
        if props.get('dead') or props.get('hidden') or source is None:
            return False
        return self.perceived(monster, 'hurt', tuple(float(v) for v in source))

    def shot_landed(self, origin, points):
        """A player's shot from *origin* struck at *points*: every awake
        monster within SHOT_NOTICE_RADIUS of one goes to look where the shot
        came from."""
        origin = tuple(float(v) for v in origin)
        noticed = set()
        for point in points:
            for m, _dist_sq in self._awake_near(point, SHOT_NOTICE_RADIUS):
                if id(m) not in noticed:
                    noticed.add(id(m))
                    self._shot_near(m, origin)

    def _shot_near(self, monster, origin):
        st = self.ai._state_for(monster)
        inv = st.get('investigation')
        if inv is not None and inv.get('phase') == 'alert' and (
                inv.get('kind') == 'shot' or inv.get('tick') == self._tick):
            return False                # facing the last shot, or this one's hurt
        return self.perceived(monster, 'shot', origin, state=st)

    def _projectiles_passing(self):
        """Player projectiles in flight within SHOT_NOTICE_RADIUS of an
        awake monster: it goes to look where the shot came from (the
        projectile's start, from its course and the distance it flew)."""
        combat = self.ai.lt.combat_runtime
        store = getattr(combat, '_monster_projectiles', None)
        if store is None or not store.count:
            return
        from .logic_combat import PLAYER_PROJECTILE_OWNER
        n = store.count
        mine = np.flatnonzero(store.owner_id[:n] == PLAYER_PROJECTILE_OWNER)
        for i in mine.tolist():
            pos = store.pos[i].astype(np.float64)
            near = self._awake_near(pos, SHOT_NOTICE_RADIUS)
            if not near:
                continue
            vel = store.vel[i].astype(np.float64)
            speed = float(np.linalg.norm(vel))
            start = pos - vel / speed * float(store.distance[i]) if speed > 1e-6 else pos
            for m, _dist_sq in near:
                self._shot_near(m, start)

    # -- the spell of alertness, and what is looked for every tick ---------------

    def tick(self, delta):
        """Count the red "!"s down, and the spells of being more alert (each
        from when its monster has settled: no investigation; one ends ->
        calm). Player
        projectiles in flight are noticed; old noises' line tests dropped."""
        self._tick += 1
        player = self.ai.lt.player_runtime.player
        self._player_before = self._player_now
        self._player_now = (None if player is None
                            else (float(player.pos[0]), float(player.pos[1]),
                                  float(player.pos[2])))
        states = self.ai.monster_states
        if states is not self._states:
            self._rebuild(states)
        if self._carries:
            oldest = time.perf_counter() - NOISE_HEARD_SECONDS
            for stamp in [s for s in self._carries if s < oldest]:
                del self._carries[stamp]
        self._projectiles_passing()
        if self.bodies:
            spots = []
            for key, body in list(self.bodies.items()):
                props = body.properties
                if not props.get('dead') or props.get('hidden'):
                    del self.bodies[key]            # gone (or up again)
                    continue
                p = body.pos
                spots.append((body, (float(p[0]), float(p[1]), float(p[2]))))
            self._body_spots = spots
        elif self._body_spots:
            self._body_spots = ()
        if not self.active:
            return
        for key, monster in list(self.active.items()):
            st = states.get(key)
            if st is None:
                del self.active[key]
                continue
            changed = False
            if st.get('seen_icon'):
                st['seen_icon'] = float(st['seen_icon']) - delta
                if st['seen_icon'] <= 1e-9:
                    del st['seen_icon']             # chasing on, unmarked
                    changed = True
            if st.get('alertness') and not st.get('investigation'):
                st['alertness'] = float(st['alertness']) - delta
                if st['alertness'] <= 1e-9:
                    del st['alertness']
                    changed = True
            if not st.get('seen_icon') and not st.get('alertness'):
                del self.active[key]
            if changed:
                self._show(monster, st)

    def _rebuild(self, states):
        """A new state dict (a restored save, or the first tick): who shows
        what in it, and which monsters lie dead."""
        self._states = states
        self.active = {}
        world = self.ai.lt.world_runtime
        self.bodies = {id(m): m for m in world.monster_things
                       if m.properties.get('dead')}
        by_id = world.monster_by_id
        for key, st in states.items():
            if not (st.get('investigation') or st.get('alertness') or st.get('in_sight')):
                continue
            monster = by_id.get(key)
            if monster is None:
                continue
            if st.get('alertness') or st.get('seen_icon'):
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
            st.pop('seen_icon', None)
            self.ai.doors.clear(st)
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
        """The out-of-sight tick of a monster: listen, look for bodies, and
        carry on any investigation. True when the investigation took the
        tick (the monster does not patrol)."""
        inv = st.get('investigation')
        if inv is None or inv.get('phase') != 'hunt':
            self.hear(monster, st)
            inv = st.get('investigation')
        if self.bodies and (inv is None or inv.get('phase') in BODY_LOOK_PHASES):
            st['body_t'] = float(st.get('body_t', 0.0)) + delta
            if st['body_t'] >= BODY_CHECK_SECONDS:
                st['body_t'] = 0.0
                self._look_for_bodies(monster, st)
                inv = st.get('investigation')
        if inv is None:
            return False
        phase = inv['phase']
        if phase == 'return':
            return self._return_home(monster, st, inv, mtype, delta, can_walk)
        if phase == 'hunt':
            return self._hunt(monster, st, inv, mtype, delta, player_pos, can_walk)
        body = inv.get('kind') in BODY_KINDS
        inv['elapsed'] = float(inv.get('elapsed', 0.0)) + delta
        cap = INVESTIGATE_MAX_SECONDS + (BODY_CAP_EXTRA_SECONDS if body else 0.0)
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
                moved = (can_walk and self._reachable(monster, here, target, inv)
                         and self._walk(monster, target, here, mtype, delta, st))
                if moved:
                    dist = self._distance(target, glm.vec3(monster.pos), mtype)
                best = inv.get('best')
                if best is None or dist < best - INVESTIGATE_PROGRESS:
                    inv['best'] = dist
                    inv['stuck'] = 0.0
                elif moved is not None:         # None: waiting at a door
                    inv['stuck'] = float(inv.get('stuck', 0.0)) + delta
                    if inv['stuck'] >= INVESTIGATE_STUCK_SECONDS:
                        self._start_look(monster, st, inv)
        elif phase == 'look':
            inv['look'] = float(inv.get('look', 0.0)) + delta
            per = LOOK_AROUND_TURN_SECONDS + LOOK_AROUND_PAUSE_SECONDS
            turns = LOOK_AROUND_TURNS + (BODY_LOOK_EXTRA_TURNS if body else 0)
            if inv['look'] >= turns * per:
                set_angle(monster, inv['look_from'])
                return self._give_up(monster, st, inv)
            turn = int(inv['look'] // per)
            part = min(1.0, (inv['look'] - turn * per) / LOOK_AROUND_TURN_SECONDS)
            set_angle(monster, inv['look_from'] + (360.0 / LOOK_AROUND_TURNS) * (turn + part))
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
        alert for a while. Back through any doors it went through first."""
        st['alertness'] = ALERTED_SECONDS
        self.active[id(monster)] = monster
        patrol = bool(inv.get('patrol'))
        if 'home' not in st or (patrol and not st.get('door_trail')):
            st.pop('investigation', None)
            self._show(monster, st)
            return False            # the patrol carries on this very tick
        st['investigation'] = {'kind': inv.get('kind'), 'phase': 'return',
                               'patrol': patrol, 'stuck': 0.0, 'best': None}
        self._show(monster, st)
        return True

    def _return_home(self, monster, st, inv, mtype, delta, can_walk):
        """Walking home -- back through the doors it went through first
        (engine.monster_doors.MonsterDoors.way_back); a patrolling monster
        back through them resumes its route."""
        here = glm.vec3(monster.pos)
        back = self.ai.doors.way_back(st, here) if st.get('door_trail') else None
        if back is None:
            if inv.get('patrol'):
                st.pop('investigation', None)
                self._show(monster, st)
                return False            # the patrol carries on this very tick
            goal, leg = glm.vec3(*st['home']), 'home'
        else:
            goal, leg = back
        if inv.get('leg') != leg:
            inv['leg'] = leg            # a new stretch: its own progress
            inv['best'] = None
            inv['stuck'] = 0.0
        dist = self._distance(goal, here, mtype)
        if back is None and dist <= HOME_ARRIVE_DISTANCE:
            set_angle(monster, st.get('home_angle', monster.properties.get('angle', 0.0)))
            st.pop('investigation', None)
            self._show(monster, st)
            return True
        moved = (can_walk and self._reachable(monster, here, goal, inv)
                 and self._walk(monster, goal, here, mtype, delta, st))
        if moved:
            dist = self._distance(goal, glm.vec3(monster.pos), mtype)
        best = inv.get('best')
        if best is None or dist < best - INVESTIGATE_PROGRESS:
            inv['best'] = dist
            inv['stuck'] = 0.0
        elif moved is not None:             # None: waiting at a door
            inv['stuck'] = float(inv.get('stuck', 0.0)) + delta
            if inv['stuck'] >= RETURN_STUCK_SECONDS:
                if back is not None:
                    self.ai.doors.drop_leg(st)    # that way back is lost
                    inv['leg'] = None
                    return True
                st.pop('investigation', None)     # cannot get home: stays
                self.ai.doors.clear(st)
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
        target = glm.vec3(player_pos)
        if can_walk and self._reachable(monster, here, target, inv):
            self._walk(monster, target, here, mtype, delta, st)
        return True

    def _reachable(self, monster, here, target, inv):
        """Whether *monster* can walk to *target*: always, but under a gravity
        volume, where a walker does not walk at what stands under other
        gravity (the player it hunts or searches for) or well above its floor
        (MonsterGravity.unreachable, as the chase holds off) -- it stays put,
        and an investigation that makes no progress looks around."""
        gravity = self.ai.gravity
        g = gravity.current
        if g is None:
            return True
        player = inv.get('kind') in ('lost', 'seen') and inv.get('phase') != 'return'
        return not gravity.unreachable(g, here, target, None,
                                       named=None if player else monster)

    # -- bodies ------------------------------------------------------------------------

    def _look_for_bodies(self, monster, st):
        """A body it has not reacted to, in sight range along a clear line:
        it goes to look (once a body)."""
        if tier_of(monster) >= TIER_DISTANT:
            return
        seen = st.get('bodies_seen', ())
        here = monster.pos
        hx, hy, hz = float(here[0]), float(here[1]), float(here[2])
        r_sq = MONSTER_SIGHT_RANGE * MONSTER_SIGHT_RANGE
        eye = None
        for body, p in self._body_spots:
            if body is monster or body_name(body) in seen:
                continue
            if (p[0] - hx) ** 2 + (p[1] - hy) ** 2 + (p[2] - hz) ** 2 > r_sq:
                continue
            if eye is None:
                eye = _eye(monster)
            spot = glm.vec3(p[0], p[1], p[2])
            if not self.ai._has_line_of_sight(eye, spot):
                continue
            # Toward the body at its own height: a body may still be falling,
            # and where it is within this tick depends on the order the AI
            # runs monsters in (the dense pass and the per-monster path agree
            # on where a falling body is over the ground, not how high).
            self.perceived(monster, 'body', (spot.x, hy, spot.z), state=st, body=body)
            return


    # -- helpers ----------------------------------------------------------------------

    def _distance(self, target, here, mtype):
        if mtype == 'flying':
            return glm.length(target - here)
        return glm.length(self.ai._ground_vector(target, here))

    def _walk(self, monster, target, here, mtype, delta, st=None):
        """One step toward *target*, sliding along walls; True if it moved,
        False if it did not, None if it waits at a door (a human type
        monster, state *st*, opens the doors in its way and remembers those
        it went through: engine.monster_doors)."""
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
        doors = ai.doors
        door_work = st is not None and doors.wanted(monster)
        if door_work and doors.before_step(monster, st, here, direction, length, delta):
            return None                 # waiting, facing the door
        moved = ai._try_step(here, direction * MONSTER_MOVE_SPEED * delta)
        if moved is None:
            return False
        if mtype == 'flying' and moved.y < here.y:
            moved = ai._floor_clamp(monster, moved)      # never into the floor
        monster.pos = [moved.x, moved.y, moved.z]
        if door_work:
            doors.after_step(monster, st, here, moved)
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
