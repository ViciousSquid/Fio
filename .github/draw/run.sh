# Films: a match with somebody bursting before the camera, and the wave of the Sml health.
out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 RUST_MIN_STACK=8388608
root=$PWD; export HOME="$RUNNER_TEMP/home"
cargo build --release -p fio-app > "$out/build_app.txt" 2>&1 || { grep -E "^error" -A12 "$out/build_app.txt" | head -80; exit 1; }
app="$CARGO_TARGET_DIR/release/fio-app"
perl -0pe 'BEGIN{open F,"<.github/draw/wave.txt";local $/;$w=<F>} s/("things": ?\[)/$1$w/' maps/DM_Overgrown.json > maps/Wave.json
for q in a=540,90,-1340,-4,-22 b=700,90,-1290,-63,-32; do
"$app" --no-window --play --map maps/Wave.json --renderer Advanced --view-size 1280x720 --frames 260 --shot "${q#*=}=$out/wave_${q%%=*}.png" --film "$out/wave_${q%%=*}.ppm" < /dev/null >> "$out/log.txt" 2>&1
gzip -1 "$out/wave_${q%%=*}.ppm"; done
rm maps/Wave.json
cp -R sdk/examples/multiplayer/assets/. assets/
cat .github/draw/burst.rs >> app/fio-app/src/multiplayer_tests.rs
cargo test --release -p fio-app --bin fio-app --no-run > "$out/build.txt" 2>&1 || { grep -E "^error" -A12 "$out/build.txt" | head -80; exit 1; }
bin=$(grep Executable "$out/build.txt" | tail -1 | sed 's/.*(\(.*\))/\1/'); case $bin in /*) ;; *) bin=$PWD/$bin;; esac
cd app/fio-app; export CARGO_MANIFEST_DIR=$PWD
FILM_MAP=DM_Retro FILM_SEED=11 FILM_CLIPS=2 FILM_PRE=100 FILM_POST=380 FILM_LOOK=9000 FILM_OUT="$out/lens" "$bin" --exact multiplayer_tests::film_practice --ignored --nocapture 2>&1 | grep -aE "FILM|panick" | tee "$out/lens.txt"
