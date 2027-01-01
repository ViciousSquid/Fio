"pictures from a pipe of PPMs, as BMP files: stills.py pipe folder"
import sys,os,struct
os.makedirs(sys.argv[2],exist_ok=True); f=open(sys.argv[1],'rb',1<<20); n=0
while f.readline():
    w,h=map(int,f.readline().split()); f.readline(); d=bytearray(f.read(w*h*3))
    if len(d)<w*h*3: break
    d[0::3],d[2::3]=d[2::3],d[0::3]; pad=(-w*3)%4; b=b''.join(bytes(d[i*w*3:(i+1)*w*3])+bytes(pad) for i in range(h))
    open(f'{sys.argv[2]}/{n:03d}.bmp','wb').write(b'BM'+struct.pack('<IHHI',54+len(b),0,0,54)+struct.pack('<IiiHHIIiiII',40,w,-h,1,24,0,len(b),2835,2835,0,0)+b); n+=1
print(n,'stills')
