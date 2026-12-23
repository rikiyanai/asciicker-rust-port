//! Frames that the C++ runtime drew, to compare those of the port with.

use std::io::Read;
use std::path::Path;

use asciicker_engine::output::ascii_cell_grid::AsciiCellGrid;
use asciicker_engine::render::resolve_bridge::XTERM_256_PALETTE;

pub fn read_gz(path: &Path) -> Vec<u8> {
    let file = std::fs::File::open(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(file)
        .read_to_end(&mut bytes)
        .expect("golden file");
    bytes
}

/// Descriptions of the cells that look different.
#[allow(dead_code)]
pub fn differing(grid: &AsciiCellGrid, expected: &[u8], width: usize) -> Vec<String> {
    let rgb = |index: u8| XTERM_256_PALETTE[index as usize];
    let mut differing = Vec::new();
    for (i, cell) in expected.chunks(3).enumerate() {
        let (glyph, fg, bg) = (cell[0] as u16, rgb(cell[1]), rgb(cell[2]));
        let actual = grid.char_indices[i];
        let [actual_fg, actual_bg] =
            [grid.fg_colors[i], grid.bg_colors[i]].map(|[r, g, b, _]| [r, g, b]);
        // The foreground of a blank can not be seen.
        let is_blank = glyph == 0 || glyph == 32;
        if actual != glyph || actual_bg != bg || (actual_fg != fg && !is_blank) {
            differing.push(format!(
                "({}, {}): {actual} {actual_fg:?} {actual_bg:?} instead of {glyph} {fg:?} {bg:?}",
                i % width,
                i / width,
            ));
        }
    }
    differing
}
