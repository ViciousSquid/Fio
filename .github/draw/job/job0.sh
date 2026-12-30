#!/bin/bash
# engine tests, the page's picture, the app's tests about monsters and Multiplayer; matches before and after
O="$1"; P=$PWD; F=$P/.github/draw/job/files; W="$RUNNER_TEMP/brains"; mkdir -p "$W"; date
python3 - <<'PY'
p='app/fio-app/src/multiplayer_training.rs'; s=open(p).read()
a='                let (whole, lines) = stands(&mut a, [map, mode], seconds);\n'
assert a in s
s=s.replace(a,a+'                for f in state(&mut a).split("\\nfighter\\t").skip(1) { println!("SCORE {}", f.lines().next().unwrap()); }\n')
open(p,'w').write(s)
PY
cargo test --release --no-run -p fio-app --bin fio-app > "$O/build.txt" 2>&1; tail -n 3 "$O/build.txt"; grep -E "^(error|warning)" -A12 "$O/build.txt" | head -120
A=$(grep -a Executable "$O/build.txt" | sed 's/.*(\(.*\))/\1/'); [ -x "$A" ] || exit 1; cp "$A" "$W/new"; date
cargo test --release --no-fail-fast -p fio-mind -p fio-ai > "$O/ai.txt" 2>&1; grep "test result\|FAILED\|panicked\|^error" "$O/ai.txt"
cargo test --release --no-fail-fast -p fio-sim --lib --test monster_minds --test monster_supplies --test monster_rest --test navigation --test no_reaching_back -- --nocapture > "$O/sim.txt" 2>&1; grep "test result\|FAILED\|panicked\|^error" -A3 "$O/sim.txt" | head -80
cargo test --release --no-fail-fast -p fio-diff --test io_table --test plays > "$O/diff.txt" 2>&1; grep "test result\|FAILED\|panicked\|^error" -A3 "$O/diff.txt"; date
( cd app/fio-app; FIO_PAGE_PICTURE="$O/page.png" "$W/new" --exact props_ui::tests::a_page_can_be_drawn_with_no_window 2>&1 | tail -5
  "$W/new" forms:: props multiplayer_tests example_game > "$O/app.txt" 2>&1; grep "test result\|FAILED\|panicked" -A3 "$O/app.txt" | head -40 ); date
git apply -R $F/mine.diff || { echo NO REVERSE; exit 1; }; cargo test --release --no-run -p fio-app --bin fio-app > "$O/build_old.txt" 2>&1; tail -2 "$O/build_old.txt"; cp "$(grep -a Executable "$O/build_old.txt" | sed "s/.*(\(.*\))/\1/")" "$W/old"; date
play() { ( cd "$P/app/fio-app"; mkdir -p "$W/t$1$3"; TMPDIR="$W/t$1$3" RAYON_NUM_THREADS=1 FIO_TRAIN=still FIO_TRAIN_WATCH=1 FIO_TRAIN_WHERE="$2" FIO_TRAIN_SECONDS=600 FIO_TRAIN_SEED=$3 "$W/$1" --exact multiplayer_training::trains_the_bots --ignored --nocapture > "$O/play_$1_${2// /_}_$3.txt" 2>&1 ); }
for s in 1 2 3; do play old "DM_Retro free" $s & play old "CTF_Fortress flags" $s & done; wait; date
git apply $F/mine.diff
for s in 1 2 3; do play new "DM_Retro free" $s & play new "CTF_Fortress flags" $s & done; wait; date
for f in "$O"/play_*; do echo "$(basename $f) $(grep "^OF\|panicked" $f)"; done
cargo test --release -p fio-sim --test monster_minds -- --ignored --nocapture 2>&1 | grep "50 monsters\|test result"
