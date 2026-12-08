"""Build the Deathmatch plugin's large arena: Fortress.

    python tools/make_deathmatch_arenas.py [fortress]

Writes plugins/deathmatch/Fortress_Arena.json. Original layouts, built
from Fio's own textures and sky panorama.

* **Fortress** (CTF): a walled compound, two two-storey keeps facing each
  other across a long courtyard, wall-walks on the perimeter reached by
  stairs, cover and a raised dais in the middle.

Every map gets Bot Navigation Nodes (``deathmatchnode``) exactly as the
bundled CTF/Deathmatch arenas have them -- ``type``, ``name``, ``id``,
``links`` -- placed on a dense grid over every walkable top and at each end of
every stair flight, and linked as the editor links a placed node
(plugins/deathmatch/authoring.py ``connect_neighbours``, one node at a time).
On top of those come *air* nodes (``air: true``), several layers of them in
the open air: they link to each other and down to the ground nodes wherever a
flying bot's body fits along the line, so flyers can route in 3D from base to
base. Walkers never route through an air node.

The script checks that every node has a neighbour and that the ground graph
and the air graph each connect the two flags, and stops if not.
"""
import json
import math
import sys
import uuid
from pathlib import Path
from types import SimpleNamespace

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))

from editor.editor_state import EditorState  # noqa: E402
from engine.constants import PLAYER_HULL_SIZE  # noqa: E402
from plugins.deathmatch.authoring import connect_neighbours  # noqa: E402
from plugins.deathmatch.entities import DeathmatchNode  # noqa: E402
from plugins.deathmatch.flight import HOVER  # noqa: E402
from plugins.deathmatch.moving_navigation import NavigationWorld  # noqa: E402

OUT = ROOT / "plugins" / "deathmatch"
NAMESPACE = uuid.UUID("5b0e7a61-3f1c-4c8e-9d2a-6a1f0c4e2b77")
HALF_H = PLAYER_HULL_SIZE[1] / 2
STEP_RISE, STEP_RUN = 16.0, 24.0


class Map:
    def __init__(self, title):
        self.title = title
        self.brushes = []
        self.things = []
        self.walk = []          # (x0, x1, z0, z1, top) rectangles to cover with nodes
        self.extra_nodes = []   # explicit ground node markers (stair ends)
        self.air = []           # air node markers

    def uid(self, name):
        return str(uuid.uuid5(NAMESPACE, self.title + "/" + name))

    def box(self, name, pos, size, tex="Dev/512.jpg", top=None, **props):
        textures = {f: tex for f in ("north", "south", "east", "west", "top", "down")}
        if top:
            textures["top"] = top
        brush = dict(name=name, id=self.uid(name), pos=[float(v) for v in pos],
                     size=[float(v) for v in size], textures=textures, is_trigger=False)
        brush.update(props)
        self.brushes.append(brush)
        return brush

    def slab(self, name, x, z, w, d, top, thick=64, tex="sci_fi_metal_panel01.jpg", walk=True,
             inset=64, toptex=None):
        self.box(name, (x, top - thick / 2, z), (w, thick, d), tex, top=toptex)
        if walk:
            self.walk.append((x - w / 2 + inset, x + w / 2 - inset, z - d / 2 + inset, z + d / 2 - inset, top))

    def stairs(self, name, x, z, axis, sign, width, bottom, top, tex="metal"):
        """A flight rising from *bottom* at (x, z) along *axis* ('x'/'z') in
        direction *sign*, to *top*; node markers at both ends."""
        tex = {"metal": "mtlgrate.jpeg"}.get(tex, tex)
        count = int(round((top - bottom) / STEP_RISE))
        for i in range(count):
            step_top = bottom + STEP_RISE * (i + 1)
            along = (i + 0.5) * STEP_RUN
            if axis == "x":
                pos, size = (x + sign * along, step_top - 16, z), (STEP_RUN, 32, width)
            else:
                pos, size = (x, step_top - 16, z + sign * along), (width, 32, STEP_RUN)
            self.box(f"{name}_step{i + 1}", pos, size, tex)
        run = count * STEP_RUN
        if axis == "x":
            self.extra_nodes.append((x - sign * 48, bottom, z))
            self.extra_nodes.append((x + sign * (run + 48), top, z))
        else:
            self.extra_nodes.append((x, bottom, z - sign * 48))
            self.extra_nodes.append((x, top, z + sign * (run + 48)))
        return run

    def thing(self, kind, pos, name, **props):
        properties = dict(type=kind, name=name, id=self.uid(name))
        properties.update(props)
        record = dict(type=kind, pos=[float(v) for v in pos], properties=properties)
        self.things.append(record)
        return record

    def light(self, name, pos, radius=1400, intensity=1.1, colour=(205, 225, 255)):
        self.thing("light", pos, name, intensity=intensity, radius=radius, colour=list(colour),
                   state="on", casts_shadows=False)

    def pickup(self, name, pos, kind, value=25, item=None):
        props = dict(render_mode="billboard", collect_enabled=True, collect_type=kind,
                     collect_value=value, collect_respawns=True, collect_respawn_time=20,
                     carry_enabled=False, no_collision=True, gravity=False, physics_enabled=True)
        if item:
            props["collect_item"] = item
        self.thing("prop_physics", pos, name, **props)

    def air_layer(self, xs, zs, y):
        for x in xs:
            for z in zs:
                self.air.append((x, y, z))


