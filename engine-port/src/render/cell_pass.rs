//! Turns the samples into the cells of the output grid: resolves them to palette cells, moves the
//! water and picks the final glyphs and colors.
//!
//! Bands of rows go through all steps on their own, so the result does not depend on the threads.

use std::time::Duration;

use bevy::platform::time::Instant;

use crate::output::ascii_cell_grid::AsciiCellGrid;
use crate::render::debug_cells::{RenderDebugCell, RenderDebugGrid, debug_flags};
use crate::render::material::Material;
use crate::render::parallel::{band_rows, par_each};
use crate::render::quantize::rgb2pal;
use crate::render::resolve::resolve_rows;
use crate::render::resolve_bridge::XTERM_256_PALETTE;
use crate::render::sample_buffer::{Sample, SampleBuffer, spare_bits};
use crate::render::shape_vector::{
    LightnessRows, LightnessTable, ShapeVectorAnalyzer, ShapeVectorConfig, ShapeVectorDecision,
    ShapeVectorFrameStats, ShapeVectorMode, ShapeVectorSkipReason, optimize_glyph_colors,
};
use crate::render::simd::vectorized;
use crate::render::spherical::flip_glyphs;
use crate::render::types::AnsiCell;
use crate::render::water::Ripples;

/// What the cells are made from.
pub struct CellPass<'a> {
    pub samples: &'a SampleBuffer,
    pub materials: &'a [Material],
    /// Water surface height, or -inf without water.
    pub water: f32,
    /// Whether the samples show a sphere, on which some of the world is upside down.
    pub is_sphere: bool,
    pub ripples: Option<Ripples>,
    pub config: &'a ShapeVectorConfig,
    /// Without it, cells keep the glyphs of their materials.
    pub analyzer: Option<ShapeVectorAnalyzer<'a>>,
    /// Of `materials`, if there is an analyzer.
    pub lightness: &'a LightnessTable,
}

/// How long the parts of the pass took. What bands do side by side counts by its share.
#[derive(Default)]
pub struct CellTiming {
    pub resolve: Duration,
    pub ripple: Duration,
    pub matching: Duration,
    pub output: Duration,
}

/// Memory that the next frame uses again.
#[derive(Default)]
pub struct BandMemory {
    lightness: LightnessRows,
    decisions: Vec<ShapeVectorDecision>,
}

/// Rows of cells that one thread draws.
struct Band<'a> {
    first_row: usize,
    cells: &'a mut [AnsiCell],
    glyphs: &'a mut [u16],
    fg_colors: &'a mut [[u8; 4]],
    bg_colors: &'a mut [[u8; 4]],
    debug: Option<&'a mut [RenderDebugCell]>,
    memory: &'a mut BandMemory,
    stats: ShapeVectorFrameStats,
    timing: CellTiming,
}

