//! Terrain shader: rasterizes terrain patch triangles into SampleBuffer.
//!
//! Ports the C++ `RenderPatch` logic from render.cpp:404-557.
//! TerrainShader implements `RasterShader` and writes material indices
//! (not RGB555) with `spare = 0` (no MESH_FLAG) so that the resolve stage
//! takes the material path.

use std::ops::Range;

use crate::asset_loader::constants::{HEIGHT_CELLS, HEIGHT_SCALE, VISUAL_CELLS};
use crate::render::camera::GameCamera;
use crate::render::math::{transform_vertex, transform_vertex_perspective};
use crate::render::parallel::{par_fill_cells, par_rows};
use crate::render::rasterizer::{RasterShader, bresenham_rows, rasterize_rows};
use crate::render::sample_buffer::{Sample, spare_bits};
use crate::terrain::patch_runtime::RuntimePatch;

type ScreenVertex = [i32; 4];
type ScreenLine = ([i32; 3], [i32; 3]);

/// Default light direction `[lx, ly, lz, ambient]`.
/// Sun from upper-left, 30% ambient. Matches typical C++ scene setup.
const LIGHT_DIR: [f32; 4] = [0.3, -0.3, 1.0, 0.3];

/// Compute per-quad Lambertian diffuse from height gradients.
///
/// Ports C++ render.cpp:1680-1686 `Diffuse(dzdx, dzdy)`.
/// `dzdx` and `dzdy` are integer height differences between quad corners.
///
/// Returns a diffuse intensity 0-255.
fn compute_diffuse(dzdx: i32, dzdy: i32) -> u8 {
    let hs = HEIGHT_SCALE as f32;
    let nl = ((dzdx * dzdx + dzdy * dzdy) as f32 + hs * hs).sqrt();
    let df = (dzdx as f32 * LIGHT_DIR[0] + dzdy as f32 * LIGHT_DIR[1] + hs * LIGHT_DIR[2]) / nl;
    let df = df * (1.0 - 0.5 * LIGHT_DIR[3]) + 0.5 * LIGHT_DIR[3];
    if df <= 0.0 {
        0
    } else {
        (df * 255.0).min(255.0) as u8
    }
}

/// Terrain shader implementing `RasterShader` for terrain patch triangles.
///
/// Writes material index into `sample.visual` and sets `spare = 0`
/// (no MESH_FLAG), directing the resolve stage to the material path.
pub struct TerrainShader {
    /// Material index from `patch.visual[vy][vx]`.
    pub material_index: u16,
    /// Base diffuse lighting value, modulated by shadow state.
    pub diffuse_base: u8,
    /// Water surface height (raw u16 units), if there is water.
    pub water_z: Option<f32>,
    /// Whether this pass draws the world mirrored below the water.
    pub reflection: bool,
}

impl RasterShader for TerrainShader {
    /// Ports the C++ `RenderPatch` shader, including its water rules: the lake bed
    /// is not drawn, so the mirrored world of the reflection pass can show there.
    fn blend(&self, sample: &mut Sample, z: f32, _bc: [f32; 3]) {
        // Depth test: LARGER z = closer/on top (Z-up world; higher objects occlude lower).
        if !(sample.height < z || sample.height == Sample::CLEAR_HEIGHT) {
            return;
        }
        let shore = HEIGHT_SCALE as f32 / 8.0;
        let mut height = z;
        if let Some(water_z) = self.water_z {
            if self.reflection {
                if z >= water_z + shore {
                    return;
                }
                height = z.min(water_z);
            } else {
                if z < water_z - shore {
                    return;
                }
                height = z.max(water_z);
            }
        }
        // Bit 15 of the material raises the surface by one height step.
        if !self.reflection && self.material_index & 0x8000 != 0 {
            height += HEIGHT_SCALE as f32;
        }
        sample.visual = self.material_index;
        sample.diffuse = self.diffuse_base;
        sample.spare = if self.reflection {
            spare_bits::REFLECTION
        } else {
            0 // NO MESH_FLAG for terrain
        };
        sample.height = height;
    }
}

