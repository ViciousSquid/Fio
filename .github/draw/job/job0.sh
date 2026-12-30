o=$1; F=.github/draw/job/files; cp $F/lean_path.txt $RUNNER_TEMP/lp.txt; unzip -qo packages/CTF_Hexagon.fiopak -d .; tar -xJf $F/lean.tar.xz; cargo build --release -p fio-app 2>&1 | tail -1; app="$CARGO_TARGET_DIR/release/fio-app"
for m in CTF_Hexagon CTF_Lean; do ( mkdir -p "$o/$m"; a=(); i=1000; while read -r at; do i=$((i+1)); a+=(--shot "$at=$o/$m/f$i.png"); done < $RUNNER_TEMP/lp.txt
"$app" --no-window --play --map maps/$m.json --seed 1234 --renderer Advanced --quality high --view-size 960x540 --frames 2 "${a[@]}" < /dev/null > "$o/log_$m.txt" 2>&1; sips -s format jpeg -s formatOptions 86 "$o/$m"/*.png --out "$o/$m" > /dev/null; rm -f "$o/$m"/*.png ) & done; wait
cat > t.py <<'P'
import subprocess,time,sys
app,o=sys.argv[1:3];C={'above':'-453,478,-20,-33,-60','floor':'0,6,-64,169,20','green':'578,406,-257,175,-23','fan':'-1698,198,-221,-12,-16','fall':'60,40,-1500,-95,-8'}
def run(m,q,c,f):
    t=time.time();subprocess.run([app,'--no-window','--map',f'maps/{m}.json','--play','--seed','1234','--quality',q,'--view-size','1920x1080','--frames',str(f),'--shot',c+'='+o+'/t.png'],stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL);return time.time()-t
for q in('high',):
    for n,c in C.items():
        B={}
        for r in range(3):
            for m in('CTF_Hexagon','CTF_Lean'): a=run(m,q,c,40);b=run(m,q,c,340);B.setdefault(m,[]).append((b-a)/.3)
        print(q,n,{m:[round(x,2) for x in sorted(v)] for m,v in B.items()},'ms a frame',flush=True)
P
uptime; python3 t.py "$app" "$o"; uptime; rm -f "$o/t.png"