/// Fill `cells`, `grid` and `debug`, which all have the size of `grid`.
pub fn draw(
    pass: &CellPass,
    cells: &mut [AnsiCell],
    grid: &mut AsciiCellGrid,
    debug: Option<&mut RenderDebugGrid>,
    memory: &mut Vec<BandMemory>,
) -> (ShapeVectorFrameStats, CellTiming) {
    let start = Instant::now();
    let rows = band_rows(grid.height as usize, 4);
    let size = rows * grid.width as usize;
    let count = cells.len().div_ceil(size);
    if memory.len() < count {
        memory.resize_with(count, BandMemory::default);
    }
    let mut debug = debug.map(|debug| debug.cells.chunks_mut(size));
    let grid = cells
        .chunks_mut(size)
        .zip(grid.char_indices.chunks_mut(size))
        .zip(grid.fg_colors.chunks_mut(size))
        .zip(grid.bg_colors.chunks_mut(size));
    let mut bands: Vec<Band> = grid
        .zip(memory)
        .enumerate()
        .map(
            |(i, ((((cells, glyphs), fg_colors), bg_colors), memory))| Band {
                first_row: i * rows,
                cells,
                glyphs,
                fg_colors,
                bg_colors,
                debug: debug.as_mut().and_then(Iterator::next),
                memory,
                stats: ShapeVectorFrameStats::default(),
                timing: CellTiming::default(),
            },
        )
        .collect();
    par_each(&mut bands, |band| draw_band(pass, band));

    let mut stats = ShapeVectorFrameStats::default();
    stats.begin_frame(bands.iter().map(|band| band.cells.len()).sum());
    for band in &bands {
        stats.add(&band.stats);
    }
    let sum = |part: fn(&CellTiming) -> Duration| {
        bands
            .iter()
            .map(|band| part(&band.timing))
            .sum::<Duration>()
    };
    let all = sum(|t| t.resolve + t.ripple + t.matching + t.output);
    let wall = start.elapsed();
    let share = |part| wall.mul_f64(sum(part).as_secs_f64() / all.as_secs_f64().max(1e-9));
    let timing = CellTiming {
        resolve: share(|t| t.resolve),
        ripple: share(|t| t.ripple),
        matching: share(|t| t.matching),
        output: share(|t| t.output),
    };
    (stats, timing)
}

vectorized! {
    fn draw_band(pass: &CellPass<'_>, band: &mut Band<'_>) {
        let mut start = Instant::now();
        let mut lap = |time: &mut Duration| {
            let now = Instant::now();
            *time += now - start;
            start = now;
        };
        let samples = pass.samples;
        let width = (samples.width as usize - 4) / 2;
        let rows = band.first_row..band.first_row + band.cells.len() / width;
        resolve_rows(
            &samples.samples,
            samples.width as i32,
            samples.height as i32,
            width as i32,
            band.first_row as i32,
            pass.materials,
            band.cells,
            band.debug.as_deref_mut(),
            pass.water,
        );
        if pass.is_sphere {
            flip_glyphs(band.cells, width, band.first_row, samples);
        }
        lap(&mut band.timing.resolve);
        // Moves palette colors, so it comes before their conversion.
        if let Some(ripples) = &pass.ripples {
            ripples.apply(samples, band.first_row, band.cells, band.debug.as_deref_mut());
        }
        lap(&mut band.timing.ripple);

        let BandMemory { lightness, decisions } = &mut *band.memory;
        if let Some(analyzer) = &pass.analyzer {
            analyzer.load(pass.lightness, rows.clone(), lightness);
        }
        let is_gated = |cell: &AnsiCell| {
            pass.config.mode == ShapeVectorMode::Combined
                && is_shape_vector_semantic_gate_cell(cell)
        };
        for (row, cell_y) in rows.enumerate() {
            let cells = &band.cells[row * width..][..width];
            decisions.clear();
            decisions.resize(width, ShapeVectorDecision::resolve_fallback());
            if let Some(analyzer) = &pass.analyzer {
                analyzer.analyze_row(lightness, cell_y, decisions, |x| is_gated(&cells[x]));
            }
            lap(&mut band.timing.matching);

            let glyphs = &mut band.glyphs[row * width..][..width];
            let fg_colors = &mut band.fg_colors[row * width..][..width];
            let bg_colors = &mut band.bg_colors[row * width..][..width];
            for (cell_x, (cell, decision)) in cells.iter().zip(decisions.iter()).enumerate() {
                let resolve_fg = XTERM_256_PALETTE[cell.fg as usize];
                let resolve_bg = XTERM_256_PALETTE[cell.bk as usize];
                let (glyph, preserved_resolve, semantic_gate) = choose_final_glyph(
                    samples,
                    pass.materials,
                    cell_x,
                    cell_y,
                    decision,
                    cell.gl,
                    resolve_fg,
                    resolve_bg,
                    pass.config,
                    is_gated(cell),
                );
                let (fg, bg) = choose_final_colors(
                    samples,
                    pass.materials,
                    cell_x,
                    cell_y,
                    decision,
                    cell.gl,
                    glyph,
                    resolve_fg,
                    resolve_bg,
                    preserved_resolve,
                    semantic_gate,
                );
                band.stats.semantic_gate_cells += semantic_gate as u32;
                band.stats.note_selection(*decision, cell.gl, glyph, fg, bg);
                if let Some(debug) = &mut band.debug {
                    let debug = &mut debug[row * width + cell_x];
                    debug.flags |= selection_flags(
                        decision,
                        cell.gl,
                        glyph,
                        [fg, bg],
                        preserved_resolve,
                        semantic_gate,
                    );
                    debug.shape_distance = decision.distance.unwrap_or(0.0);
                    debug.resolve_glyph = cell.gl as u16;
                    debug.final_glyph = glyph as u16;
                }
                glyphs[cell_x] = glyph as u16;
                fg_colors[cell_x] = [fg[0], fg[1], fg[2], 255];
                bg_colors[cell_x] = [bg[0], bg[1], bg[2], 255];
            }
            lap(&mut band.timing.output);
        }
    }
}

