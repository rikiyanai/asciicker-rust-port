//! What the editor reads from images: palettes and the terrain of new maps.

use std::path::Path;

use asciicker_sim::a3d::{HEIGHT_CELLS, VISUAL_CELLS};
use image::DynamicImage;

use crate::assets::Library;
use crate::document::Document;
use crate::materials::{Palette, THEMES};

const NEW_MAP: &str = "maps/new.png";
/// Palettes that one can choose from.
const MOST_PALETTES: usize = 256;

/// The palettes of the library, or one of a theme if there are none.
pub fn palettes(library: &Library) -> Vec<Palette> {
    let mut palettes: Vec<Palette> = library
        .files(&["palettes"], ".png")
        .into_iter()
        .filter_map(|name| {
            let path = library.root()?.join("palettes").join(&name);
            let image = image::open(path).ok()?;
            let name = name.trim_end_matches(".png").into();
            Some(palette(name, &image))
        })
        .take(MOST_PALETTES)
        .collect();
    if palettes.is_empty() {
        palettes.push(Palette {
            name: THEMES[0].name.into(),
            colors: THEMES[0].palette(),
        });
    }
    palettes
}

/// An image with 16 x 16 fields has the color in the middle of each.
fn palette(name: String, image: &DynamicImage) -> Palette {
    let image = image.to_rgb8();
    let (w, h) = image.dimensions();
    let colors = std::array::from_fn(|i| {
        let (x, y) = (i as u32 % 16, i as u32 / 16);
        let x = x * w / 16 + (w + 16) / 32;
        let y = y * h / 16 + (h + 16) / 32;
        image.get_pixel(x.min(w - 1), y.min(h - 1)).0
    });
    Palette { name, colors }
}

/// The image that new maps are made of, if there is one.
pub fn new_map(root: &Path) -> Option<DynamicImage> {
    image::open(root.join(NEW_MAP)).ok()
}

impl Document {
    /// Make terrain of an image, whose pixels are the corners of height cells. Colored ones have
    /// the height in blue and gray ones in their brightness. Those with transparency have it in
    /// red, get rock where it is rough, and grass or sand by their blue where it is flat.
    pub fn add_image(&mut self, image: &DynamicImage) {
        let (heights, scale) = match image {
            DynamicImage::ImageRgb8(image) => (channel(image, 2), 4),
            DynamicImage::ImageLuma8(image) => (channel(image, 0), 4),
            DynamicImage::ImageRgba8(image) => (channel(image, 0), 8),
            _ => return,
        };
        let blue = match image {
            DynamicImage::ImageRgba8(image) => Some(channel(image, 2)),
            _ => None,
        };
        let width = image.width() as usize;
        let patches = |pixels: u32| pixels.saturating_sub(1) as usize / HEIGHT_CELLS;
        let (right, top) = (patches(image.width()), patches(image.height()));
        // The patches at the sides are left out.
        for py in 1..top.saturating_sub(1) {
            for px in 1..right.saturating_sub(1) {
                let corner = (px + py * width) * HEIGHT_CELLS;
                let id = self.add_patch(px as i32, py as i32, 0);
                self.edit_heights(id, |map| {
                    for (y, row) in map.iter_mut().enumerate() {
                        for (x, height) in row.iter_mut().enumerate() {
                            *height = scale * u16::from(heights[corner + x + y * width]);
                        }
                    }
                });
                let Some(blue) = &blue else {
                    continue;
                };
                self.edit_visuals(id, |map| {
                    for (y, row) in map.iter_mut().enumerate() {
                        for (x, visual) in row.iter_mut().enumerate() {
                            let step = VISUAL_CELLS / HEIGHT_CELLS;
                            let at = corner + x / step + y / step * width;
                            *visual = ground(&heights, blue, width, at);
                        }
                    }
                });
            }
        }
    }
}

fn channel<P: image::Pixel<Subpixel = u8>>(
    image: &image::ImageBuffer<P, Vec<u8>>,
    channel: usize,
) -> Vec<u8> {
    image.pixels().map(|p| p.channels()[channel]).collect()
}

/// The material for the pixel at `at`.
fn ground(heights: &[u8], blue: &[u8], width: usize, at: usize) -> u16 {
    const GRASS: u16 = 1;
    const SAND: u16 = 2;
    const ROCK: u16 = 4;
    const ROUGH: u32 = 20;
    const DARK: u32 = 100;
    let above = at - width;
    let below = at + width;
    let around = [
        at + 1,
        at - 1,
        above - 1,
        above,
        above + 1,
        below - 1,
        below,
        below + 1,
    ];
    let steps = around.map(|i| u32::from(heights[i].abs_diff(heights[at])));
    if steps.iter().sum::<u32>() >= ROUGH {
        return ROCK;
    }
    let blue: u32 = [at, at + 1, below, below + 1]
        .map(|i| u32::from(blue[i]))
        .iter()
        .sum();
    if blue <= DARK { GRASS } else { SAND }
}
