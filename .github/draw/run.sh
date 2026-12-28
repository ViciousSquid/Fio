out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
export HOME="$RUNNER_TEMP/home"
cargo build --release -p fio-app 2>&1 | tail -1; app="$CARGO_TARGET_DIR/release/fio-app"
i=0; for s in "-420,70,140,-22,6" "560,20,-392,0,14" "-560,20,-392,180,14" "-1330,420,-1000,150,-8" "-1760,470,-40,180,0" "1760,470,-40,0,0" "-700,-80,-1450,180,4" "0,-40,1080,-90,10" "0,700,900,-90,-24"; do echo "== CTF_Causeway view $i"; "$app" --no-window --play --map maps/CTF_Causeway.json --renderer Advanced --bench 30 --bench-size 1920x1080 --bench-rows quality --shot "$s=$out/cw_$i.png" < /dev/null 2>&1 | grep -aE "Automatic|panick" | head -4; i=$((i+1)); done 2>&1 | tee -a "$out/times.txt"
