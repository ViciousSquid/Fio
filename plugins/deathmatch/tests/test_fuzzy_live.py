"""The bots' fuzzy inference in a live session (needs Qt: the arena)."""
import math

import pytest

from plugins.deathmatch import fuzzy
from plugins.deathmatch.tests.test_deathmatch import arena  # noqa: F401

pytestmark = pytest.mark.qt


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
