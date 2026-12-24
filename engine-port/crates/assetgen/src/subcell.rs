//! The converter for frames above 24 px, 2x2 px per cell: 216 colours, half blocks and shades,
//! compared in linear light. The rest of each error goes to the pixels around (Atkinson).

use std::collections::HashSet;
use std::sync::LazyLock;

use asciicker_viewer::sheet::{Cell, MAGENTA, Rgb};

use crate::picture::{Picture, is_magenta};

/// Width and height of a cell in pixels.
pub const SIZE: usize = 2;

const EMPTY: Cell = Cell {
    glyph: 0,
    fg: MAGENTA,
    bg: MAGENTA,
};

/// The colour table has a sample every 17 steps of each channel.
const STEP: usize = 17;
const SAMPLES: usize = 16;

/// Linear light goes from 0 to this.
const LIGHT: i32 = 8192;

struct Tables {
    to_light: [i32; 256],
    from_light: Vec<u8>,
    /// For each sampled colour the best cell of each kind.
    best: Vec<Best>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Best {
    shade: Shade,
    solid: Rgb,
}

/// A mix of two colours by a shade glyph.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Shade {
    bg: Rgb,
    fg: Rgb,
    glyph: u32,
    mixed: Rgb,
}

static TABLES: LazyLock<Tables> = LazyLock::new(Tables::new);

fn palette(index: u8) -> Rgb {
    [index / 36, index / 6 % 6, index % 6].map(|level| level * 51)
}

/// Weighted by how well the eye sees each channel.
fn difference(a: Rgb, b: Rgb) -> i32 {
    let channel = |i: usize| i32::from(a[i].abs_diff(b[i]));
    2 * channel(0) + 3 * channel(1) + channel(2)
}

impl Tables {
    fn new() -> Self {
        let to_light = std::array::from_fn(|i| {
            let value = i as f64 / 255.0;
            let light = if value >= 0.04045 {
                ((value + 0.055) / 1.055).powf(2.4)
            } else {
                value / 12.92
            };
            (light * f64::from(LIGHT)).round_ties_even() as i32
        });
        let from_light = (0..=LIGHT)
            .map(|i| {
                let light = f64::from(i) / f64::from(LIGHT);
                let value = if light > 0.0031308 {
                    1.055 * light.powf(1.0 / 2.4) - 0.055
                } else {
                    12.92 * light
                };
                (255.0 * value.clamp(0.0, 1.0)).round_ties_even() as u8
            })
            .collect();
        let mut tables = Self {
            to_light,
            from_light,
            best: Vec::new(),
        };
        let shades = tables.shades();
        tables.best = (0..SAMPLES.pow(3))
            .map(|i| {
                let color = [i, i / SAMPLES, i / SAMPLES / SAMPLES]
                    .map(|sample| (sample % SAMPLES * STEP) as u8);
                let shade = shades
                    .iter()
                    .min_by_key(|shade| difference(shade.mixed, color));
                let solid = (0..216)
                    .map(palette)
                    .min_by_key(|&solid| difference(color, solid));
                Best {
                    shade: *shade.expect("there are shades"),
                    solid: solid.expect("there are colours"),
                }
            })
            .collect();
        tables
    }

    fn light(&self, value: u8) -> i32 {
        self.to_light[usize::from(value)]
    }

    fn value(&self, light: i32) -> u8 {
        self.from_light[light.clamp(0, LIGHT) as usize]
    }

    /// Every mix of two similar colours; of those that look the same only the first.
    fn shades(&self) -> Vec<Shade> {
        let mut seen = HashSet::new();
        let mut shades = Vec::new();
        for part in 1..3 {
            for (bg, fg) in (0..216).flat_map(|bg| (0..216).map(move |fg| (bg, fg))) {
                let (bg, fg) = (palette(bg), palette(fg));
                if (0..3).any(|i| bg[i].abs_diff(fg[i]) > 2 * 51) {
                    continue;
                }
                let mixed = std::array::from_fn(|i| {
                    self.value(((4 - part) * self.light(bg[i]) + part * self.light(fg[i])) / 4)
                });
                if seen.insert(mixed) {
                    shades.push(Shade {
                        bg,
                        fg,
                        glyph: 175 + part as u32,
                        mixed,
                    });
                }
            }
        }
        shades
    }

