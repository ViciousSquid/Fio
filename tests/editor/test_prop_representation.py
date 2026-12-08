"""Switching a Prop's representation to Model gives it something to draw.

``render_mode`` and the asset paths have to stay coherent in both directions.
A fresh Prop is a billboard because the defaults ship a sprite and no mesh;
the mirror of that is that asking for a model must produce a model, rather
than a Prop set to 'model' with an empty ``model_path`` and nothing on screen.
"""

import os

import pytest

pytest.importorskip("PyQt5", reason="the property panel is editor-tier")

from editor.main_window import MainWindow               # noqa: E402
from editor.property_editor import PropertyEditor      # noqa: E402
from engine.prop_entity import (PROP_DEFAULTS, Prop, prop_physics,
                                legacy_model_properties)  # noqa: E402

pytestmark = pytest.mark.qt


ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))


@pytest.fixture
def panel(qt_app):
    editor = MainWindow(ROOT)
    widget = PropertyEditor(editor)
    yield widget
    widget.deleteLater()
    editor.unsaved_changes = False
    editor.unsaved_changes = False
    editor.close()
    editor.deleteLater()
    qt_app.processEvents()


def representation_combo(panel, thing):
    # current_object is what update_object_prop writes through; the editor sets
    # it when the selection changes.
    panel.current_object = thing
    panel.populate_for_thing(thing)
    combo = panel._widgets.get('prop_render_mode_combo')
    assert combo is not None, "the Representation combo is not in the panel"
    return combo


# ---------------------------------------------------------------------------
# The entity's side of the contract
# ---------------------------------------------------------------------------

def test_the_default_model_is_a_real_asset():
    assert Prop.DEFAULT_MODEL_PATH
    assert os.path.isfile(Prop.DEFAULT_MODEL_PATH), (
        "Prop.DEFAULT_MODEL_PATH points at %r, which is not in the tree"
        % Prop.DEFAULT_MODEL_PATH)


def test_the_default_model_is_not_applied_to_every_prop():
    """Model collision is built from ``model_path`` regardless of render_mode.

    A default mesh on every Prop would give every billboard one barrel-shaped
    collision, and would make the implied render mode read as 'model'.
    """
    assert 'model_path' not in PROP_DEFAULTS
    fresh = Prop(pos=[0, 0, 0])
    assert not fresh.properties.get('model_path')
    assert fresh.properties['render_mode'] == 'billboard'


# ---------------------------------------------------------------------------
# The panel action
# ---------------------------------------------------------------------------

def test_choosing_model_gives_the_prop_the_default_mesh(panel):
    prop = Prop(pos=[0, 0, 0])
    combo = representation_combo(panel, prop)
    assert combo.currentText() == 'Sprite'

    combo.setCurrentText('Model')

    assert prop.properties['render_mode'] == 'model'
    assert prop.properties['model_path'] == Prop.DEFAULT_MODEL_PATH, (
        "the Prop was switched to Model with nothing to draw")


def test_an_authored_model_is_never_replaced(panel):
    prop = Prop(pos=[0, 0, 0],
                properties={'model_path': 'assets/models/prop_book.obj',
                            'render_mode': 'billboard'})
    combo = representation_combo(panel, prop)
    combo.setCurrentText('Model')

    assert prop.properties['model_path'] == 'assets/models/prop_book.obj', (
        "switching representation overwrote the author's own model")


def test_switching_back_to_billboard_restores_the_default_sprite(panel):
    prop = Prop(pos=[0, 0, 0])
    combo = representation_combo(panel, prop)
    combo.setCurrentText('Model')
    combo.setCurrentText('Sprite')

    assert prop.properties['render_mode'] == 'billboard'
    assert prop.properties['sprite_path'] == 'assets/sprites/pickup.png'
    assert prop.properties['sprite_size'] == [32.0, 32.0]


def test_the_presets_list_shows_the_default(panel):
    """The panel must not show another model while the Prop has the default."""
    prop = Prop(pos=[0, 0, 0])
    combo = representation_combo(panel, prop)
    combo.setCurrentText('Model')

    presets = panel._widgets['prop_model_preset_combo']
    assert prop.properties['model_path'] == Prop.DEFAULT_MODEL_PATH
    assert presets.currentText() == 'Oil Barrel'


