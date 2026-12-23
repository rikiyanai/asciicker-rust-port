//! Frames that are at most two cells wide and high: for each 12x12 pixels, the glyph that looks
//! most like them, in the two most frequent of 16 colors.

use asciicker_viewer::sheet::{Cell, MAGENTA, Rgb};

use super::{Grid, distance};
use crate::cells::PALETTE;
use crate::picture::{FONT, GLYPH, Picture};

const TOLERANCE: i32 = 8;
/// So many transparent pixels make a cell transparent.
const MAX_TRANSPARENT: usize = GLYPH * GLYPH * 85 / 100;

const EMPTY: Cell = Cell {
    glyph: 32,
    fg: [0; 3],
    bg: MAGENTA,
};

pub fn draw(frame: &Picture) -> Grid {
    let [columns, rows] = frame.size.map(|size| size / GLYPH);
    let cell = |x, y| {
        let from = [x * GLYPH, y * GLYPH];
        draw_cell(&frame.part(from, [GLYPH; 2], [GLYPH; 2]).pixels)
    };
    (0..rows)
        .map(|y| (0..columns).map(|x| cell(x, y)).collect())
        .collect()
}

fn draw_cell(pixels: &[Rgb]) -> Cell {
    let solid = pixels
        .iter()
        .filter(|&&color| distance(color, MAGENTA) > TOLERANCE);
    if pixels.len() - solid.clone().count() >= MAX_TRANSPARENT {
        return EMPTY;
    }
    let mut counts = [0; PALETTE.len()];
    for &color in solid {
        counts[nearest(color)] += 1;
    }
    // Of those with the same count the last ones come first.
    let mut used: Vec<usize> = (0..counts.len()).rev().filter(|&i| counts[i] > 0).collect();
    used.sort_by_key(|&i| std::cmp::Reverse(counts[i]));
    let colors = || used.iter().map(|&i| PALETTE[i]);
    let fg = colors().find(|&color| color != MAGENTA).unwrap_or(MAGENTA);
    let bg = colors().find(|&color| color != fg).unwrap_or(MAGENTA);
    let glyph = (0..=u8::MAX).min_by_key(|&glyph| difference(pixels, glyph, fg, bg));
    Cell {
        glyph: glyph.unwrap_or(0).into(),
        fg,
        bg,
    }
}

fn squares(a: Rgb, b: Rgb) -> i32 {
    (0..3)
        .map(|i| (i32::from(a[i]) - i32::from(b[i])).pow(2))
        .sum()
}

fn nearest(color: Rgb) -> usize {
    let distance = |&i: &usize| squares(PALETTE[i], color);
    (0..PALETTE.len()).min_by_key(distance).unwrap_or(0)
}

fn difference(pixels: &[Rgb], glyph: u8, fg: Rgb, bg: Rgb) -> i32 {
    let drawn = |i| {
        if FONT.pixel(glyph, [i % GLYPH, i / GLYPH]) {
            fg
        } else {
            bg
        }
    };
    pixels
        .iter()
        .enumerate()
        .map(|(i, &color)| squares(color, drawn(i)))
        .sum()
}
