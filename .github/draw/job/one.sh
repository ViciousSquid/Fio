# one request: one.sh its-folder
d=$1; n=$(basename "$d"); . "$d/how"; p="$RUNNER_TEMP/$n.ppm"; o="$OUTDIR/$n"; rm -f "$p"; mkfifo "$p"; a=$(date +%s)
case $kind in
  film) "$RUNNER_TEMP/encode" "$o.mp4" "$fps" < "$p" > "$o.made" & ;;
  still) python3 "$J/stills.py" "$o" < "$p" > "$o.made" & ;;
  note) cat "$p" > /dev/null & ;;
esac; w=$!
args=(); while IFS= read -r l; do l=${l//@PIPE@/$p}; l=${l//@OUT@/$o}; args+=("${l//@DIR@/$d}"); done < "$d/args"
nice -n 15 perl -e 'alarm shift; exec @ARGV or die' 3000 env "${args[@]:0:$envs}" "$APP" "${args[@]:$envs}" < /dev/null > "$o.log" 2>&1; x=$?
( : > "$p" ) & u=$!; wait $w; kill $u 2>/dev/null; rm -f "$p"; echo "$x" > "$o.exit"
echo "$n: exit $x, $(cat "$o.made" 2>/dev/null), $(( $(date +%s) - a )) s"
