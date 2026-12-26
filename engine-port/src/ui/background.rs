//! The picture behind the main menu, turned into cells of any grid size: halves of two
//! colors or half-tones, with the error spread to the cells around. Port of `ScaleImg`
//! and its palettes in C++ `mainmenu.cpp`.

use std::io::Read;
use std::sync::LazyLock;

use bevy::prelude::Resource;
use flate2::read::GzDecoder;

use super::cells::UiCells;
use crate::render::types::AnsiCell;

/// Brightest linear value.
const LIGHT: i32 = 8192;
/// Steps of a color channel in the palette table.
const STEPS: usize = 86;
/// The picture is too dark by this.
const BRIGHTER: i32 = 3;
/// Place in the picture that must stay visible on narrow screens.
const FOCUS_X: f32 = 112.0;

type Rgb = [i32; 3];

static GAMMA: LazyLock<Gamma> = LazyLock::new(Gamma::new);
static PICTURE: LazyLock<Picture> = LazyLock::new(Picture::load);

struct Gamma {
    /// From sRGB bytes to linear values.
    decode: [i32; 256],
    encode: Vec<u8>,
}

impl Gamma {
    fn new() -> Self {
        let decode = |i: usize| {
            let t = i as f64 / 255.0;
            let linear = match t >= 0.04045 {
                true => ((t + 0.055) / 1.055).powf(2.4),
                false => t / 12.92,
            };
            (linear * LIGHT as f64).round() as i32
        };
        let encode = |i: i32| {
            let t = i as f64 / LIGHT as f64;
            let byte = match t > 0.0031308 {
                true => 1.055 * t.powf(1.0 / 2.4) - 0.055,
                false => 12.92 * t,
            };
            (255.0 * byte).round() as u8
        };
        Self {
            decode: std::array::from_fn(decode),
            encode: (0..=LIGHT).map(encode).collect(),
        }
    }

    fn encode(&self, color: Rgb) -> Rgb {
        color.map(|value| self.encode[value as usize] as i32)
    }

    fn decode(&self, color: Rgb) -> Rgb {
        color.map(|byte| self.decode[byte as usize])
    }
}

struct Picture {
    width: i32,
    height: i32,
    /// Bytes of sRGB, the bottom row first.
    pixels: Vec<[u8; 3]>,
    /// For colors in steps of 3: the nearest half-tone of two palette colors in the
    /// low bytes, then the nearest palette color, then the density of the half-tone.
    palette: Vec<[u8; 4]>,
}

impl Picture {
    fn load() -> Self {
        let png = include_bytes!("../../assets/images/menu.png");
        let image = image::load_from_memory(png).expect("the picture of the menu is broken");
        let image = image.into_rgb8();
        let rows = image.rows().rev();
        let mut pixels = Vec::with_capacity((image.width() * image.height()) as usize);
        rows.for_each(|row| pixels.extend(row.map(|pixel| pixel.0)));

        let mut table = Vec::new();
        GzDecoder::new(&include_bytes!("../../assets/palettes/palette.gz")[..])
            .read_to_end(&mut table)
            .expect("the palette of the menu is broken");
        Self {
            width: image.width() as i32,
            height: image.height() as i32,
            pixels,
            // The first four bytes are the size of a step.
            palette: table[4..].as_chunks().0.to_vec(),
        }
    }

    fn nearest(&self, linear: Rgb) -> [u8; 4] {
        let [r, g, b] = GAMMA.encode(linear).map(|value| (value as usize + 1) / 3);
        self.palette[r + (g + b * STEPS) * STEPS]
    }

    /// The part to show on a grid: x, y, width and height. The edge of the picture is
    /// left out.
    fn part(&self, columns: i32, rows: i32) -> [f32; 4] {
        let [width, height] = [self.width, self.height].map(|size| (size - 2) as f32);
        let aspect = columns as f32 / rows as f32;
        let mut part = if aspect > width / height {
            [1.0, 1.0, width, width / aspect]
        } else {
            let part_width = height * aspect;
            [1.0 + 0.5 * (width - part_width), 1.0, part_width, height]
        };
        let margin = 4.0 * (part[3] / rows as f32);
        part[0] = part[0].min(FOCUS_X - margin);
        part
    }

