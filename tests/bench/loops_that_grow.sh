#!/bin/bash
# Which lines of the tick cost more on a map with twice as much in it, with
# nothing changing: 60 ticks at rest under callgrind, which counts
# instructions, on each map and on it doubled; then 60 ticks each of shots,
# doors, crossed cells, a fight and blasts beside the player. Needs valgrind.
#   tests/bench/loops_that_grow.sh [out folder]
cd "$(dirname "$0")" || exit 1
cd "$(dirname "$(cargo locate-project --workspace --message-format plain)")" || exit 1
out="$(realpath -m "${1:-target/loops}")"
mkdir -p "$out"
export CARGO_PROFILE_RELEASE_DEBUG=line-tables-only CARGO_PROFILE_RELEASE_LTO=off CARGO_INCREMENTAL=0
cargo test --release -p fio-sim --test tick_at_rest --no-run --target-dir target/loops-build || exit 1
exe="$(ls -t target/loops-build/release/deps/tick_at_rest-* | grep -v '\.d$' | head -1)"
exe="$(realpath "$exe")"
cd "$(dirname "$(ls -d */fio-sim/Cargo.toml)")" || exit 1
for map in big bigger office offices; do
  FIO_REST=$map valgrind --tool=callgrind --collect-atstart=no \
    --toggle-collect=fio_ticks_at_rest --dump-line=yes --compress-strings=no \
    --compress-pos=no --callgrind-out-file="$out/$map.cg" \
    "$exe" --ignored --test-threads=1 counted_by_a_profiler > "$out/$map.log" 2>&1 &
done
wait
# (A profile is written each time the function is left: big.cg.1 is the shots.)
for map in big bigger office offices; do
  FIO_ACTION=$map valgrind --tool=callgrind --collect-atstart=no \
    --toggle-collect=fio_ticks_in_action --dump-after=fio_ticks_in_action \
    --dump-line=yes --compress-strings=no --compress-pos=no \
    --callgrind-out-file="$out/$map.action.cg" \
    "$exe" --ignored --test-threads=1 counted_in_action > "$out/$map.action.log" 2>&1 &
done
wait
python3 ../../bench/loops_that_grow.py "$out"
