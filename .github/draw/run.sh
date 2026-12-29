out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
export HOME="$RUNNER_TEMP/home"
cargo build --release -p fio-app > "$out/build_app.txt" 2>&1 || { grep -E "^error" -A12 "$out/build_app.txt" | head -80; exit 1; }
app="$CARGO_TARGET_DIR/release/fio-app"; cp .github/draw/festoon/*.json maps/
for m in glow light lamp_per_bulb; do "$app" --no-window --play --map maps/_fest_$m.json --renderer Advanced --view-size 1280x720 --frames 30 --shot "-820,95,560,-35,6=$out/wide_$m.png" --shot "-250,150,250,-60,28=$out/near_$m.png" < /dev/null > "$out/log_$m.txt" 2>&1; done; ls "$out"
for r in 1 2 3; do for m in plain_cable glow light lamp_per_bulb; do
t=$("$app" --no-window --play --map maps/_fest_$m.json --renderer Advanced --bench 40 --bench-size 2560x1664 --bench-rows none --shot "-820,95,560,-35,6=$out/x.png" < /dev/null 2>&1 | grep -aE "Automatic|panick" | cut -d"|" -f4); echo "$r $m $t"; done; done | tee "$out/parts.txt"
