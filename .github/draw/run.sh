# The showcase films: on each map of maps.txt a match of bots, filmed along the camera of its cutscene. It goes again when they are made.
out=$1; J=.github/draw/job; began=$(date +%s); left() { echo $(( 4200 - $(date +%s) + began )); }
export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 HOME="$RUNNER_TEMP/home" FIO_NO_AUDIO=1
python3 $J/patch.py . || exit 1
cargo build --release -p fio-app > "$out/build.txt" 2>&1 || { grep -E "^error" -A12 "$out/build.txt" | head -80; exit 1; }
rm -f "$out/build.txt"; app="$CARGO_TARGET_DIR/release/fio-app"; echo "built, $(left) s left"
swiftc -O $J/encode.swift -o "$RUNNER_TEMP/encode" || exit 1
python3 - <<'P'
# seven bots are the usual number: here are twelve
import json,glob
for l in open('.github/draw/job/maps.txt'):
    m=l.split()[0]; p=f'maps/{m}.json'; M=json.load(open(p))
    for t in M['things']:
        if t['type'].lower()=='playerstart': t['properties']['play_with']='Multiplayer; mode '+('flags' if m[:3]=='CTF' else 'free')+'; bots 12'
    json.dump(M,open(p,'w'))
P
pipe="$RUNNER_TEMP/film.ppm"; q="--quality ultra --lighting full"
while read -r m mode; do
  export FIO_FLY="cutscenes/${m}_showcase.json"
  a=$(date +%s); FIO_FLY_NOTE="$out/$m.note" FIO_FLY_LONG=280 "$app" --no-window --view-shot /dev/null --match --map "maps/$m.json" --view-size 320x180 < /dev/null > "$out/$m.log" 2>&1 || tail -5 "$out/$m.log"
  FIO_FLY_AT=$(python3 $J/pick.py "$FIO_FLY" "$out/$m.note" "$J/$m.gz" 2>> "$out/$m.log"); export FIO_FLY_AT; echo "$m: from $FIO_FLY_AT s of the match; noted in $(( $(date +%s) - a )) s"
  gzip -f "$out/$m.note"; [ -n "$FIO_FLY_AT" ] || continue
  if [ "$mode" = try ]; then
    rm -f "$pipe"; mkfifo "$pipe"; python3 $J/stills.py "$pipe" "$RUNNER_TEMP/st" & FIO_FLY_EVERY=60 "$app" --no-window --view-shot /dev/null --match --map "maps/$m.json" $q --view-size 960x540 --film "$pipe" < /dev/null >> "$out/$m.log" 2>&1; wait
    mkdir -p "$out/$m"; sips -s format jpeg -s formatOptions 80 "$RUNNER_TEMP/st"/*.bmp --out "$out/$m" < /dev/null > /dev/null; rm -rf "$RUNNER_TEMP/st"
    [ "$m" = "$(head -1 $J/maps.txt | cut -d' ' -f1)" ] || continue
    export FIO_FLY_FROM=6 FIO_FLY_TO=10
  fi
  [ "$(left)" -gt 360 ] || { echo "$m: no time left"; continue; }
  a=$(date +%s); rm -f "$pipe"; mkfifo "$pipe"; "$RUNNER_TEMP/encode" "$out/$m.mp4" 60 < "$pipe" &
  "$app" --no-window --view-shot /dev/null --match --map "maps/$m.json" $q --view-size 3840x2160 --film "$pipe" < /dev/null >> "$out/$m.log" 2>&1 || tail -5 "$out/$m.log"; wait
  echo "$m: filmed in $(( $(date +%s) - a )) s, $(left) s left"; unset FIO_FLY_FROM FIO_FLY_TO
done < $J/maps.txt
rm -f "$pipe" "$out"/*.sb-*; ls -la "$out"
