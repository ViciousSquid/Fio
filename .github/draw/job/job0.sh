export RUST_MIN_STACK=8388608 RUST_TEST_THREADS=4
cargo test -p fio-app --bin fio-app --no-run > "$1/build.txt" 2>&1; echo "app builds $?"
B=$(grep -o 'Executable.*(\(.*\))' "$1/build.txt" | sed 's/.*(\(.*\))/\1/' | head -1); case "$B" in /*) ;; *) B="$PWD/$B";; esac
cd app/fio-app
"$B" net_play::tests::a_bad --nocapture > "$1/bad.txt" 2>&1; echo "bad $?"
# The bot matches ten times each, three at a time.
for r in 1 2 3 4; do for k in 1 2 3; do n=$(( (r-1)*3+k )); [ $n -gt 10 ] && continue
  ( "$B" net_play::tests::death --nocapture > "$1/dm$n.txt" 2>&1; echo "dm $n: $?"; "$B" net_play::tests::flags --nocapture > "$1/ctf$n.txt" 2>&1; echo "ctf $n: $?" ) & done; wait; done
for f in "$1"/*.txt; do grep -HE '^error|panicked|Networking' -A4 "$f" | sed "s|$1/||" | cut -c1-330 | head -12; done