    /// The table entry for the mean of some pixels.
    fn best(&self, pixels: &[Rgb]) -> &Best {
        let sample = |channel: usize| {
            let light: i32 = pixels.iter().map(|pixel| self.light(pixel[channel])).sum();
            let mean = self.value(light / pixels.len() as i32);
            (usize::from(mean) + STEP / 2) / STEP
        };
        &self.best[sample(0) + SAMPLES * (sample(1) + SAMPLES * sample(2))]
    }

    /// The best cell for the pixels top left, top right, bottom left and bottom right, and the
    /// colours it shows instead of them.
    fn cell(&self, pixels: [Rgb; 4]) -> (Cell, [Rgb; 4]) {
        let error = |shown: [Rgb; 4]| -> i32 {
            (shown.iter().zip(pixels))
                .map(|(&shown, pixel)| difference(shown, pixel))
                .sum()
        };
        let [a, b, c, d] = pixels;
        let shade = self.best(&pixels).shade;
        let shaded = [shade.mixed; 4];
        let (left, right) = (self.best(&[a, c]).solid, self.best(&[b, d]).solid);
        let beside = [left, right, left, right];
        let (top, bottom) = (self.best(&[a, b]).solid, self.best(&[c, d]).solid);
        let above = [top, top, bottom, bottom];

        let (glyph, fg, bg, shown) =
            if error(shaded) < error(beside) && error(shaded) < error(above) {
                (shade.glyph, shade.fg, shade.bg, shaded)
            } else if error(beside) < error(above) {
                (221, left, right, beside)
            } else {
                (220, bottom, top, above)
            };
        let glyph = if fg == bg { 219 } else { glyph };
        (Cell { glyph, fg, bg }, shown)
    }
}

/// Converts a frame with even sides. The cells go row by row.
pub fn convert(frame: &Picture) -> Vec<Cell> {
    let tables = &*TABLES;
    let mut pixels = frame.clone();
    let columns = frame.width / SIZE;
    let mut cells = vec![EMPTY; columns * (frame.height / SIZE)];
    // Column by column: the order decides where the errors go.
    for x in (0..frame.width).step_by(SIZE) {
        for y in (0..frame.height).step_by(SIZE) {
            let block = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(dx, dy)| pixels.at(x + dx, y + dy));
            if block.into_iter().all(is_magenta) {
                continue;
            }
            let (cell, shown) = tables.cell(block);
            cells[y / SIZE * columns + x / SIZE] = cell;
            let error = std::array::from_fn(|channel| {
                let light = |colors: [Rgb; 4]| -> i32 {
                    colors
                        .iter()
                        .map(|color| tables.light(color[channel]))
                        .sum()
                };
                (light(block) - light(shown)).div_euclid(32)
            });
            diffuse(tables, &mut pixels, (x, y), error);
        }
    }
    cells
}

/// Adds the error to the six blocks around that come later.
fn diffuse(tables: &Tables, pixels: &mut Picture, (x, y): (usize, usize), error: [i32; 3]) {
    let blocks = [(2, 0), (4, 0), (-2, 2), (0, 2), (2, 2), (0, 4)];
    for (dx, dy) in blocks {
        let (Some(left), top) = (x.checked_add_signed(dx), y + dy) else {
            continue;
        };
        if left >= pixels.width || top >= pixels.height {
            continue;
        }
        for place in [0, 1, pixels.width, pixels.width + 1] {
            let color = &mut pixels.rgb[top * pixels.width + left + place];
            for (value, error) in color.iter_mut().zip(error) {
                *value = tables.value(tables.light(*value) + error);
            }
        }
    }
}
