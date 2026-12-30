"""rays.py FAST part parts : from every node of the bots' mesh and every 6th camera of the film, rays all round; the first drawn solid each hits, and is the face it hits taken off?"""
import os
os.environ['OMP_NUM_THREADS']='1'
import sys,json,collections,time;S='/tmp/claude-0/s/432785284327/scratchpad/';sys.path[:0]=[S+'pylib']
import numpy as np
A=json.load(open(sys.argv[4] if len(sys.argv)>4 else S+'opt/hex_in.json'));F={b['id']:b for b in json.load(open(sys.argv[1]))['brushes']};k,K=int(sys.argv[2]),int(sys.argv[3]);t0=time.time()
key=lambda p:tuple(round(v,3)+0. for v in(*p['n'],p['d']));H=[]
for b in A['brushes']:
    if b.get('is_trigger') or b.get('hidden') or not b.get('geometry') or len(b['geometry']['planes'])<4 or b.get('operation')=='subtract': continue
    P=b['geometry']['planes']
    if all('tools/' in p['texture'] for p in P): continue
    f=F.get(b['id']);N={key(p) for p in f['geometry']['planes'] if 'nodraw' in p['texture']} if f else set()
    H.append((b,P,[key(p) in N and 'nodraw' not in p['texture'] for p in P],['nodraw' in p['texture'] for p in P]))
M=max(len(h[1]) for h in H);n=len(H);NN=np.zeros((n,M,3));DD=np.full((n,M),1e9);OFF=np.zeros((n,M),bool);ND=np.zeros((n,M),bool)
for i,(b,P,o,w) in enumerate(H):
    m=len(P);NN[i,:m]=[p['n'] for p in P];DD[i,:m]=np.array([p['d'] for p in P])+NN[i,:m]@np.array(b['pos'],float);OFF[i,:m]=o;ND[i,:m]=w
CC=np.array([h[0]['pos'] for h in H],float);HH=np.array([h[0]['size'] for h in H],float)/2
nav=json.load(open(S+'bots/arena/navigation/CTF_Hexagon.json'));E=[]
def w(o):
    if isinstance(o,dict):
        for v in o.values(): w(v)
    elif isinstance(o,list):
        if len(o)==3 and all(isinstance(v,(int,float)) for v in o): E.append(tuple(o))
        else: [w(v) for v in o]
w(nav);E=sorted({(round(a),round(b),round(c)) for a,b,c in E});cams=[tuple(map(float,l.split(',')[:3])) for l in open(S+'cw8/path_CTF_Final9.txt')][::6]
P0=[np.array([x,y+q,z],float) for i,(x,y,z) in enumerate(E) for q in((70,) if i%3 else (45,120))]+[np.array(c) for c in cams];P0=P0[k::K];rng=np.random.default_rng(k);bad=collections.defaultdict(list);done=0
G=np.arange(700)+.5;Y=1-2*G/700;R=np.sqrt(1-Y*Y);T=G*2.399963;D0=np.c_[R*np.cos(T),Y,R*np.sin(T)]
for o in P0:
    if time.time()-t0>float(os.environ.get('LIM',55)): break
    a=rng.uniform(0,6.283);D=D0@np.array([[np.cos(a),0,np.sin(a)],[0,1,0],[-np.sin(a),0,np.cos(a)]]);v=CC-o;dist=np.linalg.norm(np.maximum(np.abs(v)-HH,0),axis=1);near=np.argsort(dist);near=near[dist[near]<1600]
    if ((DD[near[:80]]-NN[near[:80]]@o)>0).all(1).any(): continue      # inside a solid
    best=np.full(700,1e9);hit=np.full((700,2),-1)
    for s in range(0,len(near),160):
        j=near[s:s+160];act=np.where(best>dist[j[0]])[0]
        if not len(act): break
        aa=np.einsum('imk,rk->rim',NN[j],D[act]);bb=(DD[j]-NN[j]@o)[None]
        with np.errstate(divide='ignore',invalid='ignore'): q=bb/aa
        en=np.where(aa<-1e-9,q,-np.inf);w_=en.argmax(2);en=en.max(2);ex=np.where(aa>1e-9,q,np.inf).min(2);ok=(en>0)&(en<ex-1e-3)&~((np.abs(aa)<=1e-9)&(bb<0)).any(2)
        e=np.where(ok,en,1e9);m=e.argmin(1);r=np.arange(len(act));u=e[r,m]<best[act]-.02;best[act[u]]=e[r,m][u];hit[act[u],0]=j[m[u]];hit[act[u],1]=w_[r,m][u]
    done+=1
    for r in np.where(hit[:,0]>=0)[0]:
        i,f=hit[r]
        if OFF[i,f]: bad[(i,f)].append(([round(float(x)) for x in o],[round(float(x)) for x in o+D[r]*best[r]]))
json.dump([[H[i][0]['id'],H[i][0]['name'],key(H[i][1][f]),len(v),v[0]] for (i,f),v in bad.items()],open(S+f'opt/rays{k}.json','w'));print(k,done,'of',len(P0),'places',len(bad),'faces seen')
