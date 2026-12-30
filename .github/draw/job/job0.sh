out=$1; cargo test --release -p fio-app --bin fio-app --no-run > "$out/build.txt" 2>&1 || { grep -E "error" -A14 "$out/build.txt" | head -80; exit 1; }
bin="$CARGO_TARGET_DIR/$(grep -ao 'release/deps/fio_app-[0-9a-f]*' "$out/build.txt" | tail -1)"; [ -x "$bin" ] || bin=$(grep -ao '(.*fio_app-[0-9a-f]*)' "$out/build.txt" | tail -1 | tr -d '()'); uptime
RUST_MIN_STACK=16777216 FILM_OUT="$out/pics" FILM_SECS=40 "$bin" --exact multiplayer_tests::pics_bigworld --ignored --nocapture > "$out/run.txt" 2>&1; grep -aE "^BW|panick|test result" -A1 "$out/run.txt" | head -60; uptime
