# Pictures: every line of cams.txt is `map name x,y,z,yaw,pitch label`; the maps and what they need are in *.tar.xz.
out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
export HOME="$RUNNER_TEMP/home"
cargo build --release -p fio-app > "$out/build_app.txt" 2>&1 || { grep -E "^error" -A12 "$out/build_app.txt" | head -80; exit 1; }
app="$CARGO_TARGET_DIR/release/fio-app"
tar -xJf .github/draw/way.tar.xz
for m in $(cut -d' ' -f1 .github/draw/cams.txt | sort -u); do
a=(); while read -r map name at _; do [ "$map" = "$m" ] && a+=(--shot "$at=$out/$name.png"); done < .github/draw/cams.txt
"$app" --no-window --play --map "maps/$m.json" --renderer Advanced --view-size 1920x1080 --frames 30 "${a[@]}" < /dev/null >> "$out/log.txt" 2>&1; done
# What radiosity costs in a frame.
for r in 1 2 3; do for q in "middle 330,-6,60,186,14" "lane1 -1376,186,620,-90,8" "balcony 1940,474,380,75,-14"; do for m in CTF_Rad_Off CTF_Rad_On; do
t=$("$app" --no-window --play --map maps/$m.json --renderer Advanced --bench 60 --bench-size 1920x1080 --bench-rows none --shot "${q#* }=$out/x.png" < /dev/null 2>&1 | grep -aE "Automatic|panick" | cut -d"|" -f4); echo "$r ${q%% *} $m $t"; done; done; done | tee "$out/times.txt"
