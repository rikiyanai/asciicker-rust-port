"""items.py OUT : 5x5 inventory pictures of hat and wand (one angle, one frame, as item-helmet)."""
import sys,xp,numpy as np
from build_draft import layer,HB,HL,HD,BAND,GOLD,WOOD,WOOD2,RAMP
K=(0,170,0);C=lambda s:s.encode('cp437')[0]
def item(name,rows):
    L0=layer(10,5,32,(0,0,0),K); L0['g'][0,0]=L0['g'][0,1]=ord('1'); L0['g'][1,0]=32
    L1=layer(10,5,32,(0,0,0),(255,0,255))
    for y in range(5): L1['g'][y,:]=ord(str(4-y))
    L2=layer(10,5,0,(0,0,0),K)
    for r,c,g,f,b in rows: L2[r,c]=(C(g),f+(b or K))
    xp.write(f'{sys.argv[2]}/{name}.xp',-1,[L0,L1,L2])
item('item-witch-hat',[(0,2,'▄',HB,None),(0,3,'▄',HL,None),(1,2,'▌',HL,HB),(1,1,'▐',HB,None),(2,1,'▌',HL,HB),(2,2,'█',HB,HB),(2,3,'▌',HB,None)]+[(3,x,'▀',GOLD if x==2 else BAND,HD) for x in(1,2,3)]+[(3,x,'▄',HD,None) for x in(0,4)])
item('item-witch-wand',[(4,0,'▌',WOOD2,None),(3,0,'▐',WOOD,None),(3,1,'▌',WOOD,None),(2,1,'▐',WOOD,None),(2,2,'▌',WOOD,None),(1,2,'▐',WOOD,None),(1,3,'*',RAMP[1],None),(0,3,'+',RAMP[2],None),(0,4,'*',RAMP[0],None),(1,4,'+',RAMP[2],None)])
