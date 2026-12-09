"""The Curves panel's sections, top to bottom."""

import pytest

pytest.importorskip("PyQt5", reason="the Curves panel is editor-tier")

from PyQt5.QtWidgets import QGroupBox  # noqa: E402

pytestmark = pytest.mark.qt


def test_operations_sits_under_type_and_above_control_points(main_window):
    panel = main_window.open_curves_panel()
    try:
        boxes = [box.title() for box in panel.findChildren(QGroupBox)]
        assert boxes.index("Type") < boxes.index("Operations") < boxes.index("Control Points")
        # Nothing shown between them: Bend appears only while bending.
        layout = panel.ops_box.parentWidget().layout()
        order = [layout.itemAt(i).widget() for i in range(layout.count())]
        shown = [w.title() for w in order
                 if isinstance(w, QGroupBox) and not w.isHidden()]
        assert shown[:3] == ["Type", "Operations", "Control Points"]
    finally:
        main_window.close_curves_panel()