def _choose_preset(panel, prop, name):
    representation_combo(panel, prop)
    presets = panel._widgets['prop_model_preset_combo']
    presets.setCurrentText(name)
    presets.activated.emit(presets.currentIndex())


def test_choosing_the_ball_preset_applies_the_ball_settings(panel):
    body = prop_physics(pos=[0, 0, 0], properties={'model_path': Prop.DEFAULT_MODEL_PATH})
    _choose_preset(panel, body, 'Ball')

    p = body.properties
    assert p['model_path'] == 'assets/models/ball.obj'
    assert p['rolls'] and p['physics_enabled'] and not p['no_collision']
    assert p['collision_shape'] == 'simple' and p['bounciness'] > 0.0


def test_the_ball_preset_on_a_plain_prop_brings_its_look_not_its_physics(panel):
    """A plain Prop is scenery: a Ball chosen for one is a ball-shaped Prop."""
    prop = Prop.for_model(Prop.DEFAULT_MODEL_PATH, pos=[0, 0, 0])
    _choose_preset(panel, prop, 'Ball')

    p = prop.properties
    assert type(prop) is Prop
    assert p['model_path'] == 'assets/models/ball.obj'
    for key in ('physics_enabled', 'carry_enabled', 'rolls', 'bounciness'):
        assert key not in p, key


def test_choosing_the_oil_barrel_takes_back_the_ball_settings(panel):
    prop = Prop.for_model('assets/models/ball.obj', pos=[0, 0, 0])
    _choose_preset(panel, prop, 'Oil Barrel')

    p = prop.properties
    assert p['model_path'] == Prop.DEFAULT_MODEL_PATH
    assert not p.get('rolls') and not p.get('bounciness')
    assert p['scale'] == [1.0, 1.0, 1.0]


def test_browsing_to_the_numbered_ball_applies_the_ball_settings_at_scale_2(
        panel, monkeypatch):
    prop = prop_physics(pos=[0, 0, 0], properties={'model_path': Prop.DEFAULT_MODEL_PATH})
    representation_combo(panel, prop)
    picked = os.path.join(ROOT, 'assets', 'models', 'ball_numbers.obj')
    monkeypatch.setattr('editor.property_editor.get_open_asset_file',
                        lambda *a, **k: (picked, ''))
    panel._widgets['prop_model_browse_button'].click()

    p = prop.properties
    assert p['model_path'] == 'assets/models/ball_numbers.obj'
    assert p['rolls'] and p['physics_enabled']
    assert p['scale'] == [2.0, 2.0, 2.0]


def test_browsing_to_another_model_changes_only_the_model(panel, monkeypatch):
    prop = Prop.for_model(Prop.DEFAULT_MODEL_PATH, pos=[0, 0, 0])
    before = dict(prop.properties)
    representation_combo(panel, prop)
    picked = os.path.join(ROOT, 'assets', 'models', 'prop_book.obj')
    monkeypatch.setattr('editor.property_editor.get_open_asset_file',
                        lambda *a, **k: (picked, ''))
    panel._widgets['prop_model_browse_button'].click()

    changed = {k for k in prop.properties if prop.properties[k] != before.get(k)}
    assert changed == {'model_path'}
    assert prop.properties['model_path'] == 'assets/models/prop_book.obj'


# ---------------------------------------------------------------------------
# A sprite Prop is not solid
# ---------------------------------------------------------------------------

def _collision_brushes_for(things):
    from editor.editor_state import EditorState
    from engine.logic_thread import LogicThread
    from engine.logic_collision import LogicCollision
    from engine.threaded_game_state import ThreadedGameState

    state = EditorState()
    state.brushes = []
    state.things = list(things)
    thread = LogicThread(ThreadedGameState(), state)
    return LogicCollision(thread).build_model_collision_brushes()


