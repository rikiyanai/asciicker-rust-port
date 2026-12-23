//! Terrain pass: rasterizes terrain patches into the SampleBuffer.
//!
//! Port of C++ `Renderer::RenderPatch` (render_world_pass.cpp). Each patch is a
//! 4x4 grid of height cells, two triangles each. The 8x8 material map is looked up
//! per sample, so samples hold a material index for the resolve stage.

use std::ops::Range;

use crate::asset_loader::constants::{HEIGHT_CELLS, HEIGHT_SCALE, VISUAL_CELLS};
use crate::render::camera::GameCamera;
use crate::render::math::project_vertex;
use crate::render::parallel::{overlap, par_fill_cells, par_rows};
use crate::render::rasterizer::{RasterShader, bresenham_rows, rasterize_rows};
use crate::render::sample_buffer::{Sample, spare_bits};
use crate::terrain::patch_runtime::RuntimePatch;

type ScreenVertex = [i32; 4];

/// Width of one patch in render-space units.
///
/// C++ passes `patch_index * VISUAL_CELLS` as `x` to `RenderPatch` (terrain.cpp
/// `QueryTerrain`), which then computes `vx = x * HEIGHT_CELLS + dx * VISUAL_CELLS`.
/// Neighbouring patches therefore share their edge vertices.
const PATCH_STRIDE: i32 = (VISUAL_CELLS * HEIGHT_CELLS) as i32;

/// Visual cells per height cell along one edge.
pub(super) const VISUAL_PER_HEIGHT: usize = VISUAL_CELLS / HEIGHT_CELLS;

/// How much darker a cell in shadow is.
const SHADOW_DIFFUSE: u8 = 64;

const TRIANGLES: usize = 2 * HEIGHT_CELLS * HEIGHT_CELLS;

/// Lambertian diffuse (0-255) of a triangle that falls by `dzdx` and `dzdy`.
fn compute_diffuse(dzdx: i32, dzdy: i32, camera: &GameCamera) -> u8 {
    let [lx, ly, lz] = camera.light_dir;
    let ambient = camera.light_ambient;
    let hs = HEIGHT_SCALE as i32;
    let nl = ((dzdx * dzdx + dzdy * dzdy + hs * hs) as f64).sqrt() as f32;
    let df = (dzdx as f32 * lx + dzdy as f32 * ly + hs as f32 * lz) / nl;
    let df = df * (1.0 - 0.5 * ambient) + 0.5 * ambient;
    (df * 255.0) as u8
}

/// Shades one terrain triangle. Interpolates depth and the material map position.
pub(super) struct TerrainShader<'a> {
    pub patch: &'a RuntimePatch,
    pub diffuse: u8,
    /// Water surface height (raw u16 units), or -inf without water.
    pub water: f32,
    /// Whether this pass draws the world mirrored below the water.
    pub reflection: bool,
}

impl RasterShader<3> for TerrainShader<'_> {
    /// The lake bed is not drawn, so that the mirrored world can show there.
    #[inline(always)]
    fn blend(&self, sample: &mut Sample, &[z, u, v]: &[f32; 3]) {
        // Higher terrain is on top of lower terrain; at equal height the first wins.
        if sample.height >= z {
            return;
        }
        let shore = HEIGHT_SCALE as f32 / 8.0;
        let cell = |v: f32| (v as i32).clamp(0, VISUAL_CELLS as i32 - 1) as usize;
        if self.reflection {
            if z >= self.water + shore {
                return;
            }
            sample.height = z.min(self.water);
            sample.visual = self.patch.visual[cell(v)][cell(u)];
            sample.diffuse = self.diffuse;
            sample.spare = (sample.spare | spare_bits::REFLECTION)
                & !(spare_bits::GRID | spare_bits::WIREFRAME | spare_bits::MESH_FLAG);
            return;
        }

        if z < self.water - shore {
            return;
        }
        sample.height = z.max(self.water);
        let (u, v) = (cell(u), cell(v));
        let material = self.patch.visual[v][u];
        // Bit 15 of the material raises the surface by one height step.
        if material & 0x8000 != 0 {
            sample.height += HEIGHT_SCALE as f32;
        }
        sample.visual = material;
        let in_shadow = (self.patch.dark >> (u + v * VISUAL_CELLS)) & 1 != 0;
        sample.diffuse = if in_shadow {
            self.diffuse.saturating_sub(SHADOW_DIFFUSE)
        } else {
            self.diffuse
        };
        // Neighbouring patches alternate.
        let parity = ((self.patch.x ^ self.patch.y) & 1) as u8 + 1;
        sample.spare = (sample.spare
            & !(spare_bits::MESH_FLAG
                | spare_bits::PARITY_MASK
                | spare_bits::GRID
                | spare_bits::WIREFRAME))
            | parity;
    }
}

