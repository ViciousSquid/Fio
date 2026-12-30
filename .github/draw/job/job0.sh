export RUST_MIN_STACK=8388608 RUST_TEST_THREADS=4
cargo test --release -p fio-app --bin fio-app --no-run > "$1/build.txt" 2>&1; echo "app builds $?"
B=$(grep -o 'Executable.*(\(.*\))' "$1/build.txt" | sed 's/.*(\(.*\))/\1/' | head -1); case "$B" in /*) ;; *) B="$PWD/$B";; esac
# (The package the matches were recorded with: another is refused.)
git fetch -q --depth 1 origin ea9ea876315dc9f34c6d0a45ede70042ff4f6c4c && git show ea9ea876315dc9f34c6d0a45ede70042ff4f6c4c:packages/Multiplayer.fiopak > packages/Multiplayer.fiopak; echo "the package $?"; shasum packages/Multiplayer.fiopak
IN="$RUNNER_TEMP/lan2-in"; mkdir -p "$IN/linux"; cp .github/draw/job/files/*.match "$IN/linux/"
cd app/fio-app
FIO_CROSS_IN="$IN" "$B" a_match_from_another_system --nocapture > "$1/cross.txt" 2>&1; echo "from Linux $?"
"$B" multiplayer_tests::each_at > "$1/each.txt" 2>&1; echo "each $?"
"$B" net_ > "$1/net.txt" 2>&1; echo "net $?"
FIO_CROSS_OUT="$1/mac" "$B" a_recorded_match --nocapture > "$1/record.txt" 2>&1; echo "record $?"
# Two programs, in real time, side by side; three of them with a bad way between.
for k in 1 2 3 4 5 6; do ( export FIO_LAN_MINUTES=2.5 FIO_LAN_SEED=$((k*7919)); [ $k -gt 3 ] && export FIO_LAN_LOST=$((k-2)); "$B" two_programs_play --nocapture > "$1/two$k.txt" 2>&1; echo "two programs $k: $?" ) & done; wait
rm -rf "$IN"
grep -h "digests the same\|ticks, at" "$1"/*.txt | cut -c1-200
for f in "$1"/*.txt; do grep -HE '^error|panicked|FAILED$' -A6 "$f" | sed "s|$1/||" | cut -c1-500 | head -40; done
