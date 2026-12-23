//! Compares what the terminal client sends with `Print` of the C++ runtime.
//! `scripts/cp437_reference/record_terminal.sh` records it.

use std::io::Read;
use std::path::Path;

use asciicker_engine::output::ascii_cell_grid::AsciiCellGrid;
use asciicker_engine::render::resolve_bridge::XTERM_256_PALETTE;
use asciicker_engine::terminal::ansi::{Colors, print};

fn read_gz(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(name);
    let file = std::fs::File::open(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(file)
        .read_to_end(&mut bytes)
        .expect("golden file");
    bytes
}

fn read_grid(name: &str, width: u32) -> AsciiCellGrid {
    let cells = read_gz(name);
    let mut grid = AsciiCellGrid::new(width, cells.len() as u32 / 3 / width);
    let color = |index: u8| {
        let [red, green, blue] = XTERM_256_PALETTE[index as usize];
        [red, green, blue, 255]
    };
    for (i, cell) in cells.chunks(3).enumerate() {
        grid.char_indices[i] = cell[0] as u16;
        grid.fg_colors[i] = color(cell[1]);
        grid.bg_colors[i] = color(cell[2]);
    }
    grid
}

#[test]
fn terminal_output_matches_the_runtime() {
    let pictures = [
        ("spawn", read_grid("cp437_frames/spawn.cells.gz", 240)),
        ("glyphs", read_grid("cp437_terminal/glyphs.cells.gz", 16)),
    ];
    for (name, grid) in pictures {
        for (colors, suffix) in [
            (Colors::Xterm256, "xterm"),
            (Colors::LinuxConsole, "console"),
        ] {
            let mut actual = Vec::new();
            print(&grid, colors, "\n", &mut actual);
            let expected = read_gz(&format!("cp437_terminal/{name}.{suffix}.gz"));
            let difference = actual.iter().zip(&expected).position(|(a, e)| a != e);
            assert_eq!(difference, None, "{name} for {suffix} differs at this byte");
            assert_eq!(actual.len(), expected.len(), "{name} for {suffix}");
        }
    }
}
