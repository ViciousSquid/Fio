# The package, the arena's picture, and the tests of Multiplayer. $1: results.
o=$1; F=.github/draw/job/files; export RUST_MIN_STACK=8388608
say() { echo "[$SECONDS s] $*"; }
( cd sdk/examples/multiplayer && cargo test > "$o/guest.txt" 2>&1; say "guest tests $?" ) &
T=app/fio-app/src/multiplayer_tests.rs; cat $F/mk.rs >> $T
cargo build --release -p fio-app > "$o/build.txt" 2>&1; say "app $?"
cargo test --release -p fio-app --bins --no-run > "$o/build_t.txt" 2>&1; say "app tests $?"
t=$(sed -n 's/.*Executable.*(\(.*\)).*/\1/p' "$o/build_t.txt" | grep fio_app | tail -1); case "$t" in /*) ;; *) t="$PWD/$t";; esac; say "$t"
app="$CARGO_TARGET_DIR/release/fio-app"; R=$PWD
( cd app/fio-app; OUT="$o/Multiplayer.fiopak" "$t" multiplayer_tests::make --ignored --exact > "$o/pack.txt" 2>&1; say "pack $?"
  python3 -I "$R/$F/title.py" "$o/Multiplayer.fiopak"; ls -la "$o/Multiplayer.fiopak" ) &
( a=(); while read -r n c; do a+=(--shot "$c=$o/p_$n.png"); done < $F/cams.txt
  "$app" --no-window --play --map maps/CTF_Hexagon.json --seed 1234 --renderer Advanced --quality ultra --view-size 1600x900 --frames 40 "${a[@]}" < /dev/null > "$o/pictures.txt" 2>&1; say "pictures $?"
  sips -s format jpeg -s formatOptions 92 "$o"/p_*.png --out "$o" > /dev/null; rm -f "$o"/p_*.png ) &
wait
( cd app/fio-app; for g in multiplayer_tests multiplayer_cost_tests multiplayer_training play_with_tests example_game_tests sound; do ( "$t" $g --test-threads=2 > "$o/t_$g.txt" 2>&1; say "$g $?" ) & done; wait )
grep -HE "^test result|FAILED|panicked|^error" -A3 "$o"/t_*.txt "$o/guest.txt" "$o/pack.txt" "$o/build.txt" "$o/build_t.txt" | sed "s|$o/||" | cut -c1-400 | head -80
grep -iE "missing|not found|warn|error|panick" "$o/pictures.txt" | sort | uniq -c | head -20
