export RUST_MIN_STACK=8388608 RUST_TEST_THREADS=4
cargo test -p fio-sim --test together -- --nocapture > "$1/together.txt" 2>&1; echo "together $?"
cargo test -p fio-sim --lib together > "$1/lib.txt" 2>&1; echo "lib $?"
cargo test -p fio-app --bin fio-app --no-run > "$1/build.txt" 2>&1; echo "app builds $?"
cargo test -p fio-app --bin fio-app -- net_play net_ui net_same hud > "$1/app.txt" 2>&1; echo "app $?"
for f in together lib build app; do grep -E '^error|panicked|FAILED|^test result|ticks, Way' -A5 "$1/$f.txt" | cut -c1-330 | head -60; done
