. .github/draw/job/files/lib.sh; build --workspace --all-targets || exit 1
F=$R/.github/draw/job/files
export FIO_HELLO=$F/hello.wasm FIO_CROWD=$F/crowd.wasm FIO_BIG_STATE=$F/big_state.wasm FIO_MODULE=$R/sdk/examples/multiplayer/game/game.wasm
export MAP=$R/maps/CTF_Tunnel.json FIO_MAPS=$R/maps/Atrium.json,$R/maps/MonsterTest.json,$R/maps/_SHOWCASE.json
export -f one; export O W
# Every ignored test for itself, but the trainings, what writes files and what a profiler runs.
while read -r d k n e; do [ "$n" = macos_menu ] && continue
  (cd "$d"; "$e" --list --ignored 2>/dev/null) | sed -n 's/: test$//p' | while read -r t; do echo "$n $d $e $t"; done; done < "$W/list" > "$W/ign"
grep -cE . "$W/ign"; SKIP='trains_the_bots|write_made_maps|every_map_saved_again|profiler|editor_counted|counted_in_action|draw_the_truth'
grep -E "$SKIP" "$W/ign" | awk '{print "left out: "$1" "$4}'; grep -vE "$SKIP" "$W/ign" > "$W/i2"
xargs -P 7 -L 1 bash -c 'one 500 "$0_${3//::/.}" "$1" "$2" --exact "$3" --ignored --nocapture' < "$W/i2"
rm -rf "$TMPDIR"
echo "ran $(ls "$O"/*.log | wc -l), after ${SECONDS}s"; echo "good: $(grep -l '^exit 0 ' "$O"/*.log | wc -l)"
grep -HE "^exit [^0]" "$O"/*.log | sed "s|$O/||"; grep -hE "panicked at" -A3 "$O"/*.log | cut -c1-200 | head -80
for l in "$O"/*.log; do echo "$(basename $l .log) $(tail -n 1 $l)"; done > "$O/times.txt"
