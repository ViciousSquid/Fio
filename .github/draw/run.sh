out=$1; export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
tar -xJf .github/draw/scene.tar.xz; export HOME="$RUNNER_TEMP/home"
cargo build --release -p fio-app 2>&1 | tail -1; app="$CARGO_TARGET_DIR/release/fio-app"
draw(){ m=$1; shift; a=(); i=0; for s in "$@"; do a+=(--shot "$s=$out/${m}_$i.png"); i=$((i+1)); done
  cp "navigation/$N.json" "navigation/$m.json" 2>/dev/null
  "$app" --no-window --play --map "maps/$m.json" --renderer Advanced --view-size 1920x1080 --frames ${FR:-6} "${a[@]}" < /dev/null 2>&1 | grep -iE "panick|error" || true; }
N=none; draw CTF_Fortress "-1500,900,-1450,45,-24" "-1050,60,-160,176,2" "1050,120,140,-4,-2" "-1900,150,120,190,-22" "1900,150,-120,10,-22" "-40,-700,-900,88,38" "-620,330,-620,45,-26" "0,1150,1,90,-88"
FR=240; cp maps/CTF_Fortress.json maps/later.json; draw later "0,1150,1,90,-88" "-620,330,-620,45,-26" "-40,-700,-900,88,38"
