# Drafts and scenes of the trailers, a few side by side, with no window. It goes again when they are made.
export RAYON_NUM_THREADS=3
export OUTDIR=$1 J=$PWD/.github/draw/job CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 HOME="$RUNNER_TEMP/home" FIO_NO_AUDIO=1
k=$RUNNER_WORKSPACE/rust/film-$(shasum "$J/code.tgz" | cut -c1-12); export APP=$k/fio-app
if [ ! -x "$APP" ]; then
  tar -xzmf "$J/code.tgz" && taskpolicy -c utility cargo build --release -j 6 -p fio-app > "$OUTDIR/build.txt" 2>&1 || { grep -E "^error" -A12 "$OUTDIR/build.txt" | head -80; exit 1; }
  rm -rf "$RUNNER_WORKSPACE"/rust/film-*; mkdir -p "$k"; cp "$CARGO_TARGET_DIR/release/fio-app" "$APP"
fi
for v in $(cat "$J"/r/*/args | grep -oE '^FIO_FLY_[A-Z]+' | sort -u); do grep -aq "$v" "$APP" || { echo "the program does not know $v"; rm -rf "$k"; exit 1; }; done
cp "$J/settings.ini" settings.ini    # all blood, no FPS mark, as in our own films
swiftc -O "$J/encode.swift" -o "$RUNNER_TEMP/encode" && python3 "$J/maps.py" || exit 1
echo "ready after $SECONDS s"; df -h . | tail -1
load() { echo "$(date -u +%T) $1 $(sysctl -n vm.swapusage | tr -s ' ') | $(top -l 2 -n 0 -s 1 | grep -E '^(CPU usage|PhysMem)' | tail -2 | tr '\n' ' ')"; }
load before; ( while sleep 25; do load during; done ) & watch=$!
side=2; grep -q 3840x2160 "$J"/r/*/args && side=1
ls -d "$J"/r/*/ | sed 's,/$,,' | xargs -P $side -n 1 taskpolicy -c utility bash "$J/one.sh"    # two at a time (4K: one) of four threads each, after the apps of whoever uses the Mac: two cores stay free
kill $watch; sleep 5; load after
rm -f "$OUTDIR"/*.sb-* "$RUNNER_TEMP/encode"; ls -la "$OUTDIR"
