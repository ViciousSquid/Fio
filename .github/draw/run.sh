out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
tar -xJf .github/draw/scene.tar.xz; export HOME="$RUNNER_TEMP/home"; cat job/more.rs >> app/fio-app/src/multiplayer_tests.rs
cargo test --release -p fio-app --bin fio-app --no-run > "$out/build.txt" 2>&1 || { grep -E "^error" -A12 "$out/build.txt" | head -80; exit 1; }
bin=$(grep Executable "$out/build.txt" | sed 's/.*(\(.*\))/\1/'); case $bin in /*) ;; *) bin=$PWD/$bin;; esac
cargo build --release -p fio-app 2>&1 | tail -1; app="$CARGO_TARGET_DIR/release/fio-app"
while IFS=$'\t' read -r map size shots; do
  a=(); IFS=$'\t' read -ra list <<< "$shots"; for s in "${list[@]}"; do a+=(--shot "${s#*:}=$out/${s%%:*}.png"); done
  "$app" --no-window --play --map "maps/$map" --renderer Advanced --view-size "$size" --frames 6 "${a[@]}" < /dev/null 2>&1 | grep -iE "panick|error|wrote" || true
done < jobs.tsv
cd app/fio-app; export CARGO_MANIFEST_DIR=$PWD FILM_OUT="$out"
for n in 1 2; do for m in old shaft; do MAP=$m "$bin" --exact multiplayer_tests::map_perf --ignored --nocapture 2>&1 | grep -aE "MAPPERF|panick" -A2 | tee -a "$out/times.txt"; done; done
