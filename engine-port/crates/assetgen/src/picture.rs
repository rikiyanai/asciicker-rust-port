//! Pictures, and the few operations on them that must give the pixels of the Python library PIL.

use std::path::Path;

use asciicker_viewer::sheet::{MAGENTA, Rgb};
use image::{DynamicImage, ImageFormat, ImageReader};

use crate::{Error, Result, at};

/// Sum of the differences of the three channels.
pub fn distance(a: Rgb, b: Rgb) -> u32 {
    (0..3).map(|i| u32::from(a[i].abs_diff(b[i]))).sum()
}

/// Magenta as the later stages see it, a little blurred.
pub fn is_magenta(color: Rgb) -> bool {
    color[0] > 240 && color[1] < 15 && color[2] > 240
}

#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    /// Row by row.
    pub rgb: Vec<Rgb>,
    /// Only for a picture that has transparency.
    pub alpha: Option<Vec<u8>>,
}

impl Picture {
    pub fn new(width: usize, height: usize, fill: Rgb) -> Self {
        Self {
            width,
            height,
            rgb: vec![fill; width * height],
            alpha: None,
        }
    }

    pub fn at(&self, x: usize, y: usize) -> Rgb {
        self.rgb[y * self.width + x]
    }

    pub fn open(path: &Path) -> Result<Self> {
        let reader = ImageReader::open(path)
            .and_then(ImageReader::with_guessed_format)
            .map_err(|error| Error(format!("Cannot load image: {} ({error})", path.display())))?;
        let is_gif = reader.format() == Some(ImageFormat::Gif);
        let image = reader
            .decode()
            .map_err(|error| Error(format!("Cannot load image: {} ({error})", path.display())))?;
        let mut picture = Self::from_image(&image);
        // The decoder gives every GIF an alpha channel.
        if is_gif && picture.alpha.iter().flatten().all(|&alpha| alpha == 255) {
            picture.alpha = None;
        }
        Ok(picture)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        image::load_from_memory(bytes)
            .map(|image| Self::from_image(&image))
            .map_err(|error| Error(format!("Cannot load image: {error}")))
    }

    fn from_image(image: &DynamicImage) -> Self {
        let (width, height) = (image.width() as usize, image.height() as usize);
        let has_alpha = image.color().has_alpha();
        // Of 16 bits PIL keeps the upper eight; the conversion of `image` rounds.
        let pixels: Vec<[u8; 4]> = match image {
            DynamicImage::ImageLuma16(_)
            | DynamicImage::ImageLumaA16(_)
            | DynamicImage::ImageRgb16(_)
            | DynamicImage::ImageRgba16(_) => image
                .to_rgba16()
                .pixels()
                .map(|pixel| pixel.0.map(|value| (value >> 8) as u8))
                .collect(),
            _ => image.to_rgba8().pixels().map(|pixel| pixel.0).collect(),
        };
        Self {
            width,
            height,
            rgb: pixels.iter().map(|&[r, g, b, _]| [r, g, b]).collect(),
            alpha: has_alpha.then(|| pixels.iter().map(|pixel| pixel[3]).collect()),
        }
    }

