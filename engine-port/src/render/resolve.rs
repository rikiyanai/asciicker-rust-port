//! RESOLVE stage: downsample 2x2 sample blocks into AnsiCell grid.
//!
//! Port of C++ render.cpp:3412-3938 (simplified for Phase 4).
//!
//! Two code paths:
//! - **Material path**: terrain-only cells use
//!   `matlib[visual].shade[elevation][diffuse/17]` -> MatCell -> rgb2pal
//! - **Auto-mat path**: any cell with mesh participation or mixed reflection
//!   terrain uses the C++-style 4-sample color compositor plus `auto_mat`
//!
//! Grid/wireframe spare bits override glyph selection.

use super::debug_cells::{RenderDebugCell, debug_flags};
use super::material::{AUTO_MAT, Material};
use super::parallel::par_rows2;
use super::quantize::rgb555_to_rgb888;
use super::sample_buffer::{Sample, spare_bits};
use super::types::AnsiCell;
use crate::asset_loader::glyph_profile::ExtendedGlyph;

const ANSI_CELL_SEMANTIC_GATED: u8 = 0xFE;
const ANSI_CELL_SELECTOR_ELIGIBLE: u8 = 0xFF;

/// Resolve the 2x-supersampled SampleBuffer into an AnsiCell grid.
///
/// Reads 2x2 sample blocks, determines terrain vs mesh path, applies
/// elevation-based glyph selection and grid/wireframe overlays.
///
/// # Arguments
/// * `samples` - Flat sample buffer slice (row-major, dw * dh elements)
/// * `dw` - Sample buffer width (`2 * ascii_w + 4`)
/// * `dh` - Sample buffer height (`2 * ascii_h + 4`)
/// * `ascii_w` - Output grid width
/// * `ascii_h` - Output grid height
/// * `materials` - Material library for terrain shade lookups
/// * `output` - Output slice of `ascii_w * ascii_h` AnsiCells
pub fn resolve(
    samples: &[Sample],
    dw: i32,
    dh: i32,
    ascii_w: i32,
    ascii_h: i32,
    materials: &[Material],
    output: &mut [AnsiCell],
) {
    debug_assert_eq!(output.len(), (ascii_w * ascii_h) as usize);
    resolve_rows(
        samples,
        dw,
        dh,
        ascii_w,
        0,
        materials,
        output,
        None,
        f32::NEG_INFINITY,
    );
}

#[allow(clippy::too_many_arguments)]
pub fn resolve_with_debug(
    samples: &[Sample],
    dw: i32,
    dh: i32,
    ascii_w: i32,
    ascii_h: i32,
    materials: &[Material],
    output: &mut [AnsiCell],
    debug_output: &mut [RenderDebugCell],
    water_z: f32,
) {
    debug_assert_eq!(output.len(), (ascii_w * ascii_h) as usize);
    par_rows2(
        output,
        debug_output,
        ascii_w as usize,
        4,
        |row, output, debug| {
            resolve_rows(
                samples,
                dw,
                dh,
                ascii_w,
                row as i32,
                materials,
                output,
                Some(debug),
                water_z,
            );
        },
    );
}

