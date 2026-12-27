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
# DM_Retro at noon, in the morning, in the evening; and once more, the other way round. With 0, 100 and 500 bodies about.
for r in 2 15 18 18 15 2; do PERF_ROLL=$r PERF_NAME=DM_Retro "$RUNNER_TEMP/fio-tests" --exact multiplayer_tests::map_perf --ignored --nocapture 2>&1 | tee -a "$out/perf_all.txt" | grep -aE "PERF|MUZZLE|BODIES|panick"; done)
rm -f "$RUNNER_TEMP"/fio-now "$RUNNER_TEMP"/fio-tests; ls -la "$out"