    /// Writes a PNG file and the folders above it.
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(at(folder))?;
        }
        let size = (self.width as u32, self.height as u32);
        let written = match &self.alpha {
            None => image::save_buffer_with_format(
                path,
                self.rgb.as_flattened(),
                size.0,
                size.1,
                image::ColorType::Rgb8,
                ImageFormat::Png,
            ),
            Some(alpha) => {
                let pixels: Vec<u8> = (self.rgb.iter().zip(alpha))
                    .flat_map(|(&[r, g, b], &a)| [r, g, b, a])
                    .collect();
                image::save_buffer_with_format(
                    path,
                    &pixels,
                    size.0,
                    size.1,
                    image::ColorType::Rgba8,
                    ImageFormat::Png,
                )
            }
        };
        written.map_err(at(path))
    }

    /// The part at `x`, `y`, which must lie inside.
    pub fn crop(&self, x: usize, y: usize, width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            rgb: copy_rows(&self.rgb, self.width, (x, y), (width, height)),
            alpha: (self.alpha.as_deref())
                .map(|alpha| copy_rows(alpha, self.width, (x, y), (width, height))),
        }
    }

    /// Puts `other` at `x`, `y`; what does not fit is cut off.
    pub fn paste(&mut self, other: &Picture, x: usize, y: usize) {
        let width = other.width.min(self.width.saturating_sub(x));
        for row in 0..other.height.min(self.height.saturating_sub(y)) {
            let to = (y + row) * self.width + x;
            let from = row * other.width;
            self.rgb[to..to + width].copy_from_slice(&other.rgb[from..from + width]);
            if let Some(alpha) = &mut self.alpha {
                match &other.alpha {
                    Some(source) => {
                        alpha[to..to + width].copy_from_slice(&source[from..from + width])
                    }
                    None => alpha[to..to + width].fill(255),
                }
            }
        }
    }

    /// Fills a rectangle; what does not fit is cut off.
    pub fn fill(&mut self, x: usize, y: usize, width: usize, height: usize, color: Rgb) {
        for row in y..(y + height).min(self.height) {
            let start = row * self.width;
            self.rgb[start + x.min(self.width)..start + (x + width).min(self.width)].fill(color);
        }
    }

    /// `Image.resize(size, NEAREST)`.
    pub fn resize_nearest(&self, width: usize, height: usize) -> Self {
        // PIL adds up the step, so the rounding errors add up too.
        let sources = |from: usize, to: usize| -> Vec<usize> {
            let step = from as f64 / to as f64;
            let mut position = step * 0.5;
            (0..to)
                .map(|_| {
                    let source = (position as usize).min(from - 1);
                    position += step;
                    source
                })
                .collect()
        };
        let columns = sources(self.width, width);
        let rows = sources(self.height, height);
        let places = || {
            let columns = &columns;
            rows.iter()
                .flat_map(move |&y| columns.iter().map(move |&x| y * self.width + x))
        };
        Self {
            width,
            height,
            rgb: places().map(|place| self.rgb[place]).collect(),
            alpha: (self.alpha.as_ref()).map(|alpha| places().map(|place| alpha[place]).collect()),
        }
    }

    /// `Image.resize(size, LANCZOS)` of the colours.
    pub fn resize_lanczos(&self, width: usize, height: usize) -> Self {
        let mut picture = self.clone();
        picture.alpha = None;
        if width != self.width {
            let weights = lanczos_weights(self.width, width);
            let mut wide = Self::new(width, self.height, [0; 3]);
            for y in 0..self.height {
                for (x, (first, weights)) in weights.iter().enumerate() {
                    let pixels = weights.iter().enumerate();
                    wide.rgb[y * width + x] =
                        weighted(pixels.map(|(i, &weight)| (weight, picture.at(first + i, y))));
                }
            }
            picture = wide;
        }
        if height != self.height {
            let mut high = Self::new(width, height, [0; 3]);
            for (y, (first, weights)) in lanczos_weights(self.height, height).iter().enumerate() {
                for x in 0..width {
                    let pixels = weights.iter().enumerate();
                    high.rgb[y * width + x] =
                        weighted(pixels.map(|(i, &weight)| (weight, picture.at(x, first + i))));
                }
            }
            picture = high;
        }
        picture
    }

    /// Whether every pixel is background.
    pub fn is_empty(&self) -> bool {
        self.rgb.iter().all(|&color| color == MAGENTA)
    }
}

fn copy_rows<T: Copy>(
    values: &[T],
    stride: usize,
    (x, y): (usize, usize),
    (width, height): (usize, usize),
) -> Vec<T> {
    (y..y + height)
        .flat_map(|row| &values[row * stride + x..][..width])
        .copied()
        .collect()
}

/// PIL computes with fixed-point weights of this many bits.
const PRECISION: u32 = 22;

fn weighted(pixels: impl Iterator<Item = (i64, Rgb)>) -> Rgb {
    let mut sums = [1_i64 << (PRECISION - 1); 3];
    for (weight, color) in pixels {
        for (sum, channel) in sums.iter_mut().zip(color) {
            *sum += weight * i64::from(channel);
        }
    }
    sums.map(|sum| (sum >> PRECISION).clamp(0, 255) as u8)
}

/// For each target pixel the first source pixel and the weights from there on.
fn lanczos_weights(from: usize, to: usize) -> Vec<(usize, Vec<i64>)> {
    let sinc = |x: f64| {
        if x == 0.0 {
            1.0
        } else {
            let x = x * std::f64::consts::PI;
            x.sin() / x
        }
    };
    let lanczos = |x: f64| {
        if (-3.0..3.0).contains(&x) {
            sinc(x) * sinc(x / 3.0)
        } else {
            0.0
        }
    };
    let scale = from as f64 / to as f64;
    let stretch = scale.max(1.0);
    let support = 3.0 * stretch;
    (0..to)
        .map(|target| {
            let center = (target as f64 + 0.5) * scale;
            let first = (center - support + 0.5).max(0.0) as usize;
            let end = ((center + support + 0.5) as usize).min(from);
            let weights: Vec<f64> = (first..end)
                .map(|x| lanczos((x as f64 - center + 0.5) * (1.0 / stretch)))
                .collect();
            let sum: f64 = weights.iter().sum();
            let fixed = weights.iter().map(|weight| {
                let weight = if sum == 0.0 { *weight } else { weight / sum };
                let scaled = weight * f64::from(1_u32 << PRECISION);
                (scaled + 0.5_f64.copysign(scaled)) as i64
            });
            (first, fixed.collect())
        })
        .collect()
}
