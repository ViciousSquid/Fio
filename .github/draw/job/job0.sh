out=$1; J=$PWD/.github/draw/job/files; 
cat $J/pics.rs >> app/fio-app/src/multiplayer_tests.rs
cargo test --release -p fio-app --bin fio-app --no-run > "$out/build.txt" 2>&1 || { grep -E "^(.\[[0-9;]*m)*error" -A14 "$out/build.txt" | head -120; exit 1; }
bin=$(grep -ao 'release/deps/fio_app-[0-9a-f]*' "$out/build.txt" | tail -1); bin="$CARGO_TARGET_DIR/$bin"
t() { n=$1; k=$2; shift 2; env "$@" FILM_OUT="$out/$n" "$bin" --exact multiplayer_tests::$k --ignored --nocapture > "$out/$n.txt" 2>&1; echo "$n exit $?"; grep -aE "FILM|panick" -A2 "$out/$n.txt" | tail -40; }
a=$(date +%s)
R="West corridor=-853,70,-690;Office west=-459,70,560"; E="West corridor=-909,125,-944;Office west=-515,125,310"
t cost pics_shadows_cost FILM_MAP=DM_Retro "FILM_LAMPS=$R" "FILM_EYES=$E"
sysctl -n machdep.cpu.brand_string
t shadow_tunnel pics_shadows FILM_MAP=CTF_Tunnel "FILM_LAMPS=Blue platform=2100,118,-1400;Furnace=-1560,100,680;Shed=305,100,1630;Shaft=130,100,-1000" &
t health pics_film FILM_TAG=health FILM_FILE=$J/health.json FILM_FREE=1 "FILM_AT=190,410,152,0,-8;250,430,-20,30,-14;250,430,-150,31,-12" FILM_TICKS=300 &
t cross pics_cams FILM_MAP=crossfire FILM_MODE=flags FILM_BOTS=8 FILM_CAMS=$J/cross.txt &
t tunnel pics_cams FILM_MAP=CTF_Tunnel FILM_MODE=flags FILM_BOTS=8 FILM_CAMS=$J/tunnel.txt &
t fan pics_cams FILM_MAP=DM_Fan FILM_MODE=free FILM_BOTS=8 FILM_CAMS=$J/fan.txt &
wait
"$bin" forms > "$out/forms.txt" 2>&1; echo "forms exit $?"; tail -4 "$out/forms.txt"
echo "all in $(( $(date +%s) - a )) s"; du -sh "$out"
