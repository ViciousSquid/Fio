"""Write ``fio-rs/diff/fixtures/sky_cycle/*.json``: Python's sky cycle
(``engine.sky_cycle``) as Play steps it, for ``fio-sim``'s port.

* ``runtime.json``: ``SkyCycleRuntime`` started on a map's things (read as
  the editor reads them, ``Thing.from_dict``) and updated one 1/60 s tick at
  a time, sampled: the clock, the published ``Frame`` and every light the
  cycle drives. ``conference_room`` (the shipped map with a cycle) and
  ``synthetic`` (a small map built here: three keyframes, hex and list
  colours, per-keyframe seconds, an unmatched light, a second PlayerStart
  whose ``hd_*`` value the primary lacks), with a preview (``speed``,
  ``seek_stage``) part way through.
* ``maths.json``: ``parse`` / ``position`` / ``stage_of`` /
  ``clock_at_stage`` / ``blend_hd`` / ``blend_classic`` / ``problems`` and
  ``fnmatch.fnmatchcase`` on chosen inputs.

    python3 -I fio-rs/diff/python/emit_sky_cycle_fixtures.py
"""
import fnmatch
import json
import os
import sys

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), '..', '..', '..'))
sys.path.insert(0, ROOT)

from editor.things import Thing  # noqa: E402
from engine import player_starts  # noqa: E402
from engine import sky_cycle as sc  # noqa: E402

OUT = os.path.join(ROOT, 'fio-rs', 'diff', 'fixtures', 'sky_cycle')
TICK = 1.0 / 60.0

SYNTHETIC_CYCLE = {
    "stage_seconds": 3,
    "ease": "smooth",
    "keyframes": [
        {"name": "Day", "sky_image": "assets/backgrounds/city_day_panorama.webp",
         "hd": {"hd_exposure": 0.25, "hd_tint": "#f0f8ff", "hd_sky": "panorama",
                "hd_saturation": "1.2", "not_hd": 1},
         "lights": [{"match": "Sun_*", "colour": [200, 220, 255], "intensity": 1.0},
                    {"match": "Lamp?", "intensity": 0.5},
                    {"name": "[!S]*", "color": "#102030"}]},
        {"name": "", "seconds": 1.5,
         "hd": {"hd_exposure": -1.0, "hd_tint": [255, 155, 55], "hd_sun": True},
         "classic": {"tint": [255, 186, 110], "strength": 0.5},
         "lights": [{"match": "Sun_*", "colour": [255, 120, 80], "intensity": 0.5}]},
        {"name": "Night", "sky_image": " assets/backgrounds/city_evening_panorama.webp ",
         "hd": {"hd_exposure": -2.0, "hd_sky": "none", "hd_contrast": 9},
         "classic": {"tint": "#4060c0"},
         "lights": [{"match": "Sun_*", "intensity": 0.0},
                    {"match": "Lamp[0-9]", "colour": [255, 200, 150], "intensity": 2.0}]},
    ],
}


def synthetic_map():
    def thing(kind, name, pos, **props):
        props.update({"name": name, "type": kind, "id": name.lower()})
        return {"type": kind, "pos": list(pos), "properties": props, "io_connections": []}
    return {
        "version": 5, "mass_unit": "kg",
        "brushes": [{"name": "floor", "pos": [0.0, -16.0, 0.0], "size": [1024.0, 32.0, 1024.0]}],
        "things": [
            thing("playerstart", "Second", (64, 40, 0), primary=False, hd_vignette=0.5,
                  creation_index=1),
            thing("light_volume", "Sun_1", (0, 100, 0), colour=[236, 243, 255], intensity=1.0),
            thing("playerstart", "Start", (0, 40, 0), primary=True, creation_index=0,
                  sky_image="assets/backgrounds/cloudy-sky-panorama.webp",
                  hd_bloom=0.3, sky_cycle=SYNTHETIC_CYCLE),
            thing("light", "Lamp1", (0, 100, 100), colour=[255, 236, 214], intensity=0.4),
            thing("light", "Other", (0, 100, 200), colour=[1, 2, 3], intensity="0.7"),
            thing("light", "Unmatched", (0, 100, 300), intensity=2.0),
        ],
    }


def frame_dict(frame):
    if frame is None:
        return None
    return {
        "sky": frame.sky, "next_sky": frame.next_sky, "blend": frame.blend,
        "preload": list(frame.preload), "exposure_sky": frame.exposure_sky,
        "hd_sky": None if frame.hd_sky is None else {
            k: (list(v) if isinstance(v, tuple) else v) for k, v in frame.hd_sky.items()},
        "stage": frame.stage, "clock": frame.clock, "label": frame.label,
        "classic_tint": None if frame.classic_tint is None else list(frame.classic_tint),
    }


