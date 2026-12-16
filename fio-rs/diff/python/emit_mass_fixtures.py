"""Emit the mass-editing fixtures: `engine.prop_entity.convert_prop` (the
editor's Convert To > Prop Physics / Prop) on Props of each kind, there and
back, and `scaled_mass` over a spread of masses and scales.

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \
        python fio-rs/diff/python/emit_mass_fixtures.py

Writes `fio-rs/diff/fixtures/mass/mass.json`: per case the properties
before and after (insertion order kept) and whether it changed. Read by
`fio-rs/crates/fio-entities/tests/mass_fixtures.rs`.
"""
import os, sys, json
HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
os.chdir(REPO); sys.path.insert(0, REPO)
from engine.prop_entity import Prop, convert_prop, scaled_mass

CASES = [
    {"model_path": "assets/models/Oil_Drum.obj", "render_mode": "model", "scale": [2.0, 1.0, 1.0], "name": "A"},
    {"model_path": "assets/models/ball.obj", "render_mode": "model", "scale": 0.5, "name": "B"},
    {"render_mode": "billboard", "sprite_path": "assets/sprites/pickup.png", "scale": [1.5, 1.5, 1.5], "name": "C"},
    {"model_path": "assets/models/prop_book.obj", "render_mode": "model", "scale": [1, 1, 1], "name": "D"},
    {"model_path": "assets/models/Oil_Drum_Grey.obj", "render_mode": "model", "scale": [0.75, 1.25, 0.75],
     "name": "E", "lock": False},
    {"model_path": "assets/models/ball_numbers.obj", "render_mode": "model", "scale": "bad", "name": "F"},
]
MASSES = [
    (20.0, [1, 1, 1], [2, 2, 2]), (20.0, [1, 1, 1], [1.1, 1.3, 0.7]), (7.77777, [3, 1, 1], [1, 1, 1]),
    (20.0, None, [2, 2, 2]), ("12.5", 2, 3), (0.3, [1, 1, 1], [0.1, 0.1, 0.1]),
    (1.00005, [1, 1, 1], [1, 1, 1.0000000001]), (3.3333333, [1, 1, 1], [2.5, 1, 1]),
    (20.0, [1, 1, 1], [-2, 1, 1]), (20.0, [1, 1, 1], [0, 1, 1]), ("heavy", [1, 1, 1], [2, 2, 2]),
    (5, 1.5, [1.5, 1.5, 1.5]), (12.34565, [1, 1, 1], [1, 1, 1.0000001]), (0.00015, [1, 1, 1], [10, 10, 10]),
]


def main():
    out = []
    for case in CASES:
        prop = Prop(pos=[0, 0, 0], properties=dict(case))
        for physics in (True, True, False, False):
            before = json.loads(json.dumps(prop.properties))
            changed = convert_prop(prop, physics)
            out.append({"physics": physics, "before": before,
                        "after": json.loads(json.dumps(prop.properties)), "changed": changed})
    masses = [{"mass": m, "old": o, "new": n, "out": scaled_mass(m, o, n)} for m, o, n in MASSES]
    os.makedirs('fio-rs/diff/fixtures/mass', exist_ok=True)
    with open('fio-rs/diff/fixtures/mass/mass.json', 'w') as f:
        json.dump({"convert": out, "scaled_mass": masses}, f, indent=1)
    print(len(out), 'conversions', len(masses), 'masses')


main()
sys.stdout.flush()
os._exit(0)
