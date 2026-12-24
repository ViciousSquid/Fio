"""What each row of Settings > Advanced costs, counted outside Fio.

    python3 measure.py FIO_BINARY OUT.md [renderer ...]

Fio draws a map with everything in it (make_map.py), once with every row at
Automatic and once for each row with that row off (or at its least). A Vulkan
layer (count_layer.c) counts the render passes and copies of the last picture,
the images alive with their memory, and the graphics pipelines made since the
start. It fails if a feature that is off (LESS) costs anything. (For times: `fio --bench 3 --bench-rows all`, `bench_rows.rs`.)

Needs a C compiler, libvulkan-dev, xvfb and a Vulkan driver (mesa's lavapipe).
"""
import concurrent.futures
import os
import pathlib
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
REPO = HERE.parents[2]
LEAST = [  # key, the value that is off or least, the value counted against
    ("render_scale", "50", "auto"), ("anisotropy", "2", "16"), ("sky_cubemap_size", "128", "auto"),
    ("film_grain", "False", "auto"), ("shadows_enabled", "False", "True"), ("shadow_map_size", "256", "auto"),
    ("shadow_map_limit", "512", "auto"), ("shadow_lamps", "1", "auto"), ("shadow_edges", "0", "auto"),
    ("sun_shadows", "False", "auto"), ("light_cookies", "False", "auto"), ("screen_reflections", "False", "auto"),
    ("reflections", "8", "auto"),
    ("mirrors", "0", "auto"), ("reflection_probes", "False", "auto"), ("ambient_occlusion", "0", "auto"),
    ("bloom", "False", "auto"), ("sun_shafts", "False", "auto"), ("clouds", "False", "auto"), ("cloud_shadows", "False", "auto"),
    ("water_detail", "1", "auto"), ("water_detail", "0", "auto"), ("water_caustics", "False", "auto"),
    ("water_ripples", "False", "auto"), ("vignette", "False", "auto"), ("lens_water", "False", "auto"),
    ("fog_volumes", "2", "auto"), ("fog_volumes", "1", "auto"), ("fog_volumes", "0", "auto"),
    ("heat_haze", "False", "auto"), ("material_maps", "False", "auto"), ("parallax", "0", "auto"),
    ("lodbias", "2", "auto"), ("model_distance", "25", "auto"), ("particles", "0", "auto"),
    ("decals", "False", "auto"),
]
# What each checkbox of "Features" must take away when it is off, in Classic
# and in Advanced: p passes, c copies, m image memory, g pipelines. "-": it is
# work in a pixel, or none in a picture like this one, and nothing may come
# on top.
LESS = {
    "ambient_occlusion": ("", "pmg"), "bloom": ("", "pmg"), "sun_shafts": ("", "pmg"), "sun_shadows": ("", "m"),
    "screen_reflections": ("g", "pmg"), "reflection_probes": ("mg", "mg"), "mirrors": ("pcm", "pcm"),
    "parallax": ("", "-"), "light_cookies": ("m", "m"), "fog_volumes": ("pmg", "pmg"), "heat_haze": ("pcg", "pcg"),
    "clouds": ("mg", "mg"), "water_caustics": ("-", "-"), "water_ripples": ("m", "m"), "lens_water": ("-", "-"),
    "particles": ("g", "g"), "film_grain": ("", "-"), "vignette": ("", "-"),
}
COUNTED = {"p": 0, "c": 1, "m": 3, "g": 4}
ADVANCED_ONLY = {"film_grain", "vignette", "reflections", "sun_shadows", "ambient_occlusion", "bloom", "sun_shafts", "cloud_shadows",
                 "material_maps", "parallax", "lodbias"}


def root(work, name, settings):
    """A project of its own, so that no settings file but its own is read."""
    r = work / name
    r.mkdir()
    for d in ("maps", "assets", "plugins", "cutscenes"):
        (r / d).symlink_to(REPO / d)
    lines = ["[Renderer]"] + [f"{k} = {v}" for k, v in settings.items()]
    (r / "settings.ini").write_text("\n".join(lines) + "\n")
    return r