/// Width of one patch in render-space units.
///
/// C++ passes `patch_index * VISUAL_CELLS` as `x` to `RenderPatch` (terrain.cpp
/// `QueryTerrain`), which then computes `vx = x * HEIGHT_CELLS + dx * VISUAL_CELLS`.
/// Neighbouring patches therefore share their edge vertices.
const PATCH_STRIDE: i32 = (VISUAL_CELLS * HEIGHT_CELLS) as i32;

/// Visual cells per height cell along one edge.
const VISUAL_PER_HEIGHT: usize = VISUAL_CELLS / HEIGHT_CELLS;

/// Rasterize a terrain patch into the sample buffer.
///
/// Triangulates the VISUAL_CELLS x VISUAL_CELLS grid (heights interpolated from
/// the 5x5 height vertices) and calls `rasterize()` for each triangle (2 per quad).
///
/// # Perspective projection
/// When `camera.perspective` is true, applies per-vertex perspective scaling
/// matching C++ render.cpp:1804-1846. Each vertex screen position is scaled
/// by `1/viewer_distance` relative to the screen center, creating depth foreshortening.
///
/// # Arguments
/// * `buf` - Flat sample buffer slice (row-major, `buf_w * buf_h` elements)
/// * `buf_w` - SAMPLE buffer width (`2*ascii_w + 4`), NOT ASCII width
/// * `buf_h` - SAMPLE buffer height (`2*ascii_h + 4`), NOT ASCII height
/// * `patch` - Runtime terrain patch with height/visual/shadow data
/// * `patch_x` - Patch X coordinate in patch-grid space
/// * `patch_y` - Patch Y coordinate in patch-grid space
/// * `camera` - Camera with view matrix and perspective parameters
#[allow(clippy::too_many_arguments)]
pub fn render_patch(
    buf: &mut [Sample],
    buf_w: i32,
    buf_h: i32,
    patch: &RuntimePatch,
    patch_x: i32,
    patch_y: i32,
    camera: &GameCamera,
    water_z: Option<f32>,
    draw_grid_cross: bool,
) {
    ProjectedPatch::new(
        patch,
        patch_x,
        patch_y,
        camera,
        buf_w,
        buf_h,
        draw_grid_cross,
    )
    .draw_rows(buf, buf_w, 0..buf_h, water_z, false);
}

/// Render `patches` in order, as repeated [`render_patch`] calls would, using
/// the compute task pool. Tasks own disjoint bands of rows and each draws all
/// patches in order, so the output is identical to the sequential loop.
pub fn render_patches(
    buf: &mut [Sample],
    buf_w: i32,
    buf_h: i32,
    patches: &[&RuntimePatch],
    camera: &GameCamera,
    water_z: Option<f32>,
    reflection: bool,
) {
    // The grid cross belongs to the visible surface, not to its mirror image.
    let draw_grid_cross = !reflection;
    const PATCHES_PER_ROW: usize = 8;
    const BAND_ROWS: usize = 16;

    let mut projected: Vec<Option<ProjectedPatch>> = patches.iter().map(|_| None).collect();
    par_fill_cells(&mut projected, PATCHES_PER_ROW, |x, y| {
        let patch = patches[y * PATCHES_PER_ROW + x];
        Some(ProjectedPatch::new(
            patch,
            patch.x,
            patch.y,
            camera,
            buf_w,
            buf_h,
            draw_grid_cross,
        ))
    });
    par_rows(buf, buf_w as usize, BAND_ROWS, |first_row, band| {
        let first_row = first_row as i32;
        let rows = first_row..first_row + band.len() as i32 / buf_w;
        for patch in projected.iter().flatten() {
            patch.draw_rows(band, buf_w, rows.clone(), water_z, reflection);
        }
    });
}

/// A patch with its vertices in sample-buffer coordinates, ready to rasterize.
struct ProjectedPatch<'a> {
    patch: &'a RuntimePatch,
    /// The visual-cell corners, shared by adjacent cells. `None`: behind the camera.
    vertices: [[Option<ScreenVertex>; VISUAL_CELLS + 1]; VISUAL_CELLS + 1],
    /// Screen rows the triangles can cover; empty if they miss the buffer.
    rows: Range<i32>,
    grid_cross: [Option<ScreenLine>; 2],
}