    fn scale(&self, columns: i32, rows: i32) -> Vec<AnsiCell> {
        let [x, y, width, height] = self.part(columns, rows).map(f64::from);
        // Pixels at which a row of `count` pairs of samples reads.
        let samples = |start: f64, size: f64, count: i32, end: i32| -> Vec<[i32; 2]> {
            let pairs = (2 * count) as f64;
            let first = (256.0 * start + 128.0 * size / pairs - 128.0).round() as i32;
            let at = move |i: i32| {
                let offset = (256.0 * size * i as f64 / pairs).round() as i32;
                ((first + offset) >> 8).clamp(0, end - 1)
            };
            (0..count).map(|i| [at(2 * i), at(2 * i + 1)]).collect()
        };
        let xs = samples(x, width, columns, self.width);
        let ys = samples(y, height, rows, self.height);

        let columns = columns as usize;
        let mut cells = Vec::with_capacity(columns * ys.len());
        // What the cells of this row and the next two have to make up for. Two more
        // columns at the right and one at the left catch what falls off.
        let mut errors = [(); 3].map(|_| vec![[0; 3]; columns + 3]);
        for &[lower, upper] in &ys {
            for (x, &[left, right]) in xs.iter().enumerate() {
                let i = x + 1;
                let error = errors[0][i];
                let sample = |x: i32, y: i32| {
                    let pixel = self.pixels[(y * self.width + x) as usize].map(i32::from);
                    let pixel = GAMMA.decode(pixel);
                    std::array::from_fn(|c| {
                        let value = (pixel[c] + error[c]).clamp(0, LIGHT);
                        (value * BRIGHTER).min(LIGHT)
                    })
                };
                let quarters = [
                    sample(left, lower),
                    sample(right, lower),
                    sample(left, upper),
                    sample(right, upper),
                ];
                let (cell, rest) = self.cell(quarters);
                cells.push(cell);
                for (row, i) in [
                    (0, i + 1),
                    (0, i + 2),
                    (1, i - 1),
                    (1, i),
                    (1, i + 1),
                    (2, i),
                ] {
                    (0..3).for_each(|c| errors[row][i][c] += rest[c]);
                }
            }
            errors[0].fill([0; 3]);
            errors.rotate_left(1);
        }
        cells
    }

    /// The cell that comes closest to four colors (left and right below, then above)
    /// and what every neighbor gets of the difference.
    fn cell(&self, quarters: [Rgb; 4]) -> (AnsiCell, Rgb) {
        let [ll, lr, ul, ur] = quarters;
        let half = |a: Rgb, b: Rgb| {
            let slot = self.nearest(std::array::from_fn(|c| (a[c] + b[c]) >> 1));
            (slot[2], palette_color(slot[2]))
        };
        let (left, right) = (half(ll, ul), half(lr, ur));
        let (bottom, top) = (half(ll, lr), half(ul, ur));
        let sum: Rgb = std::array::from_fn(|c| ll[c] + lr[c] + ul[c] + ur[c]);
        let [back, front, _, density] = self.nearest(sum.map(|value| (value + 2) >> 2));
        let tone = half_tone(back, front, density as i32);

        let wanted = quarters.map(|color| GAMMA.encode(color));
        let error = |colors: [Rgb; 4]| -> i32 {
            let pairs = colors.iter().zip(&wanted);
            let error = |(a, b): (&Rgb, &Rgb)| {
                let [r, g, b] = std::array::from_fn(|c| (a[c] - b[c]).abs());
                2 * r + 3 * g + b
            };
            pairs.map(error).sum()
        };
        let sides = error([left.1, right.1, left.1, right.1]);
        let layers = error([bottom.1, bottom.1, top.1, top.1]);
        let mixed = error([tone; 4]);

        let (gl, fg, bk, colors) = if mixed <= sides && mixed <= layers {
            (176 + density, front, back, [tone; 2])
        } else if layers < sides {
            (220, bottom.0, top.0, [bottom.1, top.1])
        } else {
            (221, left.0, right.0, [left.1, right.1])
        };
        let [a, b] = colors.map(|color| GAMMA.decode(color));
        let rest = std::array::from_fn(|c| (sum[c] - 2 * (a[c] + b[c])) / 32);
        let cell = AnsiCell {
            fg: if fg == bk { 31 } else { 16 + fg },
            bk: 16 + bk,
            gl,
            spare: 0,
        };
        (cell, rest)
    }
}

/// Color of the 6x6x6 cube.
fn palette_color(index: u8) -> Rgb {
    let index = index as i32;
    [index / 36, index / 6 % 6, index % 6].map(|step| step * 51)
}

fn half_tone(back: u8, front: u8, density: i32) -> Rgb {
    let [back, front] = [back, front].map(|index| GAMMA.decode(palette_color(index)));
    let mixed = |c: usize| ((3 - density) * back[c] + (1 + density) * front[c] + 2) >> 2;
    GAMMA.encode(std::array::from_fn(mixed))
}

/// The picture for the last grid size.
#[derive(Resource, Default)]
pub struct Background {
    size: [i32; 2],
    cells: Vec<AnsiCell>,
}

impl Background {
    /// Cover the whole grid.
    pub fn paint(&mut self, cells: &mut UiCells) {
        let size = [cells.width(), cells.height()];
        if self.size != size {
            self.size = size;
            self.cells = PICTURE.scale(size[0], size[1]);
        }
        let columns = size[0] as usize;
        for (i, &cell) in self.cells.iter().enumerate() {
            *cells
                .cell_mut((i % columns) as i32, (i / columns) as i32)
                .unwrap() = cell;
        }
    }
}
