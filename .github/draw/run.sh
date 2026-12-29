out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
export HOME="$RUNNER_TEMP/home"
cargo build --release -p fio-app > "$out/build_app.txt" 2>&1 || { grep -E "^error" -A12 "$out/build_app.txt" | head -80; exit 1; }
app="$CARGO_TARGET_DIR/release/fio-app"
python3 -c "
import lzma,json;b=lzma.open('.github/draw/lit.json.xz').read();open('maps/_lit.json','wb').write(b)
d=json.loads(b)
for t in d['things']:
    if t['properties'].get('name')=='West fire light': t['properties'].update(casts_shadows=False,radius=400.)
json.dump(d,open('maps/_nofireshadow.json','w'))"
v=(hall=-500,90,500,-45,8 pit=300,-150,150,200,18 gate=300,90,-950,10,3 paint=1400,90,1200,200,4 alley=-1330,-150,-150,80,8 canal=1210,90,60,300,-10 low=1500,-150,300,250,5 yard=1650,90,-1300,190,6 west=-1600,250,-700,270,0 lobby=-430,90,-850,0,5)
for m in DM_Overgrown _lit; do a=(); for q in "${v[@]}"; do a+=(--shot "${q#*=}=$out/${q%%=*}_$m.png"); done
"$app" --no-window --play --map maps/$m.json --renderer Advanced --view-size 1280x720 --frames 40 "${a[@]}" < /dev/null > "$out/log_$m.txt" 2>&1; done
for r in 1 2 3; do for m in DM_Overgrown _lit _nofireshadow; do for q in hall=-500,90,500,-45,8 yard=1650,90,-1300,190,6 canal=1210,90,60,300,-10 west=-1330,-150,-150,80,8; do
t=$("$app" --no-window --play --map maps/$m.json --renderer Advanced --bench 40 --bench-size 2560x1664 --bench-rows none --shot "${q#*=}=$out/x.png" < /dev/null 2>&1 | grep -aE "Automatic|panick" | cut -d"|" -f4); echo "$r ${m}_${q%%=*} $t"; done; done; done | tee "$out/parts.txt"