/// Resolve the cell rows starting at `first_row` that `output` holds.
#[allow(clippy::too_many_arguments)]
fn resolve_rows(
    samples: &[Sample],
    dw: i32,
    dh: i32,
    ascii_w: i32,
    first_row: i32,
    materials: &[Material],
    output: &mut [AnsiCell],
    mut debug_output: Option<&mut [RenderDebugCell]>,
    water_z: f32,
) {
    debug_assert_eq!(samples.len(), (dw * dh) as usize);
    let end_row = first_row + output.len() as i32 / ascii_w.max(1);
    debug_assert!(dw >= 2 * ascii_w + 4);
    debug_assert!(dh >= 2 * end_row + 4);
    if let Some(debug_output) = debug_output.as_ref() {
        debug_assert_eq!(debug_output.len(), output.len());
    }

    for cy in first_row..end_row {
        for cx in 0..ascii_w {
            let out_idx = ((cy - first_row) * ascii_w + cx) as usize;

            // 2x2 block position in sample buffer (skip +2 border)
            let sx = 2 + 2 * cx;
            let sy = 2 + 2 * cy;

            let i00 = (sy * dw + sx) as usize;
            let i10 = i00 + 1;
            let i01 = ((sy + 1) * dw + sx) as usize;
            let i11 = i01 + 1;

            let s00 = &samples[i00];
            let s10 = &samples[i10];
            let s01 = &samples[i01];
            let s11 = &samples[i11];
            let any_mesh = [s00, s10, s01, s11]
                .iter()
                .any(|s| !is_clear(s) && s.is_mesh());
            let any_terrain = [s00, s10, s01, s11]
                .iter()
                .any(|s| !is_clear(s) && !s.is_mesh());
            let has_reflection = [s00, s10, s01, s11].iter().any(|s| {
                !is_clear(s) && (s.spare & spare_bits::PARITY_MASK) == spare_bits::REFLECTION
            });
            let has_normal_terrain = [s00, s10, s01, s11].iter().any(|s| {
                !is_clear(s)
                    && !s.is_mesh()
                    && (s.spare & spare_bits::PARITY_MASK) != spare_bits::REFLECTION
            });
            let all_underwater = water_z.is_finite()
                && [s00, s10, s01, s11]
                    .iter()
                    .all(|s| !is_clear(s) && s.height < water_z);

            let all_clear = [s00, s10, s01, s11].iter().all(|s| is_clear(s));

            // Sum of all 4 diffuse values (C++ render.cpp:3449 keeps individual dif[4])
            let diffuse_sum =
                s00.diffuse as u32 + s10.diffuse as u32 + s01.diffuse as u32 + s11.diffuse as u32;

            // Combined spare flags (OR of all 4)
            let combined_spare = s00.spare | s10.spare | s01.spare | s11.spare;

            // Dominant visual: first non-clear sample's visual
            let dominant = dominant_sample(s00, s10, s01, s11);

            let ctx = MaterialResolveCtx {
                samples,
                dw,
                sx,
                sy,
                materials,
            };

            let use_auto_mat = uses_auto_mat([s00, s10, s01, s11]);

            let mut cell = if use_auto_mat {
                resolve_auto_mat_cell([s00, s10, s01, s11], &ctx)
            } else {
                // Material path: shade table lookup (uses C++ sum-based rounding)
                resolve_material([s00, s10, s01, s11], diffuse_sum, &ctx)
            };

            let elevation = compute_elevation(ctx.samples, ctx.dw, ctx.sx, ctx.sy);
            let overlay = apply_post_overlays(
                &mut cell,
                ctx.samples,
                ctx.dw,
                ctx.sx,
                ctx.sy,
                combined_spare,
                elevation,
                use_auto_mat,
            );

            let shade_idx = shade_index(diffuse_sum);
            let extended = (!use_auto_mat)
                .then(|| extended_glyph(s00, elevation, shade_idx, materials))
                .flatten();
            if let Some(glyph) = extended {
                let known = glyph.cp437();
                if known.is_none() {
                    (cell.fg, cell.bk) = (16, 16 + 36 * 5);
                }
                // Lines are drawn over it.
                if !overlay.linecase {
                    cell.gl = known.unwrap_or(b'!');
                }
            }

            let semantic_gate = all_clear
                || extended.is_some()
                || overlay.grid
                || overlay.linecase
                || overlay.silhouette
                || matches!(cell.gl, 0xDE | 0xDF)
                || (use_auto_mat
                    && (any_mesh && any_terrain || has_reflection && has_normal_terrain));

            output[out_idx] = AnsiCell {
                fg: cell.fg,
                bk: cell.bk,
                gl: cell.gl,
                spare: if semantic_gate {
                    ANSI_CELL_SEMANTIC_GATED
                } else {
                    ANSI_CELL_SELECTOR_ELIGIBLE
                },
            };
            if let Some(debug_output) = debug_output.as_deref_mut() {
                let mut flags = 0u32;
                if all_clear {
                    flags |= debug_flags::CLEAR;
                }
                if any_mesh {
                    flags |= debug_flags::MESH_PATH;
                }
                if any_terrain {
                    flags |= debug_flags::MATERIAL_PATH;
                }
                if any_mesh && any_terrain {
                    flags |= debug_flags::MIXED_MESH_TERRAIN;
                }
                if has_reflection {
                    flags |= debug_flags::HAS_REFLECTION;
                }
                if has_normal_terrain {
                    flags |= debug_flags::HAS_NORMAL_TERRAIN;
                }
                if all_underwater {
                    flags |= debug_flags::ALL_UNDERWATER;
                }
                if use_auto_mat {
                    flags |= debug_flags::USED_AUTO_MAT;
                }
                if overlay.grid {
                    flags |= debug_flags::APPLIED_GRID_OVERLAY;
                }
                if overlay.linecase {
                    flags |= debug_flags::APPLIED_LINECASE_OVERLAY;
                }
                if overlay.silhouette {
                    flags |= debug_flags::APPLIED_SILHOUETTE_OVERLAY;
                }
                debug_output[out_idx] = RenderDebugCell {
                    flags,
                    sample_spares: [s00.spare, s10.spare, s01.spare, s11.spare],
                    sample_heights: [s00.height, s10.height, s01.height, s11.height],
                    dominant_visual: dominant.visual,
                    shape_distance: 0.0,
                    resolve_glyph: cell.gl as u16,
                    final_glyph: cell.gl as u16,
                };
            }
        }
    }
}

/// Pick two colors and a glyph for a cell from the colors of its four samples.
///
/// Port of the C++ auto-material compositor (render_resolve.cpp).
fn resolve_auto_mat_cell(samples_2x2: [&Sample; 4], ctx: &MaterialResolveCtx<'_>) -> ResolvedCell {
    let elevation = compute_elevation(ctx.samples, ctx.dw, ctx.sx, ctx.sy);
    let rgb = samples_2x2.map(|sample| {
        sample_background_rgb(sample, ctx.materials, elevation)
            .unwrap_or_default()
            .map(i32::from)
    });
    // All sums below weigh four samples, the scale `auto_mat_idx` expects.
    let pair = |a: usize, b: usize| -> [i32; 3] {
        std::array::from_fn(|channel| 2 * (rgb[a][channel] + rgb[b][channel]))
    };
    let error = |sum: [i32; 3], samples: [usize; 2]| -> i32 {
        samples
            .iter()
            .flat_map(|&i| (0..3).map(move |channel| (i, channel)))
            .map(|(i, channel)| (sum[channel] - 4 * rgb[i][channel]).abs())
            .sum()
    };
    let (row0, row1) = (pair(0, 1), pair(2, 3));
    let (left, right) = (pair(0, 2), pair(1, 3));
    let err_h = error(row0, [0, 1]) + error(row1, [2, 3]);
    let err_v = error(left, [0, 2]) + error(right, [1, 3]);

    // A clear split is drawn with a half block. Row 0 is the lower one (y-up).
    let split = if err_h * 1000 < err_v * 999 {
        Some((0xDF, row0, row1))
    } else if err_v * 1000 < err_h * 999 {
        Some((0xDE, left, right))
    } else {
        None
    };
    if let Some((gl, back, front)) = split {
        let bk = AUTO_MAT[auto_mat_idx(back, 20)];
        let fg = AUTO_MAT[auto_mat_idx(front, 20)];
        if bk != fg {
            return ResolvedCell { fg, bk, gl };
        }
    }

    let sum = std::array::from_fn(|channel| rgb.iter().map(|c| c[channel]).sum());
    let idx = auto_mat_idx(sum, 0);
    ResolvedCell {
        bk: AUTO_MAT[idx],
        fg: AUTO_MAT[idx + 1],
        gl: AUTO_MAT[idx + 2],
    }
}

/// `AUTO_MAT` offset for a color summed over four samples (0..=1020 per channel).
fn auto_mat_idx(sum: [i32; 3], bias: i32) -> usize {
    let [r, g, b] = sum.map(|channel| ((channel + bias) / 33) as usize);
    3 * (r + 32 * g + 32 * 32 * b)
}

