o=$1; F=.github/draw/job/files; xz -dc $F/hexold.json.xz > maps/HexOld.json; xz -dc $F/hexC.json.xz > maps/HexOneInk.json; xz -dc $F/hexD.json.xz > maps/HexOldLamps.json; for i in OldInk OneInk; do xz -dc $F/$i.obj.xz > assets/models/cel/$i.obj; done; cargo build --release -p fio-app 2>&1 | tail -1; app="$CARGO_TARGET_DIR/release/fio-app"
cat > t.py <<'P'
import subprocess,time,sys
app,o=sys.argv[1:3];C={'green':'578,406,-257,175,-23','floor':'0,6,-64,169,20','fan':'-1698,198,-221,-12,-16'};M=('HexOld','CTF_Hexagon','HexOneInk','HexOldLamps')
def run(m,c,f):
    t=time.time();subprocess.run([app,'--no-window','--map',f'maps/{m}.json','--play','--seed','1234','--quality','high','--view-size','1920x1080','--frames',str(f),'--shot',c+'='+o+'/t.png'],stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL);return time.time()-t
for n,c in C.items():
    A={m:[] for m in M};B={m:[] for m in M}
    for r in range(5):
        for m in M[r%4:]+M[:r%4]: A[m].append(run(m,c,30));B[m].append(run(m,c,230))
    print(n,{m:(round((min(B[m])-min(A[m]))/.2,1),round((sorted(B[m])[2]-sorted(A[m])[2])/.2,1)) for m in M},'ms a frame (best, middle)',flush=True)
P
uptime; python3 t.py "$app" "$o"; uptime; rm -f "$o/t.png"
