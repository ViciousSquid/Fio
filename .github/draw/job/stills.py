# the pictures of a PPM stream, each a .png: stills.py prefix
import sys,zlib,struct
i=sys.stdin.buffer; n=0
def c(t,d): return struct.pack('>I',len(d))+t+d+struct.pack('>I',zlib.crc32(t+d))
while i.readline():
    w,h=map(int,i.readline().split()); i.readline(); b=i.read(w*h*3)
    if len(b)<w*h*3: break
    n+=1; raw=b''.join(b'\0'+b[y*w*3:(y+1)*w*3] for y in range(h))
    open('%s_%02d.png'%(sys.argv[1],n),'wb').write(b'\x89PNG\r\n\x1a\n'+c(b'IHDR',struct.pack('>IIBBBBB',w,h,8,2,0,0,0))+c(b'IDAT',zlib.compress(raw,6))+c(b'IEND',b''))
print('%d stills'%n)
