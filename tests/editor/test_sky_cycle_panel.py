"""The primary PlayerStart's Sky cycle row (editor/sky_cycle_panel.py): it
says what the map has, its dialog stores only a cycle without problems,
Clear removes it, undo takes an edit back and a new primary takes it."""

import pytest

pytest.importorskip("PyQt5", reason="drives the real editor")

from PyQt5.QtWidgets import QDialog, QDialogButtonBox    # noqa: E402

from editor import sky_cycle_panel as panel_module        # noqa: E402
from editor.things import PlayerStart                     # noqa: E402

pytestmark = pytest.mark.qt

CYCLE = {"stage_seconds": 60, "keyframes": [
    {"name": "Day", "hd": {"hd_exposure": 0.0}},
    {"name": "Night", "hd": {"hd_exposure": -1.0}}]}


def _create(window, name, pos=(0, 40, 0), **props):
    start = PlayerStart(pos=list(pos), properties={"name": name, **props})
    window.save_state()
    window.state.things.append(start)
    window.set_selected_objects([start])
    return start


@pytest.fixture
def window(main_window):
    main_window.state.clear_scene()
    return main_window


def test_the_row_is_on_the_primary_start_only_and_says_what_the_map_has(window):
    _create(window, "A", sky_cycle=CYCLE)
    widgets = window.property_editor._widgets
    assert widgets["player_start_sky_cycle"].text() == "Day > Night (1.0 min, then holds)"
    assert widgets["player_start_sky_cycle_clear"].isEnabled()
    _create(window, "B", (100, 40, 0))
    assert "player_start_sky_cycle" not in window.property_editor._widgets


def test_summaries():
    assert panel_module.summary({}) == "None"
    assert panel_module.summary({"sky_cycle": dict(CYCLE, enabled=False)}) == "Off"
    assert panel_module.summary({"sky_cycle": dict(CYCLE, loop=True)}) == \
        "Day > Night (2.0 min, loops)"


def test_the_dialog_will_not_store_a_cycle_with_problems(window):
    dialog = panel_module.SkyCycleDialog(None)
    ok = dialog.buttons.button(QDialogButtonBox.Ok)
    assert ok.isEnabled(), dialog.problems.text()          # the template is good
    dialog.text.setPlainText('{"keyframes": [{"hd": {"exposure": 1}}]}')
    assert not ok.isEnabled() and "exposure" in dialog.problems.text()
    dialog.text.setPlainText("{")
    assert not ok.isEnabled() and "JSON" in dialog.problems.text()
    dialog.text.setPlainText('{"keyframes": [{"name": "Only"}]}')
    assert ok.isEnabled() and dialog.value() == {"keyframes": [{"name": "Only"}]}


def test_edit_clear_and_undo(window, monkeypatch):
    start = _create(window, "A")
    monkeypatch.setattr(panel_module.SkyCycleDialog, "exec_", lambda self: QDialog.Accepted)
    monkeypatch.setattr(panel_module.SkyCycleDialog, "value", lambda self: CYCLE)
    window.property_editor._widgets["player_start_sky_cycle_edit"].click()
    assert start.properties["sky_cycle"] == CYCLE
    assert window.property_editor._widgets["player_start_sky_cycle"].text().startswith("Day")
    window.property_editor._widgets["player_start_sky_cycle_clear"].click()
    assert panel_module.stored_value(start.properties) is None
    window.undo()
    live = next(t for t in window.state.things if t.properties.get("name") == "A")
    assert live.properties["sky_cycle"] == CYCLE


def test_making_another_start_primary_takes_the_cycle_with_it(window):
    first = _create(window, "A", sky_cycle=CYCLE)
    second = _create(window, "B", (100, 40, 0))
    window.set_selected_objects([second])
    window.property_editor._widgets["player_start_primary"].setChecked(True)
    assert second.primary and second.properties["sky_cycle"] == CYCLE
    assert "sky_cycle" not in first.properties
