. .github/draw/job/files/lib.sh; build -p fio-app -p fio-diff -p fio-editor -p fio-math --all-targets || exit 1
P=$(exe test play_digest | cut -d' ' -f4); C=$(exe test autocaulk_made_maps | cut -d' ' -f4); A=$(exe bin fio-app | cut -d' ' -f4); L=$(exe lib fio_app | cut -d' ' -f4); D=$(exe test disk_streaming | cut -d' ' -f4); M=$(exe lib fio_math | cut -d' ' -f4)
N="--ignored --nocapture"; a=$R/app/fio-app
one 60 math $R/engine/fio-math "$M"; one 100 lib_app $a "$L"
SUN_MAP=Office_1970s_unfinished one 200 sun1 $a "$A" --exact gfx::advanced::tests::a_moving_sun_timed $N &
SUN_MAP=Office_1970s_unfinished one 200 sun2 $a "$A" --exact gfx::advanced::tests::a_sun_in_classic_timed $N &
FIO_MAP=$R/maps/Atrium.json one 200 volume $a "$A" --exact hd_env::radiosity_tests::volume_cost $N &
one 200 longplay $a "$A" --exact multiplayer_tests::a_long_play_in_an_arena $N &
FIO_LONG_MAP=CTF_Hexagon FIO_LONG_RULES="mode flags" one 300 longplay_hex $a "$A" --exact multiplayer_tests::a_long_play_in_an_arena $N &
FIO_MAPS=$R/maps/CTF_Tunnel.json one 200 disk $R/tests/fio-diff "$D" --exact given_maps_play_the_same_from_the_disk $N &
wait
# Every map played alike with 1 and 8 workers: 20 seconds each; and more made maps, in four parts.
ls maps/*.json | grep -v '/_' | awk -v r="$R" '{l[NR%4]=l[NR%4]":" r "/" $0} END {for(i in l) print substr(l[i],2)}' > "$W/parts"; ls maps/_SHOWCASE.json | sed "s|^|$R/|" >> "$W/parts"
i=0; while read -r p; do i=$((i+1)); PLAY_TICKS=1200 PLAY_MAPS="$p" one 420 play$i $R/tests/fio-diff "$P" --exact every_map_is_played_alike $N & done < "$W/parts"
for f in 1034 1059 1084 1109; do FROM=$f MANY=25 one 420 made$f $R/editor/fio-editor "$C" --exact five_hundred_made_maps $N & done; wait
rm -rf "$TMPDIR"; echo "after ${SECONDS}s"; for l in "$O"/*.log; do echo "$(basename $l .log): $(grep '^test result' $l | head -1) $(tail -n 1 $l)"; done; grep -h "panicked at" -A4 "$O"/*.log | cut -c1-200 | head -40; grep -hE "so far" "$O"/made*.log | awk '{h+=$6} END {print NR" made maps, wrongly hidden faces in all: "h}'; echo "played: $(cat "$O"/play*.log | grep -cE ' (walk|rove|pair) [18]: ')"
