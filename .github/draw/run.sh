out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
export HOME="$RUNNER_TEMP/home"
cargo build --release -p fio-app 2>&1 | tail -1; app="$CARGO_TARGET_DIR/release/fio-app"
python3 - <<'PY'
import json, copy
D = json.load(open("maps/DM_Fan.json")); q = lambda t, k, d=None: t["properties"].get(k, d)
def cut(n, things=lambda t: True, brushes=lambda b: True, change=None):
    d = copy.copy(D); d["things"] = [copy.deepcopy(t) for t in D["things"] if things(t)]; d["brushes"] = [b for b in D["brushes"] if brushes(b)]
    for t in d["things"]:
        if change: change(t["properties"], t)
    json.dump(d, open(f"maps/_{n}.json", "w"))
lamp = lambda t: t["type"] == "light"
big = lambda t: q(t, "name") in ("View/Bright gap light",)
cut("full")
cut("one_light", lambda t: not lamp(t) or big(t))
cut("no_lights", lambda t: not lamp(t))
def flat(p, t):
    if t["type"] == "light": p["casts_shadows"] = False
cut("no_shadow", change=flat)
cut("no_fog", brushes=lambda b: not b.get("is_fog"))
cut("no_map_fog", brushes=lambda b: b["name"] != "Fog over the map")
cut("no_view", brushes=lambda b: not b["name"].startswith("View/") or b.get("is_fog"))
cut("no_cables", lambda t: t["type"] != "path_node")
cut("no_props", lambda t: not t["type"].startswith("prop"))
cut("bare", lambda t: not lamp(t) and t["type"] != "path_node" and not t["type"].startswith("prop"), lambda b: not b.get("is_fog"))
cut("full2")
PY
for m in _full _one_light _no_lights _no_shadow _no_fog _no_map_fog _no_view _no_cables _no_props _bare _full2 DM_Retro CTF_Tunnel DM_Atrium; do
  i=0; case $m in _*) v="-300,560,700,-80,-8 1200,160,-300,200,-6 300,120,200,-100,-4";; DM_Retro) v="60,150,-540,60,-4";; CTF_Tunnel) v="-60,150,1200,-90,-4";; *) v="-380,110,470,-75,-6";; esac
  for s in $v; do echo "== $m view $i"; "$app" --no-window --play --map maps/$m.json --renderer Advanced --bench 30 --bench-size 1920x1080 --bench-rows quality --shot "$s=$out/${m}_$i.png" < /dev/null 2>&1 | grep -aE "Automatic|Low|High|panick" | head -4; i=$((i+1)); done
done 2>&1 | tee "$out/times.txt"
