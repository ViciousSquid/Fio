o=$1; F=.github/draw/job/files; mv maps/CTF_Tunnel.json $RUNNER_TEMP/new.json; xz -dc $F/old.json.xz > maps/CTF_TunnelOld.json; cp $RUNNER_TEMP/new.json maps/CTF_Tunnel.json; cargo build --release -p fio-app 2>&1 | tail -1; app="$CARGO_TARGET_DIR/release/fio-app"
cat > t.py <<'P'
import subprocess,time,sys
app,o=sys.argv[1:3];C={'cave':'-1700,115,-700,-60,0','wheel':'-1283,115,1200,-90,0','annex':'-300,115,1250,60,0','spine':'342,115,300,-90,0','base2':'1500,160,-900,-40,0','passW':'-851,115,250,-90,0'}
def run(m,c,f):
    t=time.time();subprocess.run([app,'--no-window','--map',f'maps/{m}.json','--play','--seed','1234','--quality','high','--view-size','1920x1080','--frames',str(f),'--shot',c+'='+o+'/t.png'],stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL);return time.time()-t
for n,c in C.items():
    B={}
    for r in range(2):
        for m in('CTF_TunnelOld','CTF_Tunnel'): a=run(m,c,40);b=run(m,c,340);B.setdefault(m,[]).append((b-a)/.3)
    print(n,{m:[round(x,2) for x in sorted(v)] for m,v in B.items()},'ms a frame',flush=True)
P
uptime; python3 t.py "$app" "$o"; uptime; rm -f "$o/t.png"
