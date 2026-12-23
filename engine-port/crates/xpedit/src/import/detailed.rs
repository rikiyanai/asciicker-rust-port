//! Larger frames: a cell for 2x2 pixels, as two halves or a dithered area in the 216 colors of
//! the game. What is wrong with a cell is passed on to the pixels around it (Atkinson).

use std::sync::LazyLock;

use asciicker_viewer::sheet::{Cell, MAGENTA, Rgb};

use super::{Grid, is_magenta};
use crate::picture::Picture;

const LEVELS: u8 = 6;
const LEVEL: u8 = 51;
/// Dithered colors may be so many levels apart.
const MAX_APART: u8 = 2;
/// Colors are looked up in steps of this size.
const STEP: i32 = 17;

/// Brightness as a number that can be added, up to 8192.
type Linear = [i32; 3];

/// The brightness of a color part, and back.
struct Gamma {
    linear: [i32; 256],
    color: Vec<u8>,
}

static GAMMA: LazyLock<Gamma> = LazyLock::new(|| {
    let linear = |i: usize| {
        let v = i as f64 / 255.0;
        let v = if v >= 0.04045 {
            ((v + 0.055) / 1.055).powf(2.4)
        } else {
            v / 12.92
        };
        (v * 8192.0).round() as i32
    };
    let color = |i: i32| {
        let v = f64::from(i) / 8192.0;
        let v = if v > 0.003_130_8 {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        } else {
            12.92 * v
        };
        (255.0 * v.clamp(0.0, 1.0)).round() as u8
    };
    Gamma {
        linear: std::array::from_fn(linear),
        color: (0..=8192).map(color).collect(),
    }
});

fn linear(color: Rgb) -> Linear {
    color.map(|part| GAMMA.linear[usize::from(part)])
}

fn color(linear: Linear) -> Rgb {
    linear.map(|part| GAMMA.color[part.clamp(0, 8192) as usize])
}

/// The mean of some colors.
fn mix(colors: &[Rgb]) -> Rgb {
    let sum = colors.iter().copied().map(linear).fold([0; 3], add);
    color(sum.map(|part| part / colors.len() as i32))
}

fn add(a: Linear, b: Linear) -> Linear {
    [0, 1, 2].map(|i| a[i] + b[i])
}

fn error(a: Rgb, b: Rgb) -> i32 {
    let apart = |i: usize| (i32::from(a[i]) - i32::from(b[i])).abs();
    2 * apart(0) + 3 * apart(1) + apart(2)
}

fn palette() -> impl Iterator<Item = Rgb> {
    let levels = || (0..LEVELS).map(|level| level * LEVEL);
    levels().flat_map(move |r| levels().flat_map(move |g| levels().map(move |b| [r, g, b])))
}

/// Two colors, a glyph that mixes them, and what it looks like.
#[derive(Debug, Clone, Copy)]
struct Dither {
    glyph: u32,
    fg: Rgb,
    bg: Rgb,
    mixed: Rgb,
}

static DITHERS: LazyLock<Vec<Dither>> = LazyLock::new(|| {
    let is_near = |bg: Rgb, fg: Rgb| (0..3).all(|i| bg[i].abs_diff(fg[i]) <= MAX_APART * LEVEL);
    let mut all = Vec::new();
    for (glyph, quarters) in [(176, 1), (177, 2)] {
        for bg in palette() {
            for fg in palette().filter(|&fg| is_near(bg, fg)) {
                let [a, b] = [bg, fg].map(linear);
                let mixed = [0, 1, 2].map(|i| ((4 - quarters) * a[i] + quarters * b[i]) / 4);
                all.push(Dither {
                    glyph: if fg == bg { 176 } else { glyph },
                    fg,
                    bg,
                    mixed: color(mixed),
                });
            }
        }
    }
    all
});

/// The best dithered area and the best plain color for a color.
#[derive(Debug, Clone, Copy)]
struct Match {
    dither: Dither,
    plain: Rgb,
}

/// Matches as far as they were needed.
struct Matches(Vec<Option<Match>>);

impl Matches {
    const STEPS: i32 = 255 / STEP + 1;

    fn new() -> Self {
        Self(vec![None; Self::STEPS.pow(3) as usize])
    }

    fn find(&mut self, color: Rgb) -> Match {
        let steps = color.map(|part| (i32::from(part) + STEP / 2) / STEP);
        let i = steps.iter().fold(0, |i, step| i * Self::STEPS + step);
        *self.0[i as usize].get_or_insert_with(|| {
            let color = steps.map(|step| (step * STEP) as u8);
            let dither = DITHERS
                .iter()
                .min_by_key(|dither| error(dither.mixed, color));
            let plain = palette().min_by_key(|&plain| error(plain, color));
            Match {
                dither: *dither.expect("dithered colors"),
                plain: plain.expect("colors"),
            }
        })
    }
}

