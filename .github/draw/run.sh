# run.sh <folder>: speed of both maps, films of the portals and of pickups, and the bots' practice.
out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
tar -xJf .github/draw/scene.tar.xz
cp -R sdk/examples/multiplayer/assets/. assets/
export HOME="$RUNNER_TEMP/home"
cargo build --release -p fio-app > "$out/build_app.txt" 2>&1 || { grep -E "^error" -A12 "$out/build_app.txt" | head -60; exit 1; }
cp "$CARGO_TARGET_DIR/release/fio-app" "$RUNNER_TEMP/fio-now"
cat job/film.rs job/perf.rs >> app/fio-app/src/multiplayer_tests.rs
cargo test --release -p fio-app --bin fio-app --no-run > "$out/build.txt" 2>&1 || { grep -E "^error" -A12 "$out/build.txt" | head -80; exit 1; }
bin=$(grep Executable "$out/build.txt" | sed 's/.*(\(.*\))/\1/'); case $bin in /*) ;; *) bin=$PWD/$bin;; esac
cp "$bin" "$RUNNER_TEMP/fio-tests"
root=$PWD
(cd app/fio-app; export CARGO_MANIFEST_DIR=$PWD FILM_OUT="$out"
for m in CTF_Tunnel DM_Retro; do PERF_NAME=$m "$RUNNER_TEMP/fio-tests" --exact multiplayer_tests::map_perf --ignored --nocapture 2>&1 | tee -a "$out/perf_all.txt" | grep -aE "PERF|panick"; done)
f() { n=$1; r=$2; m=$3; k=$4; p=$5; shift 5; "$RUNNER_TEMP/fio-now" --no-window --play --map job/maps/$m.json --renderer $r --view-size 1280x720 --frames $k --play-console notarget "$@" --path "$p" --film "$out/$n.ppm" < /dev/null > "$out/$n.txt" 2>&1; gzip -1 "$out/$n.ppm"; }
f cross_c classic cross 130 "-1818.3,1378.1;2087.3,680.1"
f cross_a advanced cross 130 "-1818.3,1378.1;2087.3,680.1"
f collect_c classic collect 330 "900,-1100" --play-console "hurt !player 60" --play-console "cam third 0"
f collect_1 classic collect 330 "900,-1100" --play-console "hurt !player 60"
[ -f job/train.env ] && . job/train.env
if [ -n "$TRAIN" ]; then
  cd app/fio-app; export CARGO_MANIFEST_DIR=$PWD FIO_TRAIN=practice FIO_TRAIN_MORE=1 FIO_TRAIN_PLAYERS=8
  n=0; for w in CTF_Tunnel DM_Retro; do n=$((n+1)); l=""; [ $w = DM_Retro ] && TRAIN="$TRAIN2"; for d in $TRAIN; do l="$l, $w $d"; done
  FIO_TRAIN_WHERE="${l#, }" FIO_TRAIN_ROUNDS=4 FIO_TRAIN_SECONDS=240 FIO_TRAIN_SEED=6$n FIO_TRAIN_OUT="$out/know_$w.json" "$RUNNER_TEMP/fio-tests" --exact multiplayer_training::trains_the_bots --ignored --nocapture > "$out/practice_$w.txt" 2>&1; tail -3 "$out/practice_$w.txt"; done
fi
rm -f "$RUNNER_TEMP"/fio-now "$RUNNER_TEMP"/fio-tests; ls -la "$out"
