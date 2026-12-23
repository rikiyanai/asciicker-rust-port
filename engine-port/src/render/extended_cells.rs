//! The cells that show a glyph outside of code page 437, for outputs that can draw it.
//!
//! The renderer itself draws them with a similar glyph of the code page. Port of the
//! C++ glyph sidecar (`NativeRenderGlyphSidecarWrite`).

use bevy::prelude::*;

use super::material::Material;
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
        self.0.extend((0..grid.cells_count()).filter_map(|index| {
            let cell = [(index % width) as i32, (index / width) as i32];
            let glyph = extended_cell(&samples.samples, samples.width as i32, cell, materials)?;
            glyph.cp437()?;
            Some(ExtendedCell {
                index,
                id: glyph.id,
                drawn: drawn(grid, index),
            })
        }));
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