/// Rasterize one terrain patch into the sample buffer, sequentially.
///
/// # Arguments
/// * `buf` - Flat sample buffer slice (row-major, `buf_w * buf_h` elements)
/// * `buf_w` - SAMPLE buffer width (`2*ascii_w + 4`), NOT ASCII width
/// * `buf_h` - SAMPLE buffer height (`2*ascii_h + 4`), NOT ASCII height
/// * `water_z` - Water surface height, if there is water
pub fn render_patch(
    buf: &mut [Sample],
    buf_w: i32,
    buf_h: i32,
    patch: &RuntimePatch,
    camera: &GameCamera,
    water_z: Option<f32>,
) {
    let water = water_z.unwrap_or(f32::NEG_INFINITY);
    if let Some(patch) = ProjectedPatch::new(patch, camera, buf_w, buf_h) {
        patch.draw_rows(buf, buf_w, 0..buf_h, water, false);
    }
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
    const PATCHES_PER_ROW: usize = 8;
    const BAND_ROWS: usize = 16;

    let water = water_z.unwrap_or(f32::NEG_INFINITY);
    let mut projected: Vec<Option<ProjectedPatch>> = patches.iter().map(|_| None).collect();
    par_fill_cells(&mut projected, PATCHES_PER_ROW, |x, y| {
        ProjectedPatch::new(patches[y * PATCHES_PER_ROW + x], camera, buf_w, buf_h)
    });
    par_rows(buf, buf_w as usize, BAND_ROWS, |first_row, band| {
        let first_row = first_row as i32;
        let rows = first_row..first_row + band.len() as i32 / buf_w;
        for patch in projected.iter().flatten() {
            patch.draw_rows(band, buf_w, rows.clone(), water, reflection);
        }
    });
}

/// A height vertex, as `[row, column]`.
type Corner = [usize; 2];

/// Corners of triangle `i`, counter-clockwise on screen, in C++ drawing order:
/// height cells row by row, lower triangle first.
pub(super) fn triangle_corners(diag: u16, i: usize) -> [Corner; 3] {
    let (cell, upper) = (i / 2, i % 2 == 1);
    let (y, x) = (cell / HEIGHT_CELLS, cell % HEIGHT_CELLS);
    let [c00, c10, c01, c11] = [[y, x], [y, x + 1], [y + 1, x], [y + 1, x + 1]];
    // The diag bit selects the diagonal that splits the cell.
    match (diag >> cell & 1 != 0, upper) {
        (true, false) => [c00, c10, c01],
        (true, true) => [c11, c01, c10],
        (false, false) => [c10, c11, c00],
        (false, true) => [c01, c00, c11],
    }
}

