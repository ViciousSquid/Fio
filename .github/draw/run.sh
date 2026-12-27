# run.sh <folder>: the blood, looked at closely, as it was and as it is
out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
cp -R .github/draw/files/. .
tar -xJf .github/draw/scene.tar.xz
cp -R sdk/examples/multiplayer/assets/. assets/
cat film.rs look.rs >> app/fio-app/src/multiplayer_tests.rs
export HOME="$RUNNER_TEMP/home"
. ./job.env
cp app/fio-app/src/passes/effects.rs now.rs
for v in $VARIANTS; do
  if [ -f "$v.rs" ]; then cp $v.rs app/fio-app/src/passes/effects.rs; touch app/fio-app/src/passes/effects.rs; fi
  cargo test --release -p fio-app --bin fio-app --no-run > "$out/build_$v.txt" 2>&1 || { grep -E "^error" -A12 "$out/build_$v.txt" | head -80; exit 1; }
  bin=$(grep Executable "$out/build_$v.txt" | sed 's/.*(\(.*\))/\1/'); case $bin in /*) ;; *) bin=$PWD/$bin;; esac
  cp "$bin" "$RUNNER_TEMP/look_$v"
done
cd app/fio-app; export CARGO_MANIFEST_DIR=$PWD
for v in $VARIANTS; do FILM_OUT="$out/$v" "$RUNNER_TEMP/look_$v" --exact multiplayer_tests::blood_look --ignored --nocapture > "$out/$v.txt" 2>&1 & done; wait
grep -aE "LOOK|panick" "$out"/*.txt | cut -c1-200
rm -f "$RUNNER_TEMP"/look_*
