out=$1; J=$PWD/.github/draw/job/files; cat $J/pics.rs >> app/fio-app/src/multiplayer_tests.rs
cargo test --release -p fio-app --bin fio-app --no-run > "$out/build.txt" 2>&1 || { grep -E "^(.\[[0-9;]*m)*error" -A14 "$out/build.txt" | head -120; exit 1; }
bin=$(grep -ao 'release/deps/fio_app-[0-9a-f]*' "$out/build.txt" | tail -1); bin="$CARGO_TARGET_DIR/$bin"
t() { n=$1; k=$2; shift 2; env "$@" FILM_OUT="$out/$n" "$bin" --exact multiplayer_tests::$k --ignored --nocapture > "$out/$n.txt" 2>&1; grep -aE "FILM|panick" -A2 "$out/$n.txt" | tail -60; }
R="West corridor 1=-880,70,-600;North corridor 1=-270,70,-1070;Office west=-470,70,640;Link east=440,70,50;Reception=110,70,-926;West gallery 2=-990,390,480;South gallery=440,390,200"
T="Fan lamp=-60,70,1650;Haste=302,70,450;Tunnel E=1333,70,1200;Flag floodlight=-1360,70,-1020;Daylight=229,70,-1100;Annex=-555,70,1480;Blue base=1833,118,-1225"
a=$(date +%s)
t shadow_retro pics_shadows FILM_MAP=DM_Retro "FILM_LAMPS=$R" & t shadow_tunnel pics_shadows FILM_MAP=CTF_Tunnel "FILM_LAMPS=$T" & wait
t health pics_film FILM_TAG=health FILM_FILE=$J/health.json "FILM_AT=-820,100,460,-120,-14;-1010,100,420,-75,-14;330,420,420,-55,-14;330,420,-240,60,-12" FILM_TICKS=8 &
t blood pics_film FILM_TAG=blood FILM_FILE=$J/blood.json "FILM_AT=0,60,-60,-90,8" FILM_TICKS=300 FILM_SHOTS=10,75 FILM_GORE=3 &
t cross pics_cams FILM_MAP=crossfire FILM_MODE=flags FILM_BOTS=8 FILM_CAMS=$J/cross.txt &
t tunnel pics_survey FILM_MAP=CTF_Tunnel FILM_MODE=free "FILM_LAMPS=$(cat $J/survey_tunnel.txt)" &
t fan pics_survey FILM_MAP=DM_Fan FILM_MODE=free "FILM_LAMPS=$(cat $J/survey_fan.txt)" & wait
echo "drawn in $(( $(date +%s) - a )) s"
t cost_retro pics_shadows_cost FILM_MAP=DM_Retro "FILM_LAMPS=West corridor 1=-880,70,-600"
t cost_tunnel pics_shadows_cost FILM_MAP=CTF_Tunnel "FILM_LAMPS=Fan lamp=-60,70,1650"
echo "all in $(( $(date +%s) - a )) s"; du -sh "$out"
