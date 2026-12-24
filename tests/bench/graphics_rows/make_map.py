"""Writes a map in which every row of Settings > Advanced has something to
switch: python3 make_map.py OUT.json"""
import json
import sys

ident = iter(range(1, 1000))


def box(pos, size, texture="default.png", **more):
    faces = dict.fromkeys(("north", "south", "east", "west", "top", "down"), texture)
    faces.update(more.pop("faces", {}))
    return {"pos": pos, "size": size, "operation": "add", "textures": faces, "id": f"b{next(ident)}", **more}


def thing(kind, pos, **props):
    name = f"{kind}_{next(ident)}"
    return {"type": kind, "pos": pos, "io_connections": [],
            "properties": {"type": kind, "name": name, "id": name, "io_enabled": True, "hidden": False, **props}}


def lamp(pos, **props):
    return thing("light", pos, colour=[255, 230, 200], intensity=1.2, radius=700, state="on", **props)


brushes = [
    box([0, -8, 0], [2400, 16, 2400], "ceiling_tile.png"),
    box([-500, 100, -500], [60, 200, 60]),
    box([-250, 60, -300], [100, 120, 100]),
    # A mirror, facing the eye.
    box([-700, 150, -700], [400, 300, 20], faces=dict.fromkeys(("north", "south"), "tools/mirror.jpg")),
    # Two waters, one of high quality with its light, and a fog.
    box([350, 20, -200], [400, 40, 400], shader="Water", water_opacity=0.6, water_reflectivity=0.6,
        water_tint=[0.0, 0.4, 0.6], water_wave_enabled=True, water_wave_height=2.0, water_distortion=0.5,
        water_refraction=1.333, water_high_quality=True, water_caustics="top", caustic_strength=1.0,
        caustic_reach=400.0),
    box([-100, 100, -800], [500, 200, 300], shader="Fog", is_fog=True, fog_density=2.0,
        fog_color=[0.5, 0.6, 0.7], fog_volumetric=True, fog_style="volumetric"),
]
things = [
    thing("playerstart", [0, 60, 500], angle=90, primary=True, hd_sky="procedural", hd_clouds=True, hd_sun=True, hd_bloom=0.2, hd_sun_intensity=1.2,
          hd_exposure=-1.0,
          hd_sun_azimuth=200, hd_sun_elevation=25, hd_grain=0.05,
          sky_image="assets/backgrounds/cloudy-sky-panorama.webp"),
    lamp([-300, 220, -100], casts_shadows=True),
    lamp([200, 250, 100], casts_shadows=True, shadow_map_size=2048),
    lamp([0, 200, -400], cookie_enabled=True, cookie_texture="Spot.jpg"),
    thing("reflectionprobe", [300, 120, -100], radius=600),
    thing("effect", [100, 60, -100], effect_type="FIRE", fire_texture="assets/textures/effects/fire01.gif",
          width=80, height=140, intensity=1.0, colour=[255, 110, 25], light_enabled=True, light_radius=200,
          light_intensity=2.0, light_colour=[255, 165, 70], effect_seed=5, emitter="SPARKS", emitter_rate=1.0,
          emitter_scale=1.0),
    thing("effect", [-120, 30, 50], effect_type="PARTICLES", intensity=1.0, effect_seed=9, emitter="SMOKE",
          emitter_rate=1.0, emitter_scale=1.0, light_enabled=False),
    thing("decal", [60, 0, 250], texture="wet_puddle_01.png", width=250.0, height=250.0, depth=48.0, yaw=0.0,
          pitch=-90.0, roll=0.0, opacity=1.0),
    thing("decal", [-150, 0, 200], texture="grime_01.png", width=200.0, height=200.0, depth=48.0, yaw=0.0,
          pitch=-90.0, roll=0.0, opacity=1.0),
]
json.dump({"version": 5, "mass_unit": "kg", "brushes": brushes, "things": things}, open(sys.argv[1], "w"), indent=1)
