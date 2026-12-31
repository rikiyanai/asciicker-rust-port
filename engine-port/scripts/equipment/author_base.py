"""build_draft.py SPRITES OUT : DRAFT sheets of the witch kit (hat, wand, casting arc, broom, rider). Reads approved
sheets only, writes only into OUT. Every sheet: L0 metadata, L1 heights, L2 picture, upright and reflected halves."""
import sys,json,math,hashlib,os,numpy as np,xp
SPR,OUT=sys.argv[1],sys.argv[2]
KEY=(255,255,85);MAG=(255,0,255)
D=(102,0,153);SKIN=(255,153,102);HAND=(255,102,102);SL=(153,102,255);P1=(255,51,255);P2=(102,0,102);LEG=(153,51,0);K=(0,0,0)
HB=(51,0,102);HL=(102,51,204);HD=(51,0,51);BAND=(204,102,0);GOLD=(255,204,0)
WOOD=(204,153,102);WOOD2=(153,102,51);STRAW=(255,204,51);STRAW2=(204,102,0);BIND=(102,0,51)
RAMP=[(255,255,255),(255,204,255),(204,102,255),(153,51,255),(102,0,204)]
C=lambda s:s.encode('cp437')[0]
UP,LOW,LEFT,RIGHT,FULL=C('▀'),C('▄'),C('▌'),C('▐'),C('█')
FLIP={UP:LOW,LOW:UP,30:31,31:30,C('A'):C('V'),C('V'):C('A'),C('/'):C('\\'),C('\\'):C('/'),C('└'):C('┌'),C('┘'):C('┐'),C('┌'):C('└'),C('┐'):C('┘')}
DT=np.dtype([('g','<u4'),('c','u1',6)])
def layer(w,h,g,f,b):
    a=np.zeros((h,w),DT); a['g']=g; a['c']=f+b; return a
class Sheet:
    """cells[(angle,frame)][(row,col)]=(glyph,fg,bg,owner); fg or bg KEY = not drawn by this layer."""
    def __init__(s,name,w,h,anims): s.name,s.w,s.h,s.anims,s.n=name,w,h,anims,sum(anims); s.cells={(a,f):{} for a in range(8) for f in range(s.n)}
    def put(s,a,f,r,c,g,fg,bg=KEY,o='?'):
        if not (0<=r<s.h and 0<=c<s.w):
            raise ValueError(f'{s.name}: authored cell outside frame: angle={a} frame={f} row={r} col={c}')
        s.cells[a,f][r,c]=(g if isinstance(g,int) else C(g),fg,bg,o)
    def save(s,like):
        v,T=xp.read(f'{SPR}/{like}.xp'); W,H=s.w*s.n*2,s.h*8
        L0=layer(W,H,32,(0,0,0),KEY)
        for i,t in enumerate('8'+''.join(map(str,s.anims))): L0['g'][0,i]=ord(t)
        for y in range(4): L0['g'][y,0]=T[0]['g'][y,0]
        L1=layer(W,H,32,(0,0,0),MAG)
        for y in range(H): L1['g'][y,:]=ord('0123456789ABCDEFGHIJ'[s.h-1-y%s.h])
        L2=layer(W,H,0,(0,0,0),KEY)
        for (a,f),cs in s.cells.items():
            for (r,c),(g,fg,bg,o) in cs.items():
                L2[a*s.h+r,f*s.w+c]=(g,fg+bg); L2[a*s.h+s.h-1-r,(s.n+f)*s.w+c]=(FLIP.get(g,g),fg+bg)
        xp.write(f'{OUT}/{s.name}.xp',v,[L0,L1,L2])
def frame(L,a,c):
    n=2*sum(int(chr(g)) for g in L[0]['g'][0,1:4] if 48<g<58); H,W=L[0].shape; w,h=W//n,H//8; d={}
    for y in range(h):
        for x in range(w):
            k=L[2][a*h+y,c*w+x]; f=tuple(map(int,k['c'][:3])); b=tuple(map(int,k['c'][3:])); g=int(k['g'])
            if (b==MAG and(f==MAG or g in(0,32))) or(b==KEY and g in(0,32)): continue
            d[y,x]=(g,f,b)
    return d
sheets=[]
# ---- hat: relative to the crown (row of the old tip, column of the head) ----
BEND=[1,-1,-1,-1,-1,1,1,1]; BUCKLE={0:0,1:1,2:1,7:-1,6:-1}
def hat(sh,a,f,row,c):
    s=BEND[a]; P=lambda r,x,g,fg,bg=KEY,o='hat':sh.put(a,f,row+r,c+x,g,fg,bg,o)
    P(-2,0,'▄',HB); P(-2,s,'▄',HL,o='hat_tip')
    P(-1,0,'▌',HL,HB); P(-1,-s,'▐' if s>0 else '▌',HB)
    P(0,-1,'▐',HL); P(0,0,'*' if a in(3,4,5) else FULL,GOLD if a in(3,4,5) else HB,HB); P(0,1,'▌',HB)
    for x in(-1,0,1): P(1,x,'▀',GOLD if BUCKLE.get(a)==x else BAND,HD,o='hat_buckle' if BUCKLE.get(a)==x else 'hat_band')
    for x in(-2,2): P(1,x,'▄',HD,o='hat_brim')
