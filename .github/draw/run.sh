out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
tar -xJf .github/draw/scene.tar.xz; export HOME="$RUNNER_TEMP/home"
cargo build --release -p fio-app 2>&1 | tail -1; app="$CARGO_TARGET_DIR/release/fio-app"
draw(){ m=$1; shift; a=(); i=0; for s in "$@"; do a+=(--shot "$s=$out/${m}_$i.png"); i=$((i+1)); done
  cp "navigation/$N.json" "navigation/$m.json" 2>/dev/null
  "$app" --no-window --play --map "maps/$m.json" --renderer Advanced --view-size 1920x1080 --frames ${FR:-6} "${a[@]}" < /dev/null 2>&1 | grep -iE "panick|error" || true; }
cp -R sdk/examples/multiplayer/assets/. assets/; cp sdk/examples/multiplayer/maps/CTF_Fortress.json maps/; cp sdk/examples/multiplayer/navigation/CTF_Fortress.json navigation/
# (Time goes by first, so that storms have formed.)
wait=(); for i in $(seq 90); do wait+=(--shot "0,1100,1,90,-88=$RUNNER_TEMP/wait.png"); done
v=(); i=0; for s in "-1500,700,-1250,42,-26" "-1000,330,-300,30,-22" "0,1500,1,90,-88" "-620,190,-560,60,-17" "0,420,-1300,88,2" "0,120,-1250,90,8" "-300,60,-1200,205,-8" "-1960,-40,60,133,-27" "1960,-40,-60,-47,-27" "-1900,20,110,199,-5" "1900,20,-110,19,-5" "1250,200,300,-10,-10" "0,-520,-1050,88,34" "0,330,-770,90,-62" "700,260,-330,150,-50" "0,700,770,90,-88" "0,700,-770,90,-88" "-770,700,0,90,-88"; do v+=(--shot "$s=$out/CTF_Fortress_$i.png"); i=$((i+1)); done
"$app" --no-window --play --map maps/CTF_Fortress.json --renderer Advanced --view-size 1920x1080 --frames 8 "${wait[@]}" "${v[@]}" < /dev/null 2>&1 | grep -iE "panick|error" || true; rm -f "$RUNNER_TEMP/wait.png"
