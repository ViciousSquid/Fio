#!/usr/bin/env python3
"""summarise.py DIR : the repeats of measure.sh in DIR, as markdown tables."""
import glob, re, statistics as st, sys, os
d = sys.argv[1]
def med(v): return st.median(v)
def spread(v): return f"{min(v):.4g}–{max(v):.4g}"
def ticks(pattern):
    rows = {}
    for f in sorted(glob.glob(os.path.join(d, pattern))):
        for line in open(f):
            m = re.match(r"\.*(\S+) (\w+) (\d+): median ([\d.]+) mean ([\d.]+) p99 ([\d.]+) worst ([\d.]+) ms", line)
            if m:
                k = (m[1], m[2], int(m[3]))
                rows.setdefault(k, []).append(tuple(float(m[i]) for i in (4, 5, 6, 7)))
    return rows
def table(rows, maps=None, title=""):
    print(f"\n### {title}\n")
    print("| map | script | workers | median ms (spread of the medians) | mean ms | p99 ms | worst ms (median of worsts / worst of all) | runs |")
    print("|---|---|---|---|---|---|---|---|")
    for (m, s, w), v in sorted(rows.items()):
        if maps and m not in maps: continue
        a, b, c, e = zip(*v)
        print(f"| {m} | {s} | {w} | {med(a):.4f} ({spread(a)}) | {med(b):.4f} | {med(c):.3f} | {med(e):.2f} / {max(e):.2f} | {len(v)} |")
KEY = ["Simple_Map_Test", "Office_1970s", "BigWorld_streaming_test", "Terrain_Test_medium", "Terrain_Stacked_Test", "MonsterTest", "physics_test", "Portal_Test", "_SHOWCASE"]
t = ticks("ticks_[0-9].txt")
table(t, KEY, "Play ticks, key maps")
table(t, None, "Play ticks, every map")
table(ticks("ticks_onecore_*.txt"), None, "Play ticks on one core (taskset -c 0)")
table(ticks("ticks_disk_*.txt"), None, "Play ticks, Big World maps, far cells on the disk (PLAY_DISK=1, as the app plays them)")
# F5
tot, stages = [], {}
first = []
for f in sorted(glob.glob(os.path.join(d, "f5_*.txt"))):
    for line in open(f):
        m = re.match(r"F5 #1 ([\d.]+) ms", line)
        if m: first.append(float(m[1]))
        if line.startswith("medians from the second press:"):
            for name, val in re.findall(r"([A-Za-z][A-Za-z ,]*?) ([\d.]+)(?:,|$)", line.split(":", 1)[1].strip()):
                stages.setdefault(name.strip(), []).append(float(val))
print("\n### F5 on the office map\n")
if first: print(f"First press (cold): median {med(first):.1f} ms, spread {spread(first)}, {len(first)} runs\n")
print("| stage (warm: median of presses 2-14) | median of runs, ms | spread |")
print("|---|---|---|")
for k, v in stages.items(): print(f"| {k} | {med(v):.1f} | {spread(v)} |")
# open
o = [float(re.search(r"open ([\d.]+) ms", open(f).read())[1]) for f in sorted(glob.glob(os.path.join(d, "open_*.txt"))) if re.search(r"open ([\d.]+) ms", open(f).read())]
if o: print(f"\nOffice map opened (file to World): median {med(o):.1f} ms, spread {spread(o)}, {len(o)} runs")
# load table
rows = {}
for f in sorted(glob.glob(os.path.join(d, "load_*.txt"))):
    for line in open(f):
        p = line.split()
        if len(p) == 7 and p[1].isdigit():
            rows.setdefault(p[0], []).append([float(x) for x in p[3:]] + [int(p[1]), int(p[2])])
print("\n### Loading, per map (median of runs)\n")
print("| map | brushes | things | open ms | scene ms | entities ms | first F5 ms |")
print("|---|---|---|---|---|---|---|")
for m, v in sorted(rows.items()):
    c = list(zip(*v))
    print(f"| {m} | {c[4][0]} | {c[5][0]} | {med(c[0]):.1f} | {med(c[1]):.1f} | {med(c[2]):.1f} | {med(c[3]):.1f} |")
for name in ("records_memory.txt", "memory_3600.txt", "memory_216000.txt", "memory_disk_3600.txt", "memory_disk_216000.txt"):
    p = os.path.join(d, name)
    if os.path.exists(p):
        print(f"\n{name}:")
        for line in open(p):
            if line.strip() and not line.startswith(("running", "test ", ".")): print("    " + line.rstrip())

# crowds, arenas, physics piles
for name, title in (("crowd", "Monster crowds (AI ms per AI tick)"), ("arena", "Monster arenas (AI ms per AI tick)")):
    rows = {}
    for f in sorted(glob.glob(os.path.join(d, name + "_*.txt"))):
        for line in open(f):
            p = line.split()
            if len(p) >= 4 and p[-1].endswith("x") and p[0][0].isdigit():
                rows.setdefault(p[0], []).append((float(p[-3]), float(p[-2])))
    if rows:
        print(f"\n### {title}\n\n| monsters | 1 thread, median (spread) | all cores, median (spread) | runs |\n|---|---|---|---|")
        for k, v in rows.items():
            a, b = zip(*v)
            print(f"| {k} | {med(a):.3f} ({spread(a)}) | {med(b):.3f} ({spread(b)}) | {len(v)} |")