def hats(name,w,h,anims,crown,cols,like):
    sh=Sheet(name,w,h,anims)
    for a in range(8):
        for f in range(sh.n): hat(sh,a,f,crown,cols[a])
    sh.save(like); sheets.append(sh)
hats('hat-stand',9,11,[1,8],2,[4]*8,'2026-10-08-witch-body'); hats('hat-attack',9,11,[8],2,[4]*8,'skins/witch/attack')
hats('hat-broom-rider',15,14,[1,8],4,[7]*8,'skins/witch/bee-rider')
# ---- wand: hand and direction are those of the sword on the same frame ----
STAR=[(15,RAMP[1]),('*',RAMP[0])]
def stick(sh,a,f,sword,dr=0,dc=0):
    """The wand lies in the cells of the sword of the same frame: wood from the hand on, a star instead of the point."""
    d=lambda q:math.hypot(q[0]-5,q[1]-4); far=sorted(sword,key=d); tip=far[-1]
    if d(tip)-d(far[0])<.9:
        for q in sword: sh.put(a,f,q[0]+dr,q[1]+dc,sword[q][0],WOOD,o='wand_stick')
        return
    for q in far[:-1]:
        g=sword[q][0]; sh.put(a,f,q[0]+dr,q[1]+dc,g if g in FLIP or g in(LEFT,RIGHT) else LEFT,WOOD if q!=far[0] else WOOD2,o='wand_stick')
    sh.put(a,f,tip[0]+dr,tip[1]+dc,*STAR[f%2],o='wand_star')
_,ST=xp.read(f'{SPR}/gear/stand/sword.xp')
w=Sheet('wand-stand',9,10,[1,8]); wr=Sheet('wand-broom-rider',15,14,[1,8])
for a in range(8):
    for f in range(9): q={k:v for k,v in frame(ST,a,f).items() if v[2]!=MAG or v[1]!=MAG}; stick(w,a,f,q); stick(wr,a,f,q,3,3)
w.save('gear/stand/sword'); wr.save('skins/witch/bee-rider'); sheets+=[w,wr]
_,SW=xp.read(f'{SPR}/gear/attack/sword.xp'); _,SO=xp.read(f'{SPR}/gear/attack/swoosh.xp'); _,AT=xp.read(f'{SPR}/skins/witch/attack.xp')
wa=Sheet('wand-attack',9,10,[8]); arc=Sheet('wand-arc',9,10,[8]); tips={}
for a in range(8):
    for f in range(8):
        sw=frame(SW,a,f); d=lambda q:math.hypot(q[0]-5,q[1]-4)
        body=frame(AT,a,f); hatc={(r-1,c) for r,c in sheets[1].cells[a,f]}
        if sw: stick(wa,a,f,sw); tips[a,f]=max(sw,key=d)
        so=[q for q,v in frame(SO,a,f).items() if v[1]==(0,255,255)]
        if not so: continue
        ref=tips.get((a,f)) or tips.get((a,f-1)) or (5,4)
        ang=lambda q:math.atan2(q[0]-4.5,q[1]-4)
        t={q:abs((ang(q)-ang(ref)+math.pi)%(2*math.pi)-math.pi) for q in so}; hi=max(t.values()) or 1; src=frame(SO,a,f)
        for q in so:
            if q in body or q in hatc or q in wa.cells[a,f]: continue
            u=t[q]/hi; col=RAMP[min(4,1+int(u*3.99))]
            if u>.82: arc.put(a,f,*q,'*' if (q[0]+q[1])%2 else '+',RAMP[2],o='arc_spark')
            else: arc.put(a,f,*q,src[q][0],col,o='arc')
wa.save('gear/attack/sword'); arc.save('gear/attack/sword'); sheets+=[wa,arc]
# ---- broom: a stick and straw, seen from above at 30 degrees, drawn in half cells ----
SEAT=(10.25,7.5); DIR=[(0,1),(1,1),(1,0),(1,-1),(0,-1),(-1,-1),(-1,0),(-1,1)]
def project(a,u):
    x,y=DIR[a]; n=math.hypot(x,y); return SEAT[0]+u*y/n*.5, SEAT[1]+u*x/n
def part(a,r,c):
    best=None
    for i in range(0,81):
        u=-4.7+i*.12; y,x=project(a,u); e=math.hypot(r-y,c-x)
        if u<-1.7: rad,o=.45+(-1.7-u)*.24,'straw'
        elif u<-1.2: rad,o=.42,'binding'
        else: rad,o=.27,'stick'
        if e<rad and(best is None or e/rad<best[0]): best=(e/rad,o,u)
    return best
