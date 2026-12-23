//! Runtime terrain patch with computed height bounds and shadow bitmask.
//!
//! Constructed from parsed `TerrainPatch` (asset_loader) for use in the
//! terrain quadtree spatial index.

use crate::asset_loader::a3d_terrain::TerrainPatch;
use crate::asset_loader::constants::{
    HEIGHT_CELLS, HEIGHT_CELLS_PLUS_ONE, HEIGHT_SCALE, VISUAL_CELLS,
};
use crate::physics::collision::ray_triangle_intersection;

/// A runtime terrain patch with precomputed height bounds and shadow state.
///
/// Fields mirror `TerrainPatch` from the asset loader, plus computed `lo`/`hi`
/// height bounds and a 64-bit shadow bitmask (`dark`).
#[derive(Debug, Clone)]
pub struct RuntimePatch {
    /// World X coordinate of this patch.
    pub x: i32,
    /// World Y coordinate of this patch.
    pub y: i32,
    /// 5x5 height vertices (HEIGHT_CELLS+1 per edge).
    pub height: [[u16; HEIGHT_CELLS_PLUS_ONE]; HEIGHT_CELLS_PLUS_ONE],
    /// 8x8 material cells (VISUAL_CELLS per edge).
    pub visual: [[u16; VISUAL_CELLS]; VISUAL_CELLS],
    /// Triangle orientation bitfield.
    pub diag: u16,
    /// Shadow bitmask: 64 bits for 8x8 cells. Initially 0 (no shadows).
    pub dark: u64,
    /// Minimum height value across the 5x5 height array.
    pub lo: u16,
    /// Maximum height value across the 5x5 height array.
    pub hi: u16,
}

impl RuntimePatch {
    /// Construct a `RuntimePatch` from a parsed `TerrainPatch`.
    ///
    /// Copies all fields and computes `lo`/`hi` by scanning the 5x5 height
    /// array for min/max values. Initializes `dark = 0` (no shadows).
    pub fn from_terrain_patch(patch: &TerrainPatch) -> Self {
        let mut lo = u16::MAX;
        let mut hi = u16::MIN;

        for row in &patch.height {
            for &h in row {
                if h < lo {
                    lo = h;
                }
                if h > hi {
                    hi = h;
                }
            }
        }

        Self {
            x: patch.x,
            y: patch.y,
            height: patch.height,
            visual: patch.visual,
            diag: patch.diag,
            dark: 0,
            lo,
            hi,
        }
    }

    /// Center of visual cell (u, v) on the terrain, with its raw height.
    ///
    /// Port of C++ `QueryTerrainSample` including its flaws: on cells without the diag
    /// bit it picks a triangle by comparing `u` with the patch's world y, and
    /// one formula mixes two edges. Shadows start here, so they depend on it.
    pub fn sample_cell_center(&self, u: usize, v: usize) -> [f64; 3] {
        let split = |cell: usize| {
            let pos = (cell as f64 + 0.5) * HEIGHT_CELLS as f64 / VISUAL_CELLS as f64;
            (pos.floor() as usize, pos.fract())
        };
        let ((hx, fu), (hy, fv)) = (split(u), split(v));
        let [px, py] = [self.x, self.y].map(|v| v * VISUAL_CELLS as i32);
        let h = |dx: usize, dy: usize| self.height[hy + dy][hx + dx] as f64;

        let height = if self.diag & (1 << (hx + hy * HEIGHT_CELLS)) != 0 {
            if u < VISUAL_CELLS - v {
                h(0, 0) + fu * (h(1, 0) - h(0, 0)) + fv * (h(0, 1) - h(0, 0))
            } else {
                h(1, 1) + (1.0 - fu) * (h(0, 1) - h(1, 1)) + (1.0 - fv) * (h(1, 0) - h(1, 1))
            }
        } else if (u as i32) < py {
            h(0, 0) + fu * (h(1, 1) - h(0, 1)) + fv * (h(0, 1) - h(0, 0))
        } else {
            h(0, 0) + fu * (h(1, 0) - h(0, 0)) + fv * (h(1, 1) - h(1, 0))
        };
        [
            px as f64 + u as f64 + 0.5,
            py as f64 + v as f64 + 0.5,
            height,
        ]
    }

