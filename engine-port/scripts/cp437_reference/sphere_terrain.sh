#!/usr/bin/env bash
# Corrects how the renderer in numabe draws the terrain of a sphere without a graphics card.
#
# Usage: sphere_terrain.sh SOURCE_DIR OUT_DIR
#   SOURCE_DIR  numabe/engine/render of the runtime
#   OUT_DIR     gets render_s3.cpp and render_world_pass.cpp
#
# Triangles that are large on the screen are divided. There the renderer
# - takes positions in quarters of a world unit for world units, so that the parts end up
#   elsewhere and leave holes,
# - divides what is beyond the far end of the sphere too, whose parts then cover the land there,
# - leaves out triangles that begin at the feet of the player and reach far out of the screen.
#
# Of two faces of meshes at the same depth, it also lets the first one win, as engine/ does and
# the port. In numabe it is the one with the smaller number.
set -euo pipefail

correct() { # file changed_lines sed_script
  tr -d '\r' < "$source/$1" > "$out/original.cpp"
  sed "$3" "$out/original.cpp" > "$out/$1"
  local changed
  changed=$(diff "$out/original.cpp" "$out/$1" | grep -c '^>') || true
  rm "$out/original.cpp"
  [ "$changed" = "$2" ] || { echo "$1 is not the version that is known" >&2; exit 1; }
}

source=$1
out=$2
correct render_s3.cpp 6 '/^void RenderS3TerrainMidpoint/,/^}/ {
  s|(double)\(p[12]\.w[xy]\) -|(double)\1 / HEIGHT_CELLS -|
  s|= (float)(\(c[xy] + r->s3_anchor\[[01]\]\))|= (float)((\1) * HEIGHT_CELLS)|
}'
correct render_world_pass.cpp 8 '
/const S3TerrainVertex\* vv\[3\] = { &a, &b, &c };/ a\
		int beyond = 0;\
		for (int i = 0; i < 3; i++)\
			beyond += hypot((double)vv[i]->wx / HEIGHT_CELLS - r->s3_anchor[0],\
				(double)vv[i]->wy / HEIGHT_CELLS - r->s3_anchor[1]) > M_PI * r->s3_R * (1.0 + 1e-6);\
		if (beyond == 3)\
			return;
s/if (ex > kS3TerrainHaloDropX || ey > kS3TerrainHaloDropY)/if ((ex > kS3TerrainHaloDropX || ey > kS3TerrainHaloDropY) \&\& fmaxf(dep[0], fmaxf(dep[1], dep[2])) <= 800000 - 5000 * M_PI)/
s/if (s->height != z || !fl4208_prov || !sample_base)/if (true)/
'