/// How the glyph of a cell was found, as `debug_flags`.
fn selection_flags(
    decision: &ShapeVectorDecision,
    resolve_glyph: u8,
    glyph: u8,
    [fg, bg]: [[u8; 3]; 2],
    preserved_resolve: bool,
    semantic_gate: bool,
) -> u32 {
    let mut flags = match decision.skip_reason {
        Some(ShapeVectorSkipReason::Clear) => debug_flags::SHAPE_SKIP_CLEAR,
        Some(ShapeVectorSkipReason::Underwater) => debug_flags::SHAPE_SKIP_UNDERWATER,
        Some(ShapeVectorSkipReason::DistanceThreshold) => debug_flags::SHAPE_SKIP_THRESHOLD,
        None => 0,
    };
    if glyph != resolve_glyph {
        flags |= debug_flags::SHAPE_VECTOR_OVERRIDE;
    }
    if preserved_resolve {
        flags |= debug_flags::SHAPE_PRESERVED_RESOLVE;
    }
    if semantic_gate {
        flags |= debug_flags::SHAPE_GATED_SEMANTIC;
    }
    if decision.glyph.is_none() {
        flags |= if glyph == b' ' {
            debug_flags::SHAPE_FALLBACK_SPACE
        } else {
            debug_flags::SHAPE_FALLBACK_STRUCTURAL
        };
    }
    if glyph == b' ' && (bg != [0, 0, 0] || fg != bg) {
        flags |= debug_flags::SHAPE_COLORED_SPACE;
    }
    flags
}

#[inline(always)]
fn palette_contrast(fg_rgb: [u8; 3], bg_rgb: [u8; 3]) -> u16 {
    u16::from(fg_rgb[0].abs_diff(bg_rgb[0]))
        + u16::from(fg_rgb[1].abs_diff(bg_rgb[1]))
        + u16::from(fg_rgb[2].abs_diff(bg_rgb[2]))
}

#[inline(always)]
fn choose_structural_fallback_glyph(
    decision: &ShapeVectorDecision,
    resolve_glyph: u8,
    fg_rgb: [u8; 3],
    bg_rgb: [u8; 3],
    config: &ShapeVectorConfig,
) -> Option<u8> {
    if !config.enable_structural_fallback || resolve_glyph != b' ' {
        return None;
    }
    if decision.skip_reason != Some(ShapeVectorSkipReason::DistanceThreshold) {
        return None;
    }
    let distance = decision.distance?;
    if distance > config.structural_fallback_distance_threshold {
        return None;
    }
    if palette_contrast(fg_rgb, bg_rgb) < config.structural_fallback_contrast_threshold {
        return None;
    }
    decision.candidate_glyph
}

