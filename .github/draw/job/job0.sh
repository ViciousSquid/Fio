export RUST_MIN_STACK=8388608 RUST_TEST_THREADS=4
cargo test -p fio-sim --lib --tests --no-run > "$1/build.txt" 2>&1; echo "sim builds $?"
cargo test -p fio-diff --test disk_streaming --test play_digest --no-run > "$1/build2.txt" 2>&1; echo "diff builds $?"
( cargo test -p fio-sim --test together > "$1/together.txt" 2>&1; echo "together $?"
  cargo test -p fio-sim --lib > "$1/simlib.txt" 2>&1; echo "sim lib $?"
  for t in big_world_edges; do cargo test -p fio-sim --test $t > "$1/$t.txt" 2>&1; echo "$t $?"; done ) &
( cargo test -p fio-diff --test disk_streaming > "$1/disk.txt" 2>&1; echo "disk $?" ) &
( FIO_SAYS=1 FIO_ROUNDS=10 cargo test -p fio-sim --test big_match -- --nocapture > "$1/big_match.txt" 2>&1; echo "big_match $?" ) &
wait
tail -n 14 "$1/big_match.txt" | cut -c1-600
grep -E '^error|panicked|FAILED|test result' -A3 "$1"/*.txt | cut -c1-300 | head -60
