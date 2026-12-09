"""tools/make_gravity_test_map.py: its buttons can be pressed again and again,
and the room has a way back from ZERO-G."""
import json
import subprocess
import sys
from pathlib import Path

import pytest

pytest.importorskip("PyQt5")

pytestmark = pytest.mark.qt

ROOT = Path(__file__).resolve().parents[2]


@pytest.fixture(scope="module")
def buttons(tmp_path_factory):
    out = tmp_path_factory.mktemp("gravity_map") / "gravity_test.json"
    subprocess.run([sys.executable, str(ROOT / "tools" / "make_gravity_test_map.py"), str(out)],
                   check=True, cwd=str(ROOT), capture_output=True, timeout=300)
    data = json.loads(out.read_text(encoding="utf-8"))
    found = {b["name"]: b for b in data["brushes"]
             if b.get("is_trigger") and b.get("io_connections")}
    assert found
    return found


def test_every_button_can_be_pressed_again(buttons):
    for name, trig in buttons.items():
        assert str(trig.get("trigger_type", "multiple")).lower() != "once", name


def test_direction_buttons_restore_the_strength_after_zero_g(buttons):
    inputs = {name: {(c["input"], str(c["parameter"])) for c in trig["io_connections"]}
              for name, trig in buttons.items()}
    assert ("SetStrength", "0") in inputs["Console_ZeroG"]
    for name, sent in inputs.items():
        if any(inp == "SetGravity" for inp, _param in sent):
            assert ("SetStrength", "1") in sent, name
