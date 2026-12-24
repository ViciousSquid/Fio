#!/bin/bash
# The measurements of fio-rs/PERFORMANCE.md, for one checkout, into a folder.
#
#   fio-rs/bench/review/measure.sh OUT [headless|window|all]
#
# Build first, release:  (cd fio-rs && cargo build --release -p fio-app)
# Nothing else should be running. "headless" needs no screen. "window" opens
# Fio's window again and again (on Linux without a screen: under xvfb-run,
# where the figures are the software renderer's and say nothing of a
# graphics card). HOUR=1 adds an hour of Play for memory (window part).
# Then:  python3 fio-rs/bench/review/summarise.py OUT
set -u
OUT=${1:?where the results go}; WHAT=${2:-all}
mkdir -p "$OUT"; OUT=$(cd "$OUT" && pwd)
TREE=$(cd "$(dirname "$0")/../../.." && pwd)
APP="$TREE/fio-rs/target/release/fio-app"
OWN="$TREE/fio-rs/bench/review/maps"
T() { (cd "$TREE/fio-rs" && cargo test --release -q "$@" 2>&1); }
note() { echo "== $(date +%H:%M:%S) $*" | tee -a "$OUT/progress.txt"; }
ms() { python3 -c "import time; print(int(time.time()*1000))"; }

{
  echo "commit $(cd "$TREE" && git rev-parse HEAD)"
  echo "system $(uname -srm)"
  if [ "$(uname)" = Darwin ]; then
    sysctl -n machdep.cpu.brand_string hw.ncpu hw.perflevel0.physicalcpu hw.perflevel1.physicalcpu hw.memsize 2>/dev/null
    system_profiler SPDisplaysDataType 2>/dev/null | grep -E "Chipset Model|Metal|Resolution"
  else
    grep -m1 "model name" /proc/cpuinfo; echo "cores $(nproc)"; grep MemTotal /proc/meminfo
  fi
  rustc --version
  ls -l "$APP" | awk '{print "fio-app bytes " $5}'
} > "$OUT/machine.txt" 2>&1

headless() {
  note "play_digest times: every shipped map, walk/rove/pair, 1/4/8 workers, 5 times"
  for i in 1 2 3 4 5; do
    PLAY_TIME=1 PLAY_SCRIPTS=walk,rove,pair PLAY_WORKERS=1,4,8 T -p fio-diff --test play_digest -- --ignored --nocapture > "$OUT/ticks_$i.txt"
  done
  if command -v taskset > /dev/null; then
    note "the same on one core only (taskset), four maps"
    for i in 1 2 3 4 5; do
      PLAY_TIME=1 PLAY_SCRIPTS=walk,rove,pair PLAY_WORKERS=1 \
        PLAY_MAPS="$TREE/maps/BigWorld_streaming_test.json:$TREE/maps/Office_1970s.json:$TREE/maps/Terrain_Test_medium.json:$TREE/maps/MonsterTest.json" \
        taskset -c 0 cargo test --manifest-path "$TREE/fio-rs/Cargo.toml" --release -q -p fio-diff --test play_digest -- --ignored --nocapture > "$OUT/ticks_onecore_$i.txt" 2>&1
    done
  fi
  note "the two Big World maps with the far cells on the disk, as the app plays them, 5 times"
  for i in 1 2 3 4 5; do
    PLAY_DISK=1 PLAY_TIME=1 PLAY_SCRIPTS=walk,rove,pair PLAY_WORKERS=1,4,8 \
      PLAY_MAPS="$TREE/maps/Office_1970s.json:$TREE/maps/BigWorld_streaming_test.json" \
      T -p fio-diff --test play_digest -- --ignored --nocapture > "$OUT/ticks_disk_$i.txt"
  done
  note "F5 on the office map, 14 presses, 5 times"
  for i in 1 2 3 4 5; do
    FIO_PROF=1 FIO_PRESSES=14 T -p fio-app --test load_cost play_big_map -- --ignored --nocapture > "$OUT/f5_$i.txt"
  done
  note "loading per map, the office map opened, 5 times"
  for i in 1 2 3 4 5; do
    T -p fio-app --test load_cost load_cost_per_map -- --ignored --nocapture > "$OUT/load_$i.txt"
    T -p fio-app --test load_cost open_big_map -- --ignored --nocapture > "$OUT/open_$i.txt"
  done
  T -p fio-app --test load_cost big_map_records_memory -- --ignored --nocapture > "$OUT/records_memory.txt"
  note "monster crowds, arenas, physics piles, 3 times"
  for i in 1 2 3; do
    T -p fio-diff --test ai_crowd crowd_tick_cost -- --ignored --nocapture > "$OUT/crowd_$i.txt"
    T -p fio-diff --test monster_arena arena_cost -- --ignored --nocapture > "$OUT/arena_$i.txt"
    T -p fio-diff --test soma_cost -- --ignored --nocapture > "$OUT/soma_$i.txt"
  done
  note "tick cost per map"
  T -p fio-diff --test tick_cost -- --ignored --nocapture > "$OUT/tick_cost.txt"
  note "memory: a minute and an hour's worth of Play on the office map, no window"
  BIN=$(ls -t "$TREE"/fio-rs/target/release/deps/play_digest-* | grep -v -e '\.d$' -e dSYM | head -1)
  for run in "memory 3600" "memory 216000" "memory_disk 3600" "memory_disk 216000"; do
    set -- $run; name=$1; ticks=$2
    if [ "$name" = memory_disk ]; then export PLAY_DISK=1; else unset PLAY_DISK; fi
    PLAY_TIME=1 PLAY_SCRIPTS=rove PLAY_WORKERS=4 PLAY_TICKS=$ticks PLAY_MAPS="$TREE/maps/Office_1970s.json" \
      python3 - "$BIN" "$OUT/${name}_$ticks.txt" <<'PY'
import resource, subprocess, sys, time
t = time.time()
p = subprocess.run([sys.argv[1], "--ignored", "--nocapture"], capture_output=True, text=True)
peak = resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss
peak = peak / (1 << 20) if sys.platform == "darwin" else peak / 1024  # bytes there, kB here
open(sys.argv[2], "w").write(p.stdout + p.stderr + f"\nwall {time.time()-t:.1f} s, peak resident {peak:.1f} MB\n")
PY
  done
  unset PLAY_DISK
}