def run(binary, work, name, settings, renderer, extra):
    r = root(work, name, settings)
    env = dict(os.environ, FIO_NO_AUDIO="1", FIO_ROOT=str(r), XDG_DATA_HOME=str(work / "data"),
               XDG_CACHE_HOME=str(r / "cache"), GFX_COUNTS=str(r / "counts"), VK_LAYER_PATH=str(work),
               VK_INSTANCE_LAYERS="VK_LAYER_FIO_count")
    cmd = ["xvfb-run", "-a", "-s", "-screen 0 1280x800x24", binary, "--map", str(work / "all.json"), "--renderer",
           renderer, *extra]
    out = subprocess.run(cmd, cwd=r, env=env, capture_output=True, text=True, timeout=300)
    if out.returncode:
        raise SystemExit(f"{name}: {out.stderr[-2000:]}")
    return r, out.stdout


def main():
    args = sys.argv[1:]
    binary, target = os.path.abspath(args[0]), args[1]
    renderers = args[2:] or ["Classic", "Advanced"]
    with tempfile.TemporaryDirectory() as tmp:
        work = pathlib.Path(tmp)
        (work / "VkLayer_count.json").write_text(
            '{"file_format_version": "1.1.2", "layer": {"name": "VK_LAYER_FIO_count", "type": "GLOBAL",'
            '"library_path": "./libcount.so", "api_version": "1.3.0", "implementation_version": "1",'
            '"description": "counts"}}')
        subprocess.run(["cc", "-O1", "-shared", "-fPIC", "-o", work / "libcount.so", HERE / "count_layer.c"],
                       check=True)
        subprocess.run([sys.executable, HERE / "make_map.py", work / "all.json"], check=True)
        text, failed = [], []
        for renderer in renderers:
            rows = [r for r in LEAST if renderer == "Advanced" or r[0] not in ADVANCED_ONLY]
            jobs = {("all Automatic", ""): {}}
            for key, least, against in rows:
                if against not in ("auto", "True"):
                    jobs[(key, against)] = {key: against}
                jobs[(key, least)] = {key: least}
            jobs = {f"{renderer}-{k}-{v}".replace(" ", "_"): (k, v, s) for (k, v), s in jobs.items()}
            def count(job):
                name, (k, v, s) = job
                r, _ = run(binary, work, name, s, renderer, ["--frames", "4"])
                return (k, v), (r / "counts").read_text().split()[:5]
            with concurrent.futures.ThreadPoolExecutor(3) as pool:
                got = dict(pool.map(count, jobs.items()))
            base = [float(x) for x in got[("all Automatic", "")]]
            text += [f"### {renderer}", "", "| Setting | passes | copies | images | image MB | pipelines |",
                     "| --- | --- | --- | --- | --- | --- |"]
            for (k, v), c in got.items():
                c = [float(x) for x in c]
                cells = [f"{x:.0f}" + (f" ({x - b:+.0f})" if round(x - b) else "") for x, b in zip(c, base)]
                text.append(f"| {k} {v} | " + " | ".join(cells) + " |")
            text.append("")
            for key, less in LESS.items():
                must = less[renderer == "Advanced"]
                off = [v for k, v in got if k == key]
                if not must:
                    assert not off, key
                    continue
                c = [float(x) for x in got[(key, "0" if "0" in off else "False")]]
                bad = [i for i in COUNTED.values() if c[i] > base[i]]
                bad += [i for k, i in COUNTED.items() if k in must and c[i] >= base[i]]
                if bad:
                    failed.append(f"{renderer} {key} off: {c}, all Automatic: {base}")
        pathlib.Path(target).write_text("\n".join(text))
        print("\n".join(text))
        if failed:
            raise SystemExit("\n".join(["a feature that is off costs:", *failed]))


main()