/// Brightness of triangle `i`.
#[inline(always)]
pub(super) fn triangle_diffuse(patch: &RuntimePatch, i: usize, camera: &GameCamera) -> u8 {
    let height = |[y, x]: Corner| patch.height[y][x] as i32;
    // Slopes along the two axis-parallel edges of the triangle.
    let (y, x) = (i / 2 / HEIGHT_CELLS, i / 2 % HEIGHT_CELLS);
    let split = patch.diag >> (i / 2) & 1 != 0;
    let (upper, right) = (i % 2, usize::from((i % 2 == 1) == split));
    compute_diffuse(
        height([y + upper, x]) - height([y + upper, x + 1]),
        height([y, x + right]) - height([y + 1, x + right]),
        camera,
    )
}

/// A patch with its vertices in sample-buffer coordinates, ready to rasterize.
pub(super) struct ProjectedPatch<'a> {
    patch: &'a RuntimePatch,
    vertices: [[ScreenVertex; HEIGHT_CELLS + 1]; HEIGHT_CELLS + 1],
    diffuse: [u8; TRIANGLES],
    /// Screen columns the patch can cover.
    pub columns: Range<i32>,
    /// Screen rows the patch can cover; empty if it misses the buffer.
    pub rows: Range<i32>,
}

impl<'a> ProjectedPatch<'a> {
    /// `None` if any part of the patch is behind the camera.
    #[inline(always)]
    pub fn new(
        patch: &'a RuntimePatch,
        camera: &GameCamera,
        buf_w: i32,
        buf_h: i32,
    ) -> Option<Self> {
        let mut vertices = [[[0; 4]; HEIGHT_CELLS + 1]; HEIGHT_CELLS + 1];
        for (y, row) in vertices.iter_mut().enumerate() {
            for (x, vertex) in row.iter_mut().enumerate() {
                let world = |patch: i32, i: usize| patch * PATCH_STRIDE + (i * VISUAL_CELLS) as i32;
                *vertex = project_vertex(
                    [
                        world(patch.x, x) as f64,
                        world(patch.y, y) as f64,
                        patch.height[y][x] as f64,
                    ],
                    camera,
                    buf_w,
                    buf_h,
                )?;
            }
        }
        let diffuse = std::array::from_fn(|i| triangle_diffuse(patch, i, camera));
        let [columns, rows] = covered_area(&vertices, buf_w, buf_h);
        Some(Self {
            patch,
            columns,
            rows,
            vertices,
            diffuse,
        })
    }

    /// Draw the part of the patch inside screen rows `rows`; `buf` holds only those.
    #[inline(always)]
    pub fn draw_rows(
        &self,
        buf: &mut [Sample],
        buf_w: i32,
        rows: Range<i32>,
        water: f32,
        reflection: bool,
    ) {
        if !overlap(&self.rows, &rows) {
            return;
        }
        for (i, &diffuse) in self.diffuse.iter().enumerate() {
            let mut corners = triangle_corners(self.patch.diag, i);
            if reflection {
                corners.reverse(); // mirroring flips the winding
            }
            let vertices = corners.map(|[y, x]| &self.vertices[y][x]);
            let varying = corners.map(|[y, x]| {
                [
                    self.vertices[y][x][2] as f32,
                    (x * VISUAL_PER_HEIGHT) as f32,
                    (y * VISUAL_PER_HEIGHT) as f32,
                ]
            });
            let shader = TerrainShader {
                patch: self.patch,
                diffuse,
                water,
                reflection,
            };
            rasterize_rows(buf, buf_w, rows.clone(), &shader, vertices, &varying, false);
        }
        if !reflection {
            draw_grid_cross(buf, buf_w, rows, &self.vertices);
        }
    }
}

/// Mark the grid lines through the middle of a patch.
#[inline(always)]
pub(super) fn draw_grid_cross(
    buf: &mut [Sample],
    buf_w: i32,
    rows: Range<i32>,
    vertices: &[[ScreenVertex; HEIGHT_CELLS + 1]; HEIGHT_CELLS + 1],
) {
    const MID: usize = HEIGHT_CELLS.div_ceil(2);
    let point = |y: usize, x: usize| {
        let [x, y, z, _] = vertices[y][x];
        [x, y, z + HEIGHT_SCALE as i32 / 2]
    };
    for i in 0..HEIGHT_CELLS {
        for (from, to) in [
            (point(i, MID), point(i + 1, MID)),
            (point(MID, i), point(MID, i + 1)),
        ] {
            bresenham_rows(buf, buf_w, rows.clone(), from, to, spare_bits::GRID);
        }
    }
}

