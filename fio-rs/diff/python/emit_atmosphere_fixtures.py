"""Fixtures for fio-app's atmosphere.rs: the light of procedural skies as the
Advanced renderer measures it (`environment._env_measure_procedural`). Run
from the repository's root:

    python3 fio-rs/diff/python/emit_atmosphere_fixtures.py
"""
import json
import os
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))))
sys.path.insert(0, ROOT)
os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
from engine import hd_graphics  # noqa: E402
from engine.renderer.hd_high.environment import Environment, EnvironmentMixin  # noqa: E402


class Holder(EnvironmentMixin):
    def __init__(self):
        self.environment = Environment()


CASES = [
    {},
    {"hd_sun_elevation": 3.0, "hd_turbidity": 10.0},
    {"hd_sun_elevation": 89.0, "hd_cloud_cover": 0.0},
    {"hd_cloud_cover": 1.0, "hd_cloud_softness": 0.01},
    {"hd_sun": False},
    {"hd_rayleigh": 4.0, "hd_mie": 0.1, "hd_mie_g": 0.95, "hd_sun_azimuth": 20.0},
    {"hd_rayleigh": 0.0, "hd_mie": 0.0, "hd_sun_elevation": 20.0},
    {"hd_ground_color": [0.9, 0.1, 0.4], "hd_sun_intensity": 9.0, "hd_sun_color": [1.0, 0.5, 0.2]},
]
out = []
for props in CASES:
    props = dict(props, hd_sky="procedural")
    h = Holder()
    hd_graphics.apply(h.environment, hd_graphics.sky_settings(props, ""))
    h._env_sun_dir = h.environment.sun_direction()
    h._env_sun_rgb = h.environment.sun_radiance()
    h._env_measure_procedural()
    out.append({"props": props, "light": [list(c) for c in h._env_ambient] + [list(h._env_ground)]})
with open(os.path.join(ROOT, "fio-rs", "diff", "fixtures", "sky", "atmosphere.json"), "w") as f:
    json.dump(out, f, indent=1)
    f.write("\n")
print(len(out), out[0]["light"])
