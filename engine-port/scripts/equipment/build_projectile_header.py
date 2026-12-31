#!/usr/bin/env python3
"""Generate the C++ consumer of the same weapon-owned projectile source data."""
import json,sys
from pathlib import Path
source=Path(__file__).resolve().parents[2]/'assets/equipment/projectiles.json'
looks=json.loads(source.read_text())
assert len({r['item'] for r in looks})==len(looks)
lines=['// Generated from assets/equipment/projectiles.json. Both ports share this source.','#pragma once','#include <stdint.h>','#include <math.h>',
'struct ProjectileLookDef { uint16_t item; uint64_t flight_us; float units_per_tick; uint64_t delay_us,after_us; float tail_fraction; uint8_t tail_glyph,head_glyph,tail_color,head_color,dim_head_color,background; bool interpolate_glyphs; };',
'static const ProjectileLookDef kProjectileLooks[] = {']
for r in looks:
    fields=[str(r['item']),str(r['flight_us']),f"{float(r['units_per_tick'])}f",str(r['delay_us']),str(r['after_us']),f"{float(r['tail_fraction'])}f",*[str(r[k]) for k in ('tail_glyph','head_glyph','tail_color','head_color','dim_head_color','background')],str(r['interpolate_glyphs']).lower()]
    lines.append('    {'+', '.join(fields)+'},')
lines+=['};','static inline const ProjectileLookDef* ProjectileLookFor(uint16_t id) { for (const auto& p:kProjectileLooks) if(p.item==id)return &p;return nullptr; }',
'static inline uint64_t ProjectileFlightUs(const ProjectileLookDef* look,const float* from,const float* to) { if(!look)return 0;if(look->units_per_tick<=0)return look->flight_us;float dx=to[0]-from[0],dy=to[1]-from[1];float ticks=ceilf(sqrtf(dx*dx+dy*dy)/look->units_per_tick);if(ticks<2)ticks=2;if(ticks>18)ticks=18;return (uint64_t)ticks*1000000/30; }']
Path(sys.argv[1]).write_text('\n'.join(lines)+'\n')
