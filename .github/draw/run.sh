# DM_Overgrown's ink in one model (old.tar.xz: OG_Old) against the same in pieces: pictures and times.
out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
export HOME="$RUNNER_TEMP/home"
cargo build --release -p fio-app > "$out/build_app.txt" 2>&1 || { grep -E "^error" -A12 "$out/build_app.txt" | head -80; exit 1; }
app="$CARGO_TARGET_DIR/release/fio-app"
tar -xJf .github/draw/old.tar.xz
v=(hall=-500,90,500,-45,8 yard=1650,90,-1300,190,6 canal=1210,90,60,300,-10 alley=-1330,-150,-150,80,8 creeper=1350,100,380,-60,-35 corridor=-430,90,1100,180,0)
for m in OG_Old DM_Overgrown; do a=(); for q in "${v[@]}"; do a+=(--shot "${q#*=}=$out/${q%%=*}_$m.png"); done
"$app" --no-window --map maps/$m.json --renderer Advanced --view-size 1920x1080 --frames 30 "${a[@]}" < /dev/null >> "$out/log.txt" 2>&1; done
for r in 1 2 3; do for q in "${v[@]}"; do for m in OG_Old DM_Overgrown; do
t=$("$app" --no-window --play --map maps/$m.json --renderer Advanced --bench 60 --bench-size 1920x1080 --bench-rows none --shot "${q#*=}=$out/x.png" < /dev/null 2>&1 | grep -aE "Automatic|panick" | cut -d"|" -f4); echo "$r ${q%%=*} $m $t"; done; done; done | tee "$out/parts.txt"
