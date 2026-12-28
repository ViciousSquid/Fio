out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
tar -xJf .github/draw/scene.tar.xz; export HOME="$RUNNER_TEMP/home"
cargo build --release -p fio-app 2>&1 | tail -1; app="$CARGO_TARGET_DIR/release/fio-app"
draw(){ m=$1; shift; a=(); i=0; for s in "$@"; do a+=(--shot "$s=$out/${m}_$i.png"); i=$((i+1)); done
  cp "navigation/$N.json" "navigation/$m.json" 2>/dev/null
  "$app" --no-window --play --map "maps/$m.json" --renderer Advanced --view-size 1920x1080 --frames ${FR:-6} "${a[@]}" < /dev/null 2>&1 | grep -iE "panick|error" || true; }
cp -R sdk/examples/multiplayer/assets/. assets/; N=DM_Fan
for m in fog0 fog1 fog2 fog3 fog4 fog5; do draw $m "0,390,0,-90,0" "-250,470,-900,50,-18" "620,430,640,-142,-12"; done
tar -xJf .github/draw/coins.tar.xz; N=CTF_Tunnel
for k in A B C; do cp coins/$k/*.png assets/sprites/multiplayer/; cp maps/coins.json maps/coin$k.json; v=(); for i in 1 2 3 4 5 6; do v+=("-2100,130,-1410,225,-10"); done; for i in 1 2 3 4 5 6; do v+=("2050,145,-1385,317,-8"); done
  FR=9 draw coin$k "${v[@]}" "-1960,130,-1330,217,-6" "1900,150,-1230,314,-4"; done