def test_new_custom_models_use_mesh_collision_without_changing_old_maps():
    """New placements get surface collision -- Simplified, or the model's
    own triangles with settings.ini's [Physics] simplified_collision off --
    and existing records keep AABB."""
    from engine.collision_simplify import default_shape
    model_path = 'assets/models/prop_book.obj'
    placed = Prop.for_model(model_path, pos=[0, 0, 0],
                             properties={'no_collision': False})
    assert placed.properties['collision_shape'] == default_shape()
    assert default_shape() in ('simple', 'mesh')

    brushes = _collision_brushes_for([placed])
    assert len(brushes) == 1
    assert brushes[0]['_collision_mode'] == 'mesh'
    assert brushes[0]['_mesh_triangles']

    # The author can still request a box for an individual new model.
    boxed = Prop.for_model(model_path, pos=[0, 0, 0],
                           properties={'collision_shape': 'aabb'})
    assert boxed.properties['collision_shape'] == 'aabb'

    # Old Model records are converted to Props without acquiring the new
    # placement default. They retain their historical AABB behaviour.
    legacy = Prop(pos=[0, 0, 0], properties=legacy_model_properties({
        'model_path': model_path,
    }))
    assert legacy.properties['collision_shape'] == 'aabb'


def test_a_default_sprite_prop_has_no_collision():
    prop = Prop(pos=[0, 0, 0])
    assert prop.properties['render_mode'] == 'billboard'
    assert _collision_brushes_for([prop]) == []


def test_a_sprite_prop_that_still_has_a_mesh_path_has_no_collision():
    """The case the Representation switch makes reachable.

    Switching to Model gives the Prop the default mesh; switching back to
    Billboard leaves that path in place. It must not collide as a barrel while
    drawing a sprite.
    """
    prop = Prop(pos=[0, 0, 0], properties={
        'render_mode': 'billboard',
        'model_path': Prop.DEFAULT_MODEL_PATH,
        'no_collision': False,
        'physics_enabled': True,
    })
    assert _collision_brushes_for([prop]) == [], (
        "a Prop drawn as a sprite collided with the shape of a model it is "
        "not rendering")


def test_a_model_prop_does_collide():
    """The other half: the rule is about representation, not about Props."""
    prop = Prop(pos=[0, 0, 0], properties={
        'render_mode': 'model',
        'model_path': Prop.DEFAULT_MODEL_PATH,
        'no_collision': False,
    })
    assert _collision_brushes_for([prop]), (
        "a Prop drawn as a model should collide as one")


def test_an_authored_collision_box_still_applies_to_a_sprite_prop():
    """collision_size is authored for the entity, not derived from a mesh."""
    prop = Prop(pos=[0, 0, 0], properties={
        'render_mode': 'billboard',
        'model_path': Prop.DEFAULT_MODEL_PATH,
        'collision_size': [40.0, 40.0, 40.0],
        'no_collision': False,
    })
    brushes = _collision_brushes_for([prop])
    assert len(brushes) == 1
    assert brushes[0]['size'] == [40.0, 40.0, 40.0]


# ---------------------------------------------------------------------------
# Where the control sits
# ---------------------------------------------------------------------------

#: The rows Representation shows and hides. All of them must sit below it, or
#: choosing a mode moves the control that was just clicked.
TOGGLED_ROWS = ("Presets:", "Scale:", "Rotation:", "Tint:",
                "Sprite Path:", "Sprite Size:")


def prop_form_rows(panel):
    """``{label: row index}`` for the form holding the Representation combo."""
    from PyQt5.QtWidgets import QFormLayout, QLabel

    for form in panel.findChildren(QFormLayout):
        rows = {}
        for r in range(form.rowCount()):
            item = form.itemAt(r, QFormLayout.LabelRole)
            if item is not None and isinstance(item.widget(), QLabel):
                rows[item.widget().text()] = r
        if "Representation:" in rows:
            return rows
    raise AssertionError("no form in the panel carries a Representation row")


def test_representation_is_the_first_row(panel):
    prop = Prop(pos=[0, 0, 0])
    representation_combo(panel, prop)

    rows = prop_form_rows(panel)
    assert rows["Representation:"] == 0, (
        "Representation is at row %d; it is meant to be first"
        % rows["Representation:"])


@pytest.mark.parametrize("label", TOGGLED_ROWS)
def test_every_row_it_toggles_sits_below_it(panel, label):
    prop = Prop(pos=[0, 0, 0])
    representation_combo(panel, prop)

    rows = prop_form_rows(panel)
    assert label in rows, "the %s row is missing from the Prop form" % label
    assert rows[label] > rows["Representation:"], (
        "%s is above Representation, so showing it pushes the control down "
        "the panel when the mode is changed" % label)


