//! Draws the glyphs outside of code page 437 with their real shapes in the window.
//!
//! The shader takes its glyphs from the picture of a font with 16 glyphs in a row.
//! [`with_extended_glyphs`] adds the atlas of the extended glyphs below, and
//! [`char_data`] numbers them after those of the code page. Port of the extended path of
//! the shader in C++ `terminal_gl_present.cpp`.

use bevy::prelude::*;

use super::ascii_cell_grid::AsciiCellGrid;
use crate::render::extended_cells::ExtendedCells;

/// Relative to `assets`.
pub const ATLAS: &str = "glyphs/atlases/material.additive.v1.page16.png";

const COLUMNS: usize = 16;
const ATLAS_CELL_PX: usize = 16;
/// The place of a glyph in the atlas, as in `material.additive.v1.lut_rgba8.json` of the
/// C++ runtime. C++ marks other glyphs as an error; here their cells keep the similar glyph
/// of the code page.
pub fn place(id: u32) -> Option<u16> {
    let place = match id {
        512..=671 => id - 512,
        1876..=1879 => id - 1876 + 160,
        _ => return None,
    };
    Some(place as u16)
}

/// RGBA rows of the font with the atlas below, scaled to the size of the font's cells.
/// How much of a pixel a glyph covers is in the red channel, as in the fonts.
pub fn with_extended_glyphs(font: &[u8], cell_px: usize, atlas: &[u8]) -> Vec<u8> {
    let width = COLUMNS * cell_px;
    let mut pixels = font[..4 * width * width].to_vec();
    let atlas_width = COLUMNS * ATLAS_CELL_PX;
    let glyph_rows = atlas.len() / (4 * atlas_width * ATLAS_CELL_PX);
    let nearest = |pixel: usize| (2 * pixel + 1) * ATLAS_CELL_PX / (2 * cell_px);
    for y in 0..glyph_rows * cell_px {
        for x in 0..width {
            let at = 4 * (nearest(y) * atlas_width + nearest(x));
            let alpha = atlas[at + 3];
            pixels.extend([alpha, alpha, alpha, 255]);
        }
    }
    pixels
}

/// For every cell the number of its glyph in the picture: low byte, high byte, 0, 255.
pub fn char_data(grid: &AsciiCellGrid, extended: &ExtendedCells) -> Vec<u8> {
    let mut data = Vec::new();
    append_chars(&mut data, grid, extended);
    data
}

pub(super) fn append_chars(out: &mut Vec<u8>, grid: &AsciiCellGrid, extended: &ExtendedCells) {
    let glyph = |glyph: u16| {
        let [low, high] = glyph.to_le_bytes();
        [low, high, 0, 255]
    };
    let start = out.len();
    out.resize(start + 4 * grid.char_indices.len(), 0);
    let data = &mut out[start..];
    for (texel, &index) in data.as_chunks_mut().0.iter_mut().zip(&grid.char_indices) {
        *texel = glyph(index);
    }
    for (index, id) in extended.visible(grid) {
        if let Some(place) = place(id) {
            data[4 * index..4 * index + 4].copy_from_slice(&glyph(256 + place));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asset_loader::glyph_profile::ExtendedGlyph;
    use crate::render::material::Material;
    use crate::render::sample_buffer::SampleBuffer;
    use crate::window::FONT_SIZES;

    #[test]
    fn the_atlas_follows_the_font() {
        let atlas = std::fs::read(crate::files::base_path().join("assets").join(ATLAS));
        let atlas = Image::from_buffer(
            &atlas.expect("atlas"),
            bevy::image::ImageType::Extension("png"),
            default(),
            false,
            default(),
            default(),
        );
        let atlas = atlas.expect("PNG");
        assert_eq!(atlas.width(), 256);
        let places = atlas.height() as usize / ATLAS_CELL_PX * COLUMNS;
        assert!(places as u16 > place(1879).expect("place"));
        let atlas = atlas.data.expect("pixels");

        for size in FONT_SIZES.map(|size| size as usize) {
            let width = COLUMNS * size;
            let font = [7, 7, 7, 255].repeat(width * width);
            let picture = with_extended_glyphs(&font, size, &atlas);
            assert_eq!(&picture[..font.len()], font);
            assert_eq!(
                (picture.len() - font.len()) * ATLAS_CELL_PX * ATLAS_CELL_PX,
                atlas.len() * size * size
            );
            // The middle of each pixel, as the shader of C++ takes it.
            let middle =
                |pixel: usize| ((pixel as f32 + 0.5) / size as f32 * ATLAS_CELL_PX as f32) as usize;
            for glyph in 0..places {
                let [column, row] = [glyph % COLUMNS, glyph / COLUMNS];
                for (x, y) in (0..size * size).map(|i| (i % size, i / size)) {
                    let at = (row * size + y) * width + column * size + x;
                    let of = (row * ATLAS_CELL_PX + middle(y)) * COLUMNS * ATLAS_CELL_PX
                        + column * ATLAS_CELL_PX
                        + middle(x);
                    let [actual, expected] = [picture[font.len() + 4 * at], atlas[4 * of + 3]];
                    assert_eq!(actual, expected, "glyph {glyph}, {size} pixels, {x} {y}");
                }
            }
        }
    }

    #[test]
    fn extended_glyphs_are_shown_until_something_is_drawn_over_them() {
        let mut material = Material::default();
        let glyph = ExtendedGlyph {
            id: 514,
            coverage: 0xFFFF,
        };
        material.extended = Some(Box::new([[Some(glyph); 16]; 4]));
        let mut samples = SampleBuffer::new(2 * 2 + 4, 2 + 4);
        for sample in &mut samples.samples {
            (sample.height, sample.visual, sample.spare) = (0.0, 0, 0);
        }
        let mut grid = AsciiCellGrid::new(2, 1);
        grid.char_indices.fill(219);
        let mut extended = ExtendedCells::default();
        extended.collect(&samples, &[material], &grid);
        assert_eq!(char_data(&grid, &extended), [2, 1, 0, 255, 2, 1, 0, 255]);

        grid.char_indices[1] = b'@' as u16;
        assert_eq!(char_data(&grid, &extended), [2, 1, 0, 255, b'@', 0, 0, 255]);
    }
}