pub fn draw(frame: &Picture) -> Grid {
    let mut frame = even(frame);
    let [columns, rows] = frame.size.map(|size| size / 2);
    let mut matches = Matches::new();
    let mut grid = vec![
        vec![
            Cell {
                glyph: 0,
                fg: MAGENTA,
                bg: MAGENTA
            };
            columns
        ];
        rows
    ];
    for x in 0..columns {
        for (y, row) in grid.iter_mut().enumerate() {
            let at = [2 * x, 2 * y];
            let pixels = square(at).map(|[x, y]| frame.get(x, y).unwrap_or(MAGENTA));
            if pixels.into_iter().all(is_magenta) {
                continue;
            }
            if pixels.into_iter().any(is_magenta) {
                row[x] = draw_edge(pixels, &mut matches);
                continue;
            }
            let (cell, drawn) = draw_cell(pixels, &mut matches);
            row[x] = cell;
            spread(&mut frame, at, pixels, drawn);
        }
    }
    grid
}

/// With transparent pixels at the right and below if they are missing for whole cells.
fn even(frame: &Picture) -> Picture {
    let mut all = Picture::new(frame.size.map(|size| size.next_multiple_of(2)), MAGENTA);
    for (i, &color) in frame.pixels.iter().enumerate() {
        all.set(i % frame.size[0], i / frame.size[0], color);
    }
    all
}

/// The pixels of a cell: upper left, upper right, lower left, lower right.
fn square([x, y]: [usize; 2]) -> [[usize; 2]; 4] {
    [[x, y], [x + 1, y], [x, y + 1], [x + 1, y + 1]]
}

/// A cell with transparent pixels: half of it, or all if there is no transparent half.
fn draw_edge(pixels: [Rgb; 4], matches: &mut Matches) -> Cell {
    let solid: Vec<Rgb> = pixels
        .into_iter()
        .filter(|&pixel| !is_magenta(pixel))
        .collect();
    let mean = mix(&solid);
    let filled = pixels.map(|pixel| if is_magenta(pixel) { mean } else { pixel });
    let [a, b, c, d] = pixels.map(is_magenta);
    let glyph = match () {
        () if a && b => 220,
        () if c && d => 223,
        () if a && c => 222,
        () if b && d => 221,
        () => return draw_cell(filled, matches).0,
    };
    Cell {
        glyph,
        fg: matches.find(mean).plain,
        bg: MAGENTA,
    }
}

/// Returns also what the pixels look like.
fn draw_cell([a, b, c, d]: [Rgb; 4], matches: &mut Matches) -> (Cell, [Rgb; 4]) {
    let dither = matches.find(mix(&[a, b, c, d])).dither;
    let [left, right, top, bottom] =
        [[a, c], [b, d], [a, b], [c, d]].map(|half| matches.find(mix(&half)).plain);
    let cell = |glyph, fg, bg| Cell {
        glyph: if fg == bg { 219 } else { glyph },
        fg,
        bg,
    };
    let ways = [
        (cell(220, bottom, top), [top, top, bottom, bottom]),
        (cell(221, left, right), [left, right, left, right]),
        (cell(dither.glyph, dither.fg, dither.bg), [dither.mixed; 4]),
    ];
    let quality = |drawn: [Rgb; 4]| -> i32 {
        drawn
            .into_iter()
            .zip([a, b, c, d])
            .map(|(drawn, pixel)| error(drawn, pixel))
            .sum()
    };
    let [halves, sides, dithered] = ways;
    let [h, v, m] = ways.map(|(_, drawn)| quality(drawn));
    if m < v && m < h {
        dithered
    } else if v < h {
        sides
    } else {
        halves
    }
}

/// Six of the squares around get an eighth of the mean error each.
fn spread(frame: &mut Picture, [x, y]: [usize; 2], pixels: [Rgb; 4], drawn: [Rgb; 4]) {
    let mut sum = [0; 3];
    for (pixel, drawn) in pixels.map(linear).into_iter().zip(drawn.map(linear)) {
        sum = [0, 1, 2].map(|i| sum[i] + pixel[i] - drawn[i]);
    }
    let part = sum.map(|part| part.div_euclid(32));
    let around = [
        [x + 2, y],
        [x + 4, y],
        [x.wrapping_sub(2), y + 2],
        [x, y + 2],
        [x + 2, y + 2],
        [x, y + 4],
    ];
    for [x, y] in around.into_iter().flat_map(square) {
        if let Some(old) = frame.get(x, y).filter(|&old| !is_magenta(old)) {
            frame.set(x, y, color(add(linear(old), part)));
        }
    }
}