#[inline(always)]
fn choose_material_structural_fallback(
    sample_buffer: &SampleBuffer,
    materials: &[Material],
    cell_x: usize,
    cell_y: usize,
) -> Option<u8> {
    let sx = (2 + 2 * cell_x) as u32;
    let sy = (2 + 2 * cell_y) as u32;
    let samples = [
        sample_buffer.sample_at(sx, sy),
        sample_buffer.sample_at(sx + 1, sy),
        sample_buffer.sample_at(sx, sy + 1),
        sample_buffer.sample_at(sx + 1, sy + 1),
    ];

    let mut dominant: Option<&Sample> = None;
    for sample in samples {
        if sample.height == Sample::CLEAR_HEIGHT {
            return None;
        }
        if sample.spare & spare_bits::MESH_FLAG != 0 {
            return None;
        }
        match dominant {
            Some(prev) if prev.height >= sample.height => {}
            _ => dominant = Some(sample),
        }
    }

    let sample = dominant?;
    let mat_idx = (sample.visual & 0x00FF) as usize;
    let elevation = structural_fallback_elevation(sample_buffer, sx, sy);
    let glyph = materials.get(mat_idx)?.lookup(elevation, sample.diffuse).gl;
    (glyph != b' ').then_some(glyph)
}

#[inline(always)]
fn structural_fallback_elevation(sample_buffer: &SampleBuffer, sx: u32, sy: u32) -> u8 {
    let bit15 = |x: u32, y: u32| -> i32 {
        let sample = sample_buffer.sample_at(x, y);
        ((sample.visual >> 15) & 1) as i32
    };

    let e_lo = bit15(sx, sy - 1) + bit15(sx + 1, sy - 1);
    let e_hi = bit15(sx, sy + 1) + bit15(sx + 1, sy + 1);

    if e_lo <= 1 {
        if e_hi <= 1 { 3 } else { 2 }
    } else if e_hi <= 1 {
        0
    } else {
        1
    }
}

#[inline(always)]
fn should_preserve_resolve_glyph(
    decision: &ShapeVectorDecision,
    resolve_glyph: u8,
    fg_rgb: [u8; 3],
    bg_rgb: [u8; 3],
    config: &ShapeVectorConfig,
) -> bool {
    if !config.enable_structural_fallback || resolve_glyph == b' ' {
        return false;
    }
    if decision.skip_reason.is_some() {
        return false;
    }
    let contrast = palette_contrast(fg_rgb, bg_rgb);
    if contrast < config.structural_fallback_contrast_threshold {
        return false;
    }

    if decision.glyph == Some(b' ') {
        return true;
    }

    if let (Some(glyph), Some(distance)) = (decision.glyph, decision.distance)
        && glyph != resolve_glyph
        && distance > config.distance_threshold * 0.5
    {
        return true;
    }

    false
}

