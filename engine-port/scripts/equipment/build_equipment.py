#!/usr/bin/env python3
"""Author native equipment XP and profile content. Original upstream XP is read-only.

python scripts/equipment/build_equipment.py assets/sprites

The production compositor, not this generator, combines equipment and bodies.
Every custom cell records its source or its authored role in ownership.json.
"""
from pathlib import Path
import copy, hashlib, json, runpy, sys, types
import numpy as np
import xp

SPR=Path(sys.argv[1]).resolve()
OUT=SPR/'equipment'
OUT.mkdir(exist_ok=True)
sys.argv=['author_base.py',str(SPR),str(OUT)]
base=runpy.run_path(str(Path(__file__).with_name('author_base.py')))
Sheet,readframe=base['Sheet'],base['frame']
KEY,MAG=base['KEY'],base['MAG']
C=base['C']
FLIP=base['FLIP']
owned=[]

def load(stem):
    return xp.read(SPR/(stem+'.xp'))[1]

def layout(ls):
    anim=[int(chr(g)) for g in ls[0]['g'][0,1:4] if 48<int(g)<58]
    h,w=ls[0].shape
    return w//(sum(anim)*2),h//8,anim

def save(sh,like,role='gear'):
    sh.save(like)
    if role=='gear':
        path=OUT/(sh.name+'.xp')
        version,ls=xp.read(path)
        # Yellow is an explicit erase operation in gear, not transparency.
        # Unpainted cells and open halves must let the body show through.
        cells=ls[2]
        for start in (0,3):
            mask=np.all(cells['c'][...,start:start+3]==KEY,axis=-1)
            cells['c'][...,start:start+3][mask]=MAG
        blank=np.isin(cells['g'],[0,32,255]) & np.all(cells['c'][...,3:]==MAG,axis=-1)
        cells['c'][...,:3][blank]=MAG
        xp.write(path,version,ls)
    owned.append(sh)

def hat(sh,a,f,top,c):
    bend=1 if a in (0,5,6,7) else -1
    def p(y,x,g,fg,bg=KEY,role='hat_cloth'):
        sh.put(a,f,top+y,c+x,g,fg,bg,role)
    ink=(51,0,102); cloth=(102,0,153); light=(153,102,204)
    p(0,0,'▄',cloth);p(0,bend,'▄',light,role='bent_tip')
    p(1,0,'▒',light,ink);p(1,-bend,'/' if bend>0 else '\\',light,ink)
    p(2,-1,'▐',cloth);p(2,1,'▌',cloth)
    p(2,0,'*' if a in (3,4,5) else '·',(255,204,51) if a in (3,4,5) else (204,153,255),ink,'stitch_or_star')
    for x in (-1,0,1):
        buckle=x=={0:0,1:1,2:1,6:-1,7:-1}.get(a,99)
        p(3,x,'Θ' if buckle else '≡',(255,204,51) if buckle else (204,102,0),(153,51,0),'buckle' if buckle else 'band')
    for x in (-2,2):p(3,x,'═',light if x<0 else (51,0,51),role='brim')

# Native mount sources have a stable seat and separate rear/front ownership.
for sh in base['sheets']:
    if sh.name not in ('broom','broom-front'):continue
    for (a,f),cells in sh.cells.items():
        for q,(g,fg,bg,role) in list(cells.items()):
            if fg!=bg and bg==KEY:continue
            if role=='broom_straw':cells[q]=(C(('/','|','\\')[a%3] if sum(q)%2 else '▒'),(255,204,51),(153,102,0),role)
            elif role=='broom_binding':cells[q]=(C('≡'),(204,153,102),(102,0,51),role)
            elif role=='broom_stick':cells[q]=(C('─' if a in (0,1,3,4,5,7) else '|'),(255,204,153),(153,102,51),role)
    sh.name='witch-'+sh.name
    save(sh,'skins/witch/bee-rider',role='mount')

gearpath=SPR/'gear/gear.json'
gear=json.loads(gearpath.read_text())
gear['families']={k:v for k,v in gear['families'].items() if not k.startswith('broom-')}
for family in gear['families'].values():
    family['layers']=[l for l in family['layers'] if not set(l['with'])&{'witch_hat','witch_wand'}]
