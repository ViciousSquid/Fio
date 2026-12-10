"""The Colour from texture rows of a light's page (editor/texture_light_panel.py),
and the view animating textures by the clock the logic thread published."""

import pytest

pytest.importorskip("PyQt5", reason="drives the real editor")

from editor import texture_light_panel as panel_module    # noqa: E402
from editor.things import Light, LightVolume              # noqa: E402

pytestmark = pytest.mark.qt


@pytest.fixture
def window(main_window):
    main_window.state.clear_scene()
    return main_window


def _select(window, thing):
    window.save_state()
    window.state.things.append(thing)
    window.set_selected_objects([thing])
    return thing


def test_the_rows_are_on_lights_and_light_volumes(window):
    for cls in (Light, LightVolume):
        _select(window, cls(pos=[0, 40, 0], properties={"name": cls.__name__}))
        widgets = window.property_editor._widgets
        assert "light_colour_texture" in widgets
        assert not widgets["light_colour_texture_gain"].isEnabled()   # nothing to follow yet


def test_choosing_a_texture_region_and_gain(window, monkeypatch):
    light = _select(window, Light(pos=[0, 40, 0], properties={"name": "Screen"}))
    monkeypatch.setattr("editor.asset_dialog.get_open_asset_file",
                        lambda *a, **k: ("/x/assets/textures/led_smoke.gif", ""))
    widgets = window.property_editor._widgets
    widgets["light_colour_texture_browse"].click()
    assert light.properties["colour_from_texture"] == "led_smoke.gif"
    assert widgets["light_colour_texture_gain"].isEnabled()
    widgets["light_colour_texture_region_2"].setValue(0.5)
    assert light.properties["colour_region"] == [0.0, 0.0, 0.5, 1.0]
    widgets["light_colour_texture_gain"].setValue(2.5)
    assert light.properties["colour_gain"] == 2.5
    widgets["light_colour_texture_clear"].click()
    assert light.properties["colour_from_texture"] == ""


def test_texture_names_are_relative_to_the_textures_folder():
    assert panel_module.texture_name("C:\\p\\assets\\textures\\fx\\a.gif") == "fx/a.gif"
    assert panel_module.texture_name("/p/assets/sprites/a.gif") is None


def test_the_view_animates_textures_by_the_published_clock(main_window, monkeypatch):
    view = main_window.view_3d
    clocks = []

    class Renderer:
        ready = True

        def animate_textures(self, clock):
            clocks.append(round(clock, 3))

    class State:
        texture_clock = 12.345

    monkeypatch.setattr(view, "renderer", Renderer())
    monkeypatch.setattr(view, "play_mode", True)
    view._animate_textures(State())
    monkeypatch.setattr(view, "play_mode", False)
    view._animate_textures(State())                 # the editor: the first frame
    assert clocks == [12.345, 0.0]
