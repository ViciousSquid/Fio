# run.sh <folder>: pictures of the characters' shadows, a bot followed, and the speed of many flyers.
out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
tar -xJf .github/draw/scene.tar.xz
export HOME="$RUNNER_TEMP/home"
cat job/more.rs >> app/fio-app/src/multiplayer_tests.rs
cargo build --release -p fio-app > "$out/build_app.txt" 2>&1 || { grep -E "^error" -A12 "$out/build_app.txt" | head -60; exit 1; }
cargo test --release -p fio-app --bin fio-app --no-run > "$out/build.txt" 2>&1 || { grep -E "^error" -A12 "$out/build.txt" | head -80; exit 1; }
bin=$(grep Executable "$out/build.txt" | sed 's/.*(\(.*\))/\1/'); case $bin in /*) ;; *) bin=$PWD/$bin;; esac
app="$CARGO_TARGET_DIR/release/fio-app"
cd app/fio-app; export CARGO_MANIFEST_DIR=$PWD FILM_OUT="$out"
t() { "$bin" --exact multiplayer_tests::$1 --ignored --nocapture 2>&1 | tee -a "$out/all.txt" | grep -aE "FLYERS|BOTS|panick" -A3; }
SPITLIGHTS=48 t follow_bot
for n in 10 50 100; do for l in "0 0" "48 0" "500 0" "48 1"; do set -- $l; FLYERS=$n SPITLIGHTS=$1 SHADE=$2 t flyers_perf; done; done
cd "$out" && for f in *.ppm; do sips -s format png "$f" --out "${f%.ppm}.png" > /dev/null 2>&1 && rm "$f"; done; ls | wc -l
