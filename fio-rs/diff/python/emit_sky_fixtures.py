"""Emit the sky fixtures: what the Advanced renderer measures of each shipped
panorama (``EnvironmentMixin._sky_measure``: the picture scaled to 64 x 32 by
Pillow, then ``hd_graphics.panorama_irradiance``), with the scaled pixels
and a digest of the decoded picture, for fio-diff's ``sky`` test.

Run from the repository root:

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen python3 fio-rs/diff/python/emit_sky_fixtures.py
"""
import base64
import glob
import hashlib
import json
import os
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))))
sys.path.insert(0, ROOT)
os.chdir(ROOT)

import numpy as np  # noqa: E402
from PIL import Image  # noqa: E402

from engine import hd_graphics  # noqa: E402


def main():
    out = []
    for path in sorted(glob.glob("assets/backgrounds/*")):
        with Image.open(path) as image:
            rgba = image.convert("RGBA")
        rgba.load()
        small = rgba.convert("RGB").resize((64, 32))
        light = hd_graphics.panorama_irradiance(np.asarray(small))
        out.append({
            "path": path.replace("\\", "/"),
            "size": list(rgba.size),
            "rgba_sha256": hashlib.sha256(rgba.tobytes()).hexdigest(),
            "small_rgb": base64.b64encode(small.tobytes()).decode("ascii"),
            "light": [[float(c).hex() for c in colour] for colour in light],
        })
    dest = os.path.join(ROOT, "fio-rs", "diff", "fixtures", "sky", "panoramas.json")
    with open(dest, "w") as f:
        json.dump(out, f, indent=1)
        f.write("\n")
    print(f"wrote {len(out)} panoramas to {dest}")


if __name__ == "__main__":
    main()
