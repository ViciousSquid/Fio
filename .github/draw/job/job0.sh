export RUST_MIN_STACK=8388608
cargo test --release -p fio-sim --test big_match probe -- --nocapture > "$1/probe.txt" 2>&1; echo "probe: $?"
grep -v Compiling "$1/probe.txt" | cut -c1-900
