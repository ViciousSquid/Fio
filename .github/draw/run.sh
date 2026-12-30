# Pictures: every line of cams.txt is `map name x,y,z,yaw,pitch`; the maps and what they need are in way.tar.xz. A film of each map that has a path_MAP.txt. Then speed.
if [ -f .github/draw/job/job.sh ]; then exec bash .github/draw/job/job.sh "$1"; fi      # (another job than pictures)
out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
export HOME="$RUNNER_TEMP/home"
cargo build --release -p fio-app > "$out/build_app.txt" 2>&1 || { grep -E "^error" -A12 "$out/build_app.txt" | head -80; exit 1; }
app="$CARGO_TARGET_DIR/release/fio-app"
tar -xJf .github/draw/way.tar.xz
export FIO_NO_AUDIO=1
maps=$(cut -d' ' -f1 .github/draw/cams.txt | sort -u)
for m in $maps; do
a=(); while read -r map name at; do [ "$map" = "$m" ] && a+=(--shot "$at=$out/$name.png"); done < .github/draw/cams.txt
"$app" --no-window --play --map "maps/$m.json" --renderer Advanced --view-size 1920x1080 --frames 40 "${a[@]}" < /dev/null >> "$out/log.txt" 2>&1
[ -f ".github/draw/path_$m.txt" ] || continue
o="$out/film_$m"; mkdir -p "$o"; a=(); i=1000; while read -r at; do i=$((i+1)); a+=(--shot "$at=$o/f$i.png"); done < ".github/draw/path_$m.txt"
"$app" --no-window --play --map "maps/$m.json" --seed 1234 --renderer Advanced --quality high --view-size 1280x720 --frames 3 "${a[@]}" < /dev/null >> "$out/log.txt" 2>&1
sips -s format jpeg -s formatOptions 84 "$o"/*.png --out "$o" > /dev/null; rm -f "$o"/*.png; done
# no film, no speed: pictures only
if ls .github/draw/path_*.txt > /dev/null 2>&1; then
now() { python3 -c 'import time;print(time.time())'; }
for q in medium high; do for c in above=-453,478,-20,-33,-60 floor=0,6,-64,169,20 green=578,406,-257,175,-23; do for m in $maps; do
a=$(now); "$app" --no-window --map maps/$m.json --play --seed 1234 --quality $q --view-size 1920x1080 --frames 60 --shot "${c#*=}=$out/t.png" < /dev/null > /dev/null 2>&1
b=$(now); "$app" --no-window --map maps/$m.json --play --seed 1234 --quality $q --view-size 1920x1080 --frames 460 --shot "${c#*=}=$out/t.png" < /dev/null > /dev/null 2>&1; e=$(now)
python3 -c "print('$q ${c%%=*} $m  %.2f ms a frame'%((($e-$b)-($b-$a))/400*1000))" >> "$out/play.txt"; done; done; done
rm -f "$out/t.png"
fi
sips -s format jpeg -s formatOptions 92 "$out"/*.png --out "$out" > /dev/null; rm -f "$out"/*.png
