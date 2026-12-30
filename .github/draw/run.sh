# Pictures: every line of cams.txt is `map name x,y,z,yaw,pitch`; the maps and what they need are in way.tar.xz. Then a film of each map along path.txt.
out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
export HOME="$RUNNER_TEMP/home"
cargo build --release -p fio-app > "$out/build_app.txt" 2>&1 || { grep -E "^error" -A12 "$out/build_app.txt" | head -80; exit 1; }
app="$CARGO_TARGET_DIR/release/fio-app"
tar -xJf .github/draw/way.tar.xz
export FIO_NO_AUDIO=1
for m in $(cut -d' ' -f1 .github/draw/cams.txt | sort -u); do
a=(); while read -r map name at; do [ "$map" = "$m" ] && a+=(--shot "$at=$out/$name.png"); done < .github/draw/cams.txt
"$app" --no-window --play --map "maps/$m.json" --renderer Advanced --view-size 1920x1080 --frames 30 "${a[@]}" < /dev/null >> "$out/log.txt" 2>&1
o="$out/film_$m"; mkdir -p "$o"; a=(); i=1000; while read -r at; do i=$((i+1)); a+=(--shot "$at=$o/f$i.png"); done < .github/draw/path.txt
"$app" --no-window --play --map "maps/$m.json" --seed 1234 --renderer Advanced --quality high --view-size 1280x720 --frames 3 "${a[@]}" < /dev/null >> "$out/log.txt" 2>&1
sips -s format jpeg -s formatOptions 82 "$o"/*.png --out "$o" > /dev/null; rm -f "$o"/*.png; done
sips -s format jpeg -s formatOptions 92 "$out"/*.png --out "$out" > /dev/null; rm -f "$out"/*.png
