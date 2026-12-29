# Films: the lens with water on it and with blood of three strengths, over two maps, and somebody bursting before the camera.
out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 RUST_MIN_STACK=8388608
export HOME="$RUNNER_TEMP/home"
cp -R sdk/examples/multiplayer/assets/. assets/
cat .github/draw/burst.rs >> app/fio-app/src/multiplayer_tests.rs
cargo test --release -p fio-app --bin fio-app --no-run > "$out/build.txt" 2>&1 || { grep -E "^error" -A12 "$out/build.txt" | head -80; exit 1; }
bin=$(grep Executable "$out/build.txt" | tail -1 | sed 's/.*(\(.*\))/\1/'); case $bin in /*) ;; *) bin=$PWD/$bin;; esac
cd app/fio-app; export CARGO_MANIFEST_DIR=$PWD
FILM_MAP=DM_Fan FILM_AT=-280,130,280,20,2 FILM_OUT="$out/fan" "$bin" --exact multiplayer_tests::film_lens --ignored --nocapture 2>&1 | grep -aE "FILM|panick" | tee "$out/fan.txt"
FILM_MAP=DM_Retro FILM_AT=-60,450,-300,40,-12 FILM_OUT="$out/retro" "$bin" --exact multiplayer_tests::film_lens --ignored --nocapture 2>&1 | grep -aE "FILM|panick" | tee "$out/retro.txt"
