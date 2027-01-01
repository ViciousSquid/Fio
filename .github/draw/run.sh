# Drafts and scenes of the trailers, a few side by side, with no window. It goes again when they are made.
export OUTDIR=$1 J=$PWD/.github/draw/job CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 HOME="$RUNNER_TEMP/home" FIO_NO_AUDIO=1
k=$RUNNER_WORKSPACE/rust/film-$(shasum "$J/code.tgz" | cut -c1-12); export APP=$k/fio-app
if [ ! -x "$APP" ]; then
  tar -xzf "$J/code.tgz" && cargo build --release -p fio-app > "$OUTDIR/build.txt" 2>&1 || { grep -E "^error" -A12 "$OUTDIR/build.txt" | head -80; exit 1; }
  rm -rf "$RUNNER_WORKSPACE"/rust/film-*; mkdir -p "$k"; cp "$CARGO_TARGET_DIR/release/fio-app" "$APP"
fi
cp "$J/settings.ini" settings.ini    # all blood, no FPS mark, as in our own films
swiftc -O "$J/encode.swift" -o "$RUNNER_TEMP/encode" && python3 "$J/maps.py" || exit 1
echo "ready after $SECONDS s"; df -h . | tail -1
ls -d "$J"/r/*/ | sed 's,/$,,' | xargs -P "$(cat "$J/side")" -n 1 bash "$J/one.sh"
rm -f "$OUTDIR"/*.sb-* "$RUNNER_TEMP/encode"; ls -la "$OUTDIR"
