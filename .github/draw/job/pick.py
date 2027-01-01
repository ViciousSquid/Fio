"the stretch of a match in which the camera of a cutscene sees the most fighting: pick.py cutscene note solid.gz > seconds"
import sys,json,gzip,math,struct
C=json.load(open(sys.argv[1]))['camera']; raw=gzip.open(sys.argv[3]).read(); nx,ny,nz,x0,y0,z0,c=struct.unpack('<3i4f',raw[:28]); bits=raw[28:]
def cam(t):
    j=next((j for j in range(1,len(C)) if C[j]['time']>=t),len(C)-1); a,b=C[j-1],C[j]; f=min(1,max(0,(t-a['time'])/max(b['time']-a['time'],1e-6))); m=lambda x,y:x+(y-x)*f
    return {'pos':[m(x,y) for x,y in zip(a['pos'],b['pos'])],'yaw':m(a['yaw'],b['yaw']),'pitch':m(a['pitch'],b['pitch'])}
def solid(x,y,z):
    i,j,k=int((x-x0)//c),int((y-y0)//c),int((z-z0)//c)
    if not(0<=i<nx and 0<=j<ny and 0<=k<nz): return False
    n=(i*ny+j)*nz+k; return bits[n>>3]>>(n&7)&1
def sees(a,b,d):
    n=int(d/24)
    return not any(solid(a[0]+(b[0]-a[0])*i/n,a[1]+(b[1]-a[1])*i/n,a[2]+(b[2]-a[2])*i/n) for i in range(2,n-1)) if n>3 else True
N=[]; I=[]
for l in open(sys.argv[2]):
    p=l.split(); I.append([[float(v) for v in e.split(',')[1:]] for e in p[1:] if e[0]=='!']); p=[e for e in p if e[0]!='!']; N.append((float(p[0]),{int(q[0]):[float(v) for v in q[1:]] for q in (e.split(',') for e in p[1:])}))
hurt={}
for (t,a),(u,b) in zip(N,N[1:]):
    for k,v in b.items():
        if k in a and v[4]<a[k][4]: hurt[k]=hurt.get(k,[])+[u]
step=N[1][0]-N[0][0]; long=C[-1]['time']; K=[cam(i*.4) for i in range(int(long/.4))]
best=[]
for b in range(4,int(N[-1][0]-long-2),2):
    got=[]; fights=0; item=[0,0]
    for i,k in enumerate(K):
        t=b+i*.4; row=N[min(len(N)-1,int(round(t/step)))][1]; yaw,pit=math.radians(k['yaw']),math.radians(k['pitch']); f=(math.cos(yaw)*math.cos(pit),math.sin(pit),math.sin(yaw)*math.cos(pit)); s=0
        for who,v in row.items():
            if v[3]: continue
            d=[v[j]+(20 if j==1 else 0)-k['pos'][j] for j in range(3)]; D=math.sqrt(sum(x*x for x in d))
            if D<70 or D>1900 or sum(x*y for x,y in zip(d,f))/D<.62 or not sees(k['pos'],[k['pos'][j]+d[j] for j in range(3)],D): continue
            w=min(1,(520/D)**1.5); hit=any(-.3<t-u<1.2 for u in hurt.get(who,[])); fights+=hit*w; s+=w*(3 if hit else 1)
        for v in I[min(len(I)-1,int(round(t/step)))]:          # the Rage and the like: better there than taken
            d=[v[j]-k['pos'][j] for j in range(3)]; D=math.sqrt(sum(x*x for x in d))+1
            if D<750 and sum(x*y for x,y in zip(d,f))/D>.7 and sees(k['pos'],v,D): item[0]+=1; item[1]+=v[3]
        got.append(min(s,5)**.5)
    empty=m=0
    for g in got:
        m=m+1 if g<.3 else 0; empty=max(empty,m)
    best.append((sum(got)/len(got)-.012*empty+(.35*item[1]/item[0] if item[0] else 0),b,item,round(fights,1),empty*.4))
best.sort(reverse=True); print(best[0][1]); print(len(N),best[:4],best[-1],file=sys.stderr)