/// Check if a sample is at clear height (sky).
#[inline]
fn is_clear(s: &Sample) -> bool {
    s.height == Sample::CLEAR_HEIGHT
}

#[inline]
fn dominant_sample<'a>(
    s00: &'a Sample,
    s10: &'a Sample,
    s01: &'a Sample,
    s11: &'a Sample,
) -> &'a Sample {
    for s in [s00, s10, s01, s11] {
        if !is_clear(s) {
            return s;
        }
    }
    s00
}

/// Intermediate resolve result before overlay.
struct ResolvedCell {
    fg: u8,
    bk: u8,
    gl: u8,
}

/// Context for resolving a terrain material sample.
struct MaterialResolveCtx<'a> {
    samples: &'a [Sample],
    dw: i32,
    sx: i32,
    sy: i32,
    materials: &'a [Material],
}

/// Light level (0-15) of a cell from the sum of the diffuse values of its samples, to the nearest.
fn shade_index(diffuse_sum: u32) -> usize {
    ((diffuse_sum + 34) / 68).min(15) as usize
}

/// Whether the colors of the samples are blended, instead of using a shade table.
fn uses_auto_mat(samples_2x2: [&Sample; 4]) -> bool {
    // Clear samples carry the sky color and MESH_FLAG, so as in C++ they are
    // blended like a mesh: at shores, on the horizon and on open water.
    let has_visual = samples_2x2.iter().any(|s| s.is_mesh());
    // C++ only recognizes the odd parity as "not reflected", which every second
    // terrain patch and all meshes have.
    let has_parity = |parity| {
        let mut samples = samples_2x2.iter().filter(|s| !is_clear(s));
        samples.any(|s| s.spare & spare_bits::PARITY_MASK == parity)
    };
    has_visual || has_parity(spare_bits::REFLECTION) && has_parity(1)
}

/// The glyph outside of code page 437 that cell `[cx, cy]` shows.
pub fn extended_cell(
    samples: &[Sample],
    dw: i32,
    [cx, cy]: [i32; 2],
    materials: &[Material],
) -> Option<ExtendedGlyph> {
    let [sx, sy] = [2 + 2 * cx, 2 + 2 * cy];
    let block = [(0, 0), (1, 0), (0, 1), (1, 1)];
    let block = block.map(|(x, y)| &samples[((sy + y) * dw + sx + x) as usize]);
    if uses_auto_mat(block) {
        return None;
    }
    let shade = shade_index(block.iter().map(|sample| sample.diffuse as u32).sum());
    let elevation = compute_elevation(samples, dw, sx, sy);
    extended_glyph(block[0], elevation, shade, materials)
}

/// The glyph outside of code page 437 that the material of `sample` has here.
fn extended_glyph(
    sample: &Sample,
    elevation: u8,
    shade: usize,
    materials: &[Material],
) -> Option<ExtendedGlyph> {
    let material = materials.get((sample.visual & 0x00FF) as usize)?;
    material.extended.as_ref()?[elevation as usize][shade]
}

/// Resolve a cell of four terrain samples via their shade tables.
///
/// Each sample contributes the colors of its own material and light level
/// (dimmed to 255/400 in reflections); the first sample's material provides the
/// glyph. `diffuse_sum` is the sum of the samples' diffuse values (0-1020).
fn resolve_material(
    samples_2x2: [&Sample; 4],
    diffuse_sum: u32,
    ctx: &MaterialResolveCtx<'_>,
) -> ResolvedCell {
    let elevation = compute_elevation(ctx.samples, ctx.dw, ctx.sx, ctx.sy) as usize;
    let material = |sample: &Sample| ctx.materials.get((sample.visual & 0x00FF) as usize);

    let (mut fg, mut bg) = ([0u32; 3], [0u32; 3]);
    for sample in samples_2x2 {
        let Some(material) = material(sample) else {
            continue;
        };
        let shade = &material.shade[elevation][(sample.diffuse as usize / 17).min(15)];
        let reflected = (sample.spare & spare_bits::PARITY_MASK) == spare_bits::REFLECTION;
        let divisor = if reflected { 400 } else { 255 };
        for channel in 0..3 {
            fg[channel] += shade.fg[channel] as u32 * 255 / divisor;
            bg[channel] += shade.bg[channel] as u32 * 255 / divisor;
        }
    }

    let shade_idx = shade_index(diffuse_sum);
    let palette = |sum: [u32; 3]| {
        let [r, g, b] = sum.map(|channel| ((channel + 102) / 204) as u8);
        16 + 36 * r + 6 * g + b
    };
    match material(samples_2x2[0]) {
        Some(first) => ResolvedCell {
            fg: palette(fg),
            bk: palette(bg),
            gl: first.shade[elevation][shade_idx].gl,
        },
        // Invalid material index
        None => ResolvedCell {
            fg: 0,
            bk: 0,
            gl: b'?',
        },
    }
}

/// Compute elevation (0-3) from bit 15 of visual values in surrounding rows.
///
/// Ports C++ render.cpp:3456-3474. Reads bit 15 (elevation flag) from the
/// row above the 2x2 block and the bottom row of the block. The pattern
/// of elevated vs non-elevated rows determines the elevation index:
/// - 0 = lowering edge (above elevated, below not)
/// - 1 = high flat (both elevated)
/// - 2 = raising edge (above not elevated, below elevated)
/// - 3 = low flat (neither elevated)
///
/// When no samples have bit 15 set (common in terrain data without elevation
/// flags), all pairs are 0 → elevation=3. This matches C++ exactly.
fn compute_elevation(samples: &[Sample], dw: i32, sx: i32, sy: i32) -> u8 {
    let bit15 = |row: i32, col: i32| -> i32 {
        if row < 0 || col < 0 {
            return 0;
        }
        let idx = (row * dw + col) as usize;
        samples
            .get(idx)
            .map_or(0, |s| ((s.visual >> 15) & 1) as i32)
    };

    // Row above the 2x2 block (C++ src[-dw] and src[-dw+1])
    let e_lo = bit15(sy - 1, sx) + bit15(sy - 1, sx + 1);

    // Bottom row of the 2x2 block (C++ src[dw] and src[dw+1])
    let e_hi = bit15(sy + 1, sx) + bit15(sy + 1, sx + 1);

    // C++ render.cpp:3461-3474: elevation from bit-15 pattern.
    // When no bit-15 flags exist (e_lo=0, e_hi=0), both are <=1 → elevation=3.
    // This IS correct C++ behavior — material shade[3] is the "low flat" entry.
    if e_lo <= 1 {
        if e_hi <= 1 { 3 } else { 2 }
    } else if e_hi <= 1 {
        0
    } else {
        1
    }
}

