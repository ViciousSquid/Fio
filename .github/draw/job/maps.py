# the maps sent as what differs from the repository's own
import json,glob,lzma,os
for f in glob.glob('.github/draw/job/maps/*.xz'):
    d=json.loads(lzma.open(f).read()); m=json.load(open('maps/'+d['base'])) if d['base'] else {}
    m.update(d['with']); json.dump(m,open('maps/'+os.path.basename(f)[:-3],'w'))