#[inline(always)]
fn is_shape_vector_semantic_gate_cell(resolve_cell: &AnsiCell) -> bool {
    resolve_cell.spare == 0xFE
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn choose_final_glyph(
    sample_buffer: &SampleBuffer,
    materials: &[Material],
    cell_x: usize,
    cell_y: usize,
    decision: &ShapeVectorDecision,
    resolve_glyph: u8,
    fg_rgb: [u8; 3],
    bg_rgb: [u8; 3],
    config: &ShapeVectorConfig,
    semantic_gate: bool,
) -> (u8, bool, bool) {
    if config.mode == ShapeVectorMode::OriginalOnly {
        return (resolve_glyph, false, true);
    }

    if config.mode == ShapeVectorMode::HarriPriority {
        return (decision.glyph.unwrap_or(resolve_glyph), false, false);
    }

    if semantic_gate {
        return (resolve_glyph, false, true);
    }

    if should_preserve_resolve_glyph(decision, resolve_glyph, fg_rgb, bg_rgb, config) {
        return (resolve_glyph, true, false);
    }

    let glyph = choose_structural_fallback_glyph(decision, resolve_glyph, fg_rgb, bg_rgb, config)
        .or_else(|| {
            if decision.skip_reason == Some(ShapeVectorSkipReason::DistanceThreshold)
                && resolve_glyph == b' '
                && palette_contrast(fg_rgb, bg_rgb) >= config.structural_fallback_contrast_threshold
            {
                choose_material_structural_fallback(sample_buffer, materials, cell_x, cell_y)
            } else {
                None
            }
        })
        .unwrap_or_else(|| decision.glyph.unwrap_or(resolve_glyph));
    (glyph, false, false)
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn choose_final_colors(
    sample_buffer: &SampleBuffer,
    materials: &[Material],
    cell_x: usize,
    cell_y: usize,
    decision: &ShapeVectorDecision,
    resolve_glyph: u8,
    final_glyph: u8,
    resolve_fg_rgb: [u8; 3],
    resolve_bg_rgb: [u8; 3],
    preserved_resolve: bool,
    semantic_gate: bool,
) -> ([u8; 3], [u8; 3]) {
    if preserved_resolve || semantic_gate {
        return (resolve_fg_rgb, resolve_bg_rgb);
    }

    let Some(selected_glyph) = decision.glyph else {
        return (resolve_fg_rgb, resolve_bg_rgb);
    };
    if selected_glyph != final_glyph || final_glyph == resolve_glyph {
        return (resolve_fg_rgb, resolve_bg_rgb);
    }

    let Some((opt_fg, opt_bg)) =
        optimize_glyph_colors(sample_buffer, materials, cell_x, cell_y, final_glyph)
    else {
        return (resolve_fg_rgb, resolve_bg_rgb);
    };

    let fg_pal = rgb2pal(opt_fg);
    let bg_pal = rgb2pal(opt_bg);
    if fg_pal == bg_pal {
        return (resolve_fg_rgb, resolve_bg_rgb);
    }

    (
        XTERM_256_PALETTE[fg_pal as usize],
        XTERM_256_PALETTE[bg_pal as usize],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_choose_final_glyph_preserves_structural_resolve_when_match_is_space() {
        let config = ShapeVectorConfig::default();
        let decision = ShapeVectorDecision {
            glyph: Some(b' '),
            candidate_glyph: Some(b' '),
            distance: Some(0.0008),
            skip_reason: None,
        };

        let (glyph, preserved, gated) = choose_final_glyph(
            &SampleBuffer::new(1, 1),
            &[],
            0,
            0,
            &decision,
            b',',
            [255, 255, 153],
            [0, 102, 0],
            &config,
            false,
        );

        assert_eq!(glyph, b',');
        assert!(preserved);
        assert!(!gated);
    }

    #[test]
    fn test_choose_final_glyph_uses_candidate_for_threshold_space_fallback() {
        let config = ShapeVectorConfig::default();
        let decision = ShapeVectorDecision {
            glyph: None,
            candidate_glyph: Some(b'#'),
            distance: Some(0.12),
            skip_reason: Some(ShapeVectorSkipReason::DistanceThreshold),
        };

        let (glyph, preserved, gated) = choose_final_glyph(
            &SampleBuffer::new(1, 1),
            &[],
            0,
            0,
            &decision,
            b' ',
            [255, 255, 255],
            [0, 0, 0],
            &config,
            false,
        );

        assert_eq!(glyph, b'#');
        assert!(!preserved);
        assert!(!gated);
    }

    #[test]
    fn test_choose_material_structural_fallback_uses_dominant_material_glyph() {
        let mut buf = SampleBuffer::new(1, 1);
        for &(x, y) in &[(2u32, 2u32), (3, 2), (2, 3), (3, 3)] {
            let sample = buf.sample_at_mut(x, y);
            sample.height = 10.0;
            sample.visual = 1;
            sample.diffuse = 128;
            sample.spare = 0;
        }

        let mut mats = vec![crate::render::material::Material::default(); 2];
        mats[1].shade[3][7].gl = b',';

        assert_eq!(
            choose_material_structural_fallback(&buf, &mats, 0, 0),
            Some(b',')
        );
    }

    #[test]
    fn test_choose_material_structural_fallback_uses_computed_elevation() {
        let mut buf = SampleBuffer::new(1, 1);
        for &(x, y) in &[(2u32, 2u32), (3, 2), (2, 3), (3, 3)] {
            let sample = buf.sample_at_mut(x, y);
            sample.height = 10.0;
            sample.visual = 1;
            sample.diffuse = 128;
            sample.spare = 0;
        }
        // Above row bit15 clear, bottom row bit15 set -> elevation 2.
        buf.sample_at_mut(2, 3).visual = 0x8001;
        buf.sample_at_mut(3, 3).visual = 0x8001;

        let mut mats = vec![crate::render::material::Material::default(); 2];
        mats[1].shade[3][7].gl = b',';
        mats[1].shade[2][7].gl = b'^';

        assert_eq!(
            choose_material_structural_fallback(&buf, &mats, 0, 0),
            Some(b'^')
        );
    }

    #[test]
    fn test_choose_final_glyph_preserves_resolve_for_low_confidence_structural_swap() {
        let config = ShapeVectorConfig::default();
        let decision = ShapeVectorDecision {
            glyph: Some(b'/'),
            candidate_glyph: Some(b'/'),
            distance: Some(0.06),
            skip_reason: None,
        };

        let (glyph, preserved, gated) = choose_final_glyph(
            &SampleBuffer::new(1, 1),
            &[],
            0,
            0,
            &decision,
            b',',
            [255, 255, 153],
            [0, 102, 0],
            &config,
            false,
        );

        assert_eq!(glyph, b',');
        assert!(preserved);
        assert!(!gated);
    }

    #[test]
    fn test_choose_final_glyph_gates_silhouette_cells() {
        let config = ShapeVectorConfig::default();
        let decision = ShapeVectorDecision {
            glyph: Some(b'/'),
            candidate_glyph: Some(b'/'),
            distance: Some(0.001),
            skip_reason: None,
        };
        let (glyph, preserved, gated) = choose_final_glyph(
            &SampleBuffer::new(1, 1),
            &[],
            0,
            0,
            &decision,
            b'-',
            [255, 255, 255],
            [0, 0, 0],
            &config,
            true,
        );

        assert_eq!(glyph, b'-');
        assert!(!preserved);
        assert!(gated);
    }

    #[test]
    fn test_choose_final_glyph_gates_mixed_auto_mat_reflection_cells() {
        let config = ShapeVectorConfig::default();
        let decision = ShapeVectorDecision {
            glyph: Some(b'%'),
            candidate_glyph: Some(b'%'),
            distance: Some(0.001),
            skip_reason: None,
        };
        let (glyph, preserved, gated) = choose_final_glyph(
            &SampleBuffer::new(1, 1),
            &[],
            0,
            0,
            &decision,
            0xDE,
            [255, 255, 255],
            [0, 0, 0],
            &config,
            true,
        );

        assert_eq!(glyph, 0xDE);
        assert!(!preserved);
        assert!(gated);
    }

    #[test]
    fn test_choose_final_glyph_harri_priority_bypasses_semantic_gate() {
        let config = ShapeVectorConfig {
            mode: ShapeVectorMode::HarriPriority,
            ..Default::default()
        };
        let decision = ShapeVectorDecision {
            glyph: Some(b'/'),
            candidate_glyph: Some(b'/'),
            distance: Some(0.001),
            skip_reason: None,
        };
        let (glyph, preserved, gated) = choose_final_glyph(
            &SampleBuffer::new(1, 1),
            &[],
            0,
            0,
            &decision,
            b'-',
            [255, 255, 255],
            [0, 0, 0],
            &config,
            true,
        );

        assert_eq!(glyph, b'/');
        assert!(!preserved);
        assert!(!gated);
    }
}
