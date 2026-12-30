# Is the package what the example is now, and do the games in it run?
o=$1; export RUST_MIN_STACK=8388608; git log --oneline -1
cargo test --release -p fio-app --bins --no-run > "$o/build.txt" 2>&1; echo "[$SECONDS s] built $?"
cargo test --release -p fio-app --bins -- the_package_in_packages_is_up_to_date it_plays_from_the_packages_folder play_with_tests --test-threads=3 > "$o/t.txt" 2>&1; echo "[$SECONDS s] tests $?"
grep -E "^test |^error|panicked" -A3 "$o/t.txt" "$o/build.txt" | cut -c1-300 | head -60
