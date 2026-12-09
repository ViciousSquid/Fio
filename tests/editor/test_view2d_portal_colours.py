"""2D views: the two ends of a linked portal pair are always one Fio orange,
one Fio green, whatever their in-game rim colour (editor/view_2d.py)."""

import pytest

pytest.importorskip("PyQt5")

from editor.view_2d import (PORTAL_PAIR_GREEN, PORTAL_PAIR_ORANGE,  # noqa: E402
                            portal_pair_colour)

pytestmark = pytest.mark.qt


@pytest.mark.parametrize("a, b", [("Portal_1", "Portal_2"),
                                  ("Portal_Fixed", "Portal_Moving"),
                                  ("exit", "Entry")])
def test_a_pair_is_one_orange_and_one_green(a, b):
    assert {portal_pair_colour(a, b), portal_pair_colour(b, a)} == {
        PORTAL_PAIR_ORANGE, PORTAL_PAIR_GREEN}


def test_the_end_whose_name_sorts_first_is_orange():
    assert portal_pair_colour("Portal_1", "Portal_2") == PORTAL_PAIR_ORANGE
    assert portal_pair_colour("Portal_2", "Portal_1") == PORTAL_PAIR_GREEN
