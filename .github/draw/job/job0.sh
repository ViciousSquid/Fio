O="$1"; P=$PWD; F=$P/.github/draw/job/files; W="$RUNNER_TEMP/awk"; rm -rf "$W"; mkdir -p "$W"; date
cargo test --release --no-run -p fio-app --bin fio-app > "$O/build.txt" 2>&1; tail -n 2 "$O/build.txt"; date
A=$(grep -a Executable "$O/build.txt" | sed 's/.*(\(.*\))/\1/'); case "$A" in /*) ;; *) A="$P/$A";; esac; [ -x "$A" ] || A=$(ls -t "$CARGO_TARGET_DIR"/release/deps/fio_app-* | grep -v '\.' | head -1); echo "$A"
play() { D="$W/play$1"; mkdir -p "$D/arena" "$D/tmp" "$D/rec"; [ -d $F/arena ] && cp -R $F/arena/ "$D/arena/"; mkdir -p "$D/arena/game/data"; [ "$3" = human ] && cp $F/match.txt "$D/arena/game/data/"
  ( cd app/fio-app; env RUST_MIN_STACK=16777216 TMPDIR="$D/tmp" RAYON_NUM_THREADS=1 FIO_TRAIN=still FIO_TRAIN_WATCH=1 FIO_TRAIN_ARENAS="$D/arena" FIO_TRAIN_WHERE="CTF_Hexagon flags" FIO_TRAIN_SECONDS=${SECS:-900} FIO_TRAIN_SEED=$2 FIO_RECORD="$D/rec" "$A" --exact multiplayer_training::trains_the_bots --ignored --nocapture 2>&1 | grep -a "RECORDED\|panick\|assert\|FAILED" ); mkdir -p "$O/rec$1$3"; gzip "$D"/rec/*.txt; cp "$D"/rec/*.gz "$O/rec$1$3/"; }
for i in 0 1 2 3; do play $i $((31+i)) human & done; for i in 4 5 6 7; do play $i $((31+i)) mixed & done; wait; date
