out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
tar -xJf .github/draw/scene.tar.xz; export HOME="$RUNNER_TEMP/home"
cargo build --release -p fio-app 2>&1 | tail -1; app="$CARGO_TARGET_DIR/release/fio-app"
draw(){ m=$1; shift; a=(); i=0; for s in "$@"; do a+=(--shot "$s=$out/${m}_$i.png"); i=$((i+1)); done
  cp "navigation/$N.json" "navigation/$m.json" 2>/dev/null
  "$app" --no-window --play --map "maps/$m.json" --renderer Advanced --view-size 1920x1080 --frames 6 "${a[@]}" < /dev/null 2>&1 | grep -iE "panick|error" || true; }
N=DM_Atrium; for m in tree_now tree_olive tree_fig; do draw $m "230,650,20,184,-10" "-390,430,-330,48,2" "420,470,300,205,8" "250,186,1130,178,16"; done
N=DM_Fan; for m in a0 a1 a2 caulked; do draw $m "0,390,0,-90,0" "700,90,-300,-120,8" "-250,470,-900,50,-18" "1500,420,-500,200,-8"; done
draw block "300,560,-150,60,-22" "1450,560,-150,80,-24" "300,180,-60,50,-10" "-1000,1350,-1500,45,-35"
for n in 1 2; do for m in a0 a1 a2 caulked; do echo "== $m"; "$app" --no-window --play --map maps/$m.json --renderer Advanced --bench 60 --bench-size 1920x1080 --cam 0,390,0,-90,0 < /dev/null 2>&1 | tail -12; done; done | tee "$out/times.txt"
