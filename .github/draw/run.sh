out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 RUST_MIN_STACK=8388608
export HOME="$RUNNER_TEMP/home"; [ -f .github/draw/state.txt ] && cp .github/draw/state.txt "$out/state.txt"
cargo test --release -p fio-app --bin fio-app --no-run > "$out/build.txt" 2>&1 || { grep -E "^error" -A12 "$out/build.txt" | head -80; exit 1; }
bin=$(grep Executable "$out/build.txt" | sed 's/.*(\(.*\))/\1/'); case $bin in /*) ;; *) bin=$PWD/$bin;; esac
for v in reactor=1300,-540,1500,187,-5 reactor_floor=560,-890,1420,184,12 promenade=900,110,-1000,-140,2 bridge=700,110,-1700,-100,4 control=-2250,440,640,180,2 atrium=0,-60,420,-90,24 mezzanine=-1500,430,140,-60,-8; do name=${v%%=*}; echo "== DM_Station $name"; "$bin" --no-window --play --map maps/DM_Station.json --renderer Advanced --bench 30 --bench-size 1920x1080 --bench-rows quality --shot "${v#*=}=$out/st_$name.png" < /dev/null 2>&1 | grep -aE "Automatic|panick" | head -4; done 2>&1 | tee "$out/times.txt"
new=$PWD/.github/draw/new.txt
n=$(sysctl -n hw.ncpu); hand=$PWD/.github/draw/hand.txt; echo "cores $n"
cd app/fio-app; export CARGO_MANIFEST_DIR=$PWD
# The new table against the one in the package, 24 rounds in 7 places, both ways round: 336 matches, none seen in training.
time FIO_TRAIN=compare FIO_TRAIN_WITH=$new FIO_TRAIN_ROUNDS=24 FIO_TRAIN_SEED=77 FIO_TRAIN_PLAYERS=$((n>3?n-2:n)) nice -n 10 "$bin" --exact multiplayer_training::trains_the_bots --ignored --nocapture 2>&1 | tee "$out/train.txt" | grep -aE "ALL|pairs|panick"
