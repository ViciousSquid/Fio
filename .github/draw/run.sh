out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
export HOME="$RUNNER_TEMP/home"
cargo build --release -p fio-app > "$out/build_app.txt" 2>&1 || { grep -E "^error" -A12 "$out/build_app.txt" | head -80; exit 1; }
app="$CARGO_TARGET_DIR/release/fio-app"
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
old = copy.copy(json.load(open("maps/DM_Overgrown.json"))); old["things"] = [t for t in old["things"] if not lamp(t)] + json.load(open(".github/draw/lamps_before.json")); json.dump(old, open("maps/_DM_Overgrown_old_lamps.json", "w"))
cut("no_plants", lambda t: not prop(t))
cut("no_ivy", brushes=lambda b: not pics(b, "ivy_"))
cut("no_water", brushes=lambda b: b.get("shader") != "Water")
cut("no_decals", lambda t: t["type"] != "decal")
cut("no_curves", brushes=lambda b: "patch" not in b)
PY
# every part in turn, four times over, so that a computer that gets warm is as warm for each of them; at the size of this Mac's own screen
uptime; for r in 1 2 3 4; do for m in maps/_*.json; do m=$(basename $m .json); case $m in _DM_Fan*) v="1200,160,-300,200,-6";; *) v="600,95,560,-120,8";; esac
t=$("$app" --no-window --play --map maps/$m.json --renderer Advanced --bench 40 --bench-size 2560x1664 --bench-rows none --shot "$v=$out/x.png" < /dev/null 2>&1 | grep -aE "Automatic|panick" | cut -d"|" -f4); echo "$r $m $t"; done; done | tee "$out/parts.txt"
uptime; ls "$out"
