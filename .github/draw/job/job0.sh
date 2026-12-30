o=$1; cp .github/draw/job/files/* .github/draw/; mv .github/draw/job $RUNNER_TEMP/job_done; mkdir -p p; tar -xJf .github/draw/way.tar.xz; cargo build --release -p fio-app 2>&1 | tail -1; app="$CARGO_TARGET_DIR/release/fio-app"
for m in CTF_Hexagon CTF_Fast; do ( mkdir -p "$o/film_$m"; a=(); i=1000; while read -r at; do i=$((i+1)); a+=(--shot "$at=$o/film_$m/f$i.png"); done < .github/draw/path.txt
"$app" --no-window --play --map maps/$m.json --seed 1234 --renderer Advanced --quality high --view-size 960x540 --frames 3 "${a[@]}" < /dev/null > "$o/log_$m.txt" 2>&1; sips -s format jpeg -s formatOptions 84 "$o/film_$m"/*.png --out "$o/film_$m" > /dev/null; rm -f "$o/film_$m"/*.png ) & done; wait
cat > t.py <<'P'
import subprocess,time,sys
app,o=sys.argv[1:3];C={'above':'-453,478,-20,-33,-60','floor':'0,6,-64,169,20','green':'578,406,-257,175,-23','fan':'-1698,198,-221,-12,-16'}
def run(m,q,c,f):
    t=time.time();subprocess.run([app,'--no-window','--map',f'maps/{m}.json','--play','--seed','1234','--quality',q,'--view-size','1920x1080','--frames',str(f),'--shot',c+'='+o+'/t.png'],stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL);return time.time()-t
for q in('medium','high'):
    for n,c in C.items():
        B={}
        for r in range(4):
            for m in('CTF_Hexagon','CTF_Fast'): a=run(m,q,c,60);b=run(m,q,c,360);B.setdefault(m,[]).append((b-a)/.3)
        print(q,n,{m:(round(min(v),2),round(sorted(v)[1],2)) for m,v in B.items()},'ms a frame (best, second best of 4)',flush=True)
P
uptime >> "$o/play.txt"; python3 t.py "$app" "$o" >> "$o/play.txt" 2>&1; uptime >> "$o/play.txt"; rm -f "$o/t.png"
