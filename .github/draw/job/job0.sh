#!/bin/bash
# job.sh OUT: the navigation file, the hangs, matches
O="$1"; P=$PWD; F=$P/.github/draw/job/files; W="$RUNNER_TEMP/bots"; mkdir -p "$W/arena/maps" "$W/tmp"; date
cp -r $F/nav "$W/nav"; gunzip -c $F/map.json.gz > "$W/arena/maps/CTF_Hexagon.json"
sed -i.bak "s#/tmp/claude-0/s/432785284327/scratchpad/bots/wt#$P#" "$W/nav/Cargo.toml"
( cd "$W/nav"; CARGO_TARGET_DIR="$CARGO_TARGET_DIR/botnav" cargo build --release 2>&1 | grep -E "^error|Finished" -A7 ) & 
( cargo test --release --no-run -p fio-app --bin fio-app > "$O/build.txt" 2>&1; tail -n 2 "$O/build.txt" ) & wait; date
A=$(grep -a Executable "$O/build.txt" | sed 's/.*(\(.*\))/\1/'); T="$CARGO_TARGET_DIR/botnav/release"; echo "$A"
bash $F/navmake.sh "$W/arena" "$T" > "$O/navmake.txt" 2>&1; cat "$O/navmake.txt"; cp "$W/arena/navigation/CTF_Hexagon.json" "$O/nav.json"; cp "$W/work/check.txt" "$W/work"/mend?.txt "$W/work"/walked?.txt "$W/work/badlinks.txt" "$O/"; date
for w in 64 48; do mkdir -p "$W/a$w/navigation"; ln -s "$W/arena/maps" "$W/a$w/maps"; sed "s/\"wide\": *64\(\.0\)*/\"wide\": $w.0/" "$O/nav.json" > "$W/a$w/navigation/CTF_Hexagon.json"; grep -o '"wide": *[0-9.]*' "$W/a$w/navigation/CTF_Hexagon.json" | tr '\n' ' '
  for k in 0 1 2 3; do HELD=16 SECS=75 "$T/hang" "$W/a$w" CTF_Hexagon "$W/work/flood37.txt" $((k*5+1)) 20 64 0 "-2360 405 -100" "2360 470 -100" "8 -104 -1084" "0 -84 -64" "-1402 343 -846" "1692 295 -960" > "$O/hang${w}_$k.txt" & done; done; wait; tail -qn1 "$O"/hang*.txt; date
play() { D="$W/play$1"; mkdir -p "$D/game/data" "$D/tmp"; ln -s "$W/arena/maps" "$D/maps"; ln -s "$W/a$2/navigation" "$D/navigation"; cp $F/arenas.txt "$D/game/data/"; [ "$5" = mixed ] || cp $F/match.txt "$D/game/data/"
  ( cd app/fio-app; env TMPDIR="$D/tmp" RAYON_NUM_THREADS=1 FIO_TRAIN=still FIO_TRAIN_WATCH=1 FIO_TRAIN_ARENAS="$D" FIO_TRAIN_WHERE="CTF_Hexagon $4" FIO_TRAIN_SECONDS=900 FIO_TRAIN_SEED=$3 FIO_RECORD="$W/rec$1" "$A" --exact multiplayer_training::trains_the_bots --ignored --nocapture 2>&1 | grep "RECORDED\|panick\|assert\|FAILED" ); mkdir -p "$O/rec$1"; gzip "$W/rec$1"/*.txt; cp "$W/rec$1"/*.gz "$O/rec$1/"; }
mkdir -p $(for i in 0 1 2 3 4 5 6 7; do echo "$W/rec$i"; done)
i=0; for s in 21 22 23; do play $i 64 $s flags & i=$((i+1)); done; for s in 21 22 23; do play $i 48 $s flags & i=$((i+1)); done; play 6 64 24 free & play 7 64 25 flags mixed & wait; date
TS="--test navigation --test nav_saves --test blocked_way --test nav_gravity --test nav_lifts --test nav_hostile --test nav_scouted --test rocket_jump"
cargo test --release -p fio-sim --no-fail-fast $TS 2>&1 | grep "FAILED\|test result\|panick\|^error"; echo "== the fix off (the new test must fail)"
NOLEFT=1 cargo test --release -p fio-sim --test navigation 2>&1 | grep "FAILED\|test result\|panick\|^error"; date
