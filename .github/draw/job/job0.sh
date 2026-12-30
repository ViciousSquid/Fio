export RUST_MIN_STACK=8388608
cargo test --release -p fio-sim --test big_match probe -- --nocapture > "$1/probe.txt" 2>&1; echo "probe: $?"
grep 'bot2\|bot4' "$1/probe.txt" | grep '^big' | cut -c1-120
FIO_WAY=1 FIO_SAYS=1 FIO_ROUNDS=10 cargo test --release -p fio-sim --test big_match far_apart -- --nocapture > "$1/ten.txt" 2>&1; echo "ten: $?"
FIO_SAYS=1 FIO_ROUNDS=2 cargo test -p fio-sim --test big_match far_apart -- --nocapture > "$1/debug.txt" 2>&1; echo "debug: $?"
grep -h '^round' "$1/ten.txt" "$1/debug.txt" | cut -c1-400
grep -E 'panicked' -A3 "$1"/*.txt | cut -c1-500
