out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
tar -xJf .github/draw/scene.tar.xz; export HOME="$RUNNER_TEMP/home"
cargo build --release -p fio-app 2>&1 | tail -1; app="$CARGO_TARGET_DIR/release/fio-app"
draw(){ m=$1; shift; a=(); i=0; for s in "$@"; do a+=(--shot "$s=$out/${m}_$i.png"); i=$((i+1)); done
  cp "navigation/$N.json" "navigation/$m.json" 2>/dev/null
  "$app" --no-window --play --map "maps/$m.json" --renderer Advanced --view-size 1920x1080 --frames ${FR:-6} "${a[@]}" < /dev/null 2>&1 | grep -iE "panick|error" || true; }
N=DM_Fan; for m in a0 a1 a2 a3; do draw $m "0,390,0,-90,0" "700,90,-300,-120,8" "-250,470,-900,50,-18"; done
draw rage "850,75,40,5,-2" "1040,70,120,31,-6" "1450,80,440,0,-6" "940,120,-940,-35,-32"
FR=10; draw gib "900,85,30,-2,-6" "900,85,30,-2,-6" "900,85,30,-2,-6" "1000,120,30,-2,-20"
