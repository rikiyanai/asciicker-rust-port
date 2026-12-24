//! The cells that show a glyph outside of code page 437, for outputs that can draw it.
//!
//! The renderer itself draws them with a similar glyph of the code page. Port of the
//! C++ glyph sidecar (`NativeRenderGlyphSidecarWrite`).

use bevy::prelude::*;

use super::material::Material;
use super::parallel::{band_rows, par_each};
use super::resolve::extended_cell;
use super::sample_buffer::SampleBuffer;
use crate::output::ascii_cell_grid::AsciiCellGrid;

struct ExtendedCell {
    index: usize,
    id: u32,
    /// What the grid shows instead of the glyph.
    drawn: (u16, [u8; 4], [u8; 4]),
}

/// Filled by `render_pipeline_system` before it draws sprites.
#[derive(Resource, Default)]
pub struct ExtendedCells(Vec<ExtendedCell>);

impl ExtendedCells {
    pub fn collect(
        &mut self,
        samples: &SampleBuffer,
        materials: &[Material],
        grid: &AsciiCellGrid,
    ) {
        self.0.clear();
        if materials.iter().all(|material| material.extended.is_none()) {
            return;
        }
        let width = grid.width as usize;
        let find = |index| {
            let cell = [(index % width) as i32, (index / width) as i32];
            let glyph = extended_cell(&samples.samples, samples.width as i32, cell, materials)?;
            glyph.cp437()?;
            Some(ExtendedCell {
                index,
                id: glyph.id,
                drawn: drawn(grid, index),
            })
        };
        let rows = band_rows(grid.height as usize, 4);
        let bands = (0..grid.cells_count()).step_by(rows * width);
        let mut bands: Vec<_> = bands.map(|first| (first, Vec::new())).collect();
        par_each(&mut bands, |(first, found)| {
            let end = (*first + rows * width).min(grid.cells_count());
            found.extend((*first..end).filter_map(find));
        });
        self.0
            .extend(bands.into_iter().flat_map(|(_, found)| found));
    }

    /// Places in the grid and ids of the glyphs that nothing was drawn over.
    pub fn visible<'a>(&'a self, grid: &'a AsciiCellGrid) -> impl Iterator<Item = (usize, u32)> {
        let cells = self.0.iter();
        cells
            .filter(|cell| cell.index < grid.cells_count() && drawn(grid, cell.index) == cell.drawn)
            .map(|cell| (cell.index, cell.id))
    }
}

fn drawn(grid: &AsciiCellGrid, index: usize) -> (u16, [u8; 4], [u8; 4]) {
    (
        grid.char_indices[index],
        grid.fg_colors[index],
        grid.bg_colors[index],
    )
}
