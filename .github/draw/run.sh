out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
export HOME="$RUNNER_TEMP/home"
cargo build --release -p fio-app > "$out/build_app.txt" 2>&1 || { grep -E "^error" -A12 "$out/build_app.txt" | head -80; exit 1; }
app="$CARGO_TARGET_DIR/release/fio-app"
# DM_Fan: what each setting costs, what the map's parts cost, and how it looks at Low and at High.
python3 - <<'PY'
import json, copy
D = json.load(open("maps/DM_Fan.json"))
def cut(n, things=lambda t: True, brushes=lambda b: True, change=None):
    d = copy.copy(D); d["things"] = [copy.deepcopy(t) for t in D["things"] if things(t)]; d["brushes"] = [b for b in D["brushes"] if brushes(b)]
    for t in d["things"]:
        if change: change(t["properties"], t)
    json.dump(d, open(f"maps/_{n}.json", "w"))
lamp = lambda t: t["type"] == "light"; name = lambda t: str(t["properties"].get("name"))
cut("full")
cut("no_fog", brushes=lambda b: not b.get("is_fog"))
cut("no_lamps", lambda t: not lamp(t) or name(t).startswith("View/"))
cut("no_spots", lambda t: not name(t).startswith("Pickup spot"))
def flat(p, t):
    if t["type"] == "light": p["casts_shadows"] = False
cut("no_shadow", change=flat)
cut("no_glass", brushes=lambda b: b.get("shader") != "Glass")
cut("no_props", lambda t: not t["type"].startswith("prop"))
cut("no_cables", lambda t: t["type"] != "path_node")
PY
b() { "$app" --no-window --play --map maps/$1.json --renderer Advanced --bench $4 --bench-size 1920x1080 --bench-rows $3 --shot "$2=$out/x.png" < /dev/null 2>&1; }
V="roof=-300,560,700,-80,-8 platform=1200,160,-300,200,-6 ground=300,120,200,-100,-4"
for v in $V; do echo "== rows ${v%%=*}"; b _full "${v#*=}" all 20 | grep -aE "^\||panick"; done 2>&1 | tee "$out/rows.txt" | tail -3
for m in _full _no_fog _no_lamps _no_spots _no_shadow _no_glass _no_props _no_cables _full; do for v in $V; do echo "== $m ${v%%=*}"; b $m "${v#*=}" quality 30 | grep -aE "Automatic|Medium|panick"; done; done 2>&1 | tee "$out/parts.txt" | tail -3
for q in low high; do for v in $V; do "$app" --no-window --play --map maps/DM_Fan.json --quality $q --view-size 1920x1080 --frames 8 --shot "${v#*=}=$out/${q}_${v%%=*}.png" < /dev/null 2>&1 | grep -aE "panick|rror"; done; done; ls "$out"
