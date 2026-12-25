//! For tests that write pictures of the game.

use std::path::Path;

use asciicker_engine::output::ascii_cell_grid::AsciiCellGrid;
use asciicker_engine::terrain::RuntimeTerrain;
use image::{Rgb, RgbImage};

/// Pixels of a cell.
const CELL: u32 = 12;

/// Level ground of the map near its start, above the water.
pub fn level_place(terrain: &RuntimeTerrain) -> [f32; 2] {
    let height = |x: i32, y: i32| terrain.interpolate_height(x.into(), y.into());
    let unevenness = |x: i32, y: i32| {
        let mut heights = Vec::new();
        for dy in (-20..=20).step_by(5) {
            for dx in (-28..=28).step_by(4) {
                heights.push(height(x + dx, y + dy)?);
            }
        }
        let low = heights.iter().copied().fold(f64::INFINITY, f64::min);
        let high = heights.iter().copied().fold(0.0, f64::max);
        (low > 6.0).then_some(high - low)
    };
    let along = || (-300..300).step_by(10);
    let places = along().flat_map(|y| along().map(move |x| [x, y]));
    let level = places.filter_map(|[x, y]| Some(([x, y], unevenness(x, y)?)));
    let ([x, y], _) = level.min_by(|a, b| a.1.total_cmp(&b.1)).expect("land");
    [x as f32, y as f32]
}

/// Writes the picture as a file.
pub fn save(path: &Path, grid: &AsciiCellGrid) {
    let font = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/fonts/cp437_12x12.png");
    let font = image::open(font).expect("font").to_rgba8();
    let is_masked = font.pixels().any(|pixel| pixel[3] < 255);
    let [width, height] = [grid.width, grid.height];
    let picture = RgbImage::from_fn(width * CELL, height * CELL, |x, y| {
        let (glyph, fg, bg) = grid.cell_at(x / CELL, height - 1 - y / CELL);
        let glyph = u32::from(glyph) % 256;
        let pixel = font.get_pixel(glyph % 16 * CELL + x % CELL, glyph / 16 * CELL + y % CELL);
        let is_set = if is_masked { pixel[3] } else { pixel[0] } > 127;
        let [r, g, b, _] = if is_set { fg } else { bg };
        Rgb([r, g, b])
    });
    picture.save(path).expect("picture");
}