impl<'a> ProjectedPatch<'a> {
    fn new(
        patch: &'a RuntimePatch,
        patch_x: i32,
        patch_y: i32,
        camera: &GameCamera,
        buf_w: i32,
        buf_h: i32,
        draw_grid_cross: bool,
    ) -> Self {
        let vertices = std::array::from_fn(|v| {
            std::array::from_fn(|u| {
                let world = visual_corner(patch, patch_x, patch_y, u, v);
                if camera.perspective {
                    transform_vertex_perspective(world, camera, buf_w, buf_h)
                } else {
                    Some(transform_vertex(world, &camera.view_tm))
                }
            })
        });
        Self {
            patch,
            rows: covered_rows(&vertices, buf_w, buf_h),
            vertices,
            grid_cross: if draw_grid_cross {
                patch_grid_cross(buf_w, buf_h, patch, patch_x, patch_y, camera)
            } else {
                [None, None]
            },
        }
    }

    /// Draw the part of the patch inside screen rows `rows`; `buf` holds only those.
    fn draw_rows(
        &self,
        buf: &mut [Sample],
        buf_w: i32,
        rows: Range<i32>,
        water_z: Option<f32>,
        reflection: bool,
    ) {
        if self.rows.start < rows.end && rows.start < self.rows.end {
            self.draw_cells(buf, buf_w, &rows, water_z, reflection);
        }
        for (from, to) in self.grid_cross.into_iter().flatten() {
            bresenham_rows(buf, buf_w, rows.clone(), from, to, spare_bits::GRID);
        }
    }

    fn draw_cells(
        &self,
        buf: &mut [Sample],
        buf_w: i32,
        rows: &Range<i32>,
        water_z: Option<f32>,
        reflection: bool,
    ) {
        let Self {
            patch, vertices, ..
        } = self;
        // Draw height cell by height cell. The order is significant: water clamping
        // gives overlapping underwater fragments equal heights, so the first wins.
        for i in 0..VISUAL_CELLS * VISUAL_CELLS {
            let (u, v) = cell_in_draw_order(i);
            let (Some(sv00), Some(sv10), Some(sv01), Some(sv11)) = (
                &vertices[v][u],
                &vertices[v][u + 1],
                &vertices[v + 1][u],
                &vertices[v + 1][u + 1],
            ) else {
                continue;
            };

            // Lambertian diffuse from the height quad containing this cell
            let (hx, hy) = (u / VISUAL_PER_HEIGHT, v / VISUAL_PER_HEIGHT);
            let h00 = patch.height[hy][hx] as i32;
            let dzdx = patch.height[hy][hx + 1] as i32 - h00;
            let dzdy = patch.height[hy + 1][hx] as i32 - h00;
            let diffuse = compute_diffuse(dzdx, dzdy);

            // Shadow modulation via patch.dark bitmask
            let is_shadowed = (patch.dark >> (u + v * VISUAL_CELLS)) & 1 != 0;

            let shader = TerrainShader {
                material_index: patch.visual[v][u],
                diffuse_base: if is_shadowed { diffuse / 2 } else { diffuse },
                water_z,
                reflection,
            };

            // Diag bit selects the triangle split direction
            let triangles = if (patch.diag >> (hx + hy * HEIGHT_CELLS)) & 1 != 0 {
                [[sv00, sv10, sv11], [sv00, sv11, sv01]]
            } else {
                [[sv00, sv10, sv01], [sv10, sv11, sv01]]
            };
            for triangle in triangles {
                rasterize_rows(buf, buf_w, rows.clone(), &shader, triangle, false);
            }
        }
    }
}

