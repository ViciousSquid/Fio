out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
tar -xJf .github/draw/scene.tar.xz; export HOME="$RUNNER_TEMP/home"
cargo build --release -p fio-app 2>&1 | tail -1; app="$CARGO_TARGET_DIR/release/fio-app"
draw(){ m=$1; shift; a=(); i=0; for s in "$@"; do a+=(--shot "$s=$out/${m}_$i.png"); i=$((i+1)); done
  cp "navigation/$N.json" "navigation/$m.json" 2>/dev/null
  "$app" --no-window --play --map "maps/$m.json" --renderer Advanced --view-size 1920x1080 --frames 6 "${a[@]}" < /dev/null 2>&1 | grep -iE "panick|error" || true; }
N=DM_Atrium; draw atrium "-330,470,-60,18,14" "-390,430,-330,48,2" "230,650,20,184,-10" "420,470,300,205,8" "420,640,-420,140,-6" "-330,820,380,-50,-14" "100,60,430,-110,6"
for n in 1 2; do for m in a0 a3 caulked; do echo "== $m"; "$app" --no-window --play --map maps/$m.json --renderer Advanced --bench 40 --bench-size 1920x1080 --bench-rows quality --shot 0,390,0,-90,0="$out/t.png" < /dev/null 2>&1 | tail -12; done; done | tee "$out/times.txt"
