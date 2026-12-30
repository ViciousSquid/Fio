export RUST_MIN_STACK=8388608
cargo test --release -p fio-sim --test big_match --no-run
FIO_WAY=1 FIO_SAYS=1 FIO_ROUNDS=1 cargo test --release -p fio-sim --test big_match -- --nocapture > "$1/one.txt" 2>&1; echo "one: $?"
FIO_SAYS=1 FIO_ROUNDS=10 cargo test --release -p fio-sim --test big_match -- --nocapture > "$1/ten.txt" 2>&1; echo "ten: $?"
grep -h '^round' "$1/ten.txt" | cut -c1-400
FIO_SAYS=1 FIO_ROUNDS=2 cargo test -p fio-sim --test big_match -- --nocapture > "$1/debug.txt" 2>&1; echo "debug: $?"
grep -h '^round' "$1/debug.txt" | cut -c1-400
grep -E 'panicked' -A3 "$1"/*.txt | cut -c1-500
# 2