/// Visual cell `(u, v)` drawn at step `i`: height cells row by row, and within
/// each height cell its visual cells row by row.
fn cell_in_draw_order(i: usize) -> (usize, usize) {
    const PER_QUAD: usize = VISUAL_PER_HEIGHT * VISUAL_PER_HEIGHT;
    let (quad, sub) = (i / PER_QUAD, i % PER_QUAD);
    (
        quad % HEIGHT_CELLS * VISUAL_PER_HEIGHT + sub % VISUAL_PER_HEIGHT,
        quad / HEIGHT_CELLS * VISUAL_PER_HEIGHT + sub / VISUAL_PER_HEIGHT,
    )
}

/// Render-space position of visual-cell corner `(u, v)`, bilinearly interpolated
/// from the height grid. Raw heights: water clamping is per-pixel in `blend()`.
fn visual_corner(patch: &RuntimePatch, patch_x: i32, patch_y: i32, u: usize, v: usize) -> [f64; 3] {
    let split = |i: usize| {
        let cell = (i / VISUAL_PER_HEIGHT).min(HEIGHT_CELLS - 1);
        let fraction = (i - cell * VISUAL_PER_HEIGHT) as f64 / VISUAL_PER_HEIGHT as f64;
        (cell, fraction)
    };
    let (hx, fu) = split(u);
    let (hy, fv) = split(v);
    let height = |y: usize, x: usize| patch.height[y][x] as f64;
    let world_z = height(hy, hx) * (1.0 - fu) * (1.0 - fv)
        + height(hy, hx + 1) * fu * (1.0 - fv)
        + height(hy + 1, hx) * (1.0 - fu) * fv
        + height(hy + 1, hx + 1) * fu * fv;
    // Height vertices are VISUAL_CELLS apart, so visual corners are HEIGHT_CELLS apart.
    let world = |patch: i32, i: usize| (patch * PATCH_STRIDE + (i * HEIGHT_CELLS) as i32) as f64;
    [world(patch_x, u), world(patch_y, v), world_z]
}

/// Buffer rows inside the screen bounding box of the projected corners.
/// Empty when the box misses the buffer.
fn covered_rows<const N: usize>(
    vertices: &[[Option<ScreenVertex>; N]; N],
    buf_w: i32,
    buf_h: i32,
) -> Range<i32> {
    let (mut lo, mut hi) = ([i32::MAX; 2], [i32::MIN; 2]);
    for vertex in vertices.iter().flatten().flatten() {
        for axis in 0..2 {
            lo[axis] = lo[axis].min(vertex[axis]);
            hi[axis] = hi[axis].max(vertex[axis]);
        }
    }
    if hi[0] > 0 && hi[1] > 0 && lo[0] < buf_w && lo[1] < buf_h {
        lo[1].max(0)..hi[1].min(buf_h)
    } else {
        0..0
    }
}

fn project_patch_vertex(
    wx: f64,
    wy: f64,
    wz: f64,
    camera: &GameCamera,
    view_tm: &[f64; 16],
    buf_w: i32,
    buf_h: i32,
) -> Option<[i32; 3]> {
    if camera.perspective {
        let eye_x = wx as f32 - camera.view_pos[0];
        let eye_y = wy as f32 - camera.view_pos[1];
        let eye_z = wz as f32 - camera.view_pos[2];
        let viewer_dist =
            eye_x * camera.view_dir[0] + eye_y * camera.view_dir[1] + eye_z * camera.view_dir[2];
        if viewer_dist <= 0.0 {
            return None;
        }

        let recp_dist = 1.0 / viewer_dist;
        let fx = (camera.mul[0] * wx + camera.mul[2] * wy) as f32 * recp_dist;
        let fy = (camera.mul[1] * wx + camera.mul[3] * wy + camera.mul[5] * wz) as f32 * recp_dist;
        let qx = (camera.add[0] as f32 - camera.view_ofs[0]) * recp_dist + camera.view_ofs[0];
        let qy = (camera.add[1] as f32 - camera.view_ofs[1]) * recp_dist + camera.view_ofs[1];
        let sx = (fx + qx + 0.5).floor() as i32;
        let sy = (fy + qy + 0.5).floor() as i32;
        if sx < -1 || sx > buf_w + 1 || sy < -1 || sy > buf_h + 1 {
            return None;
        }
        Some([sx, sy, wz.floor() as i32])
    } else {
        let v = transform_vertex([wx, wy, wz], view_tm);
        if v[0] < -1 || v[0] > buf_w + 1 || v[1] < -1 || v[1] > buf_h + 1 {
            return None;
        }
        Some([v[0], v[1], v[2]])
    }
}

