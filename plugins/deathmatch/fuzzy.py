# SPDX-License-Identifier: GPL-2.0-or-later
"""A small zero-order Sugeno fuzzy inference system for bot decisions.

Pure and deterministic: no engine imports, no randomness, no state. The
session builds one row of crisp inputs per bot at its decision cadence
(``DeathmatchSession.decide``), and this module turns rows into

* a **desire** per goal (``DESIRES``), each in [0, 1]: the probabilistic OR
  (``1 - prod(1 - w)``) of the firing strengths of that goal's rules, each
  strength scaled by the rule's consequent level and the skill's weight;
* the chosen **goal**: the strongest desire (ties go to the earlier goal in
  ``DESIRES``, so the result never depends on float noise in a sort);
* an **aggression** in [0, 1]: the Sugeno weighted average of the
  aggression rules' consequents. The session turns it into fire cadence,
  strafe amplitude and preferred fighting range.

Inputs (``INPUTS``), all crisp numbers the bot already holds:

========== ==================================================================
health      health / max health, 0..1
ammo        reserve ammunition, rounds (the pistol needs none)
armor       armour points
enemy_dist  distance to the current/last known enemy (``FAR`` if none)
enemy_seen  1 visible, 0.5 heard or remembered, 0 nothing
supply      1 when a useful pickup is reachable (BotSupplies.goal), else 0
carrying    1 while carrying the enemy flag
flag_taken  1 when the bot's own flag is away from home (carried/dropped)
carrier_dist distance to the enemy carrier of our flag (``FAR`` if none)
enemy_flag  distance to the enemy flag (``FAR`` outside CTF)
team_ratio  living allies / living enemies (1 outside team modes)
heard       1 a sound is being investigated, else 0
ctf         1 in a flag mode
========== ==================================================================

Membership functions are trapezoids ``(a, b, c, d)``: 0 below a, rising to
1 at b, 1 to c, falling to 0 at d (a == b or c == d makes a shoulder).
Skill levels shift the "low health" and "near" terms (an easy bot panics
earlier and keeps further away) and weight the rules (a hard bot weighs
attack and objectives more).

Two evaluators share one rule table: :func:`evaluate_rows`, a Python loop
for a few bots, and :func:`evaluate_batch`, NumPy over an array of bots.
``FUZZY_VECTOR_FROM`` is where the session switches; both give the same
answer (plugins/deathmatch/tests/test_fuzzy.py::test_scalar_and_batch_paths_agree).
"""
from __future__ import annotations

import math

import numpy as np

FAR = 1.0e5

INPUTS = ("health", "ammo", "armor", "enemy_dist", "enemy_seen", "supply", "carrying",
          "flag_taken", "carrier_dist", "enemy_flag", "team_ratio", "heard", "ctf")
INPUT_INDEX = {name: i for i, name in enumerate(INPUTS)}

DESIRES = ("retreat", "objective", "resupply", "attack", "chase", "investigate", "roam")
DESIRE_INDEX = {name: i for i, name in enumerate(DESIRES)}

SKILLS = ("easy", "normal", "hard")

# Terms: name -> (input, trapezoid per skill (easy, normal, hard)).
_SAME = lambda t: (t, t, t)  # noqa: E731
TERMS = {
    "health_low": ("health", ((0, 0, 0.35, 0.6), (0, 0, 0.28, 0.5), (0, 0, 0.2, 0.42))),
    "health_ok": ("health", ((0.35, 0.6, 1, 1), (0.28, 0.5, 1, 1), (0.2, 0.42, 1, 1))),
    "ammo_low": ("ammo", _SAME((0, 0, 2, 6))),
    "armored": ("armor", _SAME((0, 50, 1e9, 1e9))),
    "enemy_near": ("enemy_dist", ((0, 0, 300, 700), (0, 0, 400, 900), (0, 0, 500, 1100))),
    "enemy_far": ("enemy_dist", ((300, 700, FAR, FAR), (400, 900, FAR, FAR), (500, 1100, FAR, FAR))),
    "seen": ("enemy_seen", _SAME((0.5, 1, 1, 1))),
    "unseen": ("enemy_seen", _SAME((0, 0, 0.25, 0.75))),
    "supply": ("supply", _SAME((0, 1, 1, 1))),
    "carrying": ("carrying", _SAME((0, 1, 1, 1))),
    "flag_taken": ("flag_taken", _SAME((0, 1, 1, 1))),
    "carrier_near": ("carrier_dist", _SAME((0, 0, 700, 1600))),
    "enemy_flag_near": ("enemy_flag", _SAME((0, 0, 600, 1800))),
    "outnumbered": ("team_ratio", _SAME((0, 0, 0.6, 1.0))),
    "heard": ("heard", _SAME((0, 1, 1, 1))),
    "ctf": ("ctf", _SAME((0, 1, 1, 1))),
    "always": ("ctf", _SAME((-1, -1, 2, 2))),
}
TERM_NAMES = tuple(TERMS)
TERM_INDEX = {name: i for i, name in enumerate(TERM_NAMES)}

