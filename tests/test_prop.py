"""Core ``Prop`` entity contract."""
import pytest

pytest.importorskip('PyQt5')

pytestmark = pytest.mark.qt
from editor.things import Thing, Prop


def test_prop_has_serializable_collision_and_no_physics_defaults():
    prop = Prop(pos=[1, 2, 3])
    assert prop.properties['type'] == 'prop'
    # Scenery: never carryable, and solid as its model's shape by default.
    assert 'carry_enabled' not in prop.properties
    # A bare Prop has no model_path, so its representation follows the one
    # asset it does have. See test_a_bare_prop_is_drawable.
    assert prop.properties['render_mode'] == 'billboard'
    assert 'physics_enabled' not in prop.properties
    assert prop.properties['no_collision'] is False
    assert prop.properties['collision_shape'] == 'mesh'
    for key in ('carry_offset', 'drop_angular_velocity', 'mass'):
        assert key not in prop.properties, key

    restored = Thing.from_dict(prop.to_dict())
    assert type(restored) is Prop
    assert restored.pos == [1, 2, 3]
    assert restored.properties['collision_shape'] == 'mesh'
    assert 'mass' not in restored.properties

    # A prop_physics has them all, and keeps them through a save.
    from engine.prop_entity import prop_physics
    body = Thing.from_dict(prop_physics(pos=[1, 2, 3]).to_dict())
    assert type(body) is prop_physics
    assert body.properties['carry_offset'] == [0.0, -6.0, 0.0]
    assert body.properties['drop_angular_velocity'] == [0.0, 0.0, 0.0]
    assert body.properties['mass'] == 20.0                # kg: the standard body


def test_prop_can_be_a_billboard_without_a_model():
    prop = Prop(properties={
        'render_mode': 'billboard',
        'sprite_path': 'assets/sprites/health.png',
        'sprite_size': [48, 64],
    })
    assert prop.properties['render_mode'] == 'billboard'
    assert prop.properties['model_path'] == ''
    assert prop.get_sprite_path() == 'assets/sprites/health.png'


# ---------------------------------------------------------------------------
# render_mode is authoritative, and its default has to be one that can draw.
#
# PROP_DEFAULTS ships a sprite_path but no model_path. A fixed default of
# 'model' therefore produced a prop classified as a model with no model to
# draw: it reached neither the model list nor the sprite list and was rendered
# by nothing at all -- which is exactly what the editor's "add Prop" action
# created. The default follows the authored assets instead; a record that
# states a render_mode is never second-guessed.
# ---------------------------------------------------------------------------

def _drawn_as(prop):
    import numpy as np
    from engine.entity_table import EntityTable, classify_slots

    table = EntityTable()
    hidden = table.begin_frame([prop], epoch=1)
    models, sprites = classify_slots(
        table, np.asarray([0], dtype=np.int32), hidden,
        is_play=True, show_sprites=False,
    )
    return {'model' if len(models) else None, 'sprite' if len(sprites) else None} - {None}


def test_a_bare_prop_is_drawable():
    """What the editor's right-click "Prop" action produces."""
    prop = Prop(pos=[0, 0, 0])
    assert prop.properties['render_mode'] == 'billboard'
    assert _drawn_as(prop) == {'sprite'}, (
        "a freshly placed Prop is rendered by nothing")


def test_a_prop_with_a_model_defaults_to_model_mode():
    prop = Prop(pos=[0, 0, 0],
                properties={'model_path': 'plugins/tidy/assets/book.obj'})
    assert prop.properties['render_mode'] == 'model'
    assert _drawn_as(prop) == {'model'}


def test_an_authored_render_mode_is_never_second_guessed():
    explicit_model = Prop(pos=[0, 0, 0],
                          properties={'sprite_path': 'a.png',
                                      'render_mode': 'model'})
    assert explicit_model.properties['render_mode'] == 'model'

    explicit_billboard = Prop(pos=[0, 0, 0],
                              properties={'model_path': 'm.obj',
                                          'render_mode': 'billboard'})
    assert explicit_billboard.properties['render_mode'] == 'billboard'
    assert _drawn_as(explicit_billboard) == {'sprite'}


