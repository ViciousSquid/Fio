"""The Surface Inspector edits a curve as one face (``'curve'``): it lists
just that face, and its shift, stretch, rotation, Fit and Natural write the
curve's one material (carried by every plane of its box), measured along
the surface."""
import pytest

from engine import brush_faces
from engine import patch_geometry as pg

pytestmark = pytest.mark.qt


@pytest.fixture
def inspected(main_window):
    host = main_window
    host.placement_position = lambda: [0.0, 64.0, 0.0]
    curve = host.create_curve('bevel')
    host.show_surface_inspector(curve, pg.FACE_KEY, raise_window=False)
    return host, host.surface_inspector, curve


def _material(curve):
    return brush_faces.face_material(curve, pg.FACE_KEY)


def test_a_curve_is_one_face(inspected):
    _host, inspector, _curve = inspected
    keys = [inspector.face_combo.itemData(i) for i in range(inspector.face_combo.count())]
    assert keys == [pg.FACE_KEY]


def test_shift_stretch_and_rotation_write_the_curves_material(inspected):
    _host, inspector, curve = inspected
    inspector.hshift.setValue(0.25)
    inspector.vstretch.setValue(2.0)
    inspector.rotate.setValue(90.0)
    m = _material(curve)
    assert tuple(m.uv_shift)[0] == pytest.approx(0.25)
    assert tuple(m.uv_scale)[1] == pytest.approx(2.0)
    assert m.uv_angle == pytest.approx(90.0)
    # Every plane of its box carries the one material.
    planes = curve['geometry']['planes']
    assert all(p.get('uv_angle') == pytest.approx(90.0) for p in planes)


def test_fit_spans_the_surface(inspected):
    _host, inspector, curve = inspected
    inspector.fit_w.setValue(3.0)
    inspector.fit_h.setValue(1.0)
    inspector._apply_fit()
    m = _material(curve)
    assert tuple(m.uv_scale) == pytest.approx((3.0, 1.0))
    assert not m.natural


def test_natural_follows_the_length_along_the_surface(inspected):
    _host, inspector, curve = inspected
    inspector.natural_btn.setChecked(True)
    inspector._toggle_natural()
    assert _material(curve).natural


def test_an_inspector_edit_is_one_undo_step(inspected):
    host, inspector, curve = inspected
    before = tuple(_material(curve).uv_shift)
    inspector.hshift.setValue(0.5)
    inspector._close_undo_burst()
    host.undo()
    curve = next(b for b in host.state.brushes if pg.is_curve(b))
    assert tuple(_material(curve).uv_shift) == pytest.approx(before)