rear=Sheet('broom',15,14,[1,8]); front=Sheet('broom-front',15,14,[1,8])
COL=dict(straw=STRAW,binding=BIND,stick=WOOD)
for a in range(8):
    for r in range(14):
        for c in range(15):
            q=[]
            for qr in(0,1):
                for qc in(0,1):
                    hit=[part(a,r+qr*.5+.125+i*.25,c+qc*.5+.125+j*.25) for i in(0,1) for j in(0,1)]; hit=[h for h in hit if h]
                    q.append(max(hit,key=lambda h:h[1]=='stick') if len(hit)>=2 else None)
            on=[i for i,v in enumerate(q) if v]
            if not on: continue
            names=[v[1] for v in q if v]
            # Ties must not depend on Python's randomized set iteration.
            o=max(set(names),key=lambda n:(names.count(n),{'straw':0,'stick':1,'binding':2}[n]))
            u=sum(v[2] for v in q if v)/len(on)
            if len(on)==4 or(len(on)==3 and o=='straw'): g,fg,bg=(('▒',STRAW,STRAW2) if o=='straw' else (FULL,COL[o],COL[o]))
            else:
                T=[(UP,{0,1}),(LOW,{2,3}),(LEFT,{0,2}),(RIGHT,{1,3})]; g=max(T,key=lambda t:len(t[1]&set(on))-.1*len(t[1]-set(on)))[0]
                fg,bg=(STRAW2 if o=='straw' else COL[o]),KEY
            near=(a in(0,1,7) and u>1.1) or(a in(3,4,5) and u<-.9)
            for f in range(9): (front if near else rear).put(a,f,r,c,g,fg,bg,'broom_'+o)
    for f in range(1,9):
        for j in range(7):
            u=-4.6-((f*3+j*5)%8)*.3; y,x=project(a,u); k=((f*7+j*3)%5-2)*.7; dx,dy=DIR[a]
            r,c=int(y+k*abs(dx)*.8),int(x+k*abs(dy)); age=min(4,1+((f*3+j*5)%8)//2)
            if (r,c) not in rear.cells[a,f] and (r,c) not in front.cells[a,f]: (front if a in(3,4,5) else rear).put(a,f,r,c,'+' if age>2 else '*',RAMP[min(3,age)],o='broom_spark')
rear.save('skins/witch/bee-rider'); front.save('skins/witch/bee-rider'); sheets+=[rear,front]
# ---- rider: head, torso and arms are the approved body's own cells, frame 0; seat, legs and grip are new ----
_,BO=xp.read(f'{SPR}/2026-10-08-witch-body.xp'); rd=Sheet('witch-broom-rider',15,14,[1,8])
OLD=[(0,0),(1,-1),(1,0),(1,1)]
for a in range(8):
    b=frame(BO,a,0)
    for f in range(9):
        P=lambda r,c,g,fg,bg=KEY,o='legs':rd.put(a,f,r,c,g,fg,bg,o)
        for (r,c),(g,fg,bg) in b.items():
            if r<5: rd.put(a,f,r+4,c+4,g,fg,bg,'old_hat' if (r,c-3) in OLD else 'approved_body')
        for x in(6,7,8): P(9,x,'▒',P1,P2,'skirt')
        if a in(2,6):
            s=1 if a==2 else -1
            P(10,7+s,'▒',P1,P2,'skirt'); P(10,7,'▀',P2,P2,'skirt'); P(11,7+s,'▀',LEG,K); P(9,7+2*s,'▄',HAND,o='hand')
        elif a==0:
            P(10,6,'▒',P1,P2,'skirt');P(10,8,'▒',P1,P2,'skirt');P(11,6,'▀',LEG,K);P(11,8,'▀',LEG,K);P(9,7,'▄',HAND,P2,'hand')
        elif a==4: P(10,5,'▀',LEG,K);P(10,9,'▀',LEG,K)
        elif a in(1,7):
            s=1 if a==1 else -1
            P(10,7-s,'▒',P1,P2,'skirt');P(11,7-s,'▀',LEG,K);P(10,7,'▀',P2,o='skirt');P(9,7+s,'▄',HAND,P2,'hand')
        else:
            s=1 if a==3 else -1
            P(10,7+s,'▒',P1,P2,'skirt');P(11,7+s,'▀',LEG,K)
rd.save('skins/witch/bee-rider'); sheets.append(rd)
own={s.name:dict(frame=[s.w,s.h],anims=s.anims,layer=2,state='DRAFT, unsigned, not frozen',sha256=hashlib.sha256(open(f'{OUT}/{s.name}.xp','rb').read()).hexdigest(),
  cells=[[a,f,r,c,v[3]] for (a,f),d in s.cells.items() for (r,c),v in sorted(d.items())]) for s in sheets}
json.dump(own,open(f'{OUT}/ownership.json','w'))
for s in sheets: print(s.name,s.w,s.h,s.anims,'cells',sum(map(len,s.cells.values())))
