out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
tar -xJf .github/draw/scene.tar.xz; export HOME="$RUNNER_TEMP/home"
cargo build --release -p fio-app 2>&1 | tail -1; app="$CARGO_TARGET_DIR/release/fio-app"
draw(){ m=$1; shift; a=(); i=0; for s in "$@"; do a+=(--shot "$s=$out/${m}_$i.png"); i=$((i+1)); done
  cp "navigation/$N.json" "navigation/$m.json" 2>/dev/null
  "$app" --no-window --play --map "maps/$m.json" --renderer Advanced --view-size 1920x1080 --frames ${FR:-6} "${a[@]}" < /dev/null 2>&1 | grep -iE "panick|error" || true; }
N=DM_Atrium; draw DM_Atrium "430,90,-470,-88,-8" "-250,90,480,170,-12" "-260,90,-600,180,-12" "420,90,500,88,-6" "560,130,-600,135,-16" "380,100,620,-100,-10" "420,284,-450,-90,-8" "450,284,-560,-30,-6" "20,284,-530,200,-14" "-280,284,500,170,-12" "540,290,650,-120,-10" "-250,284,480,95,-5" "420,460,-480,-90,-6" "440,460,-560,-40,-10" "0,460,-480,215,-14" "560,464,-560,120,-10" "-100,460,500,85,-6" "480,636,470,88,-6" "430,636,560,20,-4" "20,636,-540,205,-12" "430,636,-470,-30,-6" "345,820,-380,90,-14" "-300,812,600,-110,-14" "230,812,450,75,-6" "-50,812,480,90,-4" "60,812,-470,-70,-4" "-280,812,-440,-120,-12"
