export RUST_MIN_STACK=8388608 RUST_TEST_THREADS=4
cargo test -p fio-app --bin fio-app --no-run > "$1/build.txt" 2>&1; echo "app builds $?"
B=$(grep -o 'Executable.*(\(.*\))' "$1/build.txt" | sed 's/.*(\(.*\))/\1/' | head -1); case "$B" in /*) ;; *) B="$PWD/$B";; esac
cd app/fio-app
"$B" multiplayer_tests::each_at > "$1/each.txt" 2>&1; echo "each $?"
"$B" net_ > "$1/net.txt" 2>&1; echo "net $?"
FIO_CROSS_OUT="$1/mac" "$B" a_recorded_match --nocapture > "$1/record.txt" 2>&1; echo "record $?"
for r in 0 1 2 3; do for k in 1 2 3 4; do n=$((r*4+k)); ( FIO_SEED=$(( (n-1)/2 )) "$B" net_play::tests::death --nocapture > "$1/dm$n.txt" 2>&1; echo "dm $n: $?" ) & done; wait; done
for k in 1 2 3 4; do ( export FIO_LAN_MINUTES=2 FIO_LAN_SEED=$((k*7919)); [ $k -gt 2 ] && export FIO_LAN_LOST=$((k+1)); "$B" two_programs_play --nocapture > "$1/two$k.txt" 2>&1; echo "two programs $k: $?" ) & done; wait
grep -h "digests the same\|ticks, at" "$1"/*.txt | cut -c1-200
for f in "$1"/*.txt; do grep -HE '^error|panicked|FAILED$' -A6 "$f" | sed "s|$1/||" | cut -c1-500 | head -20; done
