out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
tar -xJf .github/draw/scene.tar.xz; export HOME="$RUNNER_TEMP/home"
cargo build --release -p fio-app 2>&1 | tail -1; app="$CARGO_TARGET_DIR/release/fio-app"
draw(){ m=$1; shift; a=(); i=0; for s in "$@"; do a+=(--shot "$s=$out/${m}_$i.png"); i=$((i+1)); done
  cp "navigation/$N.json" "navigation/$m.json" 2>/dev/null
  "$app" --no-window --play --map "maps/$m.json" --renderer Advanced --view-size 1920x1080 --frames ${FR:-6} "${a[@]}" < /dev/null 2>&1 | grep -iE "panick|error" || true; }
N=DM_Atrium; draw DM_Atrium "450,90,-540,-55,-10" "-180,90,540,172,-10" "-60,90,560,88,-6" "470,90,540,95,-6" "455,284,-570,-75,-10" "-330,284,500,160,-18" "520,284,330,20,-4" "420,460,-560,-95,-8" "-60,460,560,80,-10" "500,460,470,5,-4" "490,636,500,92,-6" "440,636,-500,-38,-6" "500,820,350,85,-4" "290,812,480,85,-10" "-50,812,560,92,-8" "-380,812,470,-105,-20"
