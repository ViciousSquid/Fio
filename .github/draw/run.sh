out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 RUST_MIN_STACK=8388608
export HOME="$RUNNER_TEMP/home"; [ -f .github/draw/state.txt ] && cp .github/draw/state.txt "$out/state.txt"
cargo test --release -p fio-app --bin fio-app --no-run > "$out/build.txt" 2>&1 || { grep -E "^error" -A12 "$out/build.txt" | head -80; exit 1; }
bin=$(grep Executable "$out/build.txt" | sed 's/.*(\(.*\))/\1/'); case $bin in /*) ;; *) bin=$PWD/$bin;; esac
python3 - <<'PY'
import json
d = json.load(open("maps/DM_Atrium.json")); mine = lambda q: (q.get("name") or q.get("properties", {}).get("name", "")).startswith("Greens ")
for k in ("brushes", "things"): d[k] = [q for q in d[k] if not mine(q)]
json.dump(d, open("maps/_atrium_bare.json", "w"))
PY
for m in DM_Atrium _atrium_bare DM_Atrium _atrium_bare; do echo "== $m"; "$bin" --no-window --map maps/$m.json --renderer Advanced --bench 240 --bench-size 1920x1080 < /dev/null 2>&1 | grep -aiE "ms|fps" | tail -4; done | tee "$out/bench.txt"
n=$(sysctl -n hw.ncpu); hand=$PWD/.github/draw/hand.txt; echo "cores $n"
cd app/fio-app; export CARGO_MANIFEST_DIR=$PWD
# 36 tries in 7 places, both ways round: 504 matches a generation; ten: 5,040.
time FIO_TRAIN=train FIO_TRAIN_FROM=$hand FIO_TRAIN_OUT="$out/brain.txt" FIO_TRAIN_STATE="$out/state.txt" FIO_TRAIN_MINUTES=${MIN:-50} FIO_TRAIN_TRIES=36 FIO_TRAIN_GENERATIONS=10 FIO_TRAIN_PLAYERS=$((n>3?n-2:n)) nice -n 10 "$bin" --exact multiplayer_training::trains_the_bots --ignored --nocapture 2>&1 | tee "$out/train.txt" | grep -aE "generation|panick|SCORE"
