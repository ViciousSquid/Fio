out=$1; CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 cargo build --release -p fio-app 2>&1 | tail -1
tar -xJf .github/draw/scene.tar.xz; export HOME="$RUNNER_TEMP/home"; app="$CARGO_TARGET_DIR/release/fio-app"
while IFS=$'\t' read -r map size shots; do
  a=(); IFS=$'\t' read -ra list <<< "$shots"; for s in "${list[@]}"; do a+=(--shot "${s#*:}=$out/${s%%:*}.png"); done
  "$app" --no-window --play --map "maps/$map" --renderer Advanced --view-size "$size" --frames 6 "${a[@]}" < /dev/null 2>&1 | grep -iE "panick|error|wrote" || true
done < jobs.tsv
for r in Classic Advanced; do for m in old nospots new old nospots new; do for c in 330,110,-620,-113,25 -250,140,-640,-52,24 -300,150,900,-45,8 250,120,-60,-98,15; do echo "TIME $r $m $c"; "$app" --no-window --map maps/CTF_$m.json --renderer $r --camera "$c" --bench 150 --bench-size 1920x1080 < /dev/null 2>&1 | tail -4; done; done; done | tee "$out/times.txt" | grep -E "TIME|ms" | head -200