def visible_rows_above_representation(panel):
    """How far down the panel the control actually sits.

    The row *index* never moved; what moved was the number of visible rows
    above it, which is what a person sees. Switching to Model reveals Model
    Path, Scale and Rotation — three rows that used to be above the combo.
    """
    from PyQt5.QtWidgets import QFormLayout, QLabel

    for form in panel.findChildren(QFormLayout):
        rows = {}
        for r in range(form.rowCount()):
            item = form.itemAt(r, QFormLayout.LabelRole)
            if item is not None and isinstance(item.widget(), QLabel):
                rows[r] = item.widget()
        target = next((r for r, w in rows.items()
                       if w.text() == "Representation:"), None)
        if target is None:
            continue
        # isVisibleTo, not isVisible: the panel is never shown in a test,
        # so isVisible() is False for everything and would compare 0 to 0.
        return sum(1 for r, w in rows.items()
                   if r < target and w.isVisibleTo(panel))
    raise AssertionError("no form in the panel carries a Representation row")


def _show_tab(panel, name):
    names = [panel.tab_widget.tabText(i) for i in range(panel.tab_widget.count())]
    assert name in names, names
    panel.tab_widget.setCurrentIndex(names.index(name))
    return names


def test_a_plain_prop_has_a_collision_tab_and_no_physics(panel):
    """A Prop is scenery: no Physics tab, no carrying, collecting or exploding
    -- only Collision: Off, AABB, Mesh or Simplified (the default)."""
    prop = Prop(pos=[0, 0, 0], properties={
        'render_mode': 'model', 'model_path': Prop.DEFAULT_MODEL_PATH})
    representation_combo(panel, prop)
    names = _show_tab(panel, "Collision")
    assert "Physics" not in names

    combo = panel._widgets['prop_collision_combo']
    assert [combo.itemText(i) for i in range(combo.count())] == \
        ['Off', 'AABB', 'Mesh', 'Simplified']
    assert combo.currentText() == 'Mesh'      # what this record says
    for name in ('prop_solid_cb', 'prop_mass_spin', 'prop_topples_cb',
                 'prop_physics_enabled_cb'):
        assert name not in panel._widgets, name
    assert not getattr(panel, '_prop_collection_rows', {}) or \
        panel._find_prop_collection_form() is None

    combo.setCurrentText('Off')
    assert prop.properties['no_collision'] is True
    combo.setCurrentText('AABB')
    assert prop.properties['no_collision'] is False
    assert prop.properties['collision_shape'] == 'aabb'
    combo.setCurrentText('Mesh')
    assert prop.properties['collision_shape'] == 'mesh'
    assert type(prop) is Prop and 'physics_enabled' not in prop.properties


def test_a_plain_prop_cannot_be_made_carryable_or_collectible(panel):
    prop = Prop(pos=[0, 0, 0])
    representation_combo(panel, prop)
    for key in ('carry_enabled', 'collect_enabled', 'explosive', 'physics_enabled'):
        panel.update_object_prop(key, True)
        assert key not in prop.properties, key
    assert type(prop) is Prop


def test_a_prop_physics_has_a_physics_tab_and_always_has_physics(panel):
    body = prop_physics(pos=[0, 0, 0])
    representation_combo(panel, body)
    names = _show_tab(panel, "Physics")
    assert "Collision" not in names
    assert 'prop_physics_enabled_cb' not in panel._widgets
    assert 'prop_solid_cb' in panel._widgets
    panel.update_object_prop('physics_enabled', False)
    assert type(body) is prop_physics and body.properties['physics_enabled'] is True


def test_enabling_topples_enables_solid(panel):
    """Toppling still needs a solid body: ticking it ticks Solid."""
    body = prop_physics(pos=[0, 0, 0], properties={
        'render_mode': 'model',
        'model_path': Prop.DEFAULT_MODEL_PATH,
        'no_collision': True,
        'topples': False,
    })
    representation_combo(panel, body)
    _show_tab(panel, "Physics")

    panel._widgets['prop_topples_cb'].setChecked(True)

    assert body.properties['topples'] is True
    assert body.properties['physics_enabled'] is True
    assert body.properties['no_collision'] is False
    assert panel._widgets['prop_solid_cb'].isChecked()


def test_the_control_does_not_move_when_it_is_used(panel):
    """The reported symptom: the combo jumped when you changed it."""
    prop = Prop(pos=[0, 0, 0])
    combo = representation_combo(panel, prop)
    before = visible_rows_above_representation(panel)

    combo.setCurrentText('Model')
    assert visible_rows_above_representation(panel) == before, (
        "changing the mode to Model moved the control down the panel")

    combo.setCurrentText('Sprite')
    assert visible_rows_above_representation(panel) == before, (
        "changing the mode back moved the control again")


