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
N=DM_Atrium; draw DM_Atrium "-330,830,-420,60,-38" "40,900,-600,95,-40" "-340,470,-260,46,-10" "-400,100,-300,48,-10" "290,240,30,0,-2" "-120,420,-560,110,-14" "192,92,544,-60,-3" "520,284,440,0,-8" "-256,640,650,90,-12" "440,800,-430,60,-10" "-400,836,300,-20,-25" "0,600,-330,180,-5" "-60,100,330,-120,-8" "440,460,150,40,-6"
draw DM_Atrium_before "-330,830,-420,60,-38" "40,900,-600,95,-40" "-340,470,-260,46,-10" "-400,100,-300,48,-10" "290,240,30,0,-2" "-120,420,-560,110,-14" "192,92,544,-60,-3" "520,284,440,0,-8" "-256,640,650,90,-12" "440,800,-430,60,-10" "-400,836,300,-20,-25" "0,600,-330,180,-5" "-60,100,330,-120,-8" "440,460,150,40,-6"
