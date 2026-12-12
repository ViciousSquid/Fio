"""A brush made prop_physics (engine/physics/brush_body.py): its settings, a
mass that scales with its size, and what Soma is handed for it."""
import pytest

from engine.physics import brush_body
from tests.helpers.worlds import angled_brush, box_brush


def _crate(size=(64.0, 64.0, 64.0)):
    brush = box_brush('crate', (0.0, 32.0, 0.0), size)
    brush_body.make(brush)
    return brush


def test_make_and_unmake_leave_a_plain_brush_as_it_was():
    brush = box_brush('crate', (0.0, 32.0, 0.0))
    plain = dict(brush)
    brush_body.make(brush)
    assert brush_body.is_physics_brush(brush)
    assert all(brush[k] == v for k, v in brush_body.DEFAULTS.items())
    brush_body.unmake(brush)
    assert brush == plain


def test_make_keeps_settings_already_set():
    brush = box_brush('crate', (0.0, 32.0, 0.0), physics_density=3.0)
    brush_body.make(brush)
    assert brush['physics_density'] == 3.0


def test_a_64_unit_cube_of_density_one_weighs_20_kg():
    assert brush_body.mass(_crate()) == pytest.approx(20.0)
    assert brush_body.UNIT_MASS == 20.0


def test_setting_80_kg_on_the_standard_cube_makes_it_four_times_as_dense():
    brush = _crate()
    brush_body.set_mass(brush, 80.0)
    assert brush['physics_density'] == pytest.approx(4.0)
    assert brush_body.mass(brush) == pytest.approx(80.0)


def test_mass_scales_with_the_brushs_size():
    small, big = _crate((32.0, 32.0, 32.0)), _crate((128.0, 64.0, 64.0))
    assert brush_body.mass(small) == pytest.approx(20.0 / 8.0)
    assert brush_body.mass(big) == pytest.approx(40.0)


def test_a_mass_set_by_hand_goes_on_scaling_with_the_brush():
    brush = _crate()
    brush_body.set_mass(brush, 100.0)
    assert brush_body.mass(brush) == pytest.approx(100.0)
    brush['size'] = [128.0, 64.0, 64.0]                 # made twice as long
    assert brush_body.mass(brush) == pytest.approx(200.0)


def test_a_clipped_brush_weighs_what_is_left_of_it():
    clipped = angled_brush('wedge', (0.0, 32.0, 0.0), (64.0, 64.0, 64.0),
                           clip_normal=(1.0, 1.0, 0.0), clip_offset=32.0 / 2 ** 0.5)
    # The plane runs through the cube's centre: half of it is left.
    brush_body.make(clipped)
    assert brush_body.volume(clipped) == pytest.approx(64.0 ** 3 / 2.0, rel=1e-3)
    assert brush_body.mass(clipped) == pytest.approx(10.0, rel=1e-3)


def test_even_a_tiny_brush_has_some_mass():
    assert brush_body.mass(_crate((1.0, 1.0, 1.0))) == brush_body.MIN_MASS == 0.2


@pytest.mark.parametrize('collision, shape', [('mesh', 'mesh'), ('aabb', 'aabb'),
                                              ('AABB', 'aabb'), ('nonsense', 'mesh')])
def test_the_body_takes_the_brushs_settings(collision, shape):
    brush = _crate()
    brush.update(physics_collision=collision, physics_solid=False, physics_friction=0.2,
                 physics_gravity=False)
    props = brush_body.body_properties(brush)
    assert props['type'] == 'prop_physics' and props['physics_enabled']
    assert props['collision_shape'] == shape
    assert props['no_collision'] and not props['gravity']
    assert props['friction'] == pytest.approx(0.2)
    assert props['mass'] == pytest.approx(20.0)


def test_prepare_and_release_put_and_take_the_play_keys():
    brush = _crate()
    brush_body.prepare(brush)
    entity = brush['_physics_entity']
    assert brush['_physics_body'] and entity.brush is brush
    assert entity.pos == pytest.approx([0.0, 32.0, 0.0])
    assert '_body_geometry' not in brush                 # a box: its box
    brush_body.release(brush)
    assert not any(k in brush for k in brush_body.PLAY_KEYS)


def test_a_clipped_mesh_brush_keeps_its_faces_and_aabb_drops_them():
    from engine.brush_geometry import build_collision_mesh
    for collision, kept in (('mesh', True), ('aabb', False)):
        wedge = angled_brush('wedge', (0.0, 32.0, 0.0), (64.0, 64.0, 64.0))
        brush_body.make(wedge)
        wedge['physics_collision'] = collision
        assert build_collision_mesh(wedge)    # play start's bake
        brush_body.prepare(wedge)
        assert ('_body_geometry' in wedge) is kept
        assert ('_mesh_triangles' in wedge) is kept
