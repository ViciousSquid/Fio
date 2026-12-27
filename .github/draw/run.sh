# run.sh <folder>: a practice match of the bots on film, and practice without pictures.
out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
cp -R .github/draw/files/. .
tar -xJf .github/draw/scene.tar.xz
cp -R sdk/examples/multiplayer/assets/. assets/
cat film.rs >> app/fio-app/src/multiplayer_tests.rs
export HOME="$RUNNER_TEMP/home"
cargo test --release -p fio-app --bin fio-app --no-run > "$out/build.txt" 2>&1 || { grep -E "^error" -A12 "$out/build.txt" | head -80; exit 1; }
bin=$(grep Executable "$out/build.txt" | sed 's/.*(\(.*\))/\1/')
case $bin in /*) ;; *) bin=$PWD/$bin;; esac
cargo test --release -p fio-sim --test characters > "$out/characters.txt" 2>&1; grep -aE "^test |test result|panicked" "$out/characters.txt"
cd app/fio-app; export CARGO_MANIFEST_DIR=$PWD
. ../../job.env
sysctl -n hw.ncpu
if [ -n "$FILM_MAP" ]; then FILM_OUT="$out/film" "$bin" --exact multiplayer_tests::film_practice --ignored --nocapture 2>&1 | tee "$out/film.txt" | grep -aE "FILM|panick|error" | head -80; fi
if [ -n "$FIO_TRAIN" ]; then
  for n in $SEEDS; do FIO_TRAIN_SEED=$n FIO_TRAIN_OUT="$out/practice_$n.json" "$bin" --exact multiplayer_training::trains_the_bots --ignored --nocapture > "$out/practice_$n.txt" 2>&1 & done; wait
fi
ls "$out" | head -40
