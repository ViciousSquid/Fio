export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 FIO_NO_AUDIO=1 HOME="$RUNNER_TEMP/home"
J=.github/draw/job; if [ -s $J/patch.diff ]; then git apply --3way $J/patch.diff > "$1/patch.txt" 2>&1 || { git apply $J/patch.diff >> "$1/patch.txt" 2>&1 || { echo PATCH FAILED; exit 1; }; }; fi
bash $J/job0.sh "$1" > "$1/job.txt" 2>&1; echo "exit $?" >> "$1/job.txt"
