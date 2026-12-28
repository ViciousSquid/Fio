out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
tar -xJf .github/draw/scene.tar.xz; export HOME="$RUNNER_TEMP/home"
cargo build --release -p fio-app 2>&1 | tail -1; app="$CARGO_TARGET_DIR/release/fio-app"
fio(){ "$app" --no-window "$@" < /dev/null 2>&1; }
{ time "$app" --autocaulk maps/a0.json maps/caulked.json --clip < /dev/null; } > "$out/caulk.txt" 2>&1; cat "$out/caulk.txt"
cp maps/caulked.json "$out/"; python3 job/blockout.py maps/caulked.json maps/blocknew.json || true
for m in a0 a1 a2 caulked; do
  fio --play --map maps/$m.json --renderer Advanced --view-size 1920x1080 --frames 6 --shot "0,390,0,-90,0=$out/${m}_0.png" --shot "700,90,-300,-120,8=$out/${m}_1.png" --shot "-250,470,-900,50,-18=$out/${m}_2.png" --shot "1500,420,-500,200,-8=$out/${m}_3.png" | grep -iE "panick|error" || true
done
for m in block blocknew; do [ -f maps/$m.json ] || continue
  fio --play --map maps/$m.json --renderer Advanced --view-size 1920x1080 --frames 6 --shot "300,560,-150,60,-22=$out/${m}_0.png" --shot "1450,560,-150,80,-24=$out/${m}_1.png" --shot "300,180,-60,50,-10=$out/${m}_2.png" --shot "-1000,1350,-1500,45,-35=$out/${m}_3.png" | grep -iE "panick|error" || true
done
for n in 1 2; do for m in a0 a1 a2 caulked; do echo "== $m"; fio --play --map maps/$m.json --renderer Advanced --bench 60 --bench-size 1920x1080 --cam 0,390,0,-90,0 | tail -12; done; done | tee "$out/times.txt"