def frange(lo, hi, step):
    count = max(0, int(math.floor((hi - lo) / step + 1e-6)))
    if count == 0:
        return [(lo + hi) / 2]
    span = hi - lo
    n = count + 1
    return [lo + span * i / (n - 1) for i in range(n)]


def build_nodes(m, spacing=320.0):
    """Ground nodes over every walk rectangle and stair end, linked as the
    editor links placed nodes; then the air nodes and their links."""
    state = EditorState()
    state.brushes = [dict(b) for b in m.brushes]
    world = NavigationWorld(SimpleNamespace(editor_state=state),
                            (PLAYER_HULL_SIZE[0] / 2, HALF_H, PLAYER_HULL_SIZE[2] / 2))
    static = world.brushes(static=True)
    markers = []
    for x0, x1, z0, z1, top in m.walk:
        for x in frange(x0, x1, spacing):
            for z in frange(z0, z1, spacing):
                markers.append((round(x), top, round(z)))
    markers.extend((round(x), y, round(z)) for x, y, z in m.extra_nodes)
    nodes, seen = [], set()
    for x, y, z in markers:
        if (x, y, z) in seen:
            continue
        if not any(abs(p[1] - y) <= 2 for p in world.surfaces((x, y, z), static)):
            continue                      # inside a wall or off the edge
        seen.add((x, y, z))
        node = DeathmatchNode([x, y, z], {"name": f"Nav_{len(nodes)}"})
        state.things.append(node)
        connect_neighbours(node, state)
        nodes.append(node)
    names = {n.name: n for n in nodes}
    edges = {n.name: set() for n in nodes}
    for n in nodes:
        for other in n.properties["links"].split(","):
            if other in names:
                edges[n.name].add(other)
                edges[other].add(n.name)
    # Air: several layers; each links to air neighbours and ground nodes it
    # can fly to (the flyer's body fits along the line).
    air = []
    for i, (x, y, z) in enumerate(m.air):
        feet = (x, y - HALF_H, z)
        if not world.clear(feet, feet, static):
            continue
        air.append((f"Air_{len(air)}", (x, y, z), feet))
    ground_feet = {n.name: (n.pos[0], n.pos[1] + HOVER, n.pos[2]) for n in nodes}
    air_links = {name: [] for name, _, _ in air}
    for a, (name, marker, feet) in enumerate(air):
        for other, omarker, ofeet in air[a + 1:]:
            if math.dist(feet, ofeet) <= 820 and world.clear(feet, ofeet, static):
                air_links[name].append(other)
                air_links[other].append(name)
        near = sorted(ground_feet.items(), key=lambda item: math.dist(feet, item[1]))
        linked = 0
        for gname, gfeet in near:
            if math.dist(feet, gfeet) > 700 or linked >= 3:
                break
            if world.clear(feet, gfeet, static):
                air_links[name].append(gname)
                linked += 1
    return nodes, edges, air, air_links


def connected(edges, a, b):
    seen, todo = {a}, [a]
    while todo:
        cur = todo.pop()
        for nxt in edges.get(cur, ()):
            if nxt not in seen:
                seen.add(nxt)
                todo.append(nxt)
    return b in seen


