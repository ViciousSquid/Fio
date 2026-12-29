out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
export HOME="$RUNNER_TEMP/home"
cargo build --release -p fio-app > "$out/build_app.txt" 2>&1 || { grep -E "^error" -A12 "$out/build_app.txt" | head -80; exit 1; }
app="$CARGO_TARGET_DIR/release/fio-app"
python3 - <<'PY'
import json, copy, lzma
open("maps/_before.json", "wb").write(lzma.open(".github/draw/overgrown_before.json.xz").read())
D = json.load(open("maps/DM_Overgrown.json"))
def make(n, keep=lambda q: True, sun=True):
    d = copy.deepcopy(D); d["things"] = [t for t in d["things"] if t["type"] != "light" or keep(t["properties"])]
    for t in d["things"]:
        if t["properties"].get("primary") and not sun: t["properties"]["hd_sun"] = False
    json.dump(d, open(f"maps/_{n}.json", "w"))
seen = lambda q: q["name"].startswith(("Lamp", "Pickup"))
make("now"); make("nofill", seen); make("nolamps", lambda q: False)
make("nosun", sun=False); make("nosun_nofill", seen, sun=False)
PY
v=(hall=-500,90,500,-45,8 pit=300,-150,150,200,18 gate=300,90,-950,10,3 paint=1400,90,1200,200,4 alley=-1330,-150,-150,80,8 canal=1210,90,60,300,-10 low=1500,-150,300,250,5 yard=1650,90,-1300,190,6 west=-1600,250,-700,270,0 lobby=-430,90,-850,0,5)
for m in before now nofill nolamps nosun nosun_nofill; do a=(); for q in "${v[@]}"; do a+=(--shot "${q#*=}=$out/${q%%=*}_$m.png"); done
"$app" --no-window --play --map maps/_$m.json --renderer Advanced --view-size 960x540 --frames 40 "${a[@]}" < /dev/null > "$out/log_$m.txt" 2>&1; done; ls "$out" | wc -l
# every part in turn, so that a computer that gets warm is as warm for each of them; at the size of this Mac's own screen
for r in 1 2 3 4; do for m in before now nofill nolamps nosun; do for q in hall=-500,90,500,-45,8 yard=1650,90,-1300,190,6; do
t=$("$app" --no-window --play --map maps/_$m.json --renderer Advanced --bench 40 --bench-size 2560x1664 --bench-rows none --shot "${q#*=}=$out/x.png" < /dev/null 2>&1 | grep -aE "Automatic|panick" | cut -d"|" -f4); echo "$r ${m}_${q%%=*} $t"; done; done; done | tee "$out/parts.txt"
