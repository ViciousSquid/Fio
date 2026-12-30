export RUST_MIN_STACK=8388608
FIO_SAYS=1 FIO_ROUNDS=10 cargo test --release -p fio-sim --test big_match -- --nocapture > "$1/big_match_release.txt" 2>&1; echo "release, 10 rounds: $?"
grep -h '^round' "$1/big_match_release.txt" | cut -c1-400
FIO_SAYS=1 FIO_ROUNDS=4 cargo test -p fio-sim --test big_match -- --nocapture > "$1/big_match.txt" 2>&1; echo "debug, 4 rounds: $?"
grep -h '^round' "$1/big_match.txt" | cut -c1-400
grep -E '^error|panicked|FAILED|test result' -A5 "$1"/*.txt | cut -c1-500 | head -40
# again
