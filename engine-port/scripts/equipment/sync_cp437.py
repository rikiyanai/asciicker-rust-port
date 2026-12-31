#!/usr/bin/env python3
"""Copy source-owned recipes and XP into CP437, checking exact fresh server keys.

Build examples/export_equipment first and pass its recipes.json output. This
copies native sources, never its rendered oracle cells. The CP437 compiler owns
its final table and must reject missing keys independently.
"""
from pathlib import Path
import json,hashlib,shutil,copy,sys
import argparse,subprocess
parser=argparse.ArgumentParser(description=__doc__)
parser.add_argument('--cp437',required=True,type=Path)
parser.add_argument('--recipes',required=True,type=Path)
args=parser.parse_args()
R=Path(__file__).resolve().parents[2];C=args.cp437.resolve()
native=json.loads(args.recipes.read_text())
revision=subprocess.check_output(['git','rev-parse','HEAD'],cwd=R,text=True).strip()

rows=json.loads((C/'assets/actor_visual_profiles/source/profile_bindings.json').read_text())
rows['rows']=[r for r in rows['rows'] if r.get('source_contract_kind')!='authored_stack']
reach=json.loads((C/'assets/actor_visual_profiles/current/server_reachable_keys.json').read_text())
template=copy.deepcopy(rows['rows'][0]['key'])
canon=lambda k:json.dumps({f:k.get(f,v) for f,v in template.items()},sort_keys=True)
existing={canon(r['key']):r for r in rows['rows']}
required={canon(r['key']):r['key'] for r in reach['reachable_keys']}
recipes={};sources={}
folder=C/'assets/sprites/equipment_sources';folder.mkdir(exist_ok=True)
def source(name,role):
    if name not in sources:
        src=R/'assets/sprites'/(name+'.xp')
        sid='equipment_source__'+name.replace('/','__')
        dst=folder/(sid+'.xp');shutil.copyfile(src,dst)
        # Source owners explicitly account for model-only adjustment layers.
        import gzip,struct
        n=struct.unpack_from('<ii',gzip.decompress(src.read_bytes()))[1]
        sources[name]=dict(path=dst.relative_to(C).as_posix(),origin='rust/engine-port/assets/sprites/'+name+'.xp',sha256=hashlib.sha256(src.read_bytes()).hexdigest(),raw_layers={str(i):('model_body_adjustment' if i==3 and role in ('gear','swoosh') else role) for i in range(2,n)},roles=[],review_unit='equipment-native-source-'+sid)
    if role not in sources[name]['roles']:sources[name]['roles'].append(role)
    return sources[name]

added=[]
for record in native['keys']:
    key=record['key'];ck=canon(key)
    if ck in existing:continue
    recipe=copy.deepcopy(native['recipes'][record['recipe']]);recipe.pop('native_result_index',None)
    recipes[recipe['name']]=recipe
    for p in recipe['parts']:source(p['source'],p['role'])
    if recipe.get('swoosh'):source(recipe['swoosh']['source'],'swoosh')
    body=next(p for p in recipe['parts'] if p['role']=='body')
    src=source(body['source'],'body')
    pid='equipment_'+hashlib.sha256(ck.encode()).hexdigest()[:24]
    outkey={f:copy.deepcopy(key.get(f,v)) for f,v in template.items()}
    added.append(dict(key=outkey,profile_id=pid,source_xp=src['path'],source_xp_id=Path(src['path']).stem,source_contract_kind='authored_stack',composition_kind='authored_layer_stack',authored_recipe=recipe['name'],playback={'Loop':'loop','Clamp':'forward_clamp','ReverseClamp':'reverse_clamp'}[record['playback']],walks=record['walks']))

config={}
for p in [R/'assets/sprites/gear/gear.json',*sorted((R/'assets/sprites/skins').glob('*/profile.json'))]:
    relative=p.relative_to(R).as_posix()
    config[relative]=dict(sha256=hashlib.sha256(p.read_bytes()).hexdigest(),content=json.loads(p.read_text()))
dest=C/'assets/actor_visual_profiles/source/equipment';dest.mkdir(exist_ok=True)
doc=dict(schema='actor_visual_authored_stacks/v1',source_revision=revision,sources=sources,authoring=config,recipes=recipes)
(dest/'profiles.json').write_text(json.dumps(doc,indent=2)+'\n',newline='\n')
rows['rows'].extend(added);rows['row_count']=len(rows['rows']);rows['server_reachability_hash']=reach['server_reachability_hash']
assert {canon(r['key']) for r in rows['rows']}==set(required)
(C/'assets/actor_visual_profiles/source/profile_bindings.json').write_text(json.dumps(rows,indent=2)+'\n',newline='\n')
print('Bound',len(added),'new runtime keys to',len(recipes),'authored recipes and',len(sources),'native sources')


for name in ('item-witch-hat.xp','item-witch-wand.xp','witch-broom.xp'):
    shutil.copyfile(R/'assets/sprites'/name,C/'assets/sprites'/name)
dst=C/'assets/equipment';dst.mkdir(exist_ok=True)
shutil.copyfile(R/'assets/equipment/projectiles.json',dst/'projectiles.json')
dst=C/'scripts/equipment';dst.mkdir(exist_ok=True)
shutil.copyfile(R/'scripts/equipment/build_projectile_header.py',dst/'build_projectile_header.py')
subprocess.run([sys.executable,str(dst/'build_projectile_header.py'),str(C/'engine/projectile_looks.generated.h')],check=True)
