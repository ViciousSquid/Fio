"""A prop_physics page's Physics tab is built the first time it is shown.

It is never the tab on screen when a page appears, and building it with
every Prop page (a placed model is a Prop: the commonest selection) cost a
fair share of selecting one. Built on first showing, it reads the Prop's
values as they are then.
"""

import pytest

pytestmark = pytest.mark.qt


def _physics_index(tabs):
    return next(i for i in range(tabs.count()) if tabs.tabText(i) == "Physics")


def test_the_physics_tab_is_built_when_first_shown_from_live_values(main_window):
    from engine.prop_entity import prop_physics
    prop = prop_physics.for_model("assets/models/chair.obj", pos=[0, 0, 0])
    main_window.state.things.append(prop)
    main_window.set_selected_objects([prop])
    panel = main_window.property_editor
    tabs = panel.tab_widget
    index = _physics_index(tabs)
    assert tabs.currentIndex() != index
    assert 'prop_mass_spin' not in panel._widgets, "built before it was shown"

    prop.properties['mass'] = 150.0        # changed before the tab is opened
    tabs.setCurrentIndex(index)
    spin = panel._widgets['prop_mass_spin']
    assert spin.value() == pytest.approx(150.0)       # the stored kilograms, as they are
    assert spin.suffix() == " kg"
    spin.setValue(60.0)
    assert prop.properties['mass'] == pytest.approx(60.0)

    # Shown again: the same widgets, not a second build.
    tabs.setCurrentIndex(0)
    tabs.setCurrentIndex(index)
    assert panel._widgets['prop_mass_spin'] is spin
    main_window.unsaved_changes = False


def test_a_plain_prop_has_no_physics_tab_its_collision_tab_is_deferred(main_window):
    from editor.things import Prop
    prop = Prop.for_model("assets/models/chair.obj", pos=[0, 0, 0])
    main_window.state.things.append(prop)
    main_window.set_selected_objects([prop])
    panel = main_window.property_editor
    tabs = panel.tab_widget
    titles = [tabs.tabText(i) for i in range(tabs.count())]
    assert "Physics" not in titles
    index = titles.index("Collision")
    assert 'prop_collision_combo' not in panel._widgets, "built before it was shown"
    tabs.setCurrentIndex(index)
    # A new Prop's collision is the default settings.ini gives
    # ([Physics] simplified_collision: Simplified, else Mesh).
    expected = {'simple': 'Simplified', 'mesh': 'Mesh'}[
        prop.properties.get('collision_shape', 'mesh')]
    assert panel._widgets['prop_collision_combo'].currentText() == expected
    main_window.unsaved_changes = False


def test_typing_a_scale_scales_the_mass_and_the_mass_field(main_window):
    """A prop_physics' mass goes with its volume: twice the size, eight times
    the mass, and the Mass field shows it."""
    from engine.prop_entity import prop_physics
    prop = prop_physics.for_model("assets/models/chair.obj", pos=[0, 0, 0])
    prop.properties['scale'] = [1.0, 1.0, 1.0]
    prop.properties['mass'] = 40.0
    main_window.state.things.append(prop)
    main_window.set_selected_objects([prop])
    panel = main_window.property_editor
    panel.tab_widget.setCurrentIndex(_physics_index(panel.tab_widget))
    spin = panel._widgets['prop_mass_spin']

    for axis in range(3):
        scale = list(prop.properties['scale'])
        scale[axis] = 2.0
        panel.update_object_prop('scale', scale, component=axis)
    assert prop.properties['scale'] == pytest.approx([2.0, 2.0, 2.0])
    assert prop.properties['mass'] == pytest.approx(320.0)
    assert spin.value() == pytest.approx(320.0)       # the stored kilograms


def test_a_plain_prop_has_no_physics_settings_and_its_panel_adds_none(main_window):
    """A plain Prop is scenery: its look and its collision. It has no mass,
    gravity, carrying, collecting or exploding, and opening every tab of its
    panel neither shows nor adds any."""
    from editor.things import Prop
    from engine.prop_entity import is_physics_setting
    prop = Prop.for_model("assets/models/chair.obj", pos=[0, 0, 0])
    assert [key for key in prop.properties if is_physics_setting(key)] == []
    main_window.state.things.append(prop)
    main_window.set_selected_objects([prop])
    panel = main_window.property_editor
    tabs = panel.tab_widget
    for index in range(tabs.count()):
        tabs.setCurrentIndex(index)
    assert 'prop_mass_spin' not in panel._widgets
    assert [key for key in prop.properties if is_physics_setting(key)] == []
    # The Oil Barrel preset brings its look to a plain Prop, not its physics.
    panel.update_object_prop('topples', True)
    panel.update_object_prop('carry_distance', 40.0)
    assert 'topples' not in prop.properties and 'carry_distance' not in prop.properties
    main_window.unsaved_changes = False
