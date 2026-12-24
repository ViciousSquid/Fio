#!/bin/bash
# Which lines of a frame cost more on a map with twice as much in it: the
# office and the office twice, in the editor (3D and 2D views) and in Play,
# while nothing moves, the camera does, or one thing does; Advanced, recorded
# and not drawn. As loops_that_grow.sh for the tick. Needs valgrind, a display
# (Xvfb) and a Vulkan driver (lavapipe).
#   tests/bench/loops_in_a_frame.sh [out folder]
cd "$(dirname "$0")" || exit 1
here="$PWD"
cd "$(dirname "$(cargo locate-project --workspace --message-format plain)")" || exit 1
out="$(realpath -m "${1:-target/loops-in-a-frame}")"
mkdir -p "$out"
export CARGO_PROFILE_RELEASE_DEBUG=line-tables-only CARGO_PROFILE_RELEASE_LTO=off CARGO_INCREMENTAL=0
build="${FIO_LOOPS_BUILD:-target/loops-build}"
cargo test --release -p fio-app --bin fio-app --no-run --target-dir "$build" || exit 1
exe="$(realpath "$(ls -t "$build"/release/deps/fio_app-* | grep -v '\.d$' | head -1)")"
cd "$(dirname "$(ls -d */fio-app/Cargo.toml)")" || exit 1
for map in one two; do
  FIO_FRAMES_OF=$map valgrind --tool=callgrind --collect-atstart=no \
    --toggle-collect=fio_frames --dump-after=fio_frames \
    --dump-line=yes --compress-strings=no --compress-pos=no \
    --callgrind-out-file="$out/$map.cg" \
    "$exe" --ignored --exact frame_count_tests::counted_by_a_profiler --nocapture \
    > "$out/$map.log" 2>&1 &
done
wait
python3 "$here/loops_in_a_frame.py" "$out"
