out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
export HOME="$RUNNER_TEMP/home"
cargo build --release -p fio-app > "$out/build_app.txt" 2>&1 || { grep -E "^error" -A12 "$out/build_app.txt" | head -80; exit 1; }
app="$CARGO_TARGET_DIR/release/fio-app"
# DM_Fan and DM_Overgrown: what each setting costs, what the maps' parts cost, and at which size Fio's view is drawn on this screen.
system_profiler SPDisplaysDataType 2>/dev/null | grep -E "Resolution|UI Looks|Retina|Refresh" > "$out/screen.txt"; uptime >> "$out/screen.txt"; cat "$out/screen.txt"
python3 - <<'PY'
import json, copy
def maps(M):
    D = json.load(open(f"maps/{M}.json"))
    def cut(n, things=lambda t: True, brushes=lambda b: True):
        d = copy.copy(D); d["things"] = [t for t in D["things"] if things(t)]; d["brushes"] = [b for b in D["brushes"] if brushes(b)]
        json.dump(d, open(f"maps/_{M}_{n}.json", "w"))
    return cut
lamp = lambda t: t["type"] == "light"; name = lambda t: str(t["properties"].get("name")); prop = lambda t: t["type"].startswith("prop")
cut = maps("DM_Fan"); cut("full")
cut("no_fog", brushes=lambda b: not b.get("is_fog"))
cut("no_lamps", lambda t: not lamp(t) or name(t).startswith("View/"))
cut("no_props", lambda t: not prop(t)); cut("no_cables", lambda t: t["type"] != "path_node")
cut = maps("DM_Overgrown"); cut("full")
pics = lambda b, *w: any(x in json.dumps(b) for x in w)
cut("no_lamps", lambda t: not lamp(t))
cut("no_plants", lambda t: not prop(t))
cut("no_ivy", brushes=lambda b: not pics(b, "ivy_"))
cut("no_water", brushes=lambda b: b.get("shader") != "Water")
cut("no_decals", lambda t: t["type"] != "decal")
cut("no_curves", brushes=lambda b: "patch" not in b)
PY
b() { "$app" --no-window --play --map maps/$1.json --renderer Advanced --bench $4 --bench-size $5 --bench-rows $3 --shot "$2=$out/x.png" < /dev/null 2>&1; }
F="platform=1200,160,-300,200,-6 ground=300,120,200,-100,-4"; O="turbine=600,95,560,-120,8 yard=1650,95,-1700,150,4"
for z in 1920x1080 3840x2160; do for m in DM_Fan DM_Overgrown; do [ $m = DM_Fan ] && V=$F || V=$O; for v in $V; do echo "== $m ${v%%=*} $z"; b $m "${v#*=}" quality 30 $z | grep -aE "^\||panick"; done; done; done 2>&1 | tee "$out/sizes.txt"
for m in DM_Fan DM_Overgrown; do [ $m = DM_Fan ] && V=$F || V=$O; for v in $V; do echo "== rows $m ${v%%=*}"; b $m "${v#*=}" all 16 1920x1080 | grep -aE "^\||panick"; done; done > "$out/rows.txt" 2>&1
for m in maps/_*.json; do m=$(basename $m .json); case $m in _DM_Fan*) V=$F;; *) V=$O;; esac; for v in $V; do echo "== $m ${v%%=*}"; b $m "${v#*=}" none 30 1920x1080 | grep -aE "Automatic|panick"; done; done > "$out/parts.txt" 2>&1
for m in DM_Fan DM_Overgrown; do t0=$(date +%s); "$app" --no-window --map maps/$m.json --ticks 60 >/dev/null 2>&1; t1=$(date +%s); "$app" --no-window --map maps/$m.json --ticks 6060 >/dev/null 2>&1; t2=$(date +%s); echo "$m: 6000 ticks (100 s of play) take $((t2-t1-t1+t0)) s"; done | tee "$out/ticks.txt"
uptime >> "$out/screen.txt"; ls "$out"
