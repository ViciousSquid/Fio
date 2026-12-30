o=$1; F=.github/draw/job/files; xz -dc $F/old.json.xz > maps/CTF_TunnelOld.json; xz -dc $F/hexold.json.xz > maps/CTF_HexagonOld.json; xz -dc $F/OldInk.obj.xz > assets/models/cel/OldInk.obj; cargo build --release -p fio-app 2>&1 | tail -1; app="$CARGO_TARGET_DIR/release/fio-app"
cat > t.py <<'P'
import subprocess,time,sys
app,o=sys.argv[1:3];T={'CTF_Tunnel':{'cave':'-1700,115,-700,-60,0','wheel':'-1283,115,1200,-90,0','passW':'-851,115,250,-90,0'},'CTF_Hexagon':{'green':'578,406,-257,175,-23','floor':'0,6,-64,169,20','fall':'60,40,-1500,-95,-8','fan':'-1698,198,-221,-12,-16'}}
def run(m,c,f):
    t=time.time();subprocess.run([app,'--no-window','--map',f'maps/{m}.json','--play','--seed','1234','--quality','high','--view-size','1920x1080','--frames',str(f),'--shot',c+'='+o+'/t.png'],stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL);return time.time()-t
for M,C in T.items():
  for n,c in C.items():
    B={}
    for r in range(3):
        for m in(M+'Old',M): a=run(m,c,30);b=run(m,c,230);B.setdefault(m,[]).append((b-a)/.2)
    print(n,{m:[round(x,1) for x in sorted(v)] for m,v in B.items()},'ms a frame',flush=True)
P
uptime; python3 t.py "$app" "$o"; uptime; rm -f "$o/t.png"
