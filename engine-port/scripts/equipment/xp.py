"""Read, write and draw REXPaint .xp files with native cells (glyph, fg, bg)."""
import gzip,struct,sys
import numpy as np
def read(p):
    d=gzip.open(p,'rb').read(); ver,n=struct.unpack_from('<ii',d,0); o=8; L=[]
    for _ in range(n):
        w,h=struct.unpack_from('<ii',d,o); o+=8
        a=np.frombuffer(d,dtype=np.dtype([('g','<u4'),('c','u1',6)]),count=w*h,offset=o).reshape(w,h).T.copy(); o+=w*h*10
        L.append(a)
    return ver,L
def write(p,ver,L):
    out=struct.pack('<ii',ver,len(L))
    for a in L: out+=struct.pack('<ii',a.shape[1],a.shape[0])+a.T.tobytes()
    with open(p,'wb') as f:
        with gzip.GzipFile(filename='',mode='wb',fileobj=f,mtime=0) as z: z.write(out)
def dump(a,x0,y0,w,h):
    for r in a[y0:y0+h,x0:x0+w]: print(''.join(chr(c['g']) if 32<=c['g']<127 else ('.' if c['g'] in(0,) else '#') for c in r))
if __name__=='__main__':
    for p in sys.argv[1:]:
        v,L=read(p); print(p,'ver',v,'layers',len(L),[a.shape[::-1] for a in L])
        for i,a in enumerate(L):
            u=np.unique(a['g']); print('  L',i,'glyphs',u[:20].tolist(),'bg',len(np.unique(a['c'][...,3:].reshape(-1,3),axis=0)))
        print('  meta row0',[chr(c) if 32<=c<127 else c for c in L[0]['g'][0][:24].tolist()],'col0',[chr(c) if 32<=c<127 else c for c in L[0]['g'][:6,0].tolist()])
