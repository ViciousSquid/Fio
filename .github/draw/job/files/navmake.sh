#!/bin/bash
# navmake.sh [FOLDER [TOOLS [SPOTS]]]: the navigation file anew from FOLDER/maps/CTF_Hexagon.json (put the clips in first: patch.py MAP MAP).
# Scouts it, puts it right by rule, has a bot walk every link, and leaves out what it could not walk, until all can be walked.
B0=/tmp/claude-0/s/432785284327/scratchpad/bots; R=${1:-$B0/arena}; B=${2:-$B0/nav/target/release}; W=$R/../work; mkdir -p $W $R/navigation; : > $W/badlinks.txt
DUMP=$W/flood37.txt $B/pit $R CTF_Hexagon 37 55 16 18
$B/make $R CTF_Hexagon > $W/make.txt; mv $R/*_spots.txt $W/; cp $R/navigation/CTF_Hexagon.json $W/scouted.json; grep "^CTF" $W/make.txt
for round in 1 2 3 4 5 6 7 8; do
  cp $W/scouted.json $R/navigation/CTF_Hexagon.json; $B/mend $R CTF_Hexagon $W/badlinks.txt $W/flood37.txt > $W/mend$round.txt; tail -2 $W/mend$round.txt | head -1
  for p in 0 1 2 3; do $B/links $R CTF_Hexagon $p 4 > $W/links$p.txt & done; wait
  tail -qn1 $W/links?.txt; n=$(cat $W/links?.txt | grep -c BADLINK); cat $W/links?.txt | grep BADLINK >> $W/badlinks.txt
  cat $W/links?.txt | grep -v BADLINK > $W/walked$round.txt; [ $n = 0 ] && break
done
$B/check $R CTF_Hexagon > $W/check.txt; grep "^BAD\|no floor\|None" $W/check.txt | cut -c1-160
