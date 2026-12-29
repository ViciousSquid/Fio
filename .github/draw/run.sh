out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
export HOME="$RUNNER_TEMP/home"; app="$CARGO_TARGET_DIR/release/fio-app"; old="$CARGO_TARGET_DIR/release/fio-app-before"
[ -f "$old" ] || cp "$app" "$old"
cargo build --release -p fio-app > "$out/build_app.txt" 2>&1 || { grep -E "^error" -A12 "$out/build_app.txt" | head -80; exit 1; }
cp .github/draw/near/_fest_colours.json maps/
python3 -c "
import json
d=json.load(open('maps/DM_Fan.json')); d['things']+=json.load(open('.github/draw/near/figures.json')); json.dump(d,open('maps/_near.json','w'))"
for r in Advanced Classic; do for w in before now; do b=$app; [ $w = before ] && b=$old
"$b" --no-window --play --map maps/_near.json --renderer $r --view-size 1280x720 --frames 20 --shot "0,390,-60,-90,-22=$out/${r}_$w.png" < /dev/null > "$out/log_${r}_$w.txt" 2>&1; tail -3 "$out/log_${r}_$w.txt"; done; done
"$app" --no-window --play --map maps/_fest_colours.json --renderer Advanced --view-size 1280x720 --frames 30 --shot "-820,95,560,-35,6=$out/wide.png" --shot "-250,150,250,-60,28=$out/near.png" < /dev/null > "$out/log_c.txt" 2>&1
for r in 1 2 3; do for w in before now; do b=$app; [ $w = before ] && b=$old
t=$("$b" --no-window --play --map maps/_near.json --renderer Advanced --bench 40 --bench-size 2560x1664 --bench-rows none --shot "0,390,-60,-90,-22=$out/x.png" < /dev/null 2>&1 | grep -aE "Automatic|panick" | cut -d"|" -f4); echo "$r $w $t"; done; done | tee "$out/parts.txt"
