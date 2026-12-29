# Pictures: every line of cams.txt is `map name x,y,z,yaw,pitch label`; the maps and what they need are in *.tar.xz.
out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
export HOME="$RUNNER_TEMP/home"
cargo build --release -p fio-app > "$out/build_app.txt" 2>&1 || { grep -E "^error" -A12 "$out/build_app.txt" | head -80; exit 1; }
app="$CARGO_TARGET_DIR/release/fio-app"
tar -xJf .github/draw/way.tar.xz
for m in $(cut -d' ' -f1 .github/draw/cams.txt | sort -u); do
a=(); while read -r map name at _; do [ "$map" = "$m" ] && a+=(--shot "$at=$out/$name.png"); done < .github/draw/cams.txt
"$app" --no-window --play --map "maps/$m.json" --renderer Advanced --view-size 1920x1080 --frames 30 "${a[@]}" < /dev/null >> "$out/log.txt" 2>&1; done
# Films: 15 s of play from one place, 12 pictures a second, as small JPEGs.
for c in "wall 0,330,300,-90,-14" "floor 0,390,300,-90,-40" "wide 640,330,330,-148,-22"; do set -- $c; o="$out/film_$1"; mkdir -p "$o"; a=(); for i in $(seq -w 0 179); do a+=(--shot "$2=$o/f$i.png"); done
"$app" --no-window --play --map maps/CTF_Room2Turn.json --seed 1234 --renderer Advanced --quality high --view-size 1280x720 --frames 5 "${a[@]}" < /dev/null >> "$out/log.txt" 2>&1
sips -s format jpeg -s formatOptions 82 "$o"/*.png --out "$o" > /dev/null; rm -f "$o"/*.png; done