window() {
  cd "$TREE" || exit 1
  note "start-up: launch, one frame drawn, out; 5 times"
  for m in Simple_Map_Test Office_1970s; do
    for i in 1 2 3 4 5; do
      a=$(ms); "$APP" --map maps/$m.json --frames 1 > "$OUT/startup_${m}_$i.log" 2>&1; b=$(ms)
      echo "$m $i $((b-a)) ms" >> "$OUT/startup.txt"
    done
  done
  if [ "$(uname)" = Darwin ]; then
    BIG="Office_1970s BigWorld_streaming_test Terrain_Test_medium Terrain_Stacked_Test"; N=5
  else
    BIG=""; N=1   # software drawing: minutes a run, and no graphics figure
  fi
  note "bench suite, 5 times a map"
  for m in Simple_Map_Test Portal_Test Terrain_Test_small MonsterTest physics_test $BIG; do
    for i in 1 2 3 4 5; do
      "$APP" --map maps/$m.json --bench-suite "$OUT/suite_${m}_$i.json" > /dev/null 2>&1
    done
  done
  for i in 1 2 3 4 5; do
    "$APP" --map "$OWN/Mirror_Room.json" --bench-suite "$OUT/suite_Mirror_Room_$i.json" > /dev/null 2>&1
  done
  note "--bench 300 at 1280x720, both renderers, 5 times"
  for r in Classic Advanced; do
    for m in maps/Simple_Map_Test.json maps/Portal_Test.json "$OWN/Mirror_Room.json" $( [ -n "$BIG" ] && echo maps/Office_1970s.json maps/Terrain_Test_medium.json ); do
      for i in 1 2 3 4 5; do
        "$APP" --map "$m" --renderer $r --bench 300 --bench-size 1280x720 2>&1 | grep "fio-app: bench" | sed "s|^|$(basename "$m" .json) $r $i: |" >> "$OUT/bench.txt"
      done
    done
  done
  note "play audit, 20 s, $N times: one player, then split screen"
  for m in Simple_Map_Test $( [ -n "$BIG" ] && echo Office_1970s BigWorld_streaming_test ); do
    for i in $(seq 1 $N); do
      "$APP" --map maps/$m.json --play-audit 20 --audit-json "$OUT/audit_${m}_$i.json" > /dev/null 2>&1
      "$APP" --map maps/$m.json --play-audit 20 --audit-json "$OUT/audit_split_${m}_$i.json" --play-console ss > /dev/null 2>&1
    done
  done
  if [ "${HOUR:-}" = 1 ]; then
    note "an hour of Play on the office map"
    "$APP" --map maps/Office_1970s.json --play-audit 3600 --audit-json "$OUT/audit_hour_Office_1970s.json" > /dev/null 2>&1
  fi
}

case "$WHAT" in
  headless) headless ;;
  window) window ;;
  *) headless; window ;;
esac
note "done"
