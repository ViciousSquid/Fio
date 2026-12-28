out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
tar -xJf .github/draw/scene.tar.xz; export HOME="$RUNNER_TEMP/home"
cargo build --release -p fio-app 2>&1 | tail -1; app="$CARGO_TARGET_DIR/release/fio-app"
draw(){ m=$1; shift; a=(); i=0; for s in "$@"; do a+=(--shot "$s=$out/${m}_$i.png"); i=$((i+1)); done
  cp "navigation/$N.json" "navigation/$m.json" 2>/dev/null
  "$app" --no-window --play --map "maps/$m.json" --renderer Advanced --view-size 1920x1080 --frames ${FR:-6} "${a[@]}" < /dev/null 2>&1 | grep -iE "panick|error" || true; }
cp -R sdk/examples/multiplayer/assets/. assets/
N=DM_Atrium; draw DM_Atrium "512,92,640,-120,-3" "416,92,-64,160,-3" "192,92,544,-60,-3" "-160,92,-192,40,-3" "-320,268,512,-50,-3" "416,268,608,-120,-3" "-64,268,-352,100,-3" "384,268,64,90,-3" "-160,444,512,-60,-3" "192,444,544,-100,-3" "416,444,-224,110,-3" "512,444,640,-120,-3" "-64,620,-352,100,-3" "-352,620,512,-50,-3" "448,620,512,-160,-3" "512,620,32,-170,-3" "-288,796,512,-60,-3" "-352,796,0,0,-3" "416,796,-416,130,-3" "224,796,448,-110,-3" "-360,830,-440,48,-22" "40,900,-600,95,-40" "340,150,-60,170,-12" "-150,40,-60,55,48" "640,268,470,-8,-6" "-60,470,-330,60,4" "-420,92,420,-30,-2"
# 0.7916796409430124
