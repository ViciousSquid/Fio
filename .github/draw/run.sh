out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
tar -xJf .github/draw/scene.tar.xz; export HOME="$RUNNER_TEMP/home"
cargo build --release -p fio-app 2>&1 | tail -1; app="$CARGO_TARGET_DIR/release/fio-app"
draw(){ m=$1; shift; a=(); i=0; for s in "$@"; do a+=(--shot "$s=$out/${m}_$i.png"); i=$((i+1)); done
  cp "navigation/$N.json" "navigation/$m.json" 2>/dev/null
  "$app" --no-window --play --map "maps/$m.json" --renderer Advanced --view-size 1920x1080 --frames ${FR:-6} "${a[@]}" < /dev/null 2>&1 | grep -iE "panick|error" || true; }
cp -R sdk/examples/multiplayer/assets/. assets/; python3 -c 'import json;m=json.load(open("sdk/examples/multiplayer/maps/CTF_Fortress.json"));[t["properties"].update(hidden=False) for t in m["things"] if "flag" in str(t["properties"].get("name"))];[t["properties"].update(opacity=1.0) for t in m["things"] if t["properties"].get("name") in ("Storm 2","Storm 12","Storm 17")];json.dump(m,open("maps/CTF_Fortress.json","w"))'; cp sdk/examples/multiplayer/navigation/CTF_Fortress.json navigation/
# (Time goes by first, so that storms have formed.)
wait=(); for i in $(seq 1); do wait+=(--shot "0,1100,1,90,-88=$RUNNER_TEMP/wait.png"); done
v=(); i=0; for s in "-1560,330,-60,185,-20" "1000,360,850,218,-13" "860,300,980,222,-12" "-1300,30,0,180,4" "1300,30,0,0,4" "100,260,-900,60,-40" "0,1500,1,90,-88"; do v+=(--shot "$s=$out/CTF_Fortress_$i.png"); i=$((i+1)); done
"$app" --no-window --play --map maps/CTF_Fortress.json --renderer Advanced --view-size 1920x1080 --frames 8 "${wait[@]}" "${v[@]}" < /dev/null 2>&1 | grep -iE "panick|error" || true; rm -f "$RUNNER_TEMP/wait.png"
