export RUST_MIN_STACK=8388608 RUST_TEST_THREADS=4
cargo test -p fio-app --bin fio-app --test big_match_scene --no-run > "$1/build.txt" 2>&1; echo "app builds $?"
cargo test -p fio-sim --lib --tests --no-run > "$1/build2.txt" 2>&1; echo "sim builds $?"
B=$(grep -o 'Executable.*main.rs (\(.*\))' "$1/build.txt" | sed 's/.*(\(.*\))/\1/' | head -1); case "$B" in /*) ;; *) B="$PWD/$B";; esac; echo "bin $B"
cargo test -p fio-net > "$1/net_lib.txt" 2>&1; echo "fio-net $?"
cargo test -p fio-app --test big_match_scene -- --nocapture > "$1/scene.txt" 2>&1; echo "big_match_scene $?"
( FIO_SAYS=1 FIO_ROUNDS=10 cargo test -p fio-sim --test big_match -- --nocapture > "$1/big_match.txt" 2>&1; echo "sim big_match $?"
  cargo test -p fio-sim --lib --test together --test big_world_edges > "$1/sim.txt" 2>&1; echo "sim tests $?" ) &
( cd app/fio-app; "$B" net_play > "$1/net.txt" 2>&1; echo "net tests $?" ) &
wait
cd app/fio-app
for r in 1 2 3; do
  ( "$B" a_big_world --nocapture > "$1/big$r.txt" 2>&1; echo "big match $r: $?" ) &
  ( "$B" bots_that_come_and_go --nocapture > "$1/bots$r.txt" 2>&1; echo "bots $r: $?" ) &
  wait
done
cd ../..
cargo test --release -p fio-app --test big_match_scene -- --ignored --nocapture > "$1/cost.txt" 2>&1; echo "cost $?"
grep -h '^round' "$1/big_match.txt" | cut -c1-400
tail -n 9 "$1/cost.txt"
grep -E '^error|panicked|FAILED|test result' -A4 "$1"/*.txt | cut -c1-400 | head -80
