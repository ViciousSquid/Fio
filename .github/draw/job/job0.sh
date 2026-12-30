export RUST_MIN_STACK=8388608 RUST_TEST_THREADS=4
cargo test -p fio-sim -p fio-format --no-fail-fast > "$1/engine.txt" 2>&1; echo "engine $?"
cargo test -p fio-app --bin fio-app --no-run > "$1/build.txt" 2>&1; echo "app builds $?"
B=$(grep -o 'Executable.*(\(.*\))' "$1/build.txt" | sed 's/.*(\(.*\))/\1/' | head -1); case "$B" in /*) ;; *) B="$PWD/$B";; esac
cd app/fio-app
"$B" multiplayer_tests > "$1/multi.txt" 2>&1; echo "multiplayer $?"
"$B" net_ > "$1/net.txt" 2>&1; echo "net $?"
"$B" watching > "$1/watch.txt" 2>&1; echo "watching $?"
for f in "$1"/*.txt; do grep -HE '^error|panicked|^test result: F|FAILED$' -A5 "$f" | sed "s|$1/||" | cut -c1-400 | head -40; done
