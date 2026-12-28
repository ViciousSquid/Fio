out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 RUST_MIN_STACK=8388608
export HOME="$RUNNER_TEMP/home"; [ -f .github/draw/state.txt ] && cp .github/draw/state.txt "$out/state.txt"
cargo test --release -p fio-app --bin fio-app --no-run > "$out/build.txt" 2>&1 || { grep -E "^error" -A12 "$out/build.txt" | head -80; exit 1; }
bin=$(grep Executable "$out/build.txt" | sed 's/.*(\(.*\))/\1/'); case $bin in /*) ;; *) bin=$PWD/$bin;; esac
i=0; for s in "-420,70,140,-22,6" "-760,-90,-1470,176,3" "-700,-90,860,180,3" "760,-90,-1470,4,3" "-1430,-80,-900,92,8" "-1760,470,-40,180,0" "0,700,900,-90,-24"; do echo "== CTF_Causeway view $i"; "$bin" --no-window --play --map maps/CTF_Causeway.json --renderer Advanced --bench 30 --bench-size 1920x1080 --bench-rows quality --shot "$s=$out/cave_$i.png" < /dev/null 2>&1 | grep -aE "Automatic|panick" | head -4; i=$((i+1)); done 2>&1 | tee "$out/times.txt"
n=$(sysctl -n hw.ncpu); hand=$PWD/.github/draw/hand.txt; echo "cores $n"
cd app/fio-app; export CARGO_MANIFEST_DIR=$PWD
# 36 tries in 7 places, both ways round: 504 matches a generation; ten: 5,040.
time FIO_TRAIN=train FIO_TRAIN_FROM=$hand FIO_TRAIN_OUT="$out/brain.txt" FIO_TRAIN_STATE="$out/state.txt" FIO_TRAIN_MINUTES=${MIN:-50} FIO_TRAIN_TRIES=36 FIO_TRAIN_GENERATIONS=10 FIO_TRAIN_PLAYERS=$((n>3?n-2:n)) nice -n 10 "$bin" --exact multiplayer_training::trains_the_bots --ignored --nocapture 2>&1 | tee "$out/train.txt" | grep -aE "generation|panick|SCORE"
