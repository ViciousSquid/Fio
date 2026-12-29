out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
export HOME="$RUNNER_TEMP/home"
cargo build --release -p fio-app > "$out/build_app.txt" 2>&1 || { grep -E "^error" -A12 "$out/build_app.txt" | head -80; exit 1; }
app="$CARGO_TARGET_DIR/release/fio-app"
v=(hall=-500,90,500,-45,8 squid=420,90,-420,-45,8 canal=1350,100,380,-60,-35 canal2=1360,-60,-560,50,-15 paint=1400,90,1200,200,4 yard=1650,90,-1300,190,6 west=-1600,250,-700,270,0 bend=-1600,250,-1200,-60,0 lobby=-430,90,1100,180,0 boiler=-1430,250,-1020,-20,-15 bridge=1200,90,200,-25,-12 pit=300,-150,150,200,18)
a=(); for q in "${v[@]}"; do a+=(--shot "${q#*=}=$out/${q%%=*}.png"); done
"$app" --no-window --play --map maps/DM_Overgrown.json --renderer Advanced --view-size 1920x1080 --frames 40 "${a[@]}" < /dev/null > "$out/log.txt" 2>&1
for r in 1 2 3; do for q in hall=-500,90,500,-45,8 yard=1650,90,-1300,190,6 canal=1210,90,60,300,-10 alley=-1330,-150,-150,80,8 creeper=1350,100,380,-60,-35 corridor=-430,90,1100,180,0; do
t=$("$app" --no-window --play --map maps/DM_Overgrown.json --renderer Advanced --bench 40 --bench-size 2560x1664 --bench-rows none --shot "${q#*=}=$out/x.png" < /dev/null 2>&1 | grep -aE "Automatic|panick" | cut -d"|" -f4); echo "$r ${q%%=*} $t"; done; done | tee "$out/parts.txt"
