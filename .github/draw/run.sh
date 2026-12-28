out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 RUST_MIN_STACK=8388608
export HOME="$RUNNER_TEMP/home"
cargo build --release -p fio-app > "$out/build_app.txt" 2>&1 || { grep -E "^error" -A12 "$out/build_app.txt" | head -80; exit 1; }
cargo test --release -p fio-app --bin fio-app --no-run > "$out/build.txt" 2>&1 || { grep -E "^error" -A12 "$out/build.txt" | head -80; exit 1; }
bin=$(grep Executable "$out/build.txt" | sed 's/.*(\(.*\))/\1/'); case $bin in /*) ;; *) bin=$PWD/$bin;; esac
app=$(dirname "$(dirname "$bin")")/fio-app; ls -la "$app"
# DM_Overgrown and DM_Station, drawn and timed.
for v in turbine=600,95,560,-120,8 canal=1850,330,-560,130,-10 yard=1650,95,-1700,150,4 west=-1600,255,350,-60,-14 paint=720,100,1270,-22,6 pit=300,-145,300,-130,14 gallery=60,330,-1690,35,-10; do name=${v%%=*}; echo "== DM_Overgrown $name"; "$app" --no-window --play --map maps/DM_Overgrown.json --renderer Advanced --bench 30 --bench-size 1920x1080 --bench-rows quality --shot "${v#*=}=$out/og_$name.png" < /dev/null 2>&1 | grep -aE "Automatic|panick" | head -4; done 2>&1 | tee "$out/times.txt"
for v in hall=1180,-860,1500,200,8 tanks=-330,-430,560,215,-12 machines=-500,-880,1040,50,20 catwalk=970,-265,1700,-90,-6; do name=${v%%=*}; echo "== DM_Station $name"; "$app" --no-window --play --map maps/DM_Station.json --renderer Advanced --bench 30 --bench-size 1920x1080 --bench-rows quality --shot "${v#*=}=$out/st_$name.png" < /dev/null 2>&1 | grep -aE "Automatic|panick" | head -4; done 2>&1 | tee -a "$out/times.txt"
