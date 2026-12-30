import zipfile,sys,json,os
p=sys.argv[1]; q=p+'.new'
a=zipfile.ZipFile(p); b=zipfile.ZipFile(q,'w'); b.comment=a.comment
for i in a.infolist():
    d=a.read(i)
    if i.filename=='metadata.json':
        m=json.loads(d); m.update(title='Multiplayer',version='4.0',description='Deathmatch, Team Deathmatch and Capture the Flag against bots, on foot or flying, in six arenas.'); d=json.dumps(m,indent=2).encode()
    b.writestr(i,d,compress_type=i.compress_type)
b.close(); os.replace(q,p)
