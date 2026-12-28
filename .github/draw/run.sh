out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
tar -xJf .github/draw/scene.tar.xz; export HOME="$RUNNER_TEMP/home"
cargo build --release -p fio-app 2>&1 | tail -1; app="$CARGO_TARGET_DIR/release/fio-app"
draw(){ m=$1; shift; a=(); i=0; for s in "$@"; do a+=(--shot "$s=$out/${m}_$i.png"); i=$((i+1)); done
  cp "navigation/$N.json" "navigation/$m.json" 2>/dev/null
  "$app" --no-window --play --map "maps/$m.json" --renderer Advanced --view-size 1920x1080 --frames ${FR:-6} "${a[@]}" < /dev/null 2>&1 | grep -iE "panick|error" || true; }
N=DM_Fan; for m in none p2 p3 p4 thick; do draw $m "0,390,0,-90,0" "-250,470,-900,50,-18" "1040,70,120,31,-6" "620,430,640,-142,-12"; done
for n in 1 2; do for m in none p4; do echo "== $m"; "$app" --no-window --play --map maps/$m.json --renderer Advanced --bench 40 --bench-size 1920x1080 --bench-rows quality --shot 0,390,0,-90,0="$out/t.png" < /dev/null 2>&1 | tail -12; done; done | tee "$out/times.txt"
