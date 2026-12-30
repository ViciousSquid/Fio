export RUST_MIN_STACK=8388608 RUST_TEST_THREADS=4
cargo test -p fio-app --bin fio-app --lib --tests --no-run > "$1/build.txt" 2>&1; echo "app builds $?"
B=$(grep -o 'Executable.*main.rs (\(.*\))' "$1/build.txt" | sed 's/.*(\(.*\))/\1/' | head -1); case "$B" in /*) ;; *) B="$PWD/$B";; esac; echo "bin $B"
cargo test -p fio-app --test big_match_scene -- --nocapture > "$1/scene.txt" 2>&1; echo "big_match_scene $?"
( cargo test -p fio-app --lib --test disk_streaming --test frame_rows --test smooth_scene > "$1/applib.txt" 2>&1; echo "app lib $?" ) &
( cd app/fio-app; "$B" a_big_world --nocapture > "$1/big0.txt" 2>&1; echo "big match 0: $?"
  "$B" net_play > "$1/net.txt" 2>&1; echo "net tests $?"
  "$B" console view limit > "$1/console.txt" 2>&1; echo "console tests $?" ) &
wait
cd app/fio-app
for r in 1 2 3; do for k in 1 2 3; do n=$(( (r-1)*3+k ))
  ( "$B" a_big_world --nocapture > "$1/big$n.txt" 2>&1; echo "big match $n: $?" ) & done; wait; done
cd ../..
cargo test --release -p fio-app --test big_match_scene -- --ignored --nocapture > "$1/cost.txt" 2>&1; echo "cost $?"
grep -hE 'play-big|at most' "$1"/big*.txt | cut -c1-260
tail -n 9 "$1/cost.txt"
grep -E '^error|panicked|FAILED|test result' -A3 "$1"/*.txt | cut -c1-300 | head -60