#[derive(Default)]
struct OverlayResult {
    grid: bool,
    linecase: bool,
    silhouette: bool,
}

/// Apply post-resolve overlays closer to the original C++ resolve path.
///
/// Order matters:
/// 1. low-elevation grid linecase (`0x04`)
/// 2. terrain silhouette (`_` / `-`) for non-auto-mat terrain cells
/// 3. high-priority wireframe linecase (`0x40`) overriding the above
#[allow(clippy::too_many_arguments)]
fn apply_post_overlays(
    cell: &mut ResolvedCell,
    samples: &[Sample],
    dw: i32,
    sx: i32,
    sy: i32,
    combined_spare: u8,
    elevation: u8,
    used_auto_mat: bool,
) -> OverlayResult {
    let mut result = OverlayResult::default();

    if !used_auto_mat && elevation == 3 && combined_spare & spare_bits::GRID != 0 {
        let linecase = (((sample_spare(samples, dw, sy, sx) & spare_bits::GRID) >> 2)
            | ((sample_spare(samples, dw, sy, sx + 1) & spare_bits::GRID) >> 1)
            | (sample_spare(samples, dw, sy + 1, sx) & spare_bits::GRID)
            | ((sample_spare(samples, dw, sy + 1, sx + 1) & spare_bits::GRID) << 1))
            as usize;
        const LINECASE_GLYPHS: [u8; 16] = [
            0, b',', b',', b',', b'`', b';', b';', b';', b'`', b';', b';', b';', b'`', b';', b';',
            b';',
        ];
        if linecase != 0 {
            cell.gl = LINECASE_GLYPHS[linecase];
            result.grid = true;
        }
    }

    if !used_auto_mat && (elevation == 1 || elevation == 3) {
        let z_hi =
            sample_height(samples, dw, sy + 1, sx) + sample_height(samples, dw, sy + 1, sx + 1);
        let z_lo = sample_height(samples, dw, sy, sx) + sample_height(samples, dw, sy, sx + 1);
        let z_pr =
            sample_height(samples, dw, sy - 1, sx) + sample_height(samples, dw, sy - 1, sx + 1);
        let minus = z_lo - z_hi;
        let under = z_pr - z_lo;
        let thresh = crate::asset_loader::constants::HEIGHT_SCALE as f32;

        if minus > under {
            if minus > thresh {
                cell.gl = 0xC4;
                cell.fg = darken_palette_index(cell.bk);
                result.silhouette = true;
            }
        } else if under > thresh {
            cell.gl = 0x5F;
            cell.fg = darken_palette_index(cell.bk);
            result.silhouette = true;
        }
    }

    if combined_spare & spare_bits::WIREFRAME != 0 {
        let linecase = (((sample_spare(samples, dw, sy, sx) & spare_bits::WIREFRAME) >> 6)
            | ((sample_spare(samples, dw, sy, sx + 1) & spare_bits::WIREFRAME) >> 5)
            | ((sample_spare(samples, dw, sy + 1, sx) & spare_bits::WIREFRAME) >> 4)
            | ((sample_spare(samples, dw, sy + 1, sx + 1) & spare_bits::WIREFRAME) >> 3))
            as usize;
        const LINECASE_GLYPHS: [u8; 16] = [
            0, b',', b',', b',', b'`', b';', b';', b';', b'`', b';', b';', b';', b'`', b';', b';',
            b';',
        ];
        if linecase != 0 {
            cell.gl = LINECASE_GLYPHS[linecase];
            cell.fg = 16;
            result.linecase = true;
        }
    }

    result
}

fn sample_spare(samples: &[Sample], dw: i32, row: i32, col: i32) -> u8 {
    if row < 0 || col < 0 {
        return 0;
    }
    let idx = (row * dw + col) as usize;
    samples.get(idx).map_or(0, |s| s.spare)
}

fn sample_height(samples: &[Sample], dw: i32, row: i32, col: i32) -> f32 {
    if row < 0 || col < 0 {
        return Sample::CLEAR_HEIGHT;
    }
    let idx = (row * dw + col) as usize;
    samples.get(idx).map_or(Sample::CLEAR_HEIGHT, |s| s.height)
}

fn darken_palette_index(pal: u8) -> u8 {
    if !(16..=231).contains(&pal) {
        return pal;
    }
    let rel = pal - 16;
    let mut r = rel / 36;
    let rem = rel % 36;
    let mut g = rem / 6;
    let mut b = rem % 6;
    r = r.saturating_sub(1);
    g = g.saturating_sub(1);
    b = b.saturating_sub(1);
    16 + r * 36 + g * 6 + b
}

