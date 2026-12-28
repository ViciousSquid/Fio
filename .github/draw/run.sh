out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
tar -xJf .github/draw/scene.tar.xz; export HOME="$RUNNER_TEMP/home"
cargo build --release -p fio-app 2>&1 | tail -1; app="$CARGO_TARGET_DIR/release/fio-app"
draw(){ m=$1; shift; a=(); i=0; for s in "$@"; do a+=(--shot "$s=$out/${m}_$i.png"); i=$((i+1)); done
  cp "navigation/$N.json" "navigation/$m.json" 2>/dev/null
  "$app" --no-window --play --map "maps/$m.json" --renderer Advanced --view-size 1920x1080 --frames ${FR:-6} "${a[@]}" < /dev/null 2>&1 | grep -iE "panick|error" || true; }
N=DM_Fan; for m in a3 a4; do draw $m "0,390,0,-90,0" "700,90,-300,-120,8" "-250,470,-900,50,-18"; done
cp maps/DM_Fan.json maps/fan.json; cp maps/DM_Retro.json maps/retro.json
draw fan "1088,95,-800,-90,-10" "60,430,440,0,-8" "620,430,640,-142,-12"
N=DM_Retro; draw retro "-520,450,-840,180,-10" "-780,450,-560,-90,-12" "-560,450,-620,-135,-10"
N=DM_Fan; for n in 6 14 30; do FR=$n; cp maps/gib.json maps/gib$n.json; draw gib$n "940,110,20,0,-8"; done