# Rules: (antecedent terms ANDed with min, desire, consequent level).
# In the crisp limit they keep the plugin's historical priorities: a needed
# pickup beats a routine fight, a flag objective beats a fight, and a
# fight beats roaming; fuzzy terms let health, range and odds bend them.
RULES = (
    (("supply", "health_low"), "retreat", 1.0),
    (("seen", "health_low", "enemy_near"), "retreat", 0.8),
    (("supply",), "resupply", 0.75),
    (("supply", "ammo_low"), "resupply", 0.9),
    (("carrying",), "objective", 0.95),
    (("ctf", "unseen"), "objective", 0.7),
    (("ctf", "seen", "enemy_flag_near"), "objective", 0.72),
    (("ctf", "seen", "health_ok", "enemy_far"), "objective", 0.7),
    (("flag_taken", "carrier_near"), "chase", 0.92),
    (("flag_taken",), "chase", 0.6),
    (("seen", "health_ok"), "attack", 0.65),
    (("seen", "enemy_near"), "attack", 0.6),
    (("seen", "health_low", "armored"), "attack", 0.55),
    (("heard", "unseen"), "investigate", 0.5),
    (("always",), "roam", 0.2),
)

# Aggression rules: (antecedents, consequent in [0, 1]).
AGGRESSION = (
    (("health_ok", "enemy_near"), 0.9),
    (("health_ok", "enemy_far"), 0.6),
    (("health_low",), 0.2),
    (("ammo_low",), 0.45),
    (("outnumbered",), 0.3),
    (("armored",), 0.8),
    (("always",), 0.5),
)

# Per-skill weight of each desire (rule strengths are multiplied by it).
WEIGHTS = {
    "easy": dict(retreat=1.0, objective=0.9, resupply=1.0, attack=0.9, chase=0.9, investigate=0.8, roam=1.0),
    "normal": dict(retreat=1.0, objective=1.0, resupply=1.0, attack=1.0, chase=1.0, investigate=1.0, roam=1.0),
    "hard": dict(retreat=0.9, objective=1.0, resupply=0.95, attack=1.05, chase=1.05, investigate=1.0, roam=1.0),
}

#: The bot count from which :func:`evaluate` uses the NumPy batch. Below it
#: the rule loop is cheaper: NumPy pays a fixed ~40-60 us of array setup per
#: call (stacking the inputs, the 17x13 membership broadcast and the rule
#: gather) whatever the count, while the loop costs ~25 us a bot. Measured
#: on the CI container with tests/performance/test_deathmatch_crossovers.py:
#: n=1 loop 26 us / batch 61 us, n=2 52/63, n=4 101/66, n=8 205/70; a second
#: run, n=1 48/74, n=2 98/92, n=3 144/95, n=8 391/161 (the lines cross between
#: two and three bots, so three keeps the loop for one or two). Re-measure
#: with ``python -m pytest tests/performance/test_deathmatch_crossovers.py -s
#: --run-benchmarks`` and move this to where the two lines cross.
FUZZY_VECTOR_FROM = 3

_PARAMS = np.array([[TERMS[name][1][s] for name in TERM_NAMES] for s in range(3)],
                   dtype=np.float64)                     # (skill, term, 4)
_TERM_INPUT = np.array([INPUT_INDEX[TERMS[name][0]] for name in TERM_NAMES], dtype=np.int64)
_MAX_ANTE = max(len(r[0]) for r in RULES + AGGRESSION)
_ALWAYS = TERM_INDEX["always"]


def _antecedents(rules):
    table = np.full((len(rules), _MAX_ANTE), _ALWAYS, dtype=np.int64)
    for i, rule in enumerate(rules):
        for j, term in enumerate(rule[0]):
            table[i, j] = TERM_INDEX[term]
    return table


_RULE_ANTE = _antecedents(RULES)
_RULE_DESIRE = np.array([DESIRE_INDEX[r[1]] for r in RULES], dtype=np.int64)
_RULE_LEVEL = np.array([r[2] for r in RULES], dtype=np.float64)
_RULE_ONEHOT = np.zeros((len(RULES), len(DESIRES)))
_RULE_ONEHOT[np.arange(len(RULES)), _RULE_DESIRE] = 1.0
_AGG_ANTE = _antecedents(AGGRESSION)
_AGG_OUT = np.array([r[1] for r in AGGRESSION], dtype=np.float64)
_WEIGHT = np.array([[WEIGHTS[s][d] for d in DESIRES] for s in SKILLS], dtype=np.float64)
_RULE_WEIGHT = _WEIGHT[:, _RULE_DESIRE]                  # (skill, rule)
#: Strengths are clipped below 1 so the product form never takes log(0).
_CAP = 1.0 - 1e-12


def skill_index(skill):
    try:
        return SKILLS.index(str(skill).lower())
    except ValueError:
        return 1


def trapezoid(x, a, b, c, d):
    """One membership degree (scalar)."""
    if x < a or x > d:
        return 0.0
    if x < b:
        return (x - a) / (b - a) if b > a else 1.0
    if x <= c:
        return 1.0
    return (d - x) / (d - c) if d > c else 1.0