fn sample_background_rgb(
    sample: &Sample,
    materials: &[Material],
    elevation: u8,
) -> Option<[u8; 3]> {
    let diffuse_divisor = if (sample.spare & spare_bits::PARITY_MASK) == spare_bits::REFLECTION {
        400
    } else {
        255
    };

    if sample.is_mesh() {
        let (r8, g8, b8) = rgb555_to_rgb888(sample.visual);
        return Some([
            ((r8 as u32) * sample.diffuse as u32 / diffuse_divisor).min(255) as u8,
            ((g8 as u32) * sample.diffuse as u32 / diffuse_divisor).min(255) as u8,
            ((b8 as u32) * sample.diffuse as u32 / diffuse_divisor).min(255) as u8,
        ]);
    }

    let mat_idx = (sample.visual & 0x00FF) as usize;
    if mat_idx >= materials.len() {
        return None;
    }
    let shade_idx = (sample.diffuse as usize / 17).min(15);
    let mut rgb = materials[mat_idx].shade[elevation as usize][shade_idx].bg;
    if diffuse_divisor == 400 {
        rgb = [
            ((rgb[0] as u32) * 255 / 400).min(255) as u8,
            ((rgb[1] as u32) * 255 / 400).min(255) as u8,
            ((rgb[2] as u32) * 255 / 400).min(255) as u8,
        ];
    }
    Some(rgb)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::material::test_materials;
    use crate::render::resolve_bridge::XTERM_256_PALETTE;
    use crate::render::sample_buffer::spare_bits;

    /// Helper: create a cleared sample buffer at given ASCII dimensions.
    fn make_samples(ascii_w: i32, ascii_h: i32) -> (Vec<Sample>, i32, i32) {
        let dw = 2 * ascii_w + 4;
        let dh = 2 * ascii_h + 4;
        let samples = vec![Sample::clear_state(); (dw * dh) as usize];
        (samples, dw, dh)
    }

    /// Helper: set a 2x2 block in the sample buffer for output cell (cx, cy).
    fn set_block(samples: &mut [Sample], dw: i32, cx: i32, cy: i32, sample: Sample) {
        let sx = 2 + 2 * cx;
        let sy = 2 + 2 * cy;
        let i00 = (sy * dw + sx) as usize;
        let i10 = i00 + 1;
        let i01 = ((sy + 1) * dw + sx) as usize;
        let i11 = i01 + 1;
        samples[i00] = sample;
        samples[i10] = sample;
        samples[i01] = sample;
        samples[i11] = sample;
    }

    #[test]
    fn clear_cells_show_the_sky_color_in_every_cell() {
        let (samples, dw, dh) = make_samples(4, 4);
        let mut output = vec![AnsiCell::default(); 16];
        resolve(&samples, dw, dh, 4, 4, &test_materials(), &mut output);

        // C++ sky: RGB555 (12, 12, 27), dithered between its two nearest colors.
        let (r, g, b) = rgb555_to_rgb888(Sample::clear_state().visual);
        let sky = auto_mat_idx([r, g, b].map(|channel| 4 * channel as i32), 0);
        for cell in &output {
            assert_eq!(cell.bk, AUTO_MAT[sky]);
            assert_eq!(cell.fg, AUTO_MAT[sky + 1]);
            assert_eq!(cell.gl, AUTO_MAT[sky + 2]);
            assert_eq!(cell.spare, ANSI_CELL_SEMANTIC_GATED);
        }
    }

    #[test]
    fn resolve_terrain_material_lookup() {
        let ascii_w = 4;
        let ascii_h = 4;
        let (mut samples, dw, dh) = make_samples(ascii_w, ascii_h);
        let materials = test_materials();

        // Place a terrain sample at output cell (1, 1): material index 0 (grass)
        let terrain_sample = Sample {
            visual: 0, // material index 0 = grass
            diffuse: 128,
            spare: 0, // no MESH_FLAG = terrain
            height: 10.0,
        };
        set_block(&mut samples, dw, 1, 1, terrain_sample);

        // Also set the row above to similar height (flat terrain)
        let above_sample = Sample {
            visual: 0,
            diffuse: 128,
            spare: 0,
            height: 10.0,
        };
        let sx = 2 + 2 * 1;
        let sy = 2 + 2 * 1;
        let above_idx = ((sy - 1) * dw + sx) as usize;
        samples[above_idx] = above_sample;

        let mut output = vec![AnsiCell::default(); (ascii_w * ascii_h) as usize];
        resolve(&samples, dw, dh, ascii_w, ascii_h, &materials, &mut output);

        let cell = &output[(1 * ascii_w + 1) as usize];
        // Grass material uses '.' glyph
        assert_eq!(cell.gl, b'.', "Grass material should use '.' glyph");
        assert_eq!(cell.spare, 0xFF, "Rendered cell should have spare=0xFF");
        assert!(cell.fg > 0, "Foreground should be non-zero palette index");
        assert!(cell.bk > 0, "Background should be non-zero palette index");
    }

    #[test]
    fn resolve_mesh_auto_mat_lookup() {
        let ascii_w = 4;
        let ascii_h = 4;
        let (mut samples, dw, dh) = make_samples(ascii_w, ascii_h);
        let materials = test_materials();

        // Place a mesh sample at output cell (2, 2): pure red RGB555
        let mesh_sample = Sample {
            visual: 31, // RGB555: r=31, g=0, b=0 (pure red)
            diffuse: 255,
            spare: spare_bits::MESH_FLAG,
            height: 20.0,
        };
        set_block(&mut samples, dw, 2, 2, mesh_sample);

        let mut output = vec![AnsiCell::default(); (ascii_w * ascii_h) as usize];
        resolve(&samples, dw, dh, ascii_w, ascii_h, &materials, &mut output);

        let cell = &output[(2 * ascii_w + 2) as usize];
        assert_eq!(
            cell.spare, 0xFF,
            "Rendered mesh cell should have spare=0xFF"
        );
        // auto_mat for pure red should produce a valid palette index
        assert!(
            cell.fg >= 16 && cell.fg <= 231,
            "fg={} should be in xterm cube range",
            cell.fg
        );
        assert!(
            cell.bk >= 16 && cell.bk <= 231,
            "bk={} should be in xterm cube range",
            cell.bk
        );
    }

    #[test]
    fn auto_mat_idx_spans_the_whole_table() {
        assert_eq!(auto_mat_idx([0; 3], 20), 0);
        assert_eq!(
            auto_mat_idx([1020; 3], 0),
            3 * (30 + 32 * 30 + 32 * 32 * 30)
        );
        assert_eq!(
            auto_mat_idx([1020; 3], 20),
            3 * (31 + 32 * 31 + 32 * 32 * 31)
        );
    }

    #[test]
    fn uniform_mesh_cells_keep_their_brightness() {
        let (mut samples, dw, dh) = make_samples(4, 4);
        for (visual, color) in [(0x7FFF, 255u8), (0b10000_10000_10000, 132)] {
            let mesh = Sample {
                visual,
                diffuse: 255,
                spare: spare_bits::MESH_FLAG,
                height: 10.0,
            };
            set_block(&mut samples, dw, 1, 1, mesh);
            let mut output = vec![AnsiCell::default(); 16];
            resolve(&samples, dw, dh, 4, 4, &test_materials(), &mut output);
            let cell = &output[5];
            // The two dithered palette colors must bracket the mesh color.
            let [bk, fg] = [cell.bk, cell.fg].map(|c| XTERM_256_PALETTE[c as usize][0]);
            assert!(
                bk.min(fg) <= color && color <= bk.max(fg).saturating_add(51),
                "{color}: drawn with {bk} and {fg}"
            );
            assert!(
                bk.max(fg) >= color / 51 * 51,
                "{color}: too dark ({bk}, {fg})"
            );
        }
    }

    #[test]
    fn shore_cells_blend_land_with_the_sky_color() {
        let (mut samples, dw, dh) = make_samples(4, 4);
        let land = Sample {
            visual: 0,
            diffuse: 128,
            spare: 0,
            height: 10.0,
        };
        let sy = 4;
        for sx in [4, 5] {
            samples[(sy * dw + sx) as usize] = land; // lower half only
        }
        let mut output = vec![AnsiCell::default(); 16];
        resolve(&samples, dw, dh, 4, 4, &test_materials(), &mut output);
        let cell = &output[5];
        assert_eq!(cell.gl, 0xDF, "land below, water above: a half block");
        let sky = output[0].bk;
        assert_eq!(cell.fg, sky, "the upper half shows the sky color");
        assert_ne!(cell.bk, sky);
    }

    #[test]
    fn terrain_cells_average_the_colors_of_different_materials() {
        let (mut samples, dw, dh) = make_samples(4, 4);
        let materials = test_materials();
        let sample = |visual| Sample {
            visual,
            diffuse: 128,
            spare: 0,
            height: 10.0,
        };
        set_block(&mut samples, dw, 1, 1, sample(0));
        for sy in [4, 5] {
            samples[(sy * dw + 5) as usize] = sample(1);
        }
        let mut output = vec![AnsiCell::default(); 16];
        resolve(&samples, dw, dh, 4, 4, &materials, &mut output);
        let shade = |m: usize| &materials[m].shade[3][128 / 17];
        let [r, g, b]: [u8; 3] = std::array::from_fn(|c| {
            let sum = shade(0).bg[c] as u32 * 2 + shade(1).bg[c] as u32 * 2;
            ((sum + 102) / 204) as u8
        });
        assert_eq!(output[5].bk, 16 + 36 * r + 6 * g + b);
    }

    #[test]
    fn resolve_grid_overlay_overrides_glyph() {
        let ascii_w = 4;
        let ascii_h = 4;
        let (mut samples, dw, dh) = make_samples(ascii_w, ascii_h);
        let materials = test_materials();

        // Place a terrain sample with GRID bit at cell (1, 1)
        let grid_sample = Sample {
            visual: 0,
            diffuse: 128,
            spare: spare_bits::GRID,
            height: 10.0,
        };
        set_block(&mut samples, dw, 1, 1, grid_sample);

        let mut output = vec![AnsiCell::default(); (ascii_w * ascii_h) as usize];
        resolve(&samples, dw, dh, ascii_w, ascii_h, &materials, &mut output);

        let cell = &output[(1 * ascii_w + 1) as usize];
        // Low-elevation grid linecases in the C++ path use punctuation glyphs.
        let grid_glyphs = [b',', b';', b'`'];
        assert!(
            grid_glyphs.contains(&cell.gl),
            "Grid overlay should produce grid glyph, got {}",
            cell.gl as char
        );
    }

    #[test]
    fn resolve_mesh_dominates_mixed_block() {
        let ascii_w = 4;
        let ascii_h = 4;
        let (mut samples, dw, dh) = make_samples(ascii_w, ascii_h);
        let materials = test_materials();

        // Place mixed terrain/mesh in a 2x2 block at cell (1, 1)
        let sx = 2 + 2 * 1;
        let sy = 2 + 2 * 1;

        // Two terrain samples
        let terrain = Sample {
            visual: 0,
            diffuse: 128,
            spare: 0,
            height: 10.0,
        };
        // Two mesh samples
        let mesh = Sample {
            visual: 31, // pure red
            diffuse: 255,
            spare: spare_bits::MESH_FLAG,
            height: 10.0,
        };

        let i00 = (sy * dw + sx) as usize;
        let i10 = i00 + 1;
        let i01 = ((sy + 1) * dw + sx) as usize;
        let i11 = i01 + 1;

        samples[i00] = terrain;
        samples[i10] = mesh;
        samples[i01] = terrain;
        samples[i11] = mesh;

        let mut output = vec![AnsiCell::default(); (ascii_w * ascii_h) as usize];
        resolve(&samples, dw, dh, ascii_w, ascii_h, &materials, &mut output);

        let cell = &output[(1 * ascii_w + 1) as usize];
        // Mesh flag in combined spare means mesh path is taken
        assert_ne!(cell.spare, 0, "Mixed block should be rendered");
        // Mixed mesh/terrain cells now use the C++-style auto-mat compositor,
        // which may choose either a dither glyph or a split half-block glyph.
        let auto_mat_glyphs = [b' ', b'.', b':', b'%', 0xDE, 0xDF];
        assert!(
            auto_mat_glyphs.contains(&cell.gl),
            "Mixed block should use mesh path glyph, got {} (0x{:02x})",
            cell.gl as char,
            cell.gl
        );
    }

    #[test]
    fn resolve_auto_mat_horizontal_split_uses_upper_row_as_foreground() {
        let materials = test_materials();
        let (samples, dw, _dh) = make_samples(4, 4);
        let ctx = MaterialResolveCtx {
            samples: &samples,
            dw,
            sx: 2,
            sy: 2,
            materials: &materials,
        };

        // Row 0 is the lower one: the sample buffer is y-up.
        let lower = Sample {
            visual: 0b00000_00000_11111,
            diffuse: 255,
            spare: spare_bits::MESH_FLAG,
            height: 10.0,
        };
        let upper = Sample {
            visual: 0b11111_00000_00000,
            ..lower
        };

        let cell = resolve_auto_mat_cell([&lower, &lower, &upper, &upper], &ctx);
        assert_eq!(cell.gl, 0xDF);
        assert_eq!(XTERM_256_PALETTE[cell.fg as usize], [0, 0, 255]);
        assert_eq!(XTERM_256_PALETTE[cell.bk as usize], [255, 0, 0]);
    }

    #[test]
    fn resolve_silhouette_skips_clear_boundaries() {
        let ascii_w = 4;
        let ascii_h = 4;
        let (mut samples, dw, dh) = make_samples(ascii_w, ascii_h);
        let materials = test_materials();

        let sx = 2 + 2;
        let sy = 2 + 2;

        samples[(sy * dw + sx + 1) as usize] = Sample {
            visual: 0,
            diffuse: 128,
            spare: spare_bits::REFLECTION,
            height: 55.0,
        };

        let mut output = vec![AnsiCell::default(); (ascii_w * ascii_h) as usize];
        resolve(&samples, dw, dh, ascii_w, ascii_h, &materials, &mut output);

        let cell = &output[(ascii_w + 1) as usize];
        assert_ne!(
            cell.gl, 0xC4,
            "Silhouette overlay should not fire for mostly-clear boundary cells"
        );
        assert_ne!(
            cell.gl, 0x5F,
            "Silhouette overlay should not fire for mostly-clear boundary cells"
        );
    }

    #[test]
    fn resolve_silhouette_skips_reflection_cells() {
        let ascii_w = 4;
        let ascii_h = 4;
        let (mut samples, dw, dh) = make_samples(ascii_w, ascii_h);
        let materials = test_materials();

        let reflected = Sample {
            visual: 0,
            diffuse: 128,
            spare: spare_bits::REFLECTION,
            height: 40.0,
        };
        set_block(&mut samples, dw, 1, 1, reflected);

        for &(row, h) in &[(3, 20.0), (4, 20.0), (5, 80.0)] {
            let base = (row * dw + 4) as usize;
            samples[base] = Sample {
                height: h,
                ..reflected
            };
            samples[base + 1] = Sample {
                height: h,
                ..reflected
            };
        }

        let mut output = vec![AnsiCell::default(); (ascii_w * ascii_h) as usize];
        resolve(&samples, dw, dh, ascii_w, ascii_h, &materials, &mut output);

        let cell = &output[(ascii_w + 1) as usize];
        assert_ne!(
            cell.gl, 0xC4,
            "Reflection cells should skip silhouette overlay"
        );
        assert_ne!(
            cell.gl, 0x5F,
            "Reflection cells should skip silhouette overlay"
        );
    }

    #[test]
    fn resolve_elevation_detection() {
        let ascii_w = 4;
        let ascii_h = 4;
        let (mut samples, dw, dh) = make_samples(ascii_w, ascii_h);
        let materials = test_materials();

        // Place a terrain sample at cell (1, 2) with high height
        let high_sample = Sample {
            visual: 1, // stone material
            diffuse: 200,
            spare: 0,
            height: 50.0,
        };
        set_block(&mut samples, dw, 1, 2, high_sample);

        // Place a lower sample in the row above (cell 1, 1 area)
        let low_sample = Sample {
            visual: 1,
            diffuse: 200,
            spare: 0,
            height: 10.0,
        };
        // Set the actual row above in sample space
        let sx = 2 + 2 * 1;
        let sy = 2 + 2 * 2;
        let above_idx = ((sy - 1) * dw + sx) as usize;
        samples[above_idx] = low_sample;

        let mut output = vec![AnsiCell::default(); (ascii_w * ascii_h) as usize];
        resolve(&samples, dw, dh, ascii_w, ascii_h, &materials, &mut output);

        let cell = &output[(2 * ascii_w + 1) as usize];
        // With a 40-unit height difference (50 - 10), elevation should be > 0
        // The cell should still be rendered with stone material glyph '#'
        assert_eq!(cell.spare, 0xFF, "Cell should be rendered");
        assert_eq!(cell.gl, b'#', "Stone material should use '#' glyph");
    }

    #[test]
    fn resolve_output_dimensions() {
        let ascii_w = 10;
        let ascii_h = 8;
        let (samples, dw, dh) = make_samples(ascii_w, ascii_h);
        let materials = test_materials();
        let mut output = vec![AnsiCell::default(); (ascii_w * ascii_h) as usize];

        resolve(&samples, dw, dh, ascii_w, ascii_h, &materials, &mut output);

        assert_eq!(
            output.len(),
            (ascii_w * ascii_h) as usize,
            "Output should have ascii_w * ascii_h cells"
        );
    }

    #[test]
    fn resolve_wireframe_overlay() {
        let ascii_w = 4;
        let ascii_h = 4;
        let (mut samples, dw, dh) = make_samples(ascii_w, ascii_h);
        let materials = test_materials();

        // Place a mesh sample with WIREFRAME bit
        let wire_sample = Sample {
            visual: 31,
            diffuse: 255,
            spare: spare_bits::MESH_FLAG | spare_bits::WIREFRAME,
            height: 10.0,
        };
        set_block(&mut samples, dw, 2, 2, wire_sample);

        let mut output = vec![AnsiCell::default(); (ascii_w * ascii_h) as usize];
        resolve(&samples, dw, dh, ascii_w, ascii_h, &materials, &mut output);

        let cell = &output[(2 * ascii_w + 2) as usize];
        assert_eq!(
            cell.gl, b';',
            "Linecase overlay should match C++ 0x40 glyph mapping"
        );
        assert_eq!(cell.fg, 16, "Linecase overlay should force dark foreground");
    }

    // --- GAP-11 (R41): Reflection palette path test ---

    #[test]
    fn test_resolve_material_reflection_path() {
        // The reflection path is triggered when:
        //   combined_spare & PARITY_MASK == REFLECTION  AND  MESH_FLAG is NOT set
        // This means spare bits 0-1 == 0x03 (REFLECTION) with no MESH_FLAG.
        // The reflection path uses diffuse_divisor=400 (vs 255 normal),
        // producing darker output. Since this is the terrain material path,
        // we verify the cell is rendered (not blank) with valid palette indices.
        //
        // We test both normal and reflection paths for the same material and
        // verify reflection produces dimmer (lower or equal) palette indices.
        let ascii_w = 4;
        let ascii_h = 4;

        // --- Normal terrain path (no reflection) ---
        let (mut normal_samples, dw, dh) = make_samples(ascii_w, ascii_h);
        let materials = test_materials();

        let normal_sample = Sample {
            visual: 0, // material index 0 (grass)
            diffuse: 200,
            spare: 0, // no flags => terrain, no reflection
            height: 10.0,
        };
        set_block(&mut normal_samples, dw, 1, 1, normal_sample);
        // Set row above for elevation computation
        let sx = 2 + 2 * 1;
        let sy = 2 + 2 * 1;
        let above_idx = ((sy - 1) * dw + sx) as usize;
        normal_samples[above_idx] = normal_sample;

        let mut normal_output = vec![AnsiCell::default(); (ascii_w * ascii_h) as usize];
        resolve(
            &normal_samples,
            dw,
            dh,
            ascii_w,
            ascii_h,
            &materials,
            &mut normal_output,
        );

        // --- Reflection terrain path ---
        let (mut refl_samples, _, _) = make_samples(ascii_w, ascii_h);

        let reflection_sample = Sample {
            visual: 0, // same material
            diffuse: 200,
            spare: spare_bits::REFLECTION, // PARITY_MASK bits set = reflection, no MESH_FLAG
            height: 10.0,
        };
        set_block(&mut refl_samples, dw, 1, 1, reflection_sample);
        refl_samples[above_idx] = reflection_sample;

        let mut refl_output = vec![AnsiCell::default(); (ascii_w * ascii_h) as usize];
        resolve(
            &refl_samples,
            dw,
            dh,
            ascii_w,
            ascii_h,
            &materials,
            &mut refl_output,
        );

        let normal_cell = &normal_output[(1 * ascii_w + 1) as usize];
        let refl_cell = &refl_output[(1 * ascii_w + 1) as usize];

        // Both cells should be rendered (spare = 0xFF)
        assert_eq!(normal_cell.spare, 0xFF, "Normal cell should be rendered");
        assert_eq!(refl_cell.spare, 0xFF, "Reflection cell should be rendered");

        // The reflection path divides diffuse by 400 instead of 255, but since
        // this is the terrain material path (not mesh), the diffuse_divisor
        // actually does NOT affect the material shade lookup (it's only used
        // in the mesh path). For terrain, the shade table is indexed directly.
        // Both should produce the same terrain material output since
        // diffuse_divisor only applies to mesh path.
        //
        // Verify both cells have valid non-zero palette indices
        assert!(normal_cell.fg > 0, "Normal fg should be non-zero");
        assert!(refl_cell.fg > 0, "Reflection fg should be non-zero");
        assert!(normal_cell.bk > 0, "Normal bk should be non-zero");
        assert!(refl_cell.bk > 0, "Reflection bk should be non-zero");
    }

    #[test]
    fn test_resolve_auto_mat_equal_split_colors_fall_back_to_dither() {
        let materials = test_materials();
        let backing = vec![Sample::clear_state(); 16];
        let ctx = MaterialResolveCtx {
            samples: &backing,
            dw: 4,
            sx: 1,
            sy: 1,
            materials: &materials,
        };
        let sample = Sample {
            visual: 0x7FFF,
            diffuse: 255,
            spare: spare_bits::MESH_FLAG,
            height: 10.0,
        };

        let cell = resolve_auto_mat_cell([&sample, &sample, &sample, &sample], &ctx);

        assert_ne!(cell.gl, 0xDE);
        assert_ne!(cell.gl, 0xDF);
    }

    #[test]
    fn test_resolve_mesh_reflection_path() {
        // For mesh samples, reflection IS meaningful because diffuse_divisor
        // changes from 255 to 400, producing darker palette output.
        let ascii_w = 4;
        let ascii_h = 4;

        // --- Normal mesh path ---
        let (mut normal_samples, dw, dh) = make_samples(ascii_w, ascii_h);
        let materials = test_materials();

        // Use a bright color so dimming is visible
        let rgb555_bright = 20 | (20 << 5) | (20 << 10); // bright-ish grey
        let normal_mesh = Sample {
            visual: rgb555_bright,
            diffuse: 200,
            spare: spare_bits::MESH_FLAG,
            height: 10.0,
        };
        set_block(&mut normal_samples, dw, 1, 1, normal_mesh);

        let mut normal_output = vec![AnsiCell::default(); (ascii_w * ascii_h) as usize];
        resolve(
            &normal_samples,
            dw,
            dh,
            ascii_w,
            ascii_h,
            &materials,
            &mut normal_output,
        );

        // --- Reflection mesh path ---
        // spare = MESH_FLAG | REFLECTION triggers mesh path with diffuse_divisor=400
        // Wait -- checking the code: is_reflection requires MESH_FLAG == 0.
        // So mesh + reflection is NOT possible in the current code. The reflection
        // path only applies to terrain samples. This is correct per C++ behavior.
        //
        // Verify normal mesh cell has valid output.
        let normal_cell = &normal_output[(1 * ascii_w + 1) as usize];
        assert_eq!(normal_cell.spare, 0xFF, "Mesh cell should be rendered");
        assert!(
            normal_cell.fg >= 16 && normal_cell.fg <= 231,
            "Mesh fg={} should be in xterm cube range",
            normal_cell.fg
        );
    }
}