def finish(m, filename, flags):
    nodes, edges, air, air_links = build_nodes(m)
    for n in nodes:
        assert edges[n.name], f"{m.title}: {n.name} at {n.pos} has no neighbour"
    nearest = {}
    for team, pos in flags.items():
        nearest[team] = min(nodes, key=lambda n: math.dist(n.pos, pos)).name
    assert connected(edges, nearest["red"], nearest["blue"]), f"{m.title}: ground graph splits the bases"
    flight = {name: set(links) for name, links in air_links.items()}
    for name, links in air_links.items():
        for other in links:
            flight.setdefault(other, set()).add(name)
    for n in nodes:
        flight.setdefault(n.name, set()).update(edges[n.name])
    for name, _, _ in air:
        assert air_links[name], f"{m.title}: {name} has no neighbour"
    assert connected(flight, nearest["red"], nearest["blue"]), f"{m.title}: flight graph splits the bases"
    # The air graph alone joins the airspace over both flags.
    air_only = {name: {o for o in links if o.startswith("Air_")} for name, links in air_links.items()}
    over = {team: min(air, key=lambda a: math.dist(a[1], pos))[0] for team, pos in flags.items()}
    assert connected(air_only, over["red"], over["blue"]), f"{m.title}: air graph splits the bases"
    # What the bots will do: route over the nodes, through the live walk
    # test, from flag to flag both ways.
    from plugins.deathmatch.navigation import Navigation
    state = EditorState()
    state.brushes = [dict(b) for b in m.brushes if not b.get("is_mover")]
    world = NavigationWorld(SimpleNamespace(editor_state=state),
                            (PLAYER_HULL_SIZE[0] / 2, HALF_H, PLAYER_HULL_SIZE[2] / 2))
    nav = Navigation(nodes, project=world.project, surfaces=world.surfaces)
    for a, b in (("red", "blue"), ("blue", "red")):
        route = nav.route(tuple(flags[a]), tuple(flags[b]), world.walkable)
        if "--no-check" not in sys.argv:
            assert route, f"{m.title}: no walking route from the {a} flag to the {b} flag"
    for n in nodes:
        m.thing("deathmatchnode", n.pos, n.name, links=n.properties["links"])
    for name, marker, _ in air:
        m.thing("deathmatchnode", marker, name, links=",".join(air_links[name]), air=True)
    data = dict(version=3, brushes=m.brushes, things=m.things)
    (OUT / filename).write_text(json.dumps(data, indent=1) + "\n", encoding="utf-8")
    print(f"{filename}: {len(m.brushes)} brushes, {len(nodes)} ground nodes, {len(air)} air nodes")


def team_things(m, team, base, angle, bots, skills):
    x, y, z = base
    for i, (dx, dz) in enumerate(((0, -220), (0, 220), (140, -380), (140, 380), (-120, 0))):
        m.thing("deathmatchspawn", (x + dx * (1 if team == "red" else -1), y, z + dz),
                f"{team}_spawn_{i}", team=team, angle=angle)
    for i, name in enumerate(bots):
        m.thing("deathmatchbot", (x + 200 * (1 if team == "red" else -1), y, z - 240 + 240 * i), name,
                team=team, skill=skills[i % len(skills)], health=100, disabled=True, field_of_view=240)


# --------------------------------------------------------------------------
# Fortress
# --------------------------------------------------------------------------

