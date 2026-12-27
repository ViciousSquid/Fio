# run.sh <folder>: frame times of maps in a match
out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
cp -R .github/draw/files/. .
tar -xJf .github/draw/scene.tar.xz
cp -R sdk/examples/multiplayer/assets/. assets/
cat film.rs perf.rs >> app/fio-app/src/multiplayer_tests.rs
export HOME="$RUNNER_TEMP/home"
cargo test --release -p fio-app --bin fio-app --no-run > "$out/build.txt" 2>&1 || { grep -E "^error" -A12 "$out/build.txt" | head -80; exit 1; }
bin=$(grep Executable "$out/build.txt" | sed 's/.*(\(.*\))/\1/'); case $bin in /*) ;; *) bin=$PWD/$bin;; esac
cd app/fio-app; export CARGO_MANIFEST_DIR=$PWD
for m in $(cat ../../perf.lst); do cp ../../maps/$m.json ../../sdk/examples/multiplayer/maps/CTF_Tunnel.json
PERF_NAME=$m "$bin" --exact multiplayer_tests::map_perf --ignored --nocapture 2>&1 | tee -a "$out/perf_all.txt" | grep -aE "PERF|panick"; done
