. .github/draw/job/files/lib.sh; build --workspace --all-targets || exit 1
export -f one; export O W
# Everything not ignored, in release; five programs at a time. (macos_menu: the main thread; CI has it.)
grep -v ' macos_menu ' "$W/list" | awk '{print NR, $0}' > "$W/l2"
xargs -P 5 -L 1 bash -c 'one 560 "$(basename $1)_$2_$3" "$1" "$4" --test-threads=3' < "$W/l2"
rm -rf "$TMPDIR"
echo "ran $(ls "$O"/*.log | wc -l) programs, after ${SECONDS}s"; grep -hE "^test result" "$O"/*.log | awk '{p+=$4;f+=$6;i+=$8} END {print p" passed, "f" failed, "i" ignored"}'
grep -HE "FAILED$|^exit [^0]" "$O"/*.log | sed "s|$O/||" | sort -u | head -60; grep -hE "^exit" "$O"/*.log | sort | uniq -c | sort -k5 -n | tail -3
mkdir -p "$O/ok"; for l in "$O"/*.log; do grep -q "^exit 0 " "$l" && mv "$l" "$O/ok/"; done; tail -n 2 -q "$O"/ok/*.log | grep '^exit' > /dev/null
