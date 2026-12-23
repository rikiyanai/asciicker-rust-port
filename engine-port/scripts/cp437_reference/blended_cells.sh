#!/usr/bin/env bash
# Lets the renderer in numabe finish the cells of meshes and shores like the one in engine/.
#
# Usage: blended_cells.sh RUNTIME_DIR OUT_DIR
#   OUT_DIR  gets classic_product_adapter.cpp and render_resolve.cpp
#
# In numabe such cells are finished like terrain, by mistake (see docs/PARITY.md): with the glyph
# of the material of the mesh, 200 as a rule, which is blank in most shades. engine/ mixes the
# colors and shows halves of cells, and so does the port. The code of engine/ is put in the place
# of the call.
#
# Where the world is upside down, numabe turns the glyphs around. The halves of cells show
# samples that are upside down already, so only the glyphs of materials are turned.
set -euo pipefail

adapter="$1/numabe/apps/classic-runtime/classic_product_adapter.cpp"
{
  cat <<'CODE'
    ClassicCellVotes v;
    ClassicAccumulateCellVotes(src, stride, diffuses, (Material*)GetMaterialArr(), elv, &v);
    const auto &bg = v.bg;
    const auto &bg_h = v.bg_h, &bg_v = v.bg_v;
    const int err_h = v.err_h, err_v = v.err_v;
    AnsiCell* ptr = cell;
    ptr->spare = 0xFF;
CODE
  tr -d '\r' < "$1/engine/render/render_resolve.cpp" |
    awk '/bool vh_near = true;/ { on = 1 }
         on && /^\t\t\t}$/ { exit }
         on { print }'
  echo '    return 1;'
} > "$2/blend.inc"
grep -q 'vh_near)' "$2/blend.inc" || { echo "engine/ is not the version that is known" >&2; exit 1; }

tr -d '\r' < "$adapter" | sed 's|^#include "../../|#include "|' | awk -v blend="$2/blend.inc" '
  /^uint8_t ClassicResolveAutomapCell/ { inside = 1 }
  inside && /^    return ClassicResolveTerrainCell/ {
    while ((getline line < blend) > 0) print line
    skip = 1; done = 1
  }
  !skip { print }
  skip && /;$/ { skip = 0 }
  /^}/ { inside = 0 }
  END { exit !done }' > "$2/classic_product_adapter.cpp"
rm "$2/blend.inc"

tr -d '\r' < "$1/numabe/engine/render/render_resolve.cpp" |
  sed 's/^\t\t\tif (r->s3_active == 1)$/\t\t\tif (r->s3_active == 1 \&\& !use_auto_mat)/' > "$2/render_resolve.cpp"
[ "$(grep -c 's3_active == 1 && !use_auto_mat' "$2/render_resolve.cpp")" = 1 ] ||
  { echo "render_resolve.cpp is not the version that is known" >&2; exit 1; }
