out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 RUST_MIN_STACK=8388608
cp -R sdk/examples/multiplayer/assets/. assets/; export HOME="$RUNNER_TEMP/home"
cat .github/draw/burst.rs >> app/fio-app/src/multiplayer_tests.rs
cargo test --release -p fio-app --bin fio-app --no-run > "$out/build.txt" 2>&1 || { grep -E "^error" -A12 "$out/build.txt" | head -80; exit 1; }
bin=$(grep Executable "$out/build.txt" | sed 's/.*(\(.*\))/\1/'); case $bin in /*) ;; *) bin=$PWD/$bin;; esac
cd app/fio-app; export CARGO_MANIFEST_DIR=$PWD
for m in DM_Retro CTF_Tunnel; do FILM_MAP=$m FILM_SEED=11 FILM_CLIPS=3 FILM_PRE=60 FILM_POST=110 FILM_LOOK=9000 FILM_OUT="$out/$m" "$bin" --exact multiplayer_tests::film_practice --ignored --nocapture 2>&1 | grep -aE "FILM|panick" | tee "$out/$m.txt"; done
