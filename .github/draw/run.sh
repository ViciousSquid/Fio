out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
tar -xJf .github/draw/scene.tar.xz; export HOME="$RUNNER_TEMP/home"
cargo build --release -p fio-app 2>&1 | tail -1; app="$CARGO_TARGET_DIR/release/fio-app"
draw(){ m=$1; shift; a=(); i=0; for s in "$@"; do a+=(--shot "$s=$out/${m}_$i.png"); i=$((i+1)); done
  cp "navigation/$N.json" "navigation/$m.json" 2>/dev/null
  "$app" --no-window --play --map "maps/$m.json" --renderer Advanced --view-size 1920x1080 --frames ${FR:-6} "${a[@]}" < /dev/null 2>&1 | grep -iE "panick|error" || true; }
python3 - <<'PY'
import json
d = json.load(open("maps/DM_Atrium.json")); mine = lambda q: (q.get("name") or q.get("properties", {}).get("name", "")).startswith("Greens ")
for k in ("brushes", "things"): d[k] = [q for q in d[k] if not mine(q)]
json.dump(d, open("maps/DM_Atrium_before.json", "w"))
PY
N=DM_Atrium; draw DM_Atrium "-340,470,-260,46,-10" "-380,100,-260,42,-8" "-350,830,-300,35,-32" "-300,650,-60,5,-14" "-20,600,-300,185,-3" "100,300,-120,165,2" "-380,110,470,-75,-6" "120,120,460,190,-6" "420,270,20,0,-3" "416,268,330,-30,-4" "-300,830,380,60,-8" "160,830,-540,30,-8" "400,636,-330,-35,-6" "-256,640,650,105,-12"
draw DM_Atrium_before "-340,470,-260,46,-10" "-380,100,-260,42,-8" "-350,830,-300,35,-32" "-300,650,-60,5,-14" "-20,600,-300,185,-3" "100,300,-120,165,2" "-380,110,470,-75,-6" "120,120,460,190,-6" "420,270,20,0,-3" "416,268,330,-30,-4" "-300,830,380,60,-8" "160,830,-540,30,-8" "400,636,-330,-35,-6" "-256,640,650,105,-12"
