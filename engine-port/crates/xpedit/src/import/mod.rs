//! Sheets from images: the sprite with its reflection as it was set up in the pipeline of the
//! original editor, or the plain pixels as half blocks.

mod background;
mod detailed;
mod small;
mod sprites;

use asciicker_viewer::sheet::{Cell, Layer, MAGENTA, Rgb, Sheet};
use asciicker_viewer::{Error, Result};
use image::DynamicImage;

use crate::edit::ERASED;
use crate::picture::{GLYPH, Picture};
use sprites::Frames;

/// Pixels below this alpha are not drawn.
const MIN_ALPHA: u8 = 128;
/// The highest number that fits in a cell of the metadata.
const MAX_DIGIT: usize = 35;

type Grid = Vec<Vec<Cell>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// Finds the sprites, adds their reflections, and draws cells of 2x2 pixels.
    Sprite,
    /// One cell for so many pixels in both directions, without looking for anything.
    HalfBlocks(usize),
}

pub fn import(image: &DynamicImage, method: Method) -> Result<Sheet> {
    if image.width() == 0 || image.height() == 0 {
        return Err(Error("the image is empty".into()));
    }
    match method {
        Method::Sprite => sprite(image),
        Method::HalfBlocks(size) => Ok(half_blocks(image, size)),
    }
}

fn sprite(image: &DynamicImage) -> Result<Sheet> {
    let picture = background::remove(image);
    if picture.pixels.iter().all(|&color| color == MAGENTA) {
        return Err(Error(
            "the whole image is transparent, nothing to convert".into(),
        ));
    }
    let picture = with_reflection(&picture);
    let Frames {
        angles,
        count,
        frames,
    } = sprites::find(&picture);
    let size = frames[0].size;
    let is_small = size
        .iter()
        .all(|&size| size <= 2 * GLYPH && size % GLYPH == 0);
    let draw = if is_small {
        small::draw
    } else {
        detailed::draw
    };
    let grids: Vec<Grid> = frames.iter().map(draw).collect();
    Ok(assemble(angles, count, &grids))
}

/// The reflection in water is the same picture, half as bright, to the right of it.
fn with_reflection(picture: &Picture) -> Picture {
    let [w, h] = picture.size;
    let mut all = Picture::new([2 * w, h], MAGENTA);
    for y in 0..h {
        for x in 0..w {
            let color = picture.get(x, y).unwrap_or(MAGENTA);
            all.set(x, y, color);
            if !is_magenta(color) {
                all.set(w + x, y, color.map(|part| part / 2));
            }
        }
    }
    all
}

fn is_magenta([r, g, b]: Rgb) -> bool {
    r > 240 && g < 15 && b > 240
}

/// A sheet with a row of frames for each angle: first the sprite, then its reflection.
fn assemble(angles: usize, count: usize, frames: &[Grid]) -> Sheet {
    const BLACK: Rgb = [0; 3];
    let columns = 2 * count;
    let [w, h] = [frames[0][0].len(), frames[0].len()];
    let layer = |glyph: u8, fg, bg| {
        let glyph = glyph.into();
        Layer::new(columns * w, angles * h, Cell { glyph, fg, bg })
    };
    let mut keys = layer(b' ', BLACK, BLACK);
    for (x, number) in [angles, count].into_iter().enumerate() {
        let digit = char::from_digit(number as u32, 36).unwrap_or('0');
        let glyph = digit.to_ascii_uppercase().into();
        keys.set(
            x,
            0,
            Cell {
                glyph,
                fg: [255; 3],
                bg: BLACK,
            },
        );
    }
    let mut picture = layer(b' ', BLACK, MAGENTA);
    for (i, frame) in frames.iter().enumerate() {
        for (y, row) in frame.iter().enumerate() {
            for (x, &cell) in row.iter().enumerate() {
                picture.set(i % columns * w + x, i / columns * h + y, cell);
            }
        }
    }
    let heights = layer(b'9', [200; 3], BLACK);
    let details = layer(0, BLACK, MAGENTA);
    Sheet::new(vec![keys, heights, picture, details])
}

/// A flat sheet, `size` times 12 pixels for each cell.
fn half_blocks(image: &DynamicImage, size: usize) -> Sheet {
    let picture = visible_pixels(image);
    let size = size * GLYPH;
    let w = (picture.size[0] / size).max(1);
    let h = (picture.size[1] / (size / 2)).max(1).div_ceil(2);
    let small = picture.part([0; 2], picture.size, [w, 2 * h]);
    let mut layers = vec![Layer::new(w, h, ERASED); 3];
    for y in 0..h {
        for x in 0..w {
            let [top, bottom] = [2 * y, 2 * y + 1].map(|y| small.get(x, y).unwrap_or(MAGENTA));
            if [top, bottom] != [MAGENTA; 2] {
                layers[2].set(
                    x,
                    y,
                    Cell {
                        glyph: 220,
                        fg: bottom,
                        bg: top,
                    },
                );
            }
        }
    }
    Sheet::new(layers)
}

/// The colors, with magenta for what is transparent.
fn visible_pixels(image: &DynamicImage) -> Picture {
    let pixels = image.to_rgba8();
    let color = |pixel: &image::Rgba<u8>| {
        let [r, g, b, alpha] = pixel.0;
        if alpha < MIN_ALPHA {
            MAGENTA
        } else {
            [r, g, b]
        }
    };
    Picture {
        size: [image.width(), image.height()].map(|size| size as usize),
        pixels: pixels.pixels().map(color).collect(),
    }
}

fn distance(a: Rgb, b: Rgb) -> i32 {
    (0..3)
        .map(|i| (i32::from(a[i]) - i32::from(b[i])).abs())
        .sum()
}

/// The most frequent ones; those with the same count stay in the order in which they came.
fn by_frequency(colors: impl IntoIterator<Item = Rgb>) -> Vec<(Rgb, usize)> {
    let mut counts: Vec<(Rgb, usize)> = Vec::new();
    for color in colors {
        match counts.iter_mut().find(|(other, _)| *other == color) {
            Some((_, count)) => *count += 1,
            None => counts.push((color, 1)),
        }
    }
    counts.sort_by_key(|&(_, count)| std::cmp::Reverse(count));
    counts
}

/// What is suspicious about a new sheet: almost empty, or almost only one glyph or color.
pub fn doubt(sheet: &Sheet) -> Option<&'static str> {
    let cells = sheet.layers[crate::picture::FIRST_DRAWN].cells();
    let is_blank = |cell: &&Cell| matches!(cell.glyph, 0 | 32);
    let share = |part: usize, all: usize| part as f64 / all as f64;
    if share(
        cells.len() - cells.iter().filter(is_blank).count(),
        cells.len(),
    ) < 0.05
    {
        return Some("almost nothing was found in the image");
    }
    let active: Vec<&Cell> = cells
        .iter()
        .filter(|cell| cell.bg != MAGENTA || !is_blank(cell))
        .collect();
    let mut glyphs = std::collections::HashMap::new();
    let mut colors = std::collections::HashMap::new();
    for cell in &active {
        *glyphs.entry(cell.glyph).or_insert(0) += 1;
        *colors.entry(cell.fg).or_insert(0) += 1;
    }
    let most = |count: Option<&usize>| share(count.copied().unwrap_or(0), active.len());
    if most(glyphs.values().max()) > 0.9 {
        return Some("almost all cells have the same glyph");
    }
    (most(colors.values().max()) > 0.95).then_some("almost all cells have the same color")
}