def memberships(row, skill=1):
    """``{term: degree}`` for one input row (a sequence in ``INPUTS`` order)."""
    params = _PARAMS[skill]
    return {name: trapezoid(float(row[_TERM_INPUT[i]]), *params[i])
            for i, name in enumerate(TERM_NAMES)}


class Decision:
    """One bot's inference result, kept until its next decision."""
    __slots__ = ("inputs", "skill", "degrees", "strengths", "desires", "goal", "aggression")

    def __init__(self, inputs, skill, degrees, strengths, desires, aggression):
        self.inputs = tuple(float(v) for v in inputs)
        self.skill = skill
        self.degrees = degrees
        self.strengths = strengths
        self.desires = desires
        self.aggression = aggression
        best = max(range(len(DESIRES)), key=lambda i: (desires[i], -i))
        self.goal = DESIRES[best]

    def desire(self, name):
        return self.desires[DESIRE_INDEX[name]]

    def fired(self):
        """``[(rule text, strength)]`` of the rules that fired, strongest first."""
        out = [(" AND ".join(RULES[i][0]) + " -> " + RULES[i][1], s)
               for i, s in enumerate(self.strengths) if s > 0.0]
        return sorted(out, key=lambda item: -item[1])

    def describe_inputs(self):
        """``[(input, crisp, {term: degree})]`` for display."""
        by_input = {}
        for name, degree in self.degrees.items():
            if name != "always":
                by_input.setdefault(TERMS[name][0], {})[name] = degree
        return [(name, self.inputs[INPUT_INDEX[name]], by_input.get(name, {})) for name in INPUTS]


def evaluate_rows(rows, skills):
    """The rule loop: one :class:`Decision` per row (small N)."""
    out = []
    for row, skill in zip(rows, skills):
        degrees = memberships(row, skill)
        values = [degrees[name] for name in TERM_NAMES]
        weights = _RULE_WEIGHT[skill]
        strengths = []
        log_keep = [0.0] * len(DESIRES)
        for i, (terms, desire, level) in enumerate(RULES):
            s = min(values[TERM_INDEX[t]] for t in terms) * float(weights[i])
            strengths.append(s)
            w = min(s * level, _CAP)
            log_keep[_RULE_DESIRE[i]] += math.log1p(-w)
        desires = [1.0 - math.exp(v) for v in log_keep]
        num = den = 0.0
        for terms, level in AGGRESSION:
            s = min(values[TERM_INDEX[t]] for t in terms)
            num += s * level
            den += s
        out.append(Decision(row, skill, degrees, strengths, desires, num / den if den > 0 else 0.5))
    return out


def evaluate_batch(rows, skills):
    """NumPy over every row at once: the same :class:`Decision` objects."""
    x = np.asarray(rows, dtype=np.float64).reshape(len(skills), len(INPUTS))
    sk = np.asarray(skills, dtype=np.int64)
    p = _PARAMS[sk]                                      # (n, term, 4)
    v = x[:, _TERM_INPUT]                                # (n, term)
    a, b, c, d = p[..., 0], p[..., 1], p[..., 2], p[..., 3]
    with np.errstate(divide="ignore", invalid="ignore"):
        rise = np.where(b > a, (v - a) / np.where(b > a, b - a, 1.0), 1.0)
        fall = np.where(d > c, (d - v) / np.where(d > c, d - c, 1.0), 1.0)
    mu = np.where((v < a) | (v > d), 0.0, np.where(v < b, rise, np.where(v <= c, 1.0, fall)))
    strengths = mu[:, _RULE_ANTE].min(axis=2) * _RULE_WEIGHT[sk]          # (n, rule)
    keep = np.log1p(-np.minimum(strengths * _RULE_LEVEL, _CAP))
    desires = 1.0 - np.exp(keep @ _RULE_ONEHOT)
    agg_s = mu[:, _AGG_ANTE].min(axis=2)
    den = agg_s.sum(axis=1)
    aggression = np.where(den > 0, (agg_s @ _AGG_OUT) / np.where(den > 0, den, 1.0), 0.5)
    out = []
    for i in range(len(sk)):
        degrees = dict(zip(TERM_NAMES, mu[i].tolist()))
        out.append(Decision(x[i], int(sk[i]), degrees, strengths[i].tolist(),
                            desires[i].tolist(), float(aggression[i])))
    return out


def evaluate(rows, skills):
    """Decisions for *rows*: the loop below ``FUZZY_VECTOR_FROM``, else NumPy."""
    if len(skills) < FUZZY_VECTOR_FROM:
        return evaluate_rows(rows, skills)
    return evaluate_batch(rows, skills)


def row(**values):
    """An input row from keyword values (missing inputs are neutral)."""
    defaults = dict(health=1.0, ammo=0.0, armor=0.0, enemy_dist=FAR, enemy_seen=0.0, supply=0.0,
                    carrying=0.0, flag_taken=0.0, carrier_dist=FAR, enemy_flag=FAR, team_ratio=1.0,
                    heard=0.0, ctf=0.0)
    defaults.update(values)
    return [float(defaults[name]) for name in INPUTS]