    /// Intersect a ray with the patch's triangle grid.
    ///
    /// Returns Option<toi> for the first hit within [0, max_dist].
    pub fn ray_intersect(&self, origin: [f32; 3], dir: [f32; 3], max_dist: f32) -> Option<f32> {
        let mut best_toi = None;
        let mut current_max = max_dist;

        // Patch covers 4x4 quads. Vertices are 5x5.
        // Vertex spacing is VISUAL_CELLS / HEIGHT_CELLS = 8 / 4 = 2.0 units.
        let spacing = (VISUAL_CELLS / HEIGHT_CELLS) as f32;
        let px = self.x as f32 * VISUAL_CELLS as f32;
        let py = self.y as f32 * VISUAL_CELLS as f32;

        for y in 0..HEIGHT_CELLS {
            for x in 0..HEIGHT_CELLS {
                let x0 = px + x as f32 * spacing;
                let y0 = py + y as f32 * spacing;
                let x1 = x0 + spacing;
                let y1 = y0 + spacing;

                let h00 = self.height[y][x] as f32 / HEIGHT_SCALE as f32;
                let h10 = self.height[y][x + 1] as f32 / HEIGHT_SCALE as f32;
                let h01 = self.height[y + 1][x] as f32 / HEIGHT_SCALE as f32;
                let h11 = self.height[y + 1][x + 1] as f32 / HEIGHT_SCALE as f32;

                let v00 = [x0, y0, h00];
                let v10 = [x1, y0, h10];
                let v01 = [x0, y1, h01];
                let v11 = [x1, y1, h11];

                // Triangle orientation from diag bitfield (1 bit per quad)
                let bit = 1u16 << (y * HEIGHT_CELLS + x);
                let [tri1, tri2] = if self.diag & bit != 0 {
                    [[v00, v10, v01], [v10, v11, v01]]
                } else {
                    [[v00, v10, v11], [v00, v11, v01]]
                };

                if let Some(toi) = ray_triangle_intersection(&origin, &dir, &tri1, current_max) {
                    best_toi = Some(toi);
                    current_max = toi;
                }
                if let Some(toi) = ray_triangle_intersection(&origin, &dir, &tri2, current_max) {
                    best_toi = Some(toi);
                    current_max = toi;
                }
            }
        }

        best_toi
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_test_patch(x: i32, y: i32, base_height: u16) -> TerrainPatch {
        TerrainPatch {
            x,
            y,
            height: [[base_height; HEIGHT_CELLS_PLUS_ONE]; HEIGHT_CELLS_PLUS_ONE],
            visual: [[1u16; VISUAL_CELLS]; VISUAL_CELLS],
            diag: 0,
        }
    }

    #[test]
    fn test_runtime_patch_from_terrain_patch() {
        let mut tp = make_test_patch(10, 20, 100);
        // Set one cell low and one high to test bounds
        tp.height[0][0] = 50;
        tp.height[4][4] = 200;
        tp.visual[3][5] = 42;

        let rp = RuntimePatch::from_terrain_patch(&tp);

        assert_eq!(rp.x, 10);
        assert_eq!(rp.y, 20);
        assert_eq!(rp.lo, 50, "lo must be min of height array");
        assert_eq!(rp.hi, 200, "hi must be max of height array");
        assert_eq!(rp.dark, 0, "dark must be initialized to 0");
        assert_eq!(rp.visual[3][5], 42, "visual materials must match input");
        assert_eq!(rp.height[0][0], 50);
        assert_eq!(rp.height[4][4], 200);
        assert_eq!(rp.diag, 0);
    }

    #[test]
    fn cell_centers_lie_on_the_slope() {
        let mut tp = make_test_patch(2, 3, 0);
        for (y, row) in tp.height.iter_mut().enumerate() {
            for (x, h) in row.iter_mut().enumerate() {
                *h = (10 * x + 40 * y) as u16; // 5 per visual cell in x, 20 in y
            }
        }
        for diag in [0, u16::MAX] {
            tp.diag = diag;
            let patch = RuntimePatch::from_terrain_patch(&tp);
            for (u, v) in [(0, 0), (7, 0), (0, 7), (3, 5), (7, 7)] {
                let expected = [
                    16.5 + u as f64,
                    24.5 + v as f64,
                    5.0 * (u as f64 + 0.5) + 20.0 * (v as f64 + 0.5),
                ];
                assert_eq!(patch.sample_cell_center(u, v), expected, "{diag} {u} {v}");
            }
        }
    }

    #[test]
    fn rays_hit_the_triangles_that_are_drawn() {
        // One raised corner. Without the diag bit the cell is split from (0, 0) to
        // (1, 1), so the other half stays flat; with it the raised corner is cut off.
        let mut tp = make_test_patch(0, 0, 0);
        tp.height[0][0] = 160;
        let height_at = |tp: &TerrainPatch, x: f32, y: f32| {
            let patch = RuntimePatch::from_terrain_patch(tp);
            let toi = patch.ray_intersect([x, y, 100.0], [0.0, 0.0, -1.0], 200.0);
            100.0 - toi.expect("hit")
        };
        // The middle of the first 2x2 cell lies on both possible splits.
        assert!((height_at(&tp, 0.99, 1.01) - 5.0).abs() < 0.1);
        tp.diag = 1;
        assert!(height_at(&tp, 1.01, 1.01).abs() < 0.1);
    }
}
