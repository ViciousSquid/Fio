out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
tar -xJf .github/draw/scene.tar.xz; export HOME="$RUNNER_TEMP/home"
cargo build --release -p fio-app 2>&1 | tail -1; app="$CARGO_TARGET_DIR/release/fio-app"
draw(){ m=$1; shift; a=(); i=0; for s in "$@"; do a+=(--shot "$s=$out/${m}_$i.png"); i=$((i+1)); done
  cp "navigation/$N.json" "navigation/$m.json" 2>/dev/null
  "$app" --no-window --play --map "maps/$m.json" --renderer Advanced --view-size 1920x1080 --frames ${FR:-6} "${a[@]}" < /dev/null 2>&1 | grep -iE "panick|error" || true; }
cp -R sdk/examples/multiplayer/assets/. assets/; tar -xJf .github/draw/coins.tar.xz; N=CTF_Tunnel
for k in A B C; do cp coins/$k/*.png assets/sprites/multiplayer/; cp maps/coins.json maps/coin$k.json; v=(); for i in 1 2 3 4 5 6 7 8; do v+=("-2050,95,-1400,217,-6"); done; for i in 1 2 3 4 5 6 7 8; do v+=("2010,95,-1370,320,-6"); done
  FR=9 draw coin$k "${v[@]}" "-1500,130,-1100,211,-3" "1500,130,-1100,329,-3"; done
N=DM_Atrium; draw DM_Atrium "300,95,-520,180,16" "560,95,-560,190,20" "440,95,480,60,20" "-130,95,-560,-3,18" "440,270,150,90,18" "520,270,-560,180,14" "-330,270,520,60,20" "470,446,60,-90,16" "-60,446,480,-160,16" "560,446,-560,180,12" "560,622,-560,170,18" "260,622,540,180,18" "-380,622,540,0,18" "0,798,-540,180,18" "520,798,250,95,18" "480,798,-300,90,14" "-200,798,560,170,16" "700,270,300,45,14" "-250,630,800,90,16" "690,95,330,90,18"
