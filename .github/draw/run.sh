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
cut = maps("DM_Overgrown"); cut("full")
def shade(M, n, pick):
    d = copy.deepcopy(json.load(open(f"maps/{M}.json")))
    for t in d["things"]:
        if pick(t): t["properties"]["casts_shadows"] = False
    json.dump(d, open(f"maps/_{M}_{n}.json", "w"))
shade("DM_Overgrown", "plants_no_shadow", prop)
cut("no_plants", lambda t: not prop(t))
small = lambda t: prop(t) and any(k in name(t) for k in ("Fern", "Cover", "Calathea", "Shrub"))
cut("no_small_plants", lambda t: not small(t))
cut("half_plants", lambda t: not prop(t) or hash(json.dumps(t["pos"])[:9]) % 2)
import lzma
open("maps/_CTF_Causeway_before.json", "wb").write(lzma.open(".github/draw/causeway_before.json.xz").read())
cut = maps("CTF_Causeway"); cut("now"); cut("no_lamps", lambda t: not lamp(t)); cut("no_loose", brushes=lambda b: b.get("brush_group") not in ("Adrift", "Burst"))
PY
# every part in turn, four times over, so that a computer that gets warm is as warm for each of them; at the size of this Mac's own screen
uptime; for r in 1 2 3 4; do for m in maps/_*.json; do m=$(basename $m .json); case $m in _CTF*) v="0,260,-300,100,-12";; *) v="600,95,560,-120,8";; esac
t=$("$app" --no-window --play --map maps/$m.json --renderer Advanced --bench 40 --bench-size 2560x1664 --bench-rows none --shot "$v=$out/x.png" < /dev/null 2>&1 | grep -aE "Automatic|panick" | cut -d"|" -f4); echo "$r $m $t"; done; done | tee "$out/parts.txt"
uptime; ls "$out"
