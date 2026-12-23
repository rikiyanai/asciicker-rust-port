//! The glyphs of a font as one picture, for the window and for captures.

use std::path::Path;

use asciicker_editor::canvas::Cell;
use asciicker_editor::fonts::{Font, SIDE};
use asciicker_editor::glyphs;
use asciicker_engine::output::ascii_cell_grid::AsciiCellGrid;
use asciicker_engine::output::glyph_atlas::{self, with_extended_glyphs};
use image::{Rgb, RgbImage};

/// Rows of 16 glyphs: code page 437, then those outside of it.
pub struct Sheet {
    /// Width and height of a glyph in pixels.
    pub glyph: [usize; 2],
    /// RGBA, by rows.
    pub pixels: Vec<u8>,
    /// Whether the glyphs outside of the code page are there.
    is_extended: bool,
}

impl Sheet {
    /// `assets` is the folder with the atlas of the glyphs outside of the code page, which are
    /// square. Without it and in other fonts similar glyphs are shown.
    pub fn new(font: &Font, assets: &Path) -> Self {
        let pixels = font.pixels.iter();
        let mut pixels: Vec<u8> = pixels.flat_map(|&v| [v, v, v, 255]).collect();
        let [width, height] = font.glyph;
        let atlas = image::open(assets.join(glyph_atlas::ATLAS)).ok();
        let atlas = atlas.filter(|_| width == height);
        let is_extended = atlas.is_some();
        if let Some(atlas) = atlas {
            pixels = with_extended_glyphs(&pixels, width, atlas.to_rgba8().as_raw());
        }
        Self {
            glyph: font.glyph,
            pixels,
            is_extended,
        }
    }

    pub fn size(&self) -> [u32; 2] {
        let width = SIDE * self.glyph[0];
        [width, self.pixels.len() / (4 * width)].map(|v| v as u32)
    }

    /// The place of a glyph in the sheet.
    fn number(&self, glyph: u32) -> u16 {
        match u8::try_from(glyph) {
            Ok(glyph) => glyph.into(),
            Err(_) => {
                let place = glyph_atlas::place(glyph).filter(|_| self.is_extended);
                place.map_or_else(|| glyphs::fallback(glyph).into(), |place| 256 + place)
            }
        }
    }

    /// The cells for the renderer of the window, which has the lowest row first.
    pub fn grid(&self, cells: &[Cell], [w, h]: [i32; 2]) -> AsciiCellGrid {
        let mut grid = AsciiCellGrid::new(w as u32, h as u32);
        for (row, cells) in cells.chunks_exact(w as usize).enumerate() {
            for (x, cell) in cells.iter().enumerate() {
                let rgba = |[r, g, b]: [u8; 3]| [r, g, b, 255];
                let y = h as u32 - 1 - row as u32;
                let glyph = self.number(cell.glyph);
                let bg = cell.bg.unwrap_or_default();
                grid.set_cell(x as u32, y, glyph, rgba(cell.fg), rgba(bg));
            }
        }
        grid
    }

    /// The cells as the window shows them.
    pub fn image(&self, cells: &[Cell], columns: i32) -> RgbImage {
        let columns = columns as usize;
        let rows = cells.len() / columns;
        let [glyph_w, glyph_h] = self.glyph;
        let size = [columns * glyph_w, rows * glyph_h].map(|v| v as u32);
        RgbImage::from_fn(size[0], size[1], |x, y| {
            let [x, y] = [x, y].map(|v| v as usize);
            let cell = &cells[y / glyph_h * columns + x / glyph_w];
            let glyph = usize::from(self.number(cell.glyph));
            let row = glyph / SIDE * glyph_h + y % glyph_h;
            let column = glyph % SIDE * glyph_w + x % glyph_w;
            let covered = u32::from(self.pixels[4 * (row * SIDE * glyph_w + column)]);
            let bg = cell.bg.unwrap_or_default();
            Rgb([0, 1, 2].map(|i| {
                let [fg, bg] = [cell.fg[i], bg[i]].map(u32::from);
                ((fg * covered + bg * (255 - covered) + 127) / 255) as u8
            }))
        })
    }
}