gear['poses']=[p for p in gear['poses'] if p['weapon']!='witch_wand' and p['mount']!='broom_mountable']
original_families=copy.deepcopy(gear['families'])
models={}
for name in ('adventurer','wallace','grandma','dracula','witch','cooker'):
    path=SPR/f'skins/{name}/profile.json'
    profile=json.loads(path.read_text())
    profile['bodies']={k:v for k,v in profile['bodies'].items() if not k.startswith('broom-')}
    if 'adjust' in profile.get('gear',{}):
        profile['gear']['adjust']=[a for a in profile['gear']['adjust'] if a['item'] not in ('witch_hat','witch_wand') and not set(a['families']) <= {'broom-rider','broom-attack-rider'}]
    models[name]=(path,profile)

# A broom needs its own seated silhouette. Upper body cells retain their XP
# identity. The authored hips, bent legs and boot contacts replace the holes
# in animal riders instead of borrowing an animal-dependent silhouette.
for name,(path,profile) in models.items():
    if name=='cooker':continue  # its source-owned stove/casters are drawn below
    for attack in (False,True):
        family='broom-attack-rider' if attack else 'broom-rider'
        source=f'skins/{name}/attack' if attack else profile['bodies']['stand']
        ls=load(source);w,h,anims=layout(ls)
        sh=Sheet(f'{name}-{family}',15,14,anims)
        for a in range(8):
            for f in range(sh.n):
                body=readframe(ls,a,f)
                dy=3 if attack else 4
                for (r,c),(g,fg,bg) in body.items():
                    if r < (6 if attack else 5):
                        sh.put(a,f,r+dy,c+(15-w)//2,g,fg,bg,f'source:{source}:L2:{a}:{f}:{r}:{c}')
                # Garment/skin colours come from the source-owned torso and
                # legs of this same character, not the witch's palette.
                def colour(q,which,default):
                    cell=body.get(q)
                    value=cell[which] if cell else default
                    return default if value in (KEY,MAG) else value
                shirt=colour((4,w//2),1,(170,0,170))
                leg=colour((h-3,w//2-1),1,(51,51,153))
                boot=colour((h-1,w//2-1),1,(51,0,0))
                for x in (6,7,8):sh.put(a,f,9,x,'▒',shirt,shirt,'seated_garment')
                side=1 if a in (1,2,3) else -1
                if a in (0,4):
                    for x in (6,8):
                        sh.put(a,f,10,x,'▌' if x==6 else '▐',leg,KEY,'bent_leg')
                        sh.put(a,f,11,x,'▀',boot,KEY,'boot')
                else:
                    sh.put(a,f,10,7,'▀',leg,KEY,'bent_leg')
                    sh.put(a,f,10,7+side,'▄',leg,KEY,'bent_leg')
                    sh.put(a,f,11,7+side,'▀',boot,KEY,'boot')
        save(sh,source,role='body')
        profile['bodies'][family]='equipment/'+sh.name

# Equipment is authored once per pose topology and applied by crown/ground
# alignment. Shared layers retain their regular item-slot composition.
for family,description in original_families.items():
    ref='stand' if family=='ski' else 'attack' if family=='ski-attack' else family
    ls=load(f'gear/{ref}/helmet');rw,rh,anims=layout(ls)
    extra=2 if family.startswith('ski') else 0
    sh=Sheet('hat-'+family,rw+4,rh+2+extra,anims)
    for a in range(8):
        for f in range(sh.n):
            cells=readframe(ls,a,f)
            if cells:
                top=min(r for r,c in cells)
                row=[c for r,c in cells if r==top]
                col=round(sum(row)/len(row))+2
            else:
                top,col=rh-4,rw//2+2
            hat(sh,a,f,max(0,top),col)
    save(sh,f'gear/{ref}/helmet')
    description['layers'].append({'with':['witch_hat'],'sheet':'equipment/'+sh.name})
    # Wand geometry uses the known hand and sword swing, retaining each
    # family/angle/frame topology. No renderer guesses which pose to use.
    weapon=load(f'gear/{ref}/sword')
    ww,wh,wa=layout(weapon)
    wand=Sheet('wand-'+family,ww,wh+extra,wa)
    for a in range(8):
        for f in range(wand.n):
            cells=readframe(weapon,a,f)
            if not cells:continue
            tip=max(cells,key=lambda q:(q[0]-wh*.55)**2+(q[1]-ww*.5)**2)
            for (r,c),(g,fg,bg) in cells.items():
                is_tip=(r,c)==tip
                wand.put(a,f,r,c,15 if is_tip else g,(255,204,255) if is_tip else (204,153,102),KEY,'wand_star' if is_tip else 'wand_shaft')
    save(wand,f'gear/{ref}/sword')
    description['layers'].append({'with':['witch_wand'],'sheet':'equipment/'+wand.name})
    if ref in ('attack','wolf-attack-rider'):
        arc_source=load('equipment/wand-arc')
        arc=Sheet('casting-arc-'+family,ww,wh+extra,wa)
        for a in range(8):
            for f in range(arc.n):
                for (r,c),(g,fg,bg) in readframe(arc_source,a,f).items():
                    arc.put(a,f,r+(wh-10),c+(ww-9)//2,g,fg,bg,'casting_spark')
        save(arc,f'gear/{ref}/sword')
        description['layers'].append({'with':['witch_wand'],'sheet':'equipment/'+arc.name,'is_swoosh':True})
    gear['families'][family]=description

for family,attack in [('broom-rider',False),('broom-attack-rider',True)]:
    ref='attack' if attack else 'stand'
    layers=[]
    for source in gear['families'][ref]['layers']:
        # Composite seam corrections were extracted from the original actor.
        # Reuse single item layers, with an explicit contact transform.
        if len(source['with'])!=1:continue
        stem=source['sheet'];ls=load(stem);w,h,anims=layout(ls)
        sh=Sheet(f"{family}-{stem.replace('/','_')}",15,14,anims)
        dy=(4-(1 if attack else 0))+(10 if attack else 9)-h
        dx=(7-(4 if attack else 3))+((9 if attack else 7)-w)//2
        for a in range(8):
            for f in range(sh.n):
                for (r,c),(g,fg,bg) in readframe(ls,a,f).items():
                    sh.put(a,f,r+dy,c+dx,g,fg,bg,f'source:{stem}:L2:{a}:{f}:{r}:{c}')
        save(sh,stem)
        layers.append(dict(source,sheet='equipment/'+sh.name))
    gear['families'][family]={'crown':{'row':4,'columns':[7]*8},'mount':{'rear':'equipment/witch-broom','front':'equipment/witch-broom-front','animation':0 if attack else None},'layers':layers}
    if not attack:gear['families'][family]['mount'].pop('animation')

# Add exact pose selections as content. The existing simulation/network mount
# state 2 supplies flight, with the same behavior as other flying mounts.
new=[]
for pose in gear['poses']:
    if pose['weapon']=='normal_sword':
        new.append(dict(pose,weapon='witch_wand'))
new.extend([
 {'kind':'idle_walk','mount':'broom_mountable','weapon':'any','family':'broom-rider','playback':'loop','walks':True},
 {'kind':'attack','mount':'broom_mountable','weapon':'none','family':'broom-rider','playback':'clamp'},
 {'kind':'attack','mount':'broom_mountable','weapon':'normal_sword','family':'broom-attack-rider','playback':'clamp'},
 {'kind':'attack','mount':'broom_mountable','weapon':'witch_wand','family':'broom-attack-rider','playback':'clamp'},
])
gear['poses']=new+gear['poses']
gearpath.write_text(json.dumps(gear,indent=2)+'\n')

# Cooker is not a humanoid recolour. Reuse its real figure authoring functions
# for the complete stove, antenna, hatches, gloves and locked casters. Nothing
# is hidden behind an animal or replaced with the other riders' legs.
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'figures'))
from cooker import Cooker
from common import Gear
cooker=Cooker()
contacts=Gear(SPR).sword('attack',cooker.hand)[1]
path,profile=models['cooker']
for attack in (False,True):
    family='broom-attack-rider' if attack else 'broom-rider'
    sh=Sheet('cooker-'+family,15,14,[8] if attack else [1,8])
    for a in range(8):
        for f in range(sh.n):
            cells=cooker.strike(a,f,contacts,is_locked=True) if attack else cooker.ride(a,True)
            for (x,y),(g,fg,bg) in cells.items():
                sh.put(a,f,y+3,x+7,g,fg,bg,'cooker_source:'+cooker.parts[cells.owners[x,y]])
    save(sh,'equipment/witch-broom',role='body')
    profile['bodies'][family]='equipment/'+sh.name
# Preserve the figure author's measured gear contacts in the new pose family.
adjust=profile['gear']['adjust']
for rule in list(adjust):
    families=[]
    if 'stand' in rule['families']:families.append('broom-rider')
    if 'attack' in rule['families']:families.append('broom-attack-rider')
    if families:adjust.append(dict(rule,families=families))

for name,(path,profile) in models.items():
    adjust=profile['gear']['adjust'] if 'adjust' in profile['gear'] else []
    # Original helmet masks are anatomy facts, so the independent hat inherits
    # those contacts. The full glyph mask remains separately authored below.
    for rule in list(adjust):
        if rule['item']=='normal_helmet':adjust.append(dict(rule,item='witch_hat'))
        if rule['item']=='normal_sword':adjust.append(dict(rule,item='witch_wand'))
    if name=='witch':
        adjust.append({'item':'witch_hat','families':['stand','attack','ski','ski-attack','wolf-rider','wolf-attack-rider','bee-rider','broom-rider','broom-attack-rider'],'covers':[[0,0],[1,-1],[1,0],[1,1]]})
        ownership_path=Path(__file__).with_name('witch-hat-ownership.json')
        if ownership_path.is_file():
            ownership=json.loads(ownership_path.read_text())
            fall=ownership['2026-10-08-witch-plydie']
            actual=hashlib.sha256((SPR/'2026-10-08-witch-plydie.xp').read_bytes()).hexdigest()
            if actual!=fall['sha256']:raise ValueError('old-hat ownership does not match the death source')
            for pose in fall['frames']:
                if pose['reflection']:continue
                adjust.append({'item':'witch_hat','families':['death'],'angles':[pose['angle']],'frames':[pose['column']],'covers':pose['from_crown']})
    profile['gear']['adjust']=adjust
    path.write_text(json.dumps(profile,indent=2)+'\n')

manifest={s.name:dict(frame=[s.w,s.h],animations=s.anims,source_sha256=hashlib.sha256((OUT/(s.name+'.xp')).read_bytes()).hexdigest(),cells=[[a,f,r,c,v[3]] for (a,f),cs in s.cells.items() for (r,c),v in sorted(cs.items())]) for s in owned}
(OUT/'ownership.json').write_text(json.dumps(manifest,indent=2)+'\n')
# Viewer annotations describe authored cells, never server reachability or
# approval of the frozen upstream UV ledger.
entries=[]
for name,record in manifest.items():
    entries.append(dict(source_xp=name+'.xp',source_xp_id=name,
        source_sha256=record['source_sha256'],source_commit='authored-source-in-candidate',
        source_kind='authored_equipment',visual_layer_index=2,
        render_operations=['native_cp437_layer_composition'],
        semantic_contributions=sorted({cell[-1] for cell in record['cells']}),
        review_unit_id='equipment-'+name+'-source-review'))
(OUT/'source-contract.json').write_text(json.dumps(dict(
    schema='actor_visual_custom_source_contract/v1',authority=False,
    source_owner='shared_equipment_source',entry_count=len(entries),entries=entries),indent=2)+'\n')
# Inventory icons use their native item cells from the same authoring program.
sys.argv=['items.py',str(SPR),str(OUT)]
sys.modules['build_draft']=types.SimpleNamespace(**base)
runpy.run_path(str(Path(__file__).with_name('items.py')))
for stem in ('item-witch-hat','item-witch-wand'):
    (SPR/(stem+'.xp')).write_bytes((OUT/(stem+'.xp')).read_bytes())
# The loose item owns both visible mount layers. Actors retain the separate
# rear/body/front stack, so this inventory sheet never becomes a rider proxy.
version,rear=xp.read(OUT/'witch-broom.xp')
_,front=xp.read(OUT/'witch-broom-front.xp')
xp.write(SPR/'witch-broom.xp',version,[*rear,front[2]])
print('AUTHORED',len(owned),'equipment sources and',len(models),'independent rider profiles')
