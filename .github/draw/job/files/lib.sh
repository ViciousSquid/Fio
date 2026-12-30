O=$1; R=$PWD; export TMPDIR="$RUNNER_TEMP/tst"; mkdir -p "$TMPDIR" "$HOME"; export RUST_MIN_STACK=8388608 RUST_BACKTRACE=0
W=$RUNNER_TEMP/tl; rm -rf "$W"; mkdir -p "$W" "$O"
# build ARGS.. : lists "package-dir kind name exe" in $W/list
build() { cargo test --release --no-run --message-format=json "$@" 2>"$O/build.txt" | python3 -c '
import sys,json,os
for l in sys.stdin:
    try: d=json.loads(l)
    except Exception: continue
    if d.get("executable") and d.get("profile",{}).get("test"): print(os.path.dirname(d["manifest_path"]),d["target"]["kind"][0],d["target"]["name"],d["executable"])' > "$W/list"
  grep -A12 '^error' "$O/build.txt" && { echo BUILD FAILED; return 1; }; grep -c . "$W/list"; echo "built after ${SECONDS}s"; }
# one SECONDS LOG DIR EXE ARGS.. : a test program with a limit in time
one() { local s=$1 l="$O/$2.log" d=$3; shift 3; local t=$SECONDS; (cd "$d" && CARGO_MANIFEST_DIR="$d" perl -e 'alarm shift; exec @ARGV or die' "$s" "$@" > "$l" 2>&1 < /dev/null); local e=$?; echo "exit $e after $((SECONDS-t))s" >> "$l"; tail -c 300000 "$l" > "$l.t" && mv "$l.t" "$l"; }
exe() { grep " $1 $2 " "$W/list" | head -1; }   # KIND NAME