rows = {}
for f in sorted(glob.glob(os.path.join(d, "soma_*.txt"))):
    for line in open(f):
        m = re.match(r"(\d+) props: Play start ([\d.]+) ms; tick mean ([\d.]+) ms, worst ([\d.]+) ms", line)
        if m: rows.setdefault(int(m[1]), []).append((float(m[3]), float(m[4])))
if rows:
    print("\n### Physics piles (600 ticks)\n\n| moving props | mean tick ms, median of runs (spread) | worst tick ms, median / worst of all | runs |\n|---|---|---|---|")
    for k, v in sorted(rows.items()):
        a, b = zip(*v)
        print(f"| {k} | {med(a):.3f} ({spread(a)}) | {med(b):.2f} / {max(b):.2f} | {len(v)} |")
# the window
import json
p = os.path.join(d, "startup.txt")
if os.path.exists(p):
    rows = {}
    for line in open(p):
        a = line.split()
        rows.setdefault(a[0], []).append(float(a[2]))
    print("\n### Start-up (launch, one frame, out)\n\n| map | median ms | spread | runs |\n|---|---|---|---|")
    for k, v in rows.items(): print(f"| {k} | {med(v):.0f} | {spread(v)} | {len(v)} |")
rows = {}
for f in sorted(glob.glob(os.path.join(d, "suite_*.json"))):
    try: j = json.load(open(f))
    except Exception: continue
    m = re.match(r"suite_(.+)_\d+\.json", os.path.basename(f))[1]
    rows.setdefault(m, []).append(j)
if rows:
    print("\n### Bench suite\n\n| map | figure | median (spread of the medians) | p99, median of runs | worst of all | runs |\n|---|---|---|---|---|---|")
    for m, js in sorted(rows.items()):
        for key in ("load_ms", "save_ms", "editor_frame_ms", "editor_frame_cpu_ms", "draw_2d_ms", "play_tick_ms", "render_frame_ms"):
            v = [j[key] for j in js if isinstance(j.get(key), dict) and j[key].get("n")]
            if not v: continue
            meds = [x["median"] for x in v]
            p99 = [x.get("p99", float("nan")) for x in v]
            worst = [x.get("max", float("nan")) for x in v]
            print(f"| {m} | {key} | {med(meds):.3f} ({spread(meds)}) | {med(p99):.3f} | {max(worst):.3f} | {len(v)} |")
        r = [j["rss_peak_mb"] for j in js if "rss_peak_mb" in j]
        if r: print(f"| {m} | rss_peak_mb | {med(r):.0f} ({spread(r)}) | | | {len(r)} |")
    print(f"\nAdapter: {next(iter(rows.values()))[0].get('adapter')}")
rows = {}
for f in sorted(glob.glob(os.path.join(d, "bench*.txt"))):
    for line in open(f):
        m = re.search(r"(?:(\S+) (\w+) \d+: )?fio-app: bench (\d+) frames at (\S+?),.*?min ([\d.]+) ms, median ([\d.]+) ms, p95 ([\d.]+) ms, mean ([\d.]+) ms(?:, p99 ([\d.]+) ms, worst ([\d.]+) ms)?", line)
        if m:
            k = (m[1] or "Simple_Map_Test", m[2] or "Classic", m[4])
            rows.setdefault(k, []).append((float(m[6]), float(m[9] or "nan"), float(m[10] or "nan")))
if rows:
    print("\n### --bench (the 3D view alone)\n\n| map | renderer | size | median ms (spread) | p99, median of runs | worst of all | runs |\n|---|---|---|---|---|---|---|")
    for (m, r, size), v in sorted(rows.items()):
        a, b, c = zip(*v)
        print(f"| {m} | {r} | {size} | {med(a):.2f} ({spread(a)}) | {med(b):.2f} | {max(c):.2f} | {len(v)} |")
rows = {}
for f in sorted(glob.glob(os.path.join(d, "audit_*.json"))):
    try: j = json.load(open(f))
    except Exception: continue
    rows.setdefault(re.match(r"audit_(.+?)(?:_\d+)?\.json", os.path.basename(f))[1], []).append(j)
if rows:
    print("\n### Play audit (Play as shipped, paced to 60 Hz)\n\n| run | seconds | ticks/s | paints/s | paint p50 / p99 / worst ms | memory playing / peak MB | cores used: all, main, fio-sim, fio-render | runs |\n|---|---|---|---|---|---|---|---|")
    for m, js in sorted(rows.items()):
        g = lambda f: med([f(j) for j in js])
        t = lambda n: g(lambda j: j["cpu_cores_by_thread"].get(n, 0.0))
        print(f"| {m} | {g(lambda j: j['seconds']):.0f} | {g(lambda j: j['ticks_per_s']):.1f} | {g(lambda j: j['paints_per_s']):.1f} | "
              f"{g(lambda j: j['paint_ms']['p50']):.2f} / {g(lambda j: j['paint_ms']['p99']):.2f} / {max(j['paint_ms'].get('max', float('nan')) for j in js):.2f} | "
              f"{g(lambda j: j['rss_mb']['playing']):.0f} / {g(lambda j: j['rss_mb']['peak']):.0f} | "
              f"{g(lambda j: j['cpu_cores_total']):.2f}, {t('main'):.3f}, {t('fio-sim'):.3f}, {t('fio-render'):.3f} | {len(js)} |")
p = os.path.join(d, "machine.txt")
if os.path.exists(p): print("\n### Machine\n\n```\n" + open(p).read() + "```")
