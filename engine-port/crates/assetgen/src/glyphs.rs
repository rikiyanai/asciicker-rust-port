//! The converter for small frames, 12x12 px per cell: the two most frequent of 16 colours, and
//! the glyph of the font that comes closest. Also draws cells back into pixels.

use std::sync::LazyLock;

use asciicker_viewer::sheet::{Cell, MAGENTA, Rgb};

use crate::picture::{Picture, distance};

/// Width and height of a glyph in pixels.
pub const SIZE: usize = 12;

const TRANSPARENT: Cell = Cell {
    glyph: 32,
    fg: [0; 3],
    bg: MAGENTA,
};

/// A cell with at least this many background pixels is empty: 85 percent.
const EMPTY_FROM: usize = 122;
const BACKGROUND_TOLERANCE: u32 = 8;

const COLORS: [Rgb; 16] = [
    [0, 0, 0],
    [128, 0, 0],
    [0, 128, 0],
    [128, 128, 0],
    [0, 0, 128],
    [128, 0, 128],
    [0, 128, 128],
    [192, 192, 192],
    [128, 128, 128],
    [255, 0, 0],
    [0, 255, 0],
    [255, 255, 0],
    [0, 0, 255],
    MAGENTA,
    [0, 255, 255],
    [255, 255, 255],
];
const MAGENTA_INDEX: usize = 13;

type Glyph = [bool; SIZE * SIZE];

/// The 256 glyphs of the font: which pixels have the foreground colour.
static GLYPHS: LazyLock<Vec<Glyph>> = LazyLock::new(|| {
    let font = include_bytes!("../../../assets/fonts/cp437_12x12.png");
    let font = Picture::decode(font).expect("the font is part of the program");
    (0..256)
        .map(|glyph| {
            let (left, top) = (glyph % 16 * SIZE, glyph / 16 * SIZE);
            std::array::from_fn(|i| font.at(left + i % SIZE, top + i / SIZE)[0] > 127)
        })
        .collect()
});

/// Converts a frame whose sides are multiples of [`SIZE`]. The cells go row by row.
pub fn convert(frame: &Picture) -> Vec<Cell> {
    (0..frame.height / SIZE)
        .flat_map(|y| (0..frame.width / SIZE).map(move |x| (x, y)))
        .map(|(x, y)| convert_cell(&frame.crop(x * SIZE, y * SIZE, SIZE, SIZE).rgb))
        .collect()
}

fn convert_cell(block: &[Rgb]) -> Cell {
    let mut counts = [0; COLORS.len()];
    let mut empty = 0;
    for &color in block {
        if distance(color, MAGENTA) <= BACKGROUND_TOLERANCE {
            empty += 1;
        } else {
            counts[nearest(color)] += 1;
        }
    }
    if empty >= EMPTY_FROM {
        return TRANSPARENT;
    }
    // Of equal counts the higher index is first, as in numpy without vector instructions.
    let mut order: Vec<usize> = (0..COLORS.len()).filter(|&i| counts[i] > 0).collect();
    order.sort_by_key(|&i| std::cmp::Reverse((counts[i], i)));
    let first_but = |not| (order.iter().copied().find(|&i| i != not)).unwrap_or(MAGENTA_INDEX);
    let fg_index = first_but(MAGENTA_INDEX);
    let (fg, bg) = (COLORS[fg_index], COLORS[first_but(fg_index)]);
    Cell {
        glyph: best_glyph(block, fg, bg),
        fg,
        bg,
    }
}

fn squared(a: Rgb, b: Rgb) -> u32 {
    (0..3).map(|i| u32::from(a[i].abs_diff(b[i])).pow(2)).sum()
}

fn nearest(color: Rgb) -> usize {
    (0..COLORS.len())
        .min_by_key(|&i| squared(color, COLORS[i]))
        .unwrap_or(0)
}

/// The first glyph with the smallest squared error.
fn best_glyph(block: &[Rgb], fg: Rgb, bg: Rgb) -> u32 {
    let errors: Vec<[u32; 2]> = (block.iter())
        .map(|&color| [squared(color, bg), squared(color, fg)])
        .collect();
    let error = |glyph: &Glyph| -> u32 {
        (glyph.iter().zip(&errors))
            .map(|(&set, error)| error[usize::from(set)])
            .sum()
    };
    (0..256)
        .min_by_key(|&i| error(&GLYPHS[i as usize]))
        .unwrap_or(0)
}

/// Draws cells, row by row. An empty cell, one with a magenta background, gets `empty`.
pub fn draw(cells: &[Cell], width: usize, empty: Rgb) -> Picture {
    let mut picture = Picture::new(width * SIZE, cells.len() / width * SIZE, empty);
    for (i, cell) in cells.iter().enumerate() {
        if cell.bg == MAGENTA {
            continue;
        }
        let (x, y) = (i % width * SIZE, i / width * SIZE);
        picture.fill(x, y, SIZE, SIZE, cell.bg);
        write(&mut picture, x, y, cell.glyph as u8, cell.fg, 255);
    }
    picture
}

/// Draws the pixels of one glyph; `alpha` counts only in a picture with transparency.
pub fn write(picture: &mut Picture, x: usize, y: usize, glyph: u8, color: Rgb, alpha: u8) {
    if matches!(glyph, 0 | 32) {
        return;
    }
    for (i, _) in (GLYPHS[usize::from(glyph)].iter().enumerate()).filter(|&(_, &set)| set) {
        let (x, y) = (x + i % SIZE, y + i / SIZE);
        if x < picture.width && y < picture.height {
            picture.rgb[y * picture.width + x] = color;
            if let Some(values) = &mut picture.alpha {
                values[y * picture.width + x] = alpha;
            }
        }
    }
}
