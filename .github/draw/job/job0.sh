#!/bin/bash
# matches with bots that the dark hides nothing from (old) and as they are (new); what the behaviours cost; tests
O="$1"; P=$PWD; F=$P/.github/draw/job/files; W="$RUNNER_TEMP/brains2"; mkdir -p "$W"; date
python3 - <<'PY'
p='app/fio-app/src/multiplayer_training.rs'; s=open(p).read()
a='                let (whole, lines) = stands(&mut a, [map, mode], seconds);\n'
assert a in s
s=s.replace(a,a+'                for f in state(&mut a).split("\\nfighter\\t").skip(1) { println!("SCORE {}", f.lines().next().unwrap()); }\n')
open(p,'w').write(s)
PY
cargo test --release --no-run -p fio-app --bin fio-app > "$O/build.txt" 2>&1; tail -n 2 "$O/build.txt"
A=$(grep -a Executable "$O/build.txt" | sed 's/.*(\(.*\))/\1/'); [ -x "$A" ] || { grep "^error" -A12 "$O/build.txt" | head -60; exit 1; }; cp "$A" "$W/app"; date
G=sdk/examples/multiplayer/game/game.wasm; cp $G "$W/shipped.wasm"
play() { ( cd "$P/app/fio-app"; D="$W/t$1$3$(echo $2 | cut -c1-6)"; mkdir -p "$D"; TMPDIR="$D" RAYON_NUM_THREADS=1 FIO_TRAIN=still FIO_TRAIN_WATCH=1 FIO_TRAIN_WHERE="$2" FIO_TRAIN_SECONDS=600 FIO_TRAIN_SEED=$3 "$W/app" --exact multiplayer_training::trains_the_bots --ignored --nocapture > "$O/play_$1_${2// /_}_$3.txt" 2>&1 ); }
for v in old new; do cp $F/$v.wasm $G; for s in 1 2 3 4; do play $v "DM_Retro free" $s & play $v "CTF_Hexagon flags" $s & done; wait; date; done; cp "$W/shipped.wasm" $G
for f in "$O"/play_*; do echo "$(basename $f) $(grep "^OF\|panicked" $f)"; grep "^SCORE" $f; done
( cargo test --release -p fio-diff --test io_table --test plays; cargo test --release -p fio-sim --test monster_minds; cargo test --release -p fio-sim --test monster_minds -- --ignored --nocapture ) 2>&1 | grep "50 monsters\|test result\|FAILED\|panicked"; date
( cd app/fio-app; "$W/app" multiplayer_tests props_ui forms:: > "$O/app.txt" 2>&1; grep "test result\|FAILED\|panicked" -A3 "$O/app.txt" | cut -c1-400 | head -40 ); date