def test_choosing_a_collision_is_one_undo_step(panel):
    """Off -> AABB writes no_collision and collision_shape: one choice, so one
    Ctrl+Z puts both back."""
    editor = panel.editor
    prop = Prop(pos=[0, 0, 0], properties={
        'render_mode': 'model', 'model_path': Prop.DEFAULT_MODEL_PATH,
        'no_collision': True, 'collision_shape': 'mesh'})
    editor.state.things.append(prop)
    editor.state.selected_objects = [prop]
    representation_combo(panel, prop)
    _show_tab(panel, "Collision")
    editor.save_state()                       # the scene as it was loaded
    depth = len(editor.state.undo_stack)

    panel._widgets['prop_collision_combo'].setCurrentText('AABB')
    assert prop.properties['no_collision'] is False
    assert prop.properties['collision_shape'] == 'aabb'
    assert len(editor.state.undo_stack) == depth + 1

    assert editor.state.undo()
    (restored,) = [t for t in editor.state.things if isinstance(t, Prop)]
    assert restored.properties['no_collision'] is True
    assert restored.properties['collision_shape'] == 'mesh'


def _selected(panel, primary, *others):
    panel.editor.state.selected_objects = [primary, *others]
    panel.current_object = primary


def test_a_collection_choice_leaves_a_selected_plain_prop_as_it_was(panel):
    """Made with a prop_physics, a collection choice writes the sprite it
    shows; a plain Prop selected with it is scenery and keeps its own."""
    body = prop_physics(pos=[0, 0, 0], properties={'collect_enabled': True})
    other = prop_physics(pos=[1, 0, 0], properties={'collect_enabled': True})
    scenery = Prop(pos=[2, 0, 0], properties={'sprite_path': 'assets/sprites/tree.png'})
    before = dict(scenery.properties)
    _selected(panel, body, scenery, other)

    panel.on_collect_type_changed('ammo')
    assert body.properties['sprite_path'] == 'assets/sprites/ammo.png'
    assert other.properties['sprite_path'] == 'assets/sprites/ammo.png'
    assert other.properties['collect_type'] == 'ammo'
    assert scenery.properties == before

    panel.on_collect_type_changed('key')
    panel.on_collect_key_name_changed('blue')
    assert other.properties['collect_key_name'] == 'blue'
    assert other.properties['sprite_path'] == body.properties['sprite_path']
    assert scenery.properties == before
    assert panel._collection_edits == 0


def test_a_plain_edit_still_reaches_a_selected_plain_prop(panel):
    body = prop_physics(pos=[0, 0, 0])
    scenery = Prop(pos=[2, 0, 0], properties={'sprite_path': 'assets/sprites/tree.png'})
    _selected(panel, body, scenery)
    panel.update_object_prop('sprite_path', 'assets/sprites/rock.png')
    assert scenery.properties['sprite_path'] == 'assets/sprites/rock.png'


def test_a_prop_physics_set_to_collide_with_nothing_stops_no_shot():
    """A no-collision Prop made a prop_physics keeps a box to stand in for it
    (to be carried, collected), but a shot or a projectile passes through,
    as it passed through the Prop."""
    from engine.constants import is_solid_world_brush
    from engine.logic_combat import LogicCombat
    from engine.prop_entity import set_physics
    prop = Prop(pos=[0, 0, 0], properties={
        'render_mode': 'model', 'model_path': Prop.DEFAULT_MODEL_PATH,
        'no_collision': True})
    set_physics(prop, True)
    assert type(prop) is prop_physics and prop.properties['no_collision'] is True
    brushes = _collision_brushes_for([prop])
    assert brushes
    for brush in brushes:
        assert brush['_passes_through']
        assert not is_solid_world_brush(brush)
        assert not LogicCombat._blocks_hitscan(brush)

    solid = prop_physics(pos=[0, 0, 0], properties={
        'render_mode': 'model', 'model_path': Prop.DEFAULT_MODEL_PATH})
    for brush in _collision_brushes_for([solid]):
        assert not brush['_passes_through']
        assert is_solid_world_brush(brush) and LogicCombat._blocks_hitscan(brush)
