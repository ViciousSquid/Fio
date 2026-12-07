"""The bots' fuzzy inference (plugins/deathmatch/fuzzy.py) and how a live
session uses it."""
import math

import numpy as np
import pytest

from plugins.deathmatch import fuzzy
from plugins.deathmatch.fuzzy import FAR, evaluate, evaluate_batch, evaluate_rows, row, skill_index
from plugins.deathmatch.tests.test_deathmatch import arena  # noqa: F401


def one(skill="normal", **values):
    return evaluate_rows([row(**values)], [skill_index(skill)])[0]


def test_trapezoid_memberships_rise_hold_and_fall():
    assert fuzzy.trapezoid(-1, 0, 1, 2, 3) == 0.0
    assert fuzzy.trapezoid(0.5, 0, 1, 2, 3) == 0.5
    assert fuzzy.trapezoid(1.5, 0, 1, 2, 3) == 1.0
    assert fuzzy.trapezoid(2.75, 0, 1, 2, 3) == 0.25
    assert fuzzy.trapezoid(0, 0, 0, 2, 3) == 1.0          # a left shoulder
    degrees = fuzzy.memberships(row(health=0.39), skill_index("normal"))
    assert degrees["health_low"] == pytest.approx(0.5) and degrees["health_ok"] == pytest.approx(0.5)


def test_skill_shapes_the_terms_and_weights():
    # 30% health is plainly low to an easy bot, barely to a hard one.
    easy, hard = (fuzzy.memberships(row(health=0.3), skill_index(s))["health_low"] for s in ("easy", "hard"))
    assert easy == 1.0 and hard < 0.6
    seen = dict(enemy_seen=1, enemy_dist=500, health=0.9)
    assert one("hard", **seen).desire("attack") > one("easy", **seen).desire("attack")
    assert skill_index("nonsense") == skill_index("normal")


def test_low_health_with_a_pickup_in_reach_prefers_health_over_the_fight():
    hurt = one(health=0.15, supply=1, enemy_seen=1, enemy_dist=500)
    assert hurt.goal == "retreat"
    assert hurt.desire("retreat") > hurt.desire("attack")
    assert hurt.aggression < one(health=1.0, enemy_seen=1, enemy_dist=500).aggression
    healthy = one(health=1.0, enemy_seen=1, enemy_dist=500)
    assert healthy.goal == "attack"


def test_a_nearby_enemy_carrier_is_chased():
    near = one(ctf=1, flag_taken=1, carrier_dist=400, enemy_seen=1, enemy_dist=400)
    assert near.goal == "chase"
    far = one(ctf=1, flag_taken=1, carrier_dist=FAR)
    assert far.desire("chase") < near.desire("chase")
    rules = [text for text, _s in near.fired()]
    assert "flag_taken AND carrier_near -> chase" in rules


def test_carrying_the_flag_goes_home_and_a_heard_sound_is_investigated():
    assert one(ctf=1, carrying=1, enemy_seen=1, enemy_dist=800).goal == "objective"
    assert one(heard=1).goal == "investigate"
    assert one().goal == "roam"


def test_inference_is_deterministic():
    rows = [row(health=h, enemy_seen=s, enemy_dist=d, supply=u, ctf=1, flag_taken=f, carrier_dist=c)
            for h, s, d, u, f, c in ((0.2, 1, 300, 1, 0, FAR), (0.8, 0.5, 900, 0, 1, 500),
                                     (1.0, 0, FAR, 0, 0, FAR), (0.45, 1, 650, 1, 1, 1200))]
    skills = [0, 1, 2, 1]
    first = [(d.goal, d.desires, d.aggression) for d in evaluate(rows, skills)]
    for _ in range(3):
        assert [(d.goal, d.desires, d.aggression) for d in evaluate(rows, skills)] == first


def test_scalar_and_batch_paths_agree():
    rng = np.random.default_rng(7)
    n = 300
    columns = dict(health=rng.uniform(0, 1, n), ammo=rng.integers(0, 20, n), armor=rng.integers(0, 120, n),
                   enemy_dist=np.where(rng.random(n) < 0.2, FAR, rng.uniform(0, 2000, n)),
                   enemy_seen=rng.choice([0, 0.5, 1], n), supply=rng.integers(0, 2, n),
                   carrying=rng.integers(0, 2, n), flag_taken=rng.integers(0, 2, n),
                   carrier_dist=np.where(rng.random(n) < 0.5, FAR, rng.uniform(0, 2500, n)),
                   enemy_flag=rng.uniform(0, 4000, n), team_ratio=rng.uniform(0.2, 2.5, n),
                   heard=rng.integers(0, 2, n), ctf=rng.integers(0, 2, n))
    rows = [row(**{k: float(v[i]) for k, v in columns.items()}) for i in range(n)]
    skills = rng.integers(0, 3, n).tolist()
    loop, batch = evaluate_rows(rows, skills), evaluate_batch(rows, skills)
    for a, b in zip(loop, batch):
        assert a.goal == b.goal
        assert a.desires == pytest.approx(b.desires, abs=1e-12)
        assert a.strengths == pytest.approx(b.strengths, abs=1e-12)
        assert a.aggression == pytest.approx(b.aggression, abs=1e-12)
        assert all(a.degrees[k] == pytest.approx(b.degrees[k], abs=1e-12) for k in a.degrees)
    # evaluate switches at the crossover and answers the same either side.
    below = fuzzy.FUZZY_VECTOR_FROM - 1
    assert [d.goal for d in evaluate(rows[:below], skills[:below])] == [d.goal for d in loop[:below]]
    assert [d.goal for d in evaluate(rows, skills)] == [d.goal for d in loop]


def test_a_decision_describes_its_inputs_and_rules():
    d = one(health=0.2, supply=1)
    described = {name: (value, terms) for name, value, terms in d.describe_inputs()}
    assert described["health"][0] == pytest.approx(0.2)
    assert described["health"][1]["health_low"] == 1.0
    assert d.fired()[0][1] >= d.fired()[-1][1]
    assert all(0.0 <= v <= 1.0 for v in d.desires) and 0.0 <= d.aggression <= 1.0
    assert not math.isnan(d.aggression)


@pytest.mark.qt
def test_a_live_bot_decides_at_its_cadence_not_every_tick(arena):
    """A real session: the decision is made in think (the reaction cadence),
    from the bot's own state, and kept between decisions."""
    from plugins.deathmatch.tests.test_deathmatch import place
    logic, session, human, bot = arena
    place(human, [0, 0, -400])
    place(bot, [0, 0, 400], angle=math.pi)
    bot.think_at = session.clock
    session.update_bot(bot, 1 / 60)
    first = bot.decision
    assert first is not None and first.goal in fuzzy.DESIRES
    assert first.inputs[fuzzy.INPUT_INDEX["health"]] == pytest.approx(1.0)
    bot.think_at = session.clock + 10
    session.update_bot(bot, 1 / 60)
    assert bot.decision is first