def test_the_implied_mode_survives_a_round_trip():
    prop = Prop(pos=[0, 0, 0])
    restored = Thing.from_dict(prop.to_dict())
    assert restored.properties['render_mode'] == 'billboard'
    assert _drawn_as(restored) == {'sprite'}


def test_the_defaults_table_is_internally_coherent():
    """PROP_DEFAULTS alone must describe a drawable prop.

    The table used to ship a sprite_path with render_mode='model' and no
    model_path, so a prop built from the defaults was explicitly told to draw
    a mesh it did not have. Nothing downstream should have to correct the
    defaults for them to make sense.
    """
    from engine.prop_entity import PROP_DEFAULTS

    assert PROP_DEFAULTS['render_mode'] == 'billboard'
    assert PROP_DEFAULTS['sprite_path'], "billboard mode with no sprite to draw"
    assert 'model_path' not in PROP_DEFAULTS, (
        "the table claims a model; then 'model' would be the coherent default")


def test_both_assets_present_resolves_to_model():
    """The one 2.5 rule for the ambiguous case.

    sprite_path is always populated from PROP_DEFAULTS, so treating its
    presence as a tie would make every model-bearing prop a billboard.
    """
    prop = Prop(pos=[0, 0, 0],
                properties={'model_path': 'm.obj', 'sprite_path': 's.png'})
    assert prop.properties['render_mode'] == 'model'
    assert _drawn_as(prop) == {'model'}


def test_neither_asset_present_invents_nothing():
    """An author who clears the sprite and supplies no mesh gets the default."""
    from engine.prop_entity import PROP_DEFAULTS

    prop = Prop(pos=[0, 0, 0], properties={'sprite_path': ''})
    assert prop.properties['render_mode'] == PROP_DEFAULTS['render_mode']


def test_a_new_prop_is_solid_scenery_with_mesh_collision():
    """A plain Prop is scenery: never carryable or collectible, and it
    collides as its model's actual shape unless told otherwise."""
    prop = Prop()
    assert 'carry_enabled' not in prop.properties
    assert 'collect_enabled' not in prop.properties
    assert prop.properties['no_collision'] is False
    assert prop.properties['collision_shape'] == 'mesh'


@pytest.mark.parametrize("path", ['assets/models/Oil_Drum.obj',
                                  'assets/models/catwalk_corner_right_160.obj',
                                  'models/anything_else.obj'])
def test_a_placed_model_is_solid_scenery(path):
    """A model from the Asset Browser: Solid on, Physics off, Gravity off,
    not carryable -- it stays where it is put and blocks the player."""
    props = Prop.for_model(path).properties
    assert props['no_collision'] is False
    for key in ('physics_enabled', 'gravity', 'carry_enabled', 'mass'):
        assert key not in props, key


def test_a_ball_from_the_asset_browser_is_a_plain_prop():
    """A model added from the Asset Browser is always a Prop, never a
    prop_physics -- the Ball too: it brings its look, not its physics."""
    from engine.prop_entity import BALL_MODEL_PATH
    prop = Prop.for_model(BALL_MODEL_PATH)
    assert type(prop) is Prop
    assert 'physics_enabled' not in prop.properties
    assert 'carry_enabled' not in prop.properties
    assert prop.properties['no_collision'] is False


def test_a_prop_physics_ball_still_falls_and_rolls():
    """As a prop_physics the Ball brings its own settings, with gravity."""
    from engine.prop_entity import BALL_MODEL_PATH, prop_physics
    body = prop_physics.for_model(BALL_MODEL_PATH)
    props = body.properties
    assert type(body) is prop_physics
    assert props['physics_enabled'] is True and props['gravity'] is True
    assert props['no_collision'] is False and props['rolls'] is True