def fortress():
    m = Map("Fortress_Arena")
    stone, floor, wood = "Stone_09-512x512.png", "cobblestone.jpg", "WoodenCrate_512.jpg"
    W, D, H = 6400.0, 4000.0, 512.0
    m.slab("Ground", 0, 0, W, D, 0, thick=64, tex=floor, walk=False)
    for name, pos, size in (("Wall_N", (0, H / 2, D / 2 + 32), (W + 128, H, 64)),
                            ("Wall_S", (0, H / 2, -D / 2 - 32), (W + 128, H, 64)),
                            ("Wall_E", (W / 2 + 32, H / 2, 0), (64, H, D)),
                            ("Wall_W", (-W / 2 - 32, H / 2, 0), (64, H, D))):
        m.box(name, pos, size, stone)
    # Wall-walks along north and south at 256, reached by stairs.
    walk_y = 256.0
    for side, sz in (("N", 1), ("S", -1)):
        m.slab(f"WallWalk_{side}", 0, sz * (D / 2 - 128), 3200, 256, walk_y, thick=32, tex=stone)
        m.box(f"WallWalk_{side}_Support", (0, (walk_y - 32) / 2, sz * (D / 2 - 32)), (3200, walk_y - 32, 64), stone)
        for end, sx in (("W", -1), ("E", 1)):
            m.stairs(f"WallStair_{side}{end}", sx * (1600 + 384), sz * (D / 2 - 128), "x", -sx, 192, 0, walk_y)
    # Keeps at the ends: two storeys, door gaps, an inner stair.
    for team, sx in (("red", -1), ("blue", 1)):
        kx, half = sx * 2400, 512.0
        for name, pos, size in (
                ("Front_L", (kx - sx * half, H / 2, -320), (48, H, 384)),
                ("Front_R", (kx - sx * half, H / 2, 320), (48, H, 384)),
                ("Front_Top", (kx - sx * half, 192 + (H - 192) / 2, 0), (48, H - 192, 256)),
                ("North", (kx, H / 2, half), (2 * half, H, 48)),
                ("South", (kx, H / 2, -half), (2 * half, H, 48))):
            m.box(f"{team}_Keep_{name}", pos, size, stone)
        # Upper floor over the back half, the stair rising toward the back.
        upper = 256.0
        m.slab(f"{team}_Keep_Upper", kx + sx * 256, 0, 512, 2 * half - 48, upper, thick=32, tex=wood)
        m.stairs(f"{team}_Keep_Stair", kx - sx * 384, -360, "x", sx, 160, 0, upper)
        # Keep ground floor, under the upper floor too, clear of the stair.
        m.walk.append((min(kx - sx * 440, kx + sx * 440), max(kx - sx * 440, kx + sx * 440), -220, 440, 0))
        m.box(f"{team}_Keep_Window", (kx + sx * 512, 384, 0), (48, 64, 256), "grate01_256.jpg")
        # A node in the front door gap: the keep's floor and the courtyard
        # grid are too far apart to link through the door on their own, and
        # without it a carrier walked the whole way round by the back.
        m.extra_nodes.append((kx - sx * half, 0.0, 0.0))
    # Courtyard: cover, crates and a raised dais with stairs on both sides.
    for i, (cx, cz) in enumerate(((-1200, -900), (-1200, 900), (1200, -900), (1200, 900),
                                  (-600, 0), (600, 0), (0, -1300), (0, 1300))):
        m.box(f"Cover_{i}", (cx, 96, cz), (160, 192, 320 if i < 4 else 160), stone)
    for i, (cx, cz) in enumerate(((-1700, -400), (1700, 400), (-300, 1000), (300, -1000))):
        m.box(f"Crate_{i}", (cx, 48, cz), (96, 96, 96), wood)
    m.slab("Dais", 0, 0, 640, 640, 128, thick=128, tex=stone, walk=True, inset=96)
    m.stairs("Dais_StairW", -320 - 192, 0, "x", 1, 160, 0, 128)
    m.stairs("Dais_StairE", 320 + 192, 0, "x", -1, 160, 0, 128)
    # Courtyard ground coverage, split around the keeps and dais.
    m.walk.append((-1850, 1850, -1850, 1850, 0))
    m.walk.append((-3100, -2950, -1850, 1850, 0))
    m.walk.append((2950, 3100, -1850, 1850, 0))
    m.walk.append((-2850, -1950, -1850, -600, 0))
    m.walk.append((-2850, -1950, 600, 1850, 0))
    m.walk.append((1950, 2850, -1850, -600, 0))
    m.walk.append((1950, 2850, 600, 1850, 0))
    for y in (420, 760):
        m.air_layer([-2600, -1800, -1000, -200, 600, 1400, 2200, 2600], [-1500, -700, 100, 900, 1600], y)
    m.thing("playerstart", (-2700, 50, 0), "PlayerStart_1", angle=90, primary=True, creation_index=0)
    m.thing("deathmatchsettings", (0, 0, 0), "Arena_Rules", frag_limit=0, time_limit=900.0,
            respawn_delay=3.0, spawn_protection=1.5, seed=11, show_hud=True, game_type="ctf",
            player_team="red", capture_limit=3, flag_return_time=40)
    red, blue = (-2700, 256, 0), (2700, 256, 0)
    m.thing("deathmatchflag", red, "red_flag", team="red")
    m.thing("deathmatchflag", blue, "blue_flag", team="blue")
    team_things(m, "red", (-2650, 0, 0), 90, ["Bastion", "Rampart", "Warden", "Sentry"],
                ["normal", "hard", "easy", "normal"])
    team_things(m, "blue", (2650, 0, 0), 270, ["Turret", "Moat", "Herald", "Keeper"],
                ["normal", "easy", "hard", "normal"])
    for i, x in enumerate((-2400, -1200, 0, 1200, 2400)):
        for j, z in enumerate((-1200, 1200)):
            m.light(f"Arena_Light_{i}_{j}", (x, 420, z), radius=1700, intensity=1.1, colour=(255, 232, 205))
    m.light("Red_Keep_Light", (-2400, 380, 0), radius=900, colour=(255, 140, 120))
    m.light("Blue_Keep_Light", (2400, 380, 0), radius=900, colour=(130, 160, 255))
    m.pickup("Health_W", (-1400, 50, 0), "health", 50)
    m.pickup("Health_E", (1400, 50, 0), "health", 50)
    m.pickup("Shotgun_Dais", (0, 178, 0), "item", item="gun2")
    m.pickup("Ammo_N", (0, walk_y + 50, D / 2 - 128), "ammo", 8)
    m.pickup("Ammo_S", (0, walk_y + 50, -(D / 2 - 128)), "ammo", 8)
    finish(m, "Fortress_Arena.json", dict(red=red, blue=blue))


BUILDERS = dict(fortress=fortress)

if __name__ == "__main__":
    for name in [a for a in sys.argv[1:] if not a.startswith("--")] or list(BUILDERS):
        BUILDERS[name]()