def run(doc, ticks, every, preview=None):
    things = [Thing.from_dict(r) for r in doc["things"]]
    things = [t for t in things if t is not None]
    starts = [t for t in things if t.properties.get("type") == "playerstart"]
    primary = starts[player_starts.pick_start([t.properties for t in starts])]
    runtime = sc.SkyCycleRuntime()
    assert runtime.start(things=things, primary_properties=primary.properties,
                         other_properties=[s.properties for s in starts if s is not primary])
    driven = [t for t, _n, _c, _i in runtime._lights]

    def sample(tick):
        return {"tick": tick, "clock": runtime.clock, "frame": frame_dict(runtime.frame),
                "lights": [[t.properties.get("name"), t.properties.get("colour"),
                            t.properties.get("intensity")] for t in driven]}
    samples = [sample(0)]
    for tick in range(1, ticks + 1):
        if preview is not None and tick == preview["tick"]:
            runtime.speed = preview["speed"]
            runtime.seek_stage(preview["stage"])
        runtime.update(TICK)
        if tick % every == 0 or tick == ticks:
            samples.append(sample(tick))
    return {"driven": [t.properties.get("name") for t in driven], "samples": samples,
            "status": runtime.status(), "snapshot": runtime.snapshot()}


def maths():
    cycle_value = SYNTHETIC_CYCLE
    looping = dict(SYNTHETIC_CYCLE, loop=True, ease="LINEAR ")
    out = {"cycles": {}}
    for name, value in (("hold", cycle_value), ("loop", looping)):
        cycle = sc.parse(value)
        clocks = [0.0, 0.1, 1.0, 2.9999, 3.0, 3.75, 4.5, 6.0, 7.4, 7.5, 9.0, 100.0, 1234.567]
        stages = [0.0, 0.25, 1.0, 1.5, 2.0, 2.75, 3.0, 7.3]
        out["cycles"][name] = {
            "value": value,
            "duration": sc.duration(cycle),
            "transitions": sc.transitions(cycle),
            "position": [[c] + list(sc.position(cycle, c)) for c in clocks],
            "stage_of": [[c, sc.stage_of(cycle, c)] for c in clocks],
            "clock_at_stage": [[s, sc.clock_at_stage(cycle, s)] for s in stages],
            "skies": sc.keyframe_skies(cycle, "map.webp"),
            "classic": [list(k.classic) if k.classic else None for k in cycle.keyframes],
            "blend_hd": [[a, b, t, sc.blend_hd(cycle, a, b, t, {"hd_tint": [10, 20, 30],
                                                                 "hd_vignette": "0.4"})]
                         for a, b, t in ((0, 1, 0.0), (0, 1, 0.3), (0, 1, 0.5), (1, 2, 0.75),
                                         (2, 0, 0.123))],
            "blend_classic": [[a, b, t, sc.blend_classic(cycle, a, b, t)]
                              for a, b, t in ((0, 0, 0.0), (0, 1, 0.5), (1, 2, 0.3), (2, 0, 1.0))],
        }
    bad = [
        {"ease": "fast", "keyframes": [3, {"hd": {"exposure": 1, "hd_bloom": 2}}]},
        {"keyframes": [{"hd": ["hd_ao", "x"], "classic": {"tint": "red"},
                        "lights": [{"match": "A"}, {"colour": [1, 2, 3]}, "s",
                                   {"name": "B", "color": "#ffffff"}]},
                       {"classic": None, "lights": {"k": 1}, "hd": "ab"}],
         "ease": "smooth"},
        {"keyframes": [{"classic": {"tint": [1, 2], "strength": 2}}], "ease": None},
        {"keyframes": []}, [], "text", {"keyframes": [{}], "ease": "Linear"},
    ]
    out["problems"] = [[v, sc.problems(v)] for v in bad]
    out["problems_text"] = [[t, sc.problems(t)] for t in ("{", "[1, 2]", '"x"', "{} {}")]
    unreadable = [None, "", "  ", "{not json", {"keyframes": []}, [],
                  {"enabled": "off", "keyframes": [{}]}, {"keyframes": [1, "x"]},
                  {"enabled": None, "keyframes": [{}], "stage_seconds": "0.1"}]
    out["parse_none"] = [[v, sc.parse(v) is None] for v in unreadable]
    patterns = ["*", "Sun_*", "Lamp?", "Lamp[0-9]", "[!S]*", "[!]]x", "[]]x", "[a-]x", "[z-a]x",
                "[!-a]x", "a[b-d-f]", "[", "a[", "a*b*c", "*.*", "[^a]", "Rooms/Conf_*_0",
                "[*]", "[?]x", "\\x", "[\\]x"]
    names = ["", "Sun_1", "sun_1", "Lamp", "Lamp1", "LampX", "Lamp12", "]x", "-x", "ax", "zx",
             "bx", "ab", "ad", "ae", "af", "a-", "[", "a[", "aXbYc", "abc", "acb", "x.y", "^",
             "a", "Rooms/Conf_Fill_0", "*", "?x", "\\x", "S", "Other"]
    out["fnmatch"] = [[p, "".join("1" if fnmatch.fnmatchcase(n, p) else "0" for n in names)]
                      for p in patterns]
    out["fnmatch_names"] = names
    return out


def main():
    os.makedirs(OUT, exist_ok=True)
    with open(os.path.join(ROOT, "maps", "conference_room.json")) as f:
        conference = json.load(f)
    runtime = {
        "conference_room": run(conference, ticks=3900, every=13),
        "synthetic": dict(run(synthetic_map(), ticks=900, every=7,
                              preview={"tick": 400, "speed": 3.0, "stage": 1.25}),
                          map=synthetic_map()),
    }
    with open(os.path.join(OUT, "runtime.json"), "w") as f:
        json.dump(runtime, f)
        f.write("\n")
    with open(os.path.join(OUT, "maths.json"), "w") as f:
        json.dump(maths(), f)
        f.write("\n")


if __name__ == "__main__":
    main()