/// Buffer columns and rows inside the screen bounding box of the projected corners.
/// Empty when the box misses the buffer.
#[inline(always)]
fn covered_area<const N: usize>(
    vertices: &[[ScreenVertex; N]; N],
    buf_w: i32,
    buf_h: i32,
) -> [Range<i32>; 2] {
    let (mut lo, mut hi) = ([i32::MAX; 2], [i32::MIN; 2]);
    for vertex in vertices.iter().flatten() {
        for axis in 0..2 {
            lo[axis] = lo[axis].min(vertex[axis]);
            hi[axis] = hi[axis].max(vertex[axis]);
        }
    }
    // A grid line can be drawn on the row or column just past the last vertex.
    if hi[0] >= 0 && hi[1] >= 0 && lo[0] < buf_w && lo[1] < buf_h {
        [(0, buf_w), (1, buf_h)].map(|(axis, end)| lo[axis].max(0)..(hi[axis] + 1).min(end))
    } else {
        [0..0, 0..0]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WATER: f32 = 55.0;

    fn patch(height: impl Fn(usize, usize) -> u16) -> RuntimePatch {
        RuntimePatch::from_terrain_patch(&crate::asset_loader::a3d_terrain::TerrainPatch {
            x: 0,
            y: 0,
            height: std::array::from_fn(|y| std::array::from_fn(|x| height(x, y))),
            visual: std::array::from_fn(|v| std::array::from_fn(|u| (v * VISUAL_CELLS + u) as u16)),
            diag: 0,
        })
    }

    /// Draw one patch, seen from its middle.
    fn draw(patch: &RuntimePatch, yaw: f32, perspective: bool) -> Vec<Sample> {
        const SIZE: i32 = 64;
        let mut camera = GameCamera {
            pos: [4.0, 4.0, patch.height[2][2] as f32],
            yaw,
            perspective,
            ..Default::default()
        };
        camera.update(SIZE as f64, SIZE as f64);
        let mut buf = vec![Sample::clear_state(); (SIZE * SIZE) as usize];
        render_patch(&mut buf, SIZE, SIZE, patch, &camera, None);
        buf.retain(|s| s.height != Sample::CLEAR_HEIGHT);
        buf
    }

    fn shader(patch: &RuntimePatch, reflection: bool) -> TerrainShader<'_> {
        TerrainShader {
            patch,
            diffuse: 200,
            water: WATER,
            reflection,
        }
    }

    #[test]
    fn every_material_cell_is_drawn_in_both_projections() {
        for perspective in [false, true] {
            for yaw in [0.0, 45.0, 190.0] {
                let samples = draw(&patch(|_, _| 100), yaw, perspective);
                let seen: std::collections::BTreeSet<u16> =
                    samples.iter().map(|s| s.visual).collect();
                assert_eq!(seen.len(), VISUAL_CELLS * VISUAL_CELLS, "yaw {yaw}");
                assert!(samples.iter().all(|s| (s.height - 100.0).abs() < 0.01));
                assert!(samples.iter().all(|s| s.spare & !spare_bits::GRID == 1));
            }
        }
    }

    #[test]
    fn flat_ground_has_the_brightness_of_the_original() {
        // (0.5 * 0.75 + 0.25) * 255, read from the C++ renderer's sample buffer.
        assert_eq!(compute_diffuse(0, 0, &GameCamera::default()), 159);
        assert!(
            draw(&patch(|_, _| 100), 0.0, false)
                .iter()
                .all(|s| s.diffuse == 159)
        );
    }

    #[test]
    fn slopes_facing_the_light_are_brighter() {
        // The light comes from +x: ground that falls towards +x faces it.
        let camera = GameCamera::default();
        let [towards, flat, away] = [16, 0, -16].map(|dzdx| compute_diffuse(dzdx, 0, &camera));
        assert!(towards > flat && flat > away, "{towards} {flat} {away}");
        // The two triangles of a cell use their own edges.
        let bent = patch(|x, _| if x == 0 { 116 } else { 100 });
        let diffuse: std::collections::BTreeSet<u8> =
            draw(&bent, 0.0, false).iter().map(|s| s.diffuse).collect();
        assert_eq!(diffuse.len(), 2);
    }

    #[test]
    fn triangles_cover_the_cell_and_split_on_the_diag_bit() {
        for diag in [0, 1] {
            let [lower, upper] = [0, 1].map(|i| triangle_corners(diag, i));
            let shared: Vec<_> = lower.iter().filter(|c| upper.contains(c)).collect();
            let expected: &[Corner] = if diag == 1 {
                &[[0, 1], [1, 0]]
            } else {
                &[[1, 1], [0, 0]]
            };
            assert_eq!(shared.len(), 2);
            assert!(shared.iter().all(|c| expected.contains(c)), "{shared:?}");
        }
    }

    #[test]
    fn shadowed_cells_are_a_fixed_step_darker() {
        let mut patch = patch(|_, _| 100);
        patch.dark = 1 << 9; // u 1, v 1
        for sample in draw(&patch, 0.0, false) {
            let expected = if sample.visual == 9 { 159 - 64 } else { 159 };
            assert_eq!(sample.diffuse, expected, "cell {}", sample.visual);
        }
    }

    #[test]
    fn material_bit_15_raises_the_surface() {
        let mut patch = patch(|_, _| 100);
        patch.visual[0][0] = 0x8003;
        let mut sample = Sample::clear_state();
        shader(&patch, false).blend(&mut sample, &[100.0, 0.5, 0.5]);
        assert_eq!((sample.height, sample.visual), (116.0, 0x8003));
    }

    #[test]
    fn only_the_shore_is_drawn_at_the_water_line() {
        let patch = patch(|_, _| 100);
        let blend = |reflection, z| {
            let mut sample = Sample::clear_state();
            shader(&patch, reflection).blend(&mut sample, &[z, 0.5, 0.5]);
            sample.height
        };
        assert_eq!(blend(false, WATER - 1.0), WATER);
        assert_eq!(blend(false, WATER - 3.0), Sample::CLEAR_HEIGHT);
        assert_eq!(blend(true, WATER + 1.0), WATER);
        assert_eq!(blend(true, WATER + 2.0), Sample::CLEAR_HEIGHT);
        assert_eq!(blend(true, WATER - 30.0), WATER - 30.0);
    }

    #[test]
    fn spare_bits_mark_parity_or_reflection() {
        let mut patch = patch(|_, _| 100);
        for (x, parity) in [(0, 1), (1, 2)] {
            patch.x = x;
            let mut sample = Sample::clear_state();
            shader(&patch, false).blend(&mut sample, &[60.0, 0.5, 0.5]);
            assert_eq!(sample.spare, parity);
        }
        let mut sample = Sample::clear_state();
        shader(&patch, true).blend(&mut sample, &[40.0, 0.5, 0.5]);
        assert_eq!(sample.spare, spare_bits::REFLECTION);
    }

    #[test]
    fn at_equal_height_the_first_fragment_wins() {
        let patch = patch(|_, _| 100);
        let mut sample = Sample::clear_state();
        shader(&patch, false).blend(&mut sample, &[60.0, 1.5, 0.5]);
        shader(&patch, false).blend(&mut sample, &[60.0, 2.5, 0.5]);
        assert_eq!(sample.visual, 1);
        shader(&patch, false).blend(&mut sample, &[61.0, 2.5, 0.5]);
        assert_eq!(sample.visual, 2);
    }
}
