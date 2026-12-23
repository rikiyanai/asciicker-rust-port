//! Reading what the C++ CP437 runtime has recorded in `tests/golden`, and comparing whole
//! frames with it.

use std::io::Read;
use std::path::{Path, PathBuf};

use asciicker_engine::output::ascii_cell_grid::AsciiCellGrid;
use asciicker_engine::render::resolve_bridge::XTERM_256_PALETTE;

/// Cells of a frame, of 32,400, that may differ. Where meshes overlap or their edges are
/// equally far away, the result depends on the order in which they are drawn. That of C++
/// follows from how the C library sorts.
pub const TOLERATED_CELLS: usize = 20;

pub fn golden(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(name)
}

pub fn read_gz(name: &str) -> Vec<u8> {
    let file = std::fs::File::open(golden(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(file)
        .read_to_end(&mut bytes)
        .expect("golden file");
    bytes
}

/// The lines of a table, split into fields.
pub fn read_table(name: &str) -> Vec<Vec<String>> {
    let text = std::fs::read_to_string(golden(name)).expect(name);
    text.lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| line.split_whitespace().map(str::to_string).collect())
        .collect()
}

pub fn number<T: std::str::FromStr>(field: &str) -> T {
    field.parse().ok().expect("number")
}

/// Descriptions of the cells that look different.
fn differing_cells(grid: &AsciiCellGrid, expected: &[u8]) -> Vec<String> {
    let rgb = |index: u8| XTERM_256_PALETTE[index as usize];
    let width = grid.width as usize;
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

/// Compare a frame with `<dir>/<name>.cells.gz`. Returns what is wrong if too much is.
pub fn check_frame(dir: &str, name: &str, grid: &AsciiCellGrid) -> Option<String> {
    let expected = read_gz(&format!("{dir}/{name}.cells.gz"));
    assert_eq!(expected.len(), 3 * grid.char_indices.len(), "{name}");
    let differing = differing_cells(grid, &expected);
    println!("{name}: {} cells differ", differing.len());
    (differing.len() > TOLERATED_CELLS).then(|| {
        let first = &differing[..differing.len().min(10)];
        format!(
            "{name}: {} cells differ\n  {}",
            differing.len(),
            first.join("\n  ")
        )
    })
}
