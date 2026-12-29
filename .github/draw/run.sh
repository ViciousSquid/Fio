# Pictures: every line of cams.txt is `map name x,y,z,yaw,pitch label`; the maps and what they need are in *.tar.xz.
out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
export HOME="$RUNNER_TEMP/home"
cargo build --release -p fio-app > "$out/build_app.txt" 2>&1 || { grep -E "^error" -A12 "$out/build_app.txt" | head -80; exit 1; }
app="$CARGO_TARGET_DIR/release/fio-app"
tar -xJf .github/draw/way.tar.xz
for m in $(cut -d' ' -f1 .github/draw/cams.txt | sort -u); do
a=(); while read -r map name at _; do [ "$map" = "$m" ] && a+=(--shot "$at=$out/$name.png"); done < .github/draw/cams.txt
"$app" --no-window --play --map "maps/$m.json" --renderer Advanced --view-size 1920x1080 --frames 30 "${a[@]}" < /dev/null >> "$out/log.txt" 2>&1; done
# Speed: the drawing alone at each quality from three places, then the running game with the board on, paused, hidden, and without a board.
export FIO_NO_AUDIO=1; R=CTF_Final1; : > "$out/draw.txt"; : > "$out/play.txt"
now() { python3 -c 'import time;print(time.time())'; }
MID=0,330,300,-90,-20
for m in ${R} ${R}Go ${R}Go_hide; do for c in middle=$MID flag=-1640,476,150,199,5 crossing=640,40,80,-172,6 falls=300,120,900,60,-10; do
echo "== $m ${c%%=*}" >> "$out/draw.txt"
"$app" --no-window --map maps/$m.json --play --seed 1234 --quality high --view-size 1920x1080 --frames 30 --shot "${c#*=}=$out/t.png" --bench 200 --bench-size 1920x1080 --bench-rows quality < /dev/null 2>&1 | grep -E "^\||^apart|picture|error|panick" >> "$out/draw.txt"; done; done
for q in medium high; do for m in ${R} ${R}Go ${R}Go_pause ${R}Go_hide; do
a=$(now); "$app" --no-window --map maps/$m.json --play --seed 1234 --quality $q --view-size 1920x1080 --frames 60 --shot "$MID=$out/t.png" < /dev/null > /dev/null 2>&1
b=$(now); "$app" --no-window --map maps/$m.json --play --seed 1234 --quality $q --view-size 1920x1080 --frames 660 --shot "$MID=$out/t.png" < /dev/null > /dev/null 2>&1; c=$(now)
python3 -c "print('$q $m  %.2f ms a frame'%((($c-$b)-($b-$a))/600*1000))" >> "$out/play.txt"; done; done
rm -f "$out/t.png"
# Films: 15 s of play from one place, 12 pictures a second, as small JPEGs.
for c in "eye 185,-20,230,-112,12" "floor 0,390,300,-90,-40" "wide 640,330,330,-148,-22"; do set -- $c; o="$out/film_$1"; mkdir -p "$o"; a=(); for i in $(seq -w 0 179); do a+=(--shot "$2=$o/f$i.png"); done
"$app" --no-window --play --map maps/CTF_Final1Turn.json --seed 1234 --renderer Advanced --quality high --view-size 1280x720 --frames 5 "${a[@]}" < /dev/null >> "$out/log.txt" 2>&1
sips -s format jpeg -s formatOptions 82 "$o"/*.png --out "$o" > /dev/null; rm -f "$o"/*.png; done
