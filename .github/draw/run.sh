out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 RUST_MIN_STACK=8388608
export HOME="$RUNNER_TEMP/home"
cargo build --release -p fio-app > "$out/build_app.txt" 2>&1 || { grep -E "^error" -A12 "$out/build_app.txt" | head -80; exit 1; }
cargo test --release -p fio-app --bin fio-app --no-run > "$out/build.txt" 2>&1 || { grep -E "^error" -A12 "$out/build.txt" | head -80; exit 1; }
bin=$(grep Executable "$out/build.txt" | sed 's/.*(\(.*\))/\1/'); case $bin in /*) ;; *) bin=$PWD/$bin;; esac
app=$(dirname "$(dirname "$bin")")/fio-app; ls -la "$app"
# DM_Station, drawn and timed.
for v in control=-1330,470,640,195,-4 hall=1180,-860,1500,200,8 tanks=-420,-800,-120,195,4 catwalk=970,-265,1700,-90,-6 promenade=900,110,-1000,-140,2 bridge=700,110,-1700,-100,4 atrium=0,-60,420,-90,24 lip=-1500,140,-900,115,8; do name=${v%%=*}; echo "== DM_Station $name"; "$app" --no-window --play --map maps/DM_Station.json --renderer Advanced --bench 30 --bench-size 1920x1080 --bench-rows quality --shot "${v#*=}=$out/st_$name.png" < /dev/null 2>&1 | grep -aE "Automatic|panick" | head -4; done 2>&1 | tee "$out/times.txt"
# The bots practise in every arena with the weights that are in the package now.
cd app/fio-app; export CARGO_MANIFEST_DIR=$PWD
time FIO_TRAIN=practice FIO_TRAIN_OUT="$out/practice.json" nice -n 10 "$bin" --exact multiplayer_training::trains_the_bots --ignored --nocapture 2>&1 | tail -20 | tee "$out/practice.txt"