/// Screen lines of the grid cross drawn through the middle of a patch.
fn patch_grid_cross(
    buf_w: i32,
    buf_h: i32,
    patch: &RuntimePatch,
    patch_x: i32,
    patch_y: i32,
    camera: &GameCamera,
) -> [Option<ScreenLine>; 2] {
    let mid = HEIGHT_CELLS / 2;
    let lift = HEIGHT_SCALE as f64 * 0.5;

    let project = |vx: usize, vy: usize| {
        project_patch_vertex(
            (patch_x * PATCH_STRIDE + (vx * VISUAL_CELLS) as i32) as f64,
            (patch_y * PATCH_STRIDE + (vy * VISUAL_CELLS) as i32) as f64,
            patch.height[vy][vx] as f64 + lift,
            camera,
            &camera.view_tm,
            buf_w,
            buf_h,
        )
    };
    [
        project(0, mid).zip(project(HEIGHT_CELLS, mid)),
        project(mid, 0).zip(project(mid, HEIGHT_CELLS)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asset_loader::a3d_terrain::TerrainPatch;
    use crate::asset_loader::constants::{HEIGHT_CELLS_PLUS_ONE, VISUAL_CELLS};
    use crate::render::sample_buffer::spare_bits;
    use crate::terrain::patch_runtime::RuntimePatch;

    /// Create a flat test patch at given height.
    fn make_flat_patch(base_height: u16) -> RuntimePatch {
        let tp = TerrainPatch {
            x: 0,
            y: 0,
            height: [[base_height; HEIGHT_CELLS_PLUS_ONE]; HEIGHT_CELLS_PLUS_ONE],
            visual: [[1u16; VISUAL_CELLS]; VISUAL_CELLS],
            diag: 0,
        };
        RuntimePatch::from_terrain_patch(&tp)
    }

    /// Create a simple identity-like view matrix that maps world coords
    /// to sample buffer coords with offset for the 2-pixel border.
    /// Buffer must be >= 48x48 to hold a patch at (0,0) with C++ vertex scaling
    /// (vertices span 0..32 + offset 4 = 4..36).
    fn make_test_view_tm() -> [f64; 16] {
        let mut tm = [0.0f64; 16];
        tm[0] = 1.0; // x -> screen x
        tm[5] = 1.0; // y -> screen y
        tm[10] = 1.0; // z -> screen z
        tm[15] = 1.0;
        tm[12] = 4.0; // offset to stay within buffer
        tm[13] = 4.0;
        tm
    }

    /// Create a non-perspective camera with a test view matrix.
    /// Used by existing tests that don't need perspective projection.
    fn make_test_camera() -> GameCamera {
        let tm = make_test_view_tm();
        GameCamera {
            perspective: false,
            view_tm: tm,
            ..Default::default()
        }
    }

    #[test]
    fn test_terrain_shader_writes_material_index() {
        let mut sample = Sample::clear_state();
        let shader = TerrainShader {
            material_index: 42,
            diffuse_base: 200,
            water_z: None,
            reflection: false,
        };
        shader.blend(&mut sample, 100.0, [0.33, 0.33, 0.34]);

        assert_eq!(sample.visual, 42, "Should write material index");
        assert_eq!(sample.diffuse, 200, "Should write diffuse");
        assert_eq!(sample.spare, 0, "Terrain must have spare=0 (no MESH_FLAG)");
        assert_eq!(sample.height, 100.0, "Should write depth");
    }

    #[test]
    fn test_terrain_shader_depth_test() {
        // Write an initial fragment (via CLEAR_HEIGHT path)
        let mut sample = Sample::clear_state();
        let shader_low = TerrainShader {
            material_index: 10,
            diffuse_base: 200,
            water_z: None,
            reflection: false,
        };
        shader_low.blend(&mut sample, 50.0, [0.33, 0.33, 0.34]);
        assert_eq!(sample.visual, 10);

        // Write a HIGHER z fragment -- SHOULD overwrite (higher = on top in Z-up world)
        let shader_high = TerrainShader {
            material_index: 20,
            diffuse_base: 100,
            water_z: None,
            reflection: false,
        };
        shader_high.blend(&mut sample, 200.0, [0.33, 0.33, 0.34]);
        assert_eq!(
            sample.visual, 20,
            "Higher z fragment should overwrite lower (on top in Z-up)"
        );

        // Write a LOWER z fragment -- should NOT overwrite
        let shader_below = TerrainShader {
            material_index: 30,
            diffuse_base: 255,
            water_z: None,
            reflection: false,
        };
        shader_below.blend(&mut sample, 25.0, [0.33, 0.33, 0.34]);
        assert_eq!(
            sample.visual, 20,
            "Lower z fragment should not overwrite higher (underneath in Z-up)"
        );
    }

    #[test]
    fn test_render_patch_produces_samples() {
        // Create a flat patch at height=0
        let patch = make_flat_patch(0);
        let camera = make_test_camera();

        // Buffer large enough to hold the projected patch
        let buf_w = 48;
        let buf_h = 48;
        let mut buf = vec![Sample::clear_state(); (buf_w * buf_h) as usize];

        render_patch(&mut buf, buf_w, buf_h, &patch, 0, 0, &camera, None, true);

        // Count non-clear samples
        let non_clear = buf
            .iter()
            .filter(|s| s.height != Sample::CLEAR_HEIGHT)
            .count();

        // R16-F188 FIX: For a flat 8x8 patch, we expect at least
        // VISUAL_CELLS * VISUAL_CELLS = 64 non-clear samples
        assert!(
            non_clear >= VISUAL_CELLS * VISUAL_CELLS,
            "Expected at least {} non-clear samples, got {}",
            VISUAL_CELLS * VISUAL_CELLS,
            non_clear
        );
    }

    #[test]
    fn test_render_patch_material_mapping() {
        // Create a patch with distinct materials
        let tp = TerrainPatch {
            x: 0,
            y: 0,
            height: [[0u16; HEIGHT_CELLS_PLUS_ONE]; HEIGHT_CELLS_PLUS_ONE],
            visual: {
                let mut v = [[0u16; VISUAL_CELLS]; VISUAL_CELLS];
                v[0][0] = 5;
                v[3][3] = 10;
                v[7][7] = 15;
                v
            },
            diag: 0,
        };
        let patch = RuntimePatch::from_terrain_patch(&tp);
        let camera = make_test_camera();

        let buf_w = 48;
        let buf_h = 48;
        let mut buf = vec![Sample::clear_state(); (buf_w * buf_h) as usize];

        render_patch(&mut buf, buf_w, buf_h, &patch, 0, 0, &camera, None, true);

        // Collect all unique visual values from non-clear samples
        let visuals: std::collections::HashSet<u16> = buf
            .iter()
            .filter(|s| s.height != Sample::CLEAR_HEIGHT)
            .map(|s| s.visual)
            .collect();

        // Should contain the materials we set
        assert!(
            visuals.contains(&5),
            "Should contain material 5, found: {:?}",
            visuals
        );
        assert!(
            visuals.contains(&10),
            "Should contain material 10, found: {:?}",
            visuals
        );
        assert!(
            visuals.contains(&15),
            "Should contain material 15, found: {:?}",
            visuals
        );
    }

    #[test]
    fn test_render_patch_shadow_modulates_diffuse() {
        // Create a patch with shadow on some cells
        let tp = TerrainPatch {
            x: 0,
            y: 0,
            height: [[0u16; HEIGHT_CELLS_PLUS_ONE]; HEIGHT_CELLS_PLUS_ONE],
            visual: [[1u16; VISUAL_CELLS]; VISUAL_CELLS],
            diag: 0,
        };
        let mut patch = RuntimePatch::from_terrain_patch(&tp);
        // Set shadow on cell (0,0): bit 0
        patch.dark = 1;

        let camera = make_test_camera();
        let buf_w = 48;
        let buf_h = 48;
        let mut buf = vec![Sample::clear_state(); (buf_w * buf_h) as usize];

        render_patch(&mut buf, buf_w, buf_h, &patch, 0, 0, &camera, None, true);

        // Collect diffuse values from non-clear samples
        let diffuse_values: std::collections::HashSet<u8> = buf
            .iter()
            .filter(|s| s.height != Sample::CLEAR_HEIGHT)
            .map(|s| s.diffuse)
            .collect();

        // Should have both full diffuse (0xFF) and half diffuse (0xFF/2 = 127)
        assert!(
            diffuse_values.contains(&0xFF),
            "Should have full diffuse for unshadowed cells"
        );
        assert!(
            diffuse_values.contains(&(0xFF / 2)),
            "Should have half diffuse for shadowed cells, found: {:?}",
            diffuse_values
        );
    }

    #[test]
    fn test_terrain_shader_no_mesh_flag() {
        // Verify that terrain samples never have MESH_FLAG
        let patch = make_flat_patch(100);
        let camera = make_test_camera();
        let buf_w = 48;
        let buf_h = 48;
        let mut buf = vec![Sample::clear_state(); (buf_w * buf_h) as usize];

        render_patch(&mut buf, buf_w, buf_h, &patch, 0, 0, &camera, None, true);

        for s in &buf {
            if s.height != Sample::CLEAR_HEIGHT {
                assert_eq!(
                    s.spare & spare_bits::MESH_FLAG,
                    0,
                    "Terrain samples must NOT have MESH_FLAG"
                );
            }
        }
    }

    #[test]
    fn test_render_patch_with_real_camera_tm() {
        // Reproduce the exact runtime scenario: camera at pos=[0,15,0], yaw=45°,
        // buffer 516x184, rendering patch at grid (0,15).
        use crate::render::camera::GameCamera;

        let mut camera = GameCamera {
            pos: [0.0, 15.0, 0.0],
            yaw: 45.0,
            zoom: 1.0,
            perspective: true,
            ..Default::default()
        };
        camera.update(516.0, 184.0);

        let patch = make_flat_patch(100); // flat at height 100
        let buf_w: i32 = 516;
        let buf_h: i32 = 184;
        let mut buf = vec![Sample::clear_state(); (buf_w * buf_h) as usize];

        // Render patch (0, 1): world y 8..16, under the camera at y = 15
        render_patch(&mut buf, buf_w, buf_h, &patch, 0, 1, &camera, None, true);

        let non_clear = buf
            .iter()
            .filter(|s| s.height != Sample::CLEAR_HEIGHT)
            .count();

        // Debug: print first 4 sub-quad vertices
        let base_x = 0.0;
        let base_y = PATCH_STRIDE as f64;
        let sv00 = transform_vertex([base_x, base_y, 100.0], &camera.view_tm);
        let sv10 = transform_vertex([base_x + 4.0, base_y, 100.0], &camera.view_tm);
        let sv01 = transform_vertex([base_x, base_y + 4.0, 100.0], &camera.view_tm);
        eprintln!(
            "TEST: base=({},{}) sv00=({},{},{}) sv10=({},{},{}) sv01=({},{},{})",
            base_x,
            base_y,
            sv00[0],
            sv00[1],
            sv00[2],
            sv10[0],
            sv10[1],
            sv10[2],
            sv01[0],
            sv01[1],
            sv01[2],
        );
        let area = 2
            * ((sv10[0] - sv00[0]) * (sv01[1] - sv00[1])
                - (sv10[1] - sv00[1]) * (sv01[0] - sv00[0]));
        eprintln!("TEST: triangle area={}, non_clear={}", area, non_clear);

        assert!(
            non_clear > 0,
            "Patch (0,1) with real camera should produce samples, got {} non-clear out of {}",
            non_clear,
            buf.len()
        );
    }
}
