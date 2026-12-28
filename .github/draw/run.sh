out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
export HOME="$RUNNER_TEMP/home"
cargo build --release -p fio-app 2>&1 | tail -1; app="$CARGO_TARGET_DIR/release/fio-app"
for r in 1 2; do i=0; for s in "-300,560,700,-80,-8" "1200,160,-300,200,-6" "300,120,200,-100,-4"; do echo "== DM_Fan view $i"; "$app" --no-window --play --map maps/DM_Fan.json --renderer Advanced --bench 30 --bench-size 1920x1080 --bench-rows quality --shot "$s=$out/fan_$i.png" < /dev/null 2>&1 | grep -aE "Automatic|panick" | head -4; i=$((i+1)); done; done 2>&1 | tee -a "$out/times.txt"
