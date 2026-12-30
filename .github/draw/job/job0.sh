git apply .github/draw/job/files/print.patch; echo "print patch $?"
export RUST_MIN_STACK=8388608 RUST_TEST_THREADS=4
cargo test -p fio-app --bin fio-app --no-run > "$1/build.txt" 2>&1; echo "app builds $?"
cargo test -p fio-net > "$1/net_lib.txt" 2>&1; echo "fio-net $?"
B=$(grep -o 'Executable.*main.rs (\(.*\))' "$1/build.txt" | sed 's/.*(\(.*\))/\1/' | head -1); case "$B" in /*) ;; *) B="$PWD/$B";; esac; echo "bin $B"
cd app/fio-app
for r in 1 2 3; do
  ( "$B" a_beginning_that_is_lost --nocapture > "$1/lost$r.txt" 2>&1; echo "lost $r: $?" ) &
  ( "$B" bots_that_come_and_go --nocapture > "$1/bots$r.txt" 2>&1; echo "bots $r: $?" ) &
  ( "$B" flags_with_bots_is --nocapture > "$1/flags$r.txt" 2>&1; echo "flags $r: $?" ) &
  wait
done
"$B" net_play > "$1/net.txt" 2>&1; echo "net tests $?"
grep -h 'BEGIN\|BEGUN\|digests the same' "$1"/flags*.txt "$1"/bots1.txt | cut -c1-300
grep -E '^error|panicked|FAILED|test result' -A4 "$1"/*.txt | cut -c1-500 | head -60
# on b0d54f75
